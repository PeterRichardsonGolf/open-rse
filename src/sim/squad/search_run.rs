//! A team's search, as the squad carries it out: the order that starts and stops it, and each
//! tick's work (see `search.rs` for the rules). The team sends itself where the search picks with
//! the order it already has for that (`Order::Go`: the first member goes and the rest follow it),
//! and the rules of engagement it had are given back when the search ends.

use super::*;
use super::search::{BUSY_CAP, CLAIM_FOR, COOL_FOR, CONTACT_BAND, CONTACT_REACH, ENTRY_CAP, ENTRY_TRIES, Entering, Entry, FLOOD_WORK, NO_ROUTE_WAIT, Pending, Pick, Progress, SearchRun, SweepMap, SectorState, cut_off_left, entry, first_of, floor_plan, given_up, given_up_left, grow_rooms, next_stage, next_retry, passed_over, pick_from, reachable_left, record_stall, sector_tree};
use crate::sim::nav::{Blockers, Flood};
use crate::sim::tactical::planner::ray_clear;

/// With the search hint on, it comes once this few terrorists are up (after the first full recheck)
const HINT_AT_MOST: usize = 5;
/// With the known places on (`Squad::search_known`), where the terrorists are is known once this few
/// are up: the last two
const KNOWN_AT_MOST: usize = 2;

/// The doorway portals every leaf of whose door stands shut (or less than half open) or is locked:
/// a searching team's members do not open these themselves, the door entry does. A door blown open
/// is open, so it is not here (only its lock would, and a blown door is not locked): a double door
/// with one leaf open (and not locked) is a way through too.
pub(super) fn shut_portals(sim: &Sim) -> Vec<bool> {
    let portals = sim.level.portals.portals.len();
    let mut shut = vec![true; portals];
    let mut any = vec![false; portals];
    for (d, door) in sim.doors.iter().enumerate() {
        let Some(p) = door.portal.filter(|&p| p < portals) else { continue };
        any[p] = true;
        shut[p] &= crate::door::counts_shut(&sim.door_states[d]) || sim.gadgets.locked.contains(&d);
    }
    (0..portals).map(|p| any[p] && shut[p]).collect()
}

/// Whether the mission has a hostage still to find or bring out, who could be behind a door
pub(in crate::sim::squad) fn hostages_possible(sim: &Sim) -> bool {
    sim.rules.as_ref().is_some_and(|r| r.hostages.iter().any(|h| h.care != crate::sim::rules::Care::Out && sim.npcs.get(h.npc).is_some_and(|n| !n.health.is_dead())))
}

/// Which rooms (by the grid's number for them) are open to the sky
fn open_rooms(sim: &Sim) -> Vec<u32> {
    (0..sim.level.rooms.rooms.len())
        .filter(|&i| sim.level.rooms.rooms[i].flash_space == crate::map::FlashSpace::Open)
        .filter_map(|i| sim.visibility.number_of(i))
        .collect()
}

/// The hostages going with one of `slots` (by character)
fn hostages_with(sim: &Sim, slots: &[usize]) -> Vec<usize> {
    sim.rules.as_ref().map_or(Vec::new(), |r| r.hostages.iter().filter(|h| matches!(h.care, crate::sim::rules::Care::Following(s) if slots.contains(&s))).map(|h| h.npc).collect())
}

/// Whether character `i` is a terrorist still up
fn terrorist_up(sim: &Sim, i: usize) -> bool {
    sim.npcs.get(i).is_some_and(|n| n.mind.is_some() && !n.health.is_dead()) && !sim.is_hostage(i)
}

/// Whether the answer to an order to search says the team began (or was already searching)
fn started(text: &str) -> bool {
    matches!(text, "Search" | "Search carefully")
}

/// A team's name as a message says it: its colour (`Red`)
pub(super) fn team_name(number: u32) -> String {
    let colour = team::colour(number);
    let mut name = colour[..1].to_string();
    name.push_str(&colour[1..].to_ascii_lowercase());
    name
}

/// Who an order to search for other teams is for, as a message says it; none for the player's own team
pub(super) fn scope_name(scope: SearchScope) -> Option<String> {
    match scope {
        SearchScope::Own => None,
        SearchScope::Team(n) => Some(team_name(n)),
        SearchScope::AllAi => Some("Other teams".to_string()),
        SearchScope::All => Some("All teams".to_string()),
    }
}

impl Squad {
    /// Whether the team is searching, and whether it was asked to search carefully
    pub fn searching(&self) -> Option<bool> {
        self.team.search.as_ref().map(|s| s.careful)
    }

    /// Where the team's search stands, for the test cards: `searching`, `careful`, `swept`, `done`
    /// (no terrorist left), `escort` (a hostage found), `stopped`, or `none` (never begun, or ended
    /// by another order)
    pub fn search_state(&self) -> &'static str {
        match (&self.team.search, self.team.search_end) {
            (Some(run), _) => if run.careful { "careful" } else { "searching" },
            (None, Some("swept")) => "swept",
            (None, Some("done")) => "done",
            (None, Some("escort")) => "escort",
            (None, Some("stop")) => "stopped",
            _ => "none",
        }
    }

    /// How many sectors of the mission are swept, once a search has been ordered
    pub fn sectors_swept(&self) -> Option<usize> {
        self.sweep.as_ref().map(SweepMap::swept_count)
    }

    /// How many sectors the mission's search map has, once one was ordered
    pub fn sectors(&self) -> Option<usize> {
        self.sweep.as_ref().map(SweepMap::len)
    }

    /// The order to search: refused where the rule is off, with no one up, or with no grid.
    /// Asked again by a team that is searching, it only changes how carefully.
    pub(super) fn start_search(&mut self, sim: &Sim, careful: bool) -> &'static str {
        let text = self.begin_search(sim, careful);
        if started(text) {
            self.keep_sweep(sim);
        }
        text
    }

    /// The mission's memory of the sectors, built the first time a search is ordered: the player's
    /// squad's, shared by every team's search
    fn keep_sweep(&mut self, sim: &Sim) {
        if let (None, Some(nav)) = (&self.sweep, &self.nav) {
            let open = open_rooms(sim);
            // Rooms, not patches: a door always splits two
            let doors: Vec<(u32, u32)> = sim.doors.iter().filter(|d| d.rooms.len() == 2).map(|d| (d.rooms[0], d.rooms[1])).collect();
            #[cfg(test)]
            let by_patches = self.search_as_before || !sim.rooms_fully_seen;
            #[cfg(not(test))]
            let by_patches = !sim.rooms_fully_seen;
            let rooms = if by_patches {
                (0..nav.patches.len()).map(|i| vec![i]).collect()
            } else {
                grow_rooms(&nav.patches, |a, b| ray_clear(sim, a, b), |a, b| a != b && doors.iter().any(|&d| d == (a, b) || d == (b, a)))
            };
            let mut sweep = SweepMap::from_groups(&nav.patches, &rooms, |room| open.contains(&room));
            // A revisit walks a room again, every point of it, seen or not
            sweep.set_walk_again(sim.search_mend);
            self.sweep = Some(sweep);
        }
    }

    /// This team begins to search (see `start_search`); the memory of the sectors is the caller's
    fn begin_search(&mut self, sim: &Sim, careful: bool) -> &'static str {
        let text = if careful { "Search carefully" } else { "Search" };
        if !sim.team_search {
            return "Search is off";
        }
        let up = self.up(sim);
        let Some(&leader) = up.first() else { return "No team" };
        if self.nav.is_none() {
            return "Can't search here";
        }
        // A team held after a search is let go by the order
        self.team.search_hold = false;
        // Careful and plain search are the same walk for now (the careful one's slower, crouched pace is
        // the search's fourth task); only the flag differs
        if let Some(run) = self.team.search.as_mut() {
            run.careful = careful;
            return text;
        }
        let now = sim.time;
        // What the team was doing is let go: the plan's step goes back in the queue, the player's
        // orders and steps are dropped
        self.cancel_orders();
        self.pause_plan();
        self.scripts.clear();
        self.spots.clear();
        let feet = sim.players[leader].player.pos;
        // The team searches by its own rules of engagement and speed (the owner's call), and has
        // them still at the end
        let mut run = SearchRun::new(careful, self.team.mode, self.team.speed, feet, now);
        let slots: Vec<usize> = self.members.iter().map(|m| m.slot).collect();
        run.escorted = hostages_with(sim, &slots);
        run.had_up = Squad::terrorists_up(sim) > 0;
        self.team.search = Some(run);
        self.team.search_end = None;
        self.order = Order::Go { point: feet, reached: true };
        self.note_team(sim, "Search", "start", format!("careful={careful}"));
        text
    }

    /// The order to stop searching: they hold where they stand
    pub(super) fn stop_search(&mut self, sim: &mut Sim, player: bool) -> &'static str {
        if self.team.search.is_none() {
            return "Not searching";
        }
        self.finish_search(sim, "stop", true, player);
        "Search stopped"
    }

    /// The numbers of the teams `scope` names that the mission has: the player's own team first
    pub(super) fn scope_numbers(&self, scope: SearchScope) -> Vec<u32> {
        let own = self.team.number;
        match scope {
            SearchScope::Own => vec![own],
            SearchScope::Team(n) => self.team_numbered(n).map(|_| vec![n]).unwrap_or_default(),
            SearchScope::AllAi => self.others.iter().map(|t| t.team.number).collect(),
            SearchScope::All => self.teams().map(|t| t.team.number).collect(),
        }
    }

    /// The order to search for the teams `scope` names (called on the player's squad): each begins
    /// as the player's own team does, and they share the mission's memory of the sectors. What to
    /// say: the one team's answer, or for several, that they search if any does (else the first
    /// refusal).
    pub fn search_teams(&mut self, sim: &Sim, scope: SearchScope, careful: bool) -> &'static str {
        if !sim.team_search {
            return "Search is off";
        }
        let mut said: Option<&'static str> = None;
        let mut any = false;
        for n in self.scope_numbers(scope) {
            let text = if n == self.team.number {
                self.begin_search(sim, careful)
            } else {
                match self.others.iter_mut().find(|t| t.team.number == n) {
                    Some(t) => {
                        let text = t.begin_search(sim, careful);
                        self.events.append(&mut t.events);
                        text
                    }
                    None => "No team",
                }
            };
            any |= started(text);
            said.get_or_insert(text);
            if started(text) {
                said = Some(text);
            }
        }
        if any {
            self.keep_sweep(sim);
        }
        said.unwrap_or("No team")
    }

    /// The order to stop searching for the teams `scope` names: each that searches holds where it stands
    pub fn stop_teams(&mut self, sim: &mut Sim, scope: SearchScope) -> &'static str {
        let mut any = false;
        for n in self.scope_numbers(scope) {
            let text = if n == self.team.number {
                self.stop_search(sim, true)
            } else {
                match self.others.iter_mut().find(|t| t.team.number == n) {
                    Some(t) => {
                        let text = t.stop_search(sim, false);
                        self.events.append(&mut t.events);
                        text
                    }
                    None => "Not searching",
                }
            };
            any |= text == "Search stopped";
        }
        if any { "Search stopped" } else { "Not searching" }
    }

    /// The sectors two or more teams are going to at once (none, by the rule): for the test cards
    pub fn search_shared(&self) -> usize {
        let targets: Vec<usize> = self.teams().filter_map(|t| t.team.search.as_ref().and_then(|r| r.target)).collect();
        targets.iter().enumerate().filter(|(i, s)| targets[..*i].contains(s)).count()
    }

    /// Ends the team's search for `why`, as the player's own team's: the rules of engagement it had
    /// come back, and the team holds where its leader stands. Nothing if it is not searching.
    pub fn end_search(&mut self, sim: &mut Sim, why: &'static str) {
        self.finish_search(sim, why, true, true);
    }

    /// The search ends because an order was given, which has set the order the team is under
    pub(super) fn finish_search_by_order(&mut self, sim: &mut Sim) {
        self.finish_search(sim, "order", false, true);
    }

    fn finish_search(&mut self, sim: &mut Sim, why: &'static str, hold: bool, player: bool) {
        let Some(run) = self.team.search.take() else { return };
        // A door entry that is under way is dropped: its steps, and what the team was told by them
        if let Some(e) = &run.entry {
            self.abort_entry(sim, e);
        }
        // The room of a clear that was held is let go, entry or none
        self.drop_steps(&[]);
        for n in self.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
            n.bar(&[]);
            n.forbid_ladders(false);
        }
        self.team.mode = run.saved_mode;
        self.team.speed = run.saved_speed;
        self.team.search_end = Some(why);
        // The player's own team, finished or stopped, stays where it is until his next order; another
        // team goes back to its plan at once (the step the search paused starts again), a hostage it
        // found going with it along its plan
        self.team.search_hold = player && matches!(why, "swept" | "gave_up" | "stop" | "done" | "escort");
        self.team.release_order();
        if hold {
            if let Some(&leader) = self.up(sim).first() {
                self.order = Order::Go { point: sim.players[leader].player.pos, reached: true };
            }
        }
        self.note_team(sim, "Search", "end", format!("why={why} secs={:.0}", sim.time - run.began));
    }

    /// While searching, a change of rules takes at once and is the one the team keeps at the end
    pub(super) fn cycle_mode_searching(&mut self, now: f32) -> String {
        let said = self.cycle_mode(now);
        if let Some(run) = self.team.search.as_mut() {
            run.saved_mode = self.team.mode;
        }
        said
    }

    pub(super) fn cycle_speed_searching(&mut self, now: f32, original: bool) -> String {
        let said = self.cycle_speed(now, original);
        if let Some(run) = self.team.search.as_mut() {
            run.saved_speed = self.team.speed;
        }
        said
    }

    /// A terrorist still up whom an operative of any team sees makes the sector he is in one to search
    /// again, swept or not, and keeps it so while he is seen: walking past him (or being shot by him)
    /// is not clearing it. Then every living operative of every team, and the player, walks the
    /// sectors they stand in.
    pub(super) fn mark_walked(&mut self, sim: &Sim, human: usize, sweep: &mut SweepMap) {
        let now = sim.time;
        self.mark_contacts(sim, sweep);
        #[cfg(test)]
        let blind_walk = self.walk_sweeps_blind;
        #[cfg(not(test))]
        let blind_walk = false;
        let seen = |a: V3, b: V3| blind_walk || sight_clear(sim, a, b);
        for team in self.teams() {
            let number = team.team.number;
            for m in team.members.iter().filter(|m| alive(sim, m.slot)) {
                sweep.sweep_near_seen(sim.players[m.slot].player.pos, sim.eye(m.slot), now, number, seen);
            }
        }
        if alive(sim, human) {
            sweep.sweep_near_seen(sim.players[human].player.pos, sim.eye(human), now, self.team.number, seen);
        }
        self.tell_swept(sim, sweep);
    }

    /// Each sector swept since the last call goes into the log of the team that swept it, with how
    /// (walk or look) and from where, so a round's log shows which man called a room clear wrongly
    fn tell_swept(&mut self, sim: &Sim, sweep: &mut SweepMap) {
        for t in sweep.take_swept() {
            let [x, y, z] = t.from.map(|v| v.round() as i32);
            self.note_team_number(sim, t.by, "Search", "sector_swept", format!("sector={} room={} how={} from={x},{y},{z}", t.sector, sweep.sector(t.sector).room, t.how));
        }
    }

    /// A terrorist still up whom an operative of any team sees makes his sector hot (see
    /// `SweepMap::hot`), and where he was seen is kept
    fn mark_contacts(&mut self, sim: &Sim, sweep: &mut SweepMap) {
        let now = sim.time;
        let Some(nav) = self.nav.clone() else { return };
        let mut seen: Vec<(u32, usize, usize)> = Vec::new();
        for team in self.teams() {
            for m in team.members.iter().filter(|m| alive(sim, m.slot)) {
                for &i in &m.seen {
                    if sim.npcs.get(i).is_some_and(|n| n.mind.is_some() && !n.health.is_dead()) && !seen.iter().any(|c| c.1 == i) {
                        seen.push((team.team.number, i, m.slot));
                    }
                }
            }
        }
        for (number, i, by) in seen {
            let n = &sim.npcs[i];
            let feet = [n.pos[0], n.floor, n.pos[2]];
            sweep.saw(i, feet, now);
            if let Some(s) = nav.patch_at(sim, feet).and_then(|p| sweep.sector_of_patch(p)) {
                let newly = !sweep.is_hot(s);
                let was_swept = sweep.hot(s, now);
                if newly {
                    self.note_team_number(sim, number, "Search", "hot", format!("sector={s} terrorist={i} by={by}"));
                }
                if was_swept {
                    self.note_team_number(sim, number, "Search", "contact", format!("sector={s} terrorist={i} by={by}"));
                }
            }
        }
        // With the known places on and the last few up, each one's sector is hot, as if he were seen
        // there: it is searched first and not swept while he is in it
        if self.search_known && self.teams().any(|t| t.team.search.is_some()) {
            let up: Vec<usize> = (0..sim.npcs.len()).filter(|&i| terrorist_up(sim, i)).collect();
            if !up.is_empty() && up.len().max(Squad::terrorists_up(sim)) <= KNOWN_AT_MOST {
                for i in up {
                    let n = &sim.npcs[i];
                    let feet = [n.pos[0], n.floor, n.pos[2]];
                    if let Some(s) = nav.patch_at(sim, feet).and_then(|p| sweep.sector_of_patch(p)) {
                        if !sweep.is_hot(s) {
                            self.search_says(sim, "known", format!("sector={s} terrorist={i}"));
                        }
                        sweep.known(s, feet);
                        sweep.hot(s, now);
                    }
                }
            }
        }
    }

    /// The gunfire of terrorists that an operative of any team is near enough to hear, after the game's
    /// tick, into the search's memory: roughly where it came from (as a heard sound is kept), never who
    pub(super) fn note_gunfire(&mut self, sim: &Sim, events: &[Event]) {
        let ears: Vec<V3> = self.teams().flat_map(|t| t.members.iter()).filter(|m| alive(sim, m.slot)).map(|m| sim.players[m.slot].player.pos).collect();
        let Some(sweep) = self.sweep.as_mut() else { return };
        for event in events {
            if let Event::CharacterShot { npc, start, .. } = event {
                if terrorist_up(sim, *npc) && ears.iter().any(|&at| flat(at, *start) < HEARING) {
                    sweep.heard_shot(heard_place(sim, *start).0, sim.time);
                }
            }
        }
    }

    /// How many terrorists are still up: a search that swept everything does not call the area secure
    /// while any is. The count is the mission's where it has rules (the count the player is told),
    /// else the terrorists on the level who are not down.
    fn terrorists_up(sim: &Sim) -> usize {
        sim.mission_status().map(|m| m.terrorists_left)
            .unwrap_or_else(|| (0..sim.npcs.len()).filter(|&i| sim.npcs[i].mind.is_some() && !sim.npcs[i].health.is_dead() && !sim.is_hostage(i)).count())
    }

    fn search_says(&mut self, sim: &Sim, what: &'static str, detail: String) {
        self.note_team(sim, "Search", what, detail);
    }

    /// One tick of this team's search, if it has one: what its members see, whether the sector it
    /// is going to is done or it has stopped making headway, the flood that prices the sectors
    /// worked a slice, and the next pick. `human` is the player's slot for the player's team (the
    /// player's own walking is marked by `mark_walked`): another team's messages name it.
    pub(super) fn run_search(&mut self, sim: &mut Sim, human: Option<usize>, sweep: &mut SweepMap) {
        let Some(mut run) = self.team.search.take() else { return };
        let now = sim.time;
        let up = self.up(sim);
        let (Some(&leader), Some(nav)) = (up.first(), self.nav.clone()) else {
            // No one on his feet to search, or no grid to search by
            self.team.search = Some(run);
            self.finish_search(sim, "retired", false, human.is_some());
            return;
        };
        let number = self.team.number;
        let feet = sim.players[leader].player.pos;
        // On a revisit pass a sector is walked point by point (see `SweepMap::goal`)
        let goal_since = Self::walk_since(&run, run.reason);
        // Another team's messages say which team it is
        let who = human.is_none().then(|| team_name(number));
        let up_n = Squad::terrorists_up(sim);
        run.had_up |= up_n > 0;
        // A hostage has come to go with one of its members: the search ends there, the hostage found
        let slots: Vec<usize> = self.members.iter().map(|m| m.slot).collect();
        if let Some(h) = hostages_with(sim, &slots).into_iter().find(|h| !run.escorted.contains(h)) {
            self.team.search = Some(run);
            self.search_says(sim, "hostage", format!("hostage={h}"));
            self.finish_search(sim, "escort", true, human.is_some());
            self.say_hostage_found(sim, leader, who);
            return;
        }
        // None is left of the terrorists there were: the area is secure
        if run.had_up && up_n == 0 {
            self.team.search = Some(run);
            self.search_says(sim, "done", format!("sectors={}/{}", sweep.swept_count(), sweep.len()));
            self.finish_search(sim, "done", true, human.is_some());
            self.say_secure(sim, leader, who);
            return;
        }
        // The leader fell: the next one leads on to the same sector, with no new pick, and his
        // headway is counted from where he stands
        if let Some(was) = run.leader.filter(|&l| l != leader) {
            run.progress = Progress::new(feet, now);
            if let Some(t) = run.target.filter(|_| run.entry.is_none()) {
                self.order = Order::Go { point: sweep.goal(t, goal_since), reached: false };
            }
            let sector = run.target.map_or("none".to_string(), |t| t.to_string());
            self.search_says(sim, "lead", format!("from={was} to={leader} sector={sector}"));
        }
        run.leader = Some(leader);
        // Its members do not open the doors that stand shut or locked: the door entry does. The
        // doors it has found it cannot go through are closed to every way its members find, as to
        // the flood.
        run.shut = shut_portals(sim);
        run.barred.resize(run.shut.len(), false);
        for n in self.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
            n.bar(&run.barred);
            n.forbid_ladders(!run.ladders);
        }
        // What the members see of the sectors in front of them, a few lines a tick between teams
        let viewers: Vec<(V3, f32)> = self.members.iter().filter(|m| up.contains(&m.slot)).map(|m| (sim.eye(m.slot), m.gunner.facing().0)).collect();
        #[cfg(test)]
        let blind = self.search_blind;
        #[cfg(not(test))]
        let blind = false;
        sweep.look(&viewers, now, number, |a, b| !blind && ray_clear(sim, a, b));
        self.tell_swept(sim, sweep);
        // The terrorists they have seen, and where; one who is dead is forgotten
        run.contacts.retain(|c| sim.npcs.get(c.0).is_some_and(|n| !n.health.is_dead()));
        for m in self.members.iter().filter(|m| up.contains(&m.slot)) {
            for &i in &m.seen {
                if let Some(n) = sim.npcs.get(i).filter(|n| n.mind.is_some() && !n.health.is_dead()) {
                    let at = [n.pos[0], n.floor, n.pos[2]];
                    match run.contacts.iter_mut().find(|c| c.0 == i) {
                        Some(c) => c.1 = at,
                        None => run.contacts.push((i, at)),
                    }
                }
            }
        }
        // A door entry that was under way: given up if it runs on past its limit, or settled when its
        // steps are done
        let had_steps = self.team.has_steps();
        let mut settled = false;
        if let Some(e) = run.entry.clone() {
            let way_open = |sim: &Sim| sim.doors.iter().enumerate().filter(|(_, d)| d.portal == Some(e.portal as usize)).any(|(i, _)| !crate::door::counts_shut(&sim.door_states[i]) && !sim.gadgets.locked.contains(&i));
            if had_steps && now - e.since > ENTRY_CAP {
                self.abort_entry(sim, &e);
                run.entry = None;
                if way_open(sim) {
                    // The door is open: only the steps ran on. The team goes on by it.
                    self.search_says(sim, "entered", format!("door={} portal={} opened=true cut=true", sim.doors[e.door].name, e.portal));
                    if let Some(t) = run.target {
                        self.order = Order::Go { point: sweep.goal(t, goal_since), reached: false };
                        run.progress = Progress::new(feet, now);
                    }
                } else {
                    self.bar_portal(&mut run, sim, e.door, e.portal, "entry_too_long", feet);
                }
            } else if !had_steps {
                settled = true;
                run.entry = None;
                let opened = sim.doors.iter().enumerate().filter(|(_, d)| d.portal == Some(e.portal as usize)).any(|(i, _)| !crate::door::counts_shut(&sim.door_states[i]) && !sim.gadgets.locked.contains(&i));
                let tries = run.tries.iter().find(|t| t.0 == e.portal).map_or(0, |t| t.1);
                self.search_says(sim, "entered", format!("door={} portal={} opened={opened}", sim.doors[e.door].name, e.portal));
                if !opened && tries >= ENTRY_TRIES {
                    self.bar_portal(&mut run, sim, e.door, e.portal, "would_not_open", feet);
                } else if let Some(t) = run.target {
                    // On to the sector it was going to
                    self.order = Order::Go { point: sweep.goal(t, goal_since), reached: false };
                    run.progress = Progress::new(feet, now);
                }
            }
        }
        // The leader has come to a shut door on his way and stopped short of it: the team goes in by
        // the entry that suits what is known and what it carries, or leaves a locked door it cannot open
        let climbing = self.members.iter().any(|m| alive(sim, m.slot) && sim.players[m.slot].ladder.is_some());
        // (not on the tick an entry settles: the door the leader's way waited at during the clear is behind him)
        // A door another team is going in by is left to it: the team waits there (and is not stalled)
        // until that entry is over, then goes through, or makes its own entry if the door is still shut
        let mut waiting_other = false;
        if run.entry.is_none() && !had_steps && !settled && !climbing && run.target.is_some() {
            let waiting = self.members.iter().find(|m| m.slot == leader).and_then(|m| m.nav.as_ref()).and_then(|n| n.door_waiting());
            if let Some(door) = waiting.filter(|&d| d < sim.doors.len()) {
                if sim.doors[door].portal.is_some_and(|p| sweep.door_taken(p as u32, number)) {
                    waiting_other = true;
                    if run.door_wait != Some(door) {
                        run.door_wait = Some(door);
                        self.search_says(sim, "wait_door", format!("door={} portal={:?}", sim.doors[door].name, sim.doors[door].portal));
                    }
                } else {
                    run.door_wait = None;
                    self.meet_door(sim, &up, &mut run, door, feet);
                }
            } else {
                run.door_wait = None;
            }
        }
        // Working at something with limits of its own, fighting, or on a ladder: not stalled, and
        // no new pick while a climb is under way. A door entry has limits of its own (and `ENTRY_CAP`
        // over them); a fight that does not end is only waited for `BUSY_CAP` (a target that never
        // clears must not freeze the search).
        let entering = self.team.has_steps();
        // With `contact_return_fire`, an elite member answering a shooter he does not see is
        // fighting too: the team holds and answers, not leads on (`shooter::apply`)
        let answering = sim.contact_return_fire && self.elite.as_ref().is_some_and(|st| st.answering_unseen(sim));
        let fighting = answering || self.members.iter().any(|m| alive(sim, m.slot) && (m.target.is_some() || sim.players[m.slot].ladder.is_some()));
        if fighting {
            run.busy_since.get_or_insert(now);
        } else {
            run.busy_since = None;
        }
        let busy = entering || waiting_other || (fighting && (climbing || run.busy_since.is_some_and(|since| now - since < BUSY_CAP)));
        // What the revisit pass has still to stand in: not what anyone has stood in since it began
        if let Some((since, list)) = run.revisit.as_mut() {
            let since = *since;
            list.retain(|&s| !sweep.walked_since(s, since));
        }
        // The sector it was going to is done once anyone has walked or seen it (stood in again, on the
        // revisit pass): they hold where they stand until the next is picked, not on to a place that
        // no longer needs them
        let done_with = |t: usize| match (run.reason, &run.revisit) {
            ("revisit", Some((since, _))) => sweep.walked_since(t, *since),
            ("hint", _) => run.hint_since.is_some_and(|since| sweep.walked_since(t, since)),
            _ => matches!(sweep.state(t), SectorState::Swept { .. }),
        };
        // A sector goes on to the next point of it not yet stood at (revisit) or not yet seen (first pass)
        if let (Some(t), None) = (run.target, &run.entry) {
            if !done_with(t) && !busy {
                let goal = sweep.goal_from(t, goal_since, feet);
                if let Order::Go { point, .. } = self.order {
                    // (the first pass keeps the point it is going to until that is seen: no change of mind on the way)
                    let keeps = goal_since.is_none() && sweep.is_unseen_point(t, point);
                    if !keeps && flat(point, goal) > 1.0 {
                        self.order = Order::Go { point: goal, reached: false };
                        run.progress = Progress::new(feet, now);
                    }
                }
            }
        }
        if run.target.is_some_and(done_with) {
            run.target = None;
            self.order = Order::Go { point: feet, reached: true };
        }
        // The team has come to where the known places put a terrorist and none is in sight: a member
        // that stands facing elsewhere would never see him, so each looks toward the place, as at a glimpse. If that shows nobody because a door
        // leaf stands between (a door opened against the wall he squats behind), the leader shuts it.
        let mut at_known = false;
        if let (Some(t), Order::Go { reached: true, .. }) = (run.target, self.order) {
            if let Some(at) = sweep.known_place(t) {
                at_known = true;
                let since = sweep.arrived_at_known(number, t, now);
                for m in self.members.iter_mut().filter(|m| up.contains(&m.slot) && m.target.is_none() && m.seen.is_empty()) {
                    m.listen = Some((yaw_of(sub(at, sim.eye(m.slot))), now + LISTEN_FOR));
                }
                let none_seen = self.members.iter().all(|m| !up.contains(&m.slot) || m.seen.is_empty());
                let top = [at[0], at[1] + sim.world.params().body_height(true), at[2]];
                if none_seen && now - since >= LISTEN_FOR && !busy {
                    let eye = sim.eye(leader);
                    let d = sub(top, eye);
                    let len = length(d);
                    let blocker = (len > 0.0).then(|| sim.world.shot_hit(eye, [d[0] / len, d[1] / len, d[2] / len], len)).flatten().and_then(|h| h.door);
                    if let Some(door) = blocker.filter(|&b| b < sim.door_states.len() && sim.door_states[b].open > 0.0) {
                        if sim.door_states[door].target() <= 0.0 || sim.set_door_aim(leader, door, 0.0) {
                            self.search_says(sim, "known_door", format!("sector={t} door={}", sim.doors[door].name));
                        }
                    }
                }
            }
        }
        if !at_known {
            sweep.left_known(number);
        }
        // A terrorist was seen in a sector that was not hot: that sector comes first, so the team picks
        // again (not in a door entry or on a ladder, which finish first)
        if sweep.fresh_hot() && run.entry.is_none() && !climbing {
            if let Some(t) = run.target.filter(|&t| !sweep.is_hot(t)) {
                run.target = None;
                run.progress.hold(now);
                self.order = Order::Go { point: feet, reached: true };
                self.search_says(sim, "repick", format!("sector={t} why=hot"));
            }
        }
        if let Some(t) = run.target.filter(|_| run.flood.is_none()) {
            if busy {
                run.progress.hold(now);
            } else {
                // Headway keeps its hold on the sector: a long walk to a far one is not let go
                if (if sim.rooms_fully_seen { run.progress.note_new(feet, now) } else { run.progress.note(feet, now) }) {
                    run.claim_until = run.claim_until.max(now + CLAIM_FOR);
                }
                if run.progress.stalled(now, false) {
                    let gave_up = record_stall(&mut run.cooled, &mut run.stalls, number, t, now);
                    sweep.stalled_on(t, number, now + COOL_FOR);
                    run.target = None;
                    run.progress.hold(now);
                    self.order = Order::Go { point: feet, reached: true };
                    self.search_says(sim, "stall", format!("sector={t} gave_up={gave_up}"));
                }
            }
        }
        // Its hold on the sector it is going to: kept while it is busy or makes headway; run out
        // (neither for the whole hold, which the stall rule mostly ends first), the sector is let go as
        // after a stall (the second time for good), so that no team is sent to one sector again and again
        if busy {
            run.claim_until = run.claim_until.max(now + CLAIM_FOR);
        } else if let Some(t) = run.target.filter(|_| run.flood.is_none() && now >= run.claim_until) {
            let gave_up = record_stall(&mut run.cooled, &mut run.stalls, number, t, now);
            sweep.stalled_on(t, number, now + COOL_FOR);
            run.target = None;
            run.progress.hold(now);
            self.order = Order::Go { point: feet, reached: true };
            self.search_says(sim, "lapsed", format!("sector={t} gave_up={gave_up}"));
        }
        // With nowhere to go, the leader's place is priced to every sector
        if run.target.is_none() && run.flood.is_none() && !busy && now >= run.next_look {
            // Where the team stands: the leader's place, else another member's, else the nearest
            // place of the grid to the leader (it may stand where a body does not quite fit)
            let place_of = |slot: usize| {
                let at = sim.players[slot].player.pos;
                nav.grid.attach_place(&sim.world, at, &sim.standing_rooms(at, None).0)
            };
            let attached = up.iter().find_map(|&slot| place_of(slot))
                .or_else(|| nav.grid.locate(feet, &sim.standing_rooms(feet, None).0));
            match attached {
                Some(start) => {
                    let blockers = Blockers::capture(&sim.world, sim.panes.len(), &[]).bar(run.barred.clone()).forbid_ladders(!run.ladders);
                    let mut flood = Flood::new();
                    flood.reset(start, None);
                    run.flood = Some(Pending { flood, blockers, start });
                }
                None => {
                    run.next_look = now + NO_ROUTE_WAIT;
                    self.search_says(sim, "unreachable", "the leader's place has no grid place".to_string());
                }
            }
        }
        // (not while busy: no pick is made while a member fights)
        let mut done = None;
        if let Some(p) = run.flood.as_mut().filter(|_| !busy) {
            let mut work = FLOOD_WORK;
            if p.flood.step(&nav.grid, &sim.world, &p.blockers, &[], &mut work) {
                done = run.flood.take();
            }
        }
        // The flood by every way (ladders too, no door barred) that says what a way leads to at
        // all, worked a slice a tick when the search comes to its end; done, the end is weighed again
        if let Some(w) = run.wide.as_mut() {
            let mut work = FLOOD_WORK;
            if w.flood.step(&nav.grid, &sim.world, &w.blockers, &[], &mut work) {
                let w = run.wide.take().unwrap();
                run.anyway = Some((0..sweep.len()).map(|s| w.flood.paths.cost.get(sweep.sector(s).node as usize).is_some_and(|c| c.is_finite())).collect());
                run.next_look = now;
            }
        }
        let mut ended: Option<&'static str> = None;
        let mut left = given_up_left(sweep, number, &run.cooled);
        // Which sectors were left, their rooms and why, for the log: given up (after stalls) or no
        // way to them by the ways the search takes
        let mut left_at = String::new();
        if let Some(p) = done {
            let cost_at = |node: u32| p.flood.paths.cost.get(node as usize).copied().unwrap_or(f32::INFINITY);
            run.reached.resize(sweep.len(), false);
            for s in 0..sweep.len() {
                run.reached[s] |= cost_at(sweep.sector(s).node).is_finite();
            }
            // What it can still reach by its own ways and means to sweep, for the other teams to know
            let cannot: Vec<bool> = (0..sweep.len()).map(|s| given_up(&run.cooled, number, s) || !cost_at(sweep.sector(s).node).is_finite()).collect();
            let ways = (0..sweep.len()).map(|s| !matches!(sweep.state(s), SectorState::Swept { .. }) && !cannot[s]).collect();
            sweep.set_ways(number, ways);
            // With one terrorist left, where he was last known to be comes first
            let known = if up_n == 1 { Squad::known_sector(sim, &nav, sweep) } else { None };
            let first = known.and_then(|(s, t, how)| first_of(sweep, &[s], number, cost_at, now, &run.cooled).map(|(s, cost)| (s, cost, t, how)));
            let choice = match first {
                Some((s, cost, t, how)) => {
                    self.search_says(sim, "known", format!("sector={s} how={how} age={:.0}", now - t));
                    Pick::Go { s, cost, reason: "known" }
                }
                None => {
                    // (with the search mended, every sector is priced by its walk and the cheapest goes:
                    // the four nearest by straight line can all be a wall away and far round)
                    #[cfg(test)]
                    let from = (!self.search_as_before && sim.rooms_fully_seen && !sim.search_mend).then_some(feet);
                    #[cfg(not(test))]
                    let from = (sim.rooms_fully_seen && !sim.search_mend).then_some(feet);
                    let nearest = pick_from(sweep, number, from, cost_at, now, &run.cooled);
                    // (ordered, the next sector of the floor's order goes instead of the nearest; a hot
                    // one still comes first, and after it the order goes on where it was)
                    match nearest {
                        Pick::Go { reason: "nearest", .. } if sim.ordered_search => self.ordered_pick(sim, &mut run, sweep, &nav, &p.flood.paths, cost_at, feet, now).unwrap_or(nearest),
                        other => other,
                    }
                }
            };
            let mut over: Option<&'static str> = None;
            match choice {
                Pick::Go { s, cost, reason } => self.go_to_sector(sim, &mut run, sweep, s, cost, reason, feet, now),
                // Nothing reachable is left that the team has not given up: the search is over, once
                // no other team means to sweep what this one cannot, and once what a way leads to at all
                // is known
                Pick::NoRoute if !reachable_left(sweep, number, cost_at, &run.cooled) => {
                    let others = sweep.left_to_others(number, |s| cannot[s]);
                    if others > 0 {
                        run.next_look = now + NO_ROUTE_WAIT;
                        if !run.waits {
                            run.waits = true;
                            self.search_says(sim, "wait_others", format!("sectors={others}"));
                        }
                    } else if let Some(anyway) = &run.anyway {
                        // What a way leads to that this team was kept from (by a door it barred, a
                        // ladder, any way the search does not take) was never searched: that is not
                        // secure, and it is counted with what was given up
                        left = cut_off_left(sweep, number, cost_at, &run.cooled, anyway);
                        left_at = (0..sweep.len())
                            .filter(|&s| !matches!(sweep.state(s), SectorState::Swept { .. }))
                            .filter_map(|s| {
                                let why = if given_up(&run.cooled, number, s) {
                                    "given_up"
                                } else if anyway.get(s).copied().unwrap_or(false) && !cost_at(sweep.sector(s).node).is_finite() {
                                    "no_way"
                                } else {
                                    return None;
                                };
                                Some(format!("{s}:room{}:{why}", sweep.sector(s).room))
                            })
                            .collect::<Vec<_>>()
                            .join(",");
                        over = Some(if left > 0 { "gave_up" } else { "swept" });
                    } else {
                        let blockers = Blockers::capture(&sim.world, sim.panes.len(), &[]);
                        let mut flood = Flood::new();
                        flood.reset(p.start, None);
                        run.wide = Some(Pending { flood, blockers, start: p.start });
                        run.next_look = f32::INFINITY;
                    }
                }
                // What is left is cooled for now: they look again when the first cool-off ends
                Pick::NoRoute => {
                    run.next_look = next_retry(&run.cooled, number, now).unwrap_or(now + NO_ROUTE_WAIT);
                    self.search_says(sim, "retry", format!("at={:.0}", run.next_look));
                }
                Pick::Swept => over = Some("swept"),
            }
            // Everything is swept and a terrorist is still up, unseen: before it ends, the team goes
            // round once more, to the sectors swept longest ago first
            // (with the search hint on, once that round is made and five or fewer are up, the rooms they
            // are in and beside come first)
            let rechecked = run.revisit_used && run.revisit.as_ref().is_none_or(|(_, list)| list.is_empty());
            if over == Some("swept") && up_n > 0 && self.search_hint && up_n <= HINT_AT_MOST && rechecked {
                if let Some((s, cost)) = self.hint_pick(sim, &nav, &mut run, sweep, cost_at, "recheck", now) {
                    self.go_to_sector(sim, &mut run, sweep, s, cost, "hint", feet, now);
                    over = None;
                }
            }
            if over == Some("swept") && up_n > 0 {
                if let Some((s, cost)) = self.next_revisit(sim, &mut run, sweep, cost_at, now, sim.search_mend) {
                    self.go_to_sector(sim, &mut run, sweep, s, cost, "revisit", feet, now);
                    over = None;
                } else if run.revisit.as_ref().is_some_and(|(_, list)| !list.is_empty()) {
                    // What is left of the pass is cooled for now: it goes on when the cool-off ends
                    run.next_look = next_retry(&run.cooled, number, now).unwrap_or(now + NO_ROUTE_WAIT);
                    over = None;
                }
            }
            // Some of it cannot be reached and a terrorist is still up: the search does not say so yet.
            // It tries the ways over ladders it does not take at first, then (with the search hint on)
            // the rooms the terrorists are in and beside, then goes round what it can reach once more;
            // when all that is done it says what was not reached, and holds.
            if over == Some("gave_up") && up_n > 0 {
                let pass_done = run.revisit_used && run.revisit.as_ref().is_none_or(|(_, list)| list.is_empty());
                if !run.ladders {
                    run.ladders = true;
                    run.anyway = None;
                    run.next_look = now;
                    self.search_says(sim, "ladders", format!("left={left} left_at={left_at} terrorists_up={up_n}"));
                    over = None;
                } else if let Some((s, cost)) = self.search_hint.then(|| self.hint_pick(sim, &nav, &mut run, sweep, cost_at, "unreached", now)).flatten() {
                    self.go_to_sector(sim, &mut run, sweep, s, cost, "hint", feet, now);
                    over = None;
                } else if !pass_done {
                    if let Some((s, cost)) = self.next_revisit(sim, &mut run, sweep, cost_at, now, sim.search_mend) {
                        self.go_to_sector(sim, &mut run, sweep, s, cost, "revisit", feet, now);
                        over = None;
                    } else if run.revisit.as_ref().is_some_and(|(_, list)| !list.is_empty()) {
                        run.next_look = next_retry(&run.cooled, number, now).unwrap_or(now + NO_ROUTE_WAIT);
                        over = None;
                    }
                }
            }
            ended = over;
        }
        // The map knows where it is going and which doorway it is going in by, for the other teams
        sweep.hold(number, run.target, run.claim_until);
        sweep.enter(number, run.entry.as_ref().map(|e| e.portal));
        self.team.search = Some(run);
        match ended {
            Some("swept") => {
                let up = Squad::terrorists_up(sim);
                self.search_says(sim, "swept", format!("sectors={}/{} terrorists_up={up}", sweep.swept_count(), sweep.len()));
                self.finish_search(sim, "swept", true, human.is_some());
                if up == 0 {
                    self.say_secure(sim, leader, who);
                } else {
                    // Swept, but a terrorist is still up somewhere: not secure, and nothing is called
                    let left = if up == 1 { "1 terrorist left".to_string() } else { format!("{up} terrorists left") };
                    let (text, word) = match &who {
                        None => (format!("Search ended: {left}"), "SEARCH ENDED".to_string()),
                        Some(name) => (format!("{name}: search ended, {left}"), format!("{}: SEARCH ENDED", name.to_ascii_uppercase())),
                    };
                    self.caption = Some((word, now + ORDER_SHOWN));
                    self.order_message = Some((text.clone(), now + CAPTION));
                    self.notice = Some(text);
                }
            }
            Some(_) => {
                self.search_says(sim, "gave_up", format!("sectors={}/{} left={left} left_at={left_at}", sweep.swept_count(), sweep.len()));
                self.finish_search(sim, "gave_up", true, human.is_some());
                // Not "area secure": some of it was never searched; and the terrorists still up, if any
                let mut areas = if left == 1 { "1 area not reached".to_string() } else { format!("{left} areas not reached") };
                match Squad::terrorists_up(sim) {
                    0 => {}
                    1 => areas.push_str(", 1 terrorist left"),
                    n => areas.push_str(&format!(", {n} terrorists left")),
                }
                let (text, word) = match &who {
                    None => (format!("Search ended: {areas}"), "SEARCH ENDED".to_string()),
                    Some(name) => (format!("{name}: search ended, {areas}"), format!("{}: SEARCH ENDED", name.to_ascii_uppercase())),
                };
                self.caption = Some((word, now + ORDER_SHOWN));
                self.order_message = Some((text.clone(), now + CAPTION));
                self.notice = Some(text);
            }
            None => {}
        }
    }

    /// Since when a sector is walked point by point for `reason`: the revisit pass's (and the hint's)
    /// start, none for the first pass
    fn walk_since(run: &SearchRun, reason: &str) -> Option<f32> {
        match reason {
            "revisit" => run.revisit.as_ref().map(|r| r.0),
            "hint" => run.hint_since,
            _ => None,
        }
    }

    /// The sectors the search hint points the team at (`Squad::search_hint`): for each terrorist up,
    /// his room and the rooms a door leads to from it, the sectors in them that no one has stood in
    /// since the hint began; the group nearest the team first, its own room's sectors before the next
    /// rooms', read afresh each time as the terrorists move. Empty when no terrorist is up.
    fn hint_sectors(sim: &Sim, nav: &Navigation, sweep: &SweepMap, run: &SearchRun, cost_at: impl Fn(u32) -> f32) -> Vec<usize> {
        let since = run.hint_since.unwrap_or(f32::INFINITY);
        let mut groups: Vec<(f32, Vec<usize>)> = Vec::new();
        for i in (0..sim.npcs.len()).filter(|&i| terrorist_up(sim, i)) {
            let n = &sim.npcs[i];
            let feet = [n.pos[0], n.floor, n.pos[2]];
            let Some(at) = nav.patch_at(sim, feet).and_then(|p| sweep.sector_of_patch(p)).or_else(|| sweep.nearest(feet)) else { continue };
            // (a sector is a group of patches, which may be of more than one room: a room is in the
            // sectors its patches are in)
            let room = nav.patches.get(nav.patch_at(sim, feet).unwrap_or(usize::MAX)).map_or(sweep.sector(at).room, |p| p.room);
            let next: Vec<u32> = sim.doors.iter().filter(|d| d.rooms.len() == 2 && d.rooms.contains(&room)).flat_map(|d| d.rooms.iter().copied().filter(|&r| r != room)).collect();
            let mut own: Vec<usize> = vec![at];
            let mut beside: Vec<usize> = Vec::new();
            for (p, patch) in nav.patches.iter().enumerate() {
                let Some(s) = sweep.sector_of_patch(p) else { continue };
                if sweep.walked_since(s, since) || own.contains(&s) || beside.contains(&s) {
                    continue;
                }
                if patch.room == room {
                    own.push(s);
                } else if next.contains(&patch.room) {
                    beside.push(s);
                }
            }
            own.retain(|&s| !sweep.walked_since(s, since));
            let by_cost = |a: &usize, b: &usize| cost_at(sweep.sector(*a).node).total_cmp(&cost_at(sweep.sector(*b).node));
            own.sort_by(by_cost);
            beside.sort_by(by_cost);
            own.extend(beside);
            let near = own.iter().map(|&s| cost_at(sweep.sector(s).node)).filter(|c| c.is_finite()).fold(f32::INFINITY, f32::min);
            groups.push((near, own));
        }
        groups.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<usize> = Vec::new();
        for (_, g) in groups {
            for s in g {
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        out
    }

    /// The next sector of the search hint the team may go to, and its cost, said in the log (see
    /// `hint_sectors`); the hint begins at the first call. None when the hint has nothing left to clear.
    #[allow(clippy::too_many_arguments)]
    fn hint_pick(&mut self, sim: &Sim, nav: &Navigation, run: &mut SearchRun, sweep: &SweepMap, cost_at: impl Fn(u32) -> f32 + Copy, why: &'static str, now: f32) -> Option<(usize, f32)> {
        let since = *run.hint_since.get_or_insert(now);
        let list = Self::hint_sectors(sim, nav, sweep, run, cost_at);
        let (s, cost) = first_of(sweep, &list, self.team.number, cost_at, now, &run.cooled)?;
        self.search_says(sim, "hint", format!("sector={s} room={} why={why} sectors={} since={since:.0}", sweep.sector(s).room, list.len()));
        Some((s, cost))
    }

    /// The team sets out for sector `s`, which costs `cost` to walk to, for `reason`
    #[allow(clippy::too_many_arguments)]
    fn go_to_sector(&mut self, sim: &Sim, run: &mut SearchRun, sweep: &SweepMap, s: usize, cost: f32, reason: &'static str, feet: V3, now: f32) {
        let point = sweep.goal(s, Self::walk_since(run, reason));
        self.front = yaw_of(sub(point, feet));
        self.order = Order::Go { point, reached: false };
        run.target = Some(s);
        run.reason = reason;
        run.claim_until = now + CLAIM_FOR;
        run.progress = Progress::new(feet, now);
        run.waits = false;
        self.search_says(sim, "pick", format!("sector={s} cost={cost:.0} reason={reason}"));
    }

    /// The next sector of the team's order (`Sim::ordered_search`): the first of the floor's order (see
    /// `search::floor_plan`) not swept. What is swept is done with; what it gave up or no way leads to
    /// any more is left out of the order, and said. With nothing of the order left, the next order is
    /// made from where it stands (`search::next_stage`). When the first is one it stalled on a short
    /// while ago or another team is going to, it is passed over (said once) and the order is made again
    /// from where it stands, of only what it may go to now. None when nothing is left.
    #[allow(clippy::too_many_arguments)]
    fn ordered_pick(&mut self, sim: &Sim, run: &mut SearchRun, sweep: &SweepMap, nav: &Navigation, paths: &crate::sim::nav::Paths, cost_at: impl Fn(u32) -> f32 + Copy, feet: V3, now: f32) -> Option<Pick> {
        let number = self.team.number;
        let mut kept = Vec::with_capacity(run.plan.len());
        for s in std::mem::take(&mut run.plan) {
            if matches!(sweep.state(s), SectorState::Swept { .. }) {
                continue;
            }
            match passed_over(sweep, number, s, cost_at, now, &run.cooled) {
                Some(why @ ("given_up" | "unreachable")) => self.say_passed(sim, run, s, why),
                _ => kept.push(s),
            }
        }
        run.plan = kept;
        if run.plan.is_empty() {
            self.plan_floor(sim, run, sweep, nav, paths, cost_at, feet, now, false);
        }
        let &first = run.plan.first()?;
        match passed_over(sweep, number, first, cost_at, now, &run.cooled) {
            None => return Some(Pick::Go { s: first, cost: cost_at(sweep.sector(first).node), reason: "order" }),
            Some(why) => self.say_passed(sim, run, first, why),
        }
        // The next of the order is another team's to sweep, or one it stalled on: the order is made again
        // from where it stands, of what it may go to (not on down the order, which another team's way
        // may have left far off)
        self.plan_floor(sim, run, sweep, nav, paths, cost_at, feet, now, true);
        let &s = run.plan.first()?;
        passed_over(sweep, number, s, cost_at, now, &run.cooled).is_none().then(|| Pick::Go { s, cost: cost_at(sweep.sector(s).node), reason: "order" })
    }

    /// The order of what the team sweeps next (see `ordered_pick`, `search::next_stage`), and what it
    /// says of it: the floor's height and which part of it (`rooms` or `open` air), its sectors in
    /// order, and those of them no way leads to
    #[allow(clippy::too_many_arguments)]
    fn plan_floor(&mut self, sim: &Sim, run: &mut SearchRun, sweep: &SweepMap, nav: &Navigation, paths: &crate::sim::nav::Paths, cost_at: impl Fn(u32) -> f32 + Copy, feet: V3, now: f32, free_only: bool) {
        let number = self.team.number;
        run.plan.clear();
        let Some(stage) = next_stage(sweep, number, feet, cost_at, now, &run.cooled) else { return };
        let (entry, parent) = sector_tree(&paths.cost, paths.came(), |n| nav.patch_of_node(n).and_then(|p| sweep.sector_of_patch(p)), sweep.len());
        let (order, cut) = floor_plan(sweep, number, stage, &entry, &parent, now, &run.cooled, free_only);
        let list = |v: &[usize]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(",");
        self.search_says(sim, "plan", format!("{stage} sectors={} unreachable={}", list(&order), list(&cut)));
        run.plan = order;
    }

    /// The team says once that it passes over sector `s` of its order, and why (see `search::passed_over`)
    fn say_passed(&mut self, sim: &Sim, run: &mut SearchRun, s: usize, why: &'static str) {
        if !run.passed.contains(&(s, why)) {
            run.passed.push((s, why));
            self.search_says(sim, "skip", format!("sector={s} why={why}"));
        }
    }

    /// With one terrorist left: the sector where he was last known to be (see `SweepMap::last_known`),
    /// to be searched again if it was swept before then, with when and how he was known there; none
    /// when nothing is known of him, or that sector has been swept since
    fn known_sector(sim: &Sim, nav: &Navigation, sweep: &mut SweepMap) -> Option<(usize, f32, &'static str)> {
        let (at, t, how) = sweep.last_known(|i| terrorist_up(sim, i))?;
        let s = nav.patch_at(sim, at).and_then(|p| sweep.sector_of_patch(p)).or_else(|| sweep.nearest(at))?;
        sweep.reopen(s, t);
        (!matches!(sweep.state(s), SectorState::Swept { .. })).then_some((s, t, how))
    }

    /// The revisit pass: begun the first time it is asked for, with every swept sector a way leads to,
    /// to stand in again, oldest swept first (see `SweepMap::revisit_order`); the next of them the team
    /// may go to, and its cost. When every one has been stood in the pass begins again (a terrorist is
    /// still up: a search does not end swept while any is), so none when no sector can be gone to
    fn next_revisit(&mut self, sim: &Sim, run: &mut SearchRun, sweep: &SweepMap, cost_at: impl Fn(u32) -> f32 + Copy, now: f32, mended: bool) -> Option<(usize, f32)> {
        // (what a way no longer leads to is left out of it, and with the search mended what the team
        // has given up, which it would otherwise wait on for ever)
        let number = self.team.number;
        if let Some((_, list)) = run.revisit.as_mut() {
            list.retain(|&s| cost_at(sweep.sector(s).node).is_finite() && !(mended && given_up(&run.cooled, number, s)));
        }
        if run.revisit.as_ref().is_none_or(|(_, list)| list.is_empty()) {
            run.revisit_used = true;
            let list: Vec<usize> = sweep.revisit_order().into_iter().filter(|&s| cost_at(sweep.sector(s).node).is_finite() && !(mended && given_up(&run.cooled, number, s))).collect();
            if list.is_empty() {
                return None;
            }
            self.search_says(sim, "revisit", format!("sectors={}", list.len()));
            run.revisit = Some((now, list));
        }
        let (_, list) = run.revisit.as_ref()?;
        first_of(sweep, list, self.team.number, cost_at, now, &run.cooled)
    }

    /// The team found a hostage, who goes with one of its members: the leader says the team is
    /// escorting (another team's colour first), and the caption names another team
    fn say_hostage_found(&mut self, sim: &Sim, leader: usize, who: Option<String>) {
        let now = sim.time;
        let roll = (now * 10.0) as u32 + leader as u32;
        let (line, then, text) = match &who {
            None => (Line::Kind(voice::K_ESCORTING), None, "Hostage found".to_string()),
            Some(name) => (Line::Kind(voice::colour_kind(self.team.number)), Some(Line::Kind(voice::K_ESCORTING)), format!("{name}: hostage found")),
        };
        self.said.push(Said { line, speaker: leader, roll, then, due: 0.0, idle: false });
        self.caption = Some((text.to_ascii_uppercase(), now + ORDER_SHOWN));
        self.order_message = Some((text.clone(), now + CAPTION));
        self.notice = Some(text);
    }

    /// A door entry is given up: its steps are taken away, and what it had begun with: a grenade being
    /// wound up is not thrown and is put away, a charge in hand is put away, one put on the door is
    /// taken off it and given back
    fn abort_entry(&mut self, sim: &mut Sim, e: &Entering) {
        self.drop_steps(&e.steps);
        let slots: Vec<usize> = self.members.iter().map(|m| m.slot).collect();
        let doors: Vec<usize> = (0..sim.doors.len()).filter(|&d| sim.doors[d].portal == Some(e.portal as usize)).collect();
        sim.disarm_entry(&slots, &doors);
    }

    /// The leader has stopped short of the shut door `door`: the entry that suits what is known behind
    /// it and what the team carries is queued (see `search::entry`). A locked door with nothing to
    /// open it is barred for this team, and so is one it has no way to enter by.
    fn meet_door(&mut self, sim: &Sim, up: &[usize], run: &mut SearchRun, door: usize, feet: V3) {
        let now = sim.time;
        let Some(portal) = sim.doors[door].portal.filter(|&p| p < run.shut.len() && run.shut[p] && !run.barred[p]) else { return };
        let locked = sim.doors.iter().enumerate().any(|(i, d)| d.portal == Some(portal) && sim.gadgets.locked.contains(&i));
        let Some((doorway, _)) = self.room_behind(sim, up, door) else {
            self.bar_portal(run, sim, door, portal as u32, "no_doorway", feet);
            return;
        };
        // Behind the door: on its far side, near it, on its floor
        let behind = |at: V3| doorway.depth(at) > 0.0 && flat(at, doorway.centre) <= CONTACT_REACH && (at[1] - doorway.centre[1]).abs() <= CONTACT_BAND;
        // A contact is a terrorist seen who was behind it
        let contacts = run.contacts.iter().any(|&(i, at)| sim.npcs.get(i).is_some_and(|n| !n.health.is_dead()) && behind(at));
        // A friend behind it (anyone of the operatives, a hostage) is as a hostage: nothing that hurts goes in
        let friends = (0..sim.players.len()).any(|s| sim.players[s].active && alive(sim, s) && behind(sim.players[s].player.pos))
            || sim.rules.as_ref().is_some_and(|r| r.hostages.iter().any(|h| h.care != crate::sim::rules::Care::Out && sim.npcs.get(h.npc).is_some_and(|n| !n.health.is_dead() && behind(n.pos))));
        let careful_of_friends = hostages_possible(sim) || friends;
        let gear = self.door_gear(sim, up);
        let how = entry(careful_of_friends, locked, contacts, run.careful, gear);
        if how == Entry::Barred {
            let why = if gear.charge && careful_of_friends { "locked_hostages" } else { "locked_no_breacher" };
            self.bar_portal(run, sim, door, portal as u32, why, feet);
            return;
        }
        run.shotgun_only = locked && careful_of_friends;
        let Some(steps) = self.queue_entry(sim, up, door, how) else {
            self.bar_portal(run, sim, door, portal as u32, "no_way_to_enter", feet);
            return;
        };
        match run.tries.iter_mut().find(|t| t.0 == portal as u32) {
            Some(t) => t.1 += 1,
            None => run.tries.push((portal as u32, 1)),
        }
        run.entry = Some(Entering { door, portal: portal as u32, since: now, steps });
        run.progress.hold(now);
        // The way they were on is let go; they come back to it when the room is cleared
        for n in self.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
            n.interrupt();
        }
        self.order = Order::Go { point: feet, reached: true };
        let kind = match how {
            Entry::Open => "open",
            Entry::Flash => "flash",
            Entry::Frag => "frag",
            Entry::Breach => "breach",
            Entry::Barred => "barred",
        };
        self.search_says(sim, "entry", format!("door={} portal={portal} kind={kind}", sim.doors[door].name));
    }

    /// The team will not go through the doorway `portal` again: it is barred for this search. Where it
    /// was going is let go, and the sectors are priced again without it.
    fn bar_portal(&mut self, run: &mut SearchRun, sim: &Sim, door: usize, portal: u32, why: &str, feet: V3) {
        if let Some(b) = run.barred.get_mut(portal as usize) {
            *b = true;
        }
        run.target = None;
        run.flood = None;
        run.progress.hold(sim.time);
        for n in self.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
            n.interrupt();
        }
        self.order = Order::Go { point: feet, reached: true };
        self.search_says(sim, "barred", format!("door={} portal={portal} why={why}", sim.doors[door].name));
    }

    /// The team calls the area secure: the leader's radio (the room-clear call; another team's
    /// leader says its colour first, as in a status call) and the caption, which names another team
    fn say_secure(&mut self, sim: &Sim, leader: usize, who: Option<String>) {
        let now = sim.time;
        let roll = (now * 10.0) as u32 + leader as u32;
        let (line, then, text) = match &who {
            None => (Line::Kind(voice::K_CLEAR), None, "Area secure".to_string()),
            Some(name) => (Line::Kind(voice::colour_kind(self.team.number)), Some(Line::Kind(voice::K_CLEAR)), format!("{name}: area secure")),
        };
        self.said.push(Said { line, speaker: leader, roll, then, due: 0.0, idle: false });
        self.caption = Some((text.to_ascii_uppercase(), now + ORDER_SHOWN));
        self.order_message = Some((text.clone(), now + CAPTION));
        self.notice = Some(text);
    }
}

#[cfg(test)]
mod tests;

/// Whether an operative at `a` sees `b` as he walks past: a line of sight, which a shut door
/// stops as a wall does (a bullet's line goes through a thin door)
fn sight_clear(sim: &Sim, a: V3, b: V3) -> bool {
    let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
    sim.bot_sight_reach(a, b) >= d - crate::sim::tactical::planner::LINE_SLACK
}
