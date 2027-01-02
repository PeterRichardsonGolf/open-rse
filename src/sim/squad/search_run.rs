//! A team's search, as the squad carries it out: the order that starts and stops it, and each
//! tick's work (see `search.rs` for the rules). The team sends itself where the search picks with
//! the order it already has for that (`Order::Go`: the first member goes and the rest follow it),
//! and the rules of engagement it had are given back when the search ends.

use super::*;
use super::houses;
use super::search::{Gear, BUSY_CAP, CLAIM_FOR, COOL_FOR, CONTACT_BAND, CONTACT_REACH, ENTRY_CAP, ENTRY_TRIES, Entering, Entry, FLOOD_WORK, NO_ROUTE_WAIT, Pending, Pick, Progress, SearchRun, SmokeThrow, SweepMap, SectorState, cut_off_left, entry, FLASH_KEPT, first_of, LOOK_UP, WALKED_NEAR, floor_plan, rooms_of_others, yields_room, given_up, given_up_left, Ground, choose, ground, lures, may_go, near_free, near_pick, may_turn, told_pick, Rethink, grow_rooms, next_stage, next_retry, passed_over, pick_from, reachable_left, record_stall, sector_tree, room_corners};
use crate::sim::nav::{ladder_of, Blockers, Flood, CELL, STEP};
use crate::sim::tactical::planner::ray_clear;
use crate::sim::tactical::doorway::{portal_doorway, Doorway};
use super::danger::{self, Eye, CAME_ON, DANGER_FOR, EDGE_WAIT, PATIENCE};
use super::search::Halt;
use super::roads::{self, Road};
use super::team::room;
use crate::plan::Grenade;

/// With the search hint on, it comes once this few terrorists are up (after the first full recheck)
const HINT_AT_MOST: usize = 5;
/// With the known places on (`Squad::search_known`), where the terrorists are is known once this few
/// are up: the last two
const KNOWN_AT_MOST: usize = 2;

/// Whether `at` is behind the doorway `d`: on its far side, near it, on its floor
fn behind(d: &Doorway, at: V3) -> bool {
    d.depth(at) > 0.0 && flat(at, d.centre) <= CONTACT_REACH && (at[1] - d.centre[1]).abs() <= CONTACT_BAND
}

/// Smoke is thrown this soon after a shot came at the team, this far toward the shooter at most
const UNDER_FIRE: f32 = 2.0;
const SMOKE_REACH: f32 = 600.0;
/// The smoke throw: the time it is wound up, the time the team waits for the cloud after it, the
/// longest the whole may take, and the time before another
const SMOKE_WIND: f32 = 0.9;
const SMOKE_WAIT: f32 = 3.0;
const SMOKE_LIMIT: f32 = 8.0;
const SMOKE_REST: f32 = 20.0;

/// Whether a team on open ground (`open`), shot at last at `shot_at`, throws smoke at `now`, none
/// thrown before `next`
fn smoke_now(shot_at: Option<f32>, now: f32, open: bool, next: f32) -> bool {
    open && now >= next && shot_at.is_some_and(|t| now - t < UNDER_FIRE)
}

/// Just inside a doorway, where the room it leads to is read
const INTO_ROOM: f32 = 100.0;

/// Whether `at` is in the room the doorway `d` leads to: behind it, and of the room just inside it (where
/// the grid names no room for either, behind it is enough)
fn in_room_behind(sim: &Sim, nav: &Navigation, d: &Doorway, at: V3) -> bool {
    if !behind(d, at) {
        return false;
    }
    let room = |p: V3| nav.patch_at(sim, p).map(|i| nav.patches[i].room);
    match (room(d.inside(INTO_ROOM)), room(at)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// Whether a man of another team than the one of `own` is behind the doorway `d`
fn other_team_behind(sim: &Sim, nav: &Navigation, own: &[usize], d: &Doorway) -> bool {
    (0..sim.players.len()).any(|s| !own.contains(&s) && sim.players[s].active && alive(sim, s) && in_room_behind(sim, nav, d, sim.players[s].player.pos))
}

/// Why a searching team's flashbang must not go through the doorway `d` now, `own` the team's
/// slots: not with another team's man behind it
pub(super) fn grenade_barred(sim: &Sim, nav: &Navigation, own: &[usize], d: &Doorway) -> Option<String> {
    other_team_behind(sim, nav, own, d).then(|| "another team's man is in the room".to_string())
}

/// Why a grenade of `kind` thrown level by `thrower` at `at` must not be let go now, if so: it
/// would not come down near there, a flashbang near a man of another team than `own` can see, or a
/// frag with any man or hostage within its reach, whatever the friendly fire setting
pub(super) fn throw_barred(sim: &Sim, own: &[usize], kind: Grenade, thrower: usize, at: V3) -> Option<String> {
    let bursts = super::team::frag_bursts(sim, thrower, sim.eye(thrower), at, super::team::room::THROW_POWER);
    if !bursts.first().is_some_and(|&b| flat(b, at) <= SMOKE_REACH) {
        return Some("it would not come down there".to_string());
    }
    let frag = kind == Grenade::FragGrenade;
    let chest = sim.world.params().body_height(false) * 0.5;
    let near = |who: crate::sim::Actor, feet: V3| bursts.iter().any(|&b| {
        let body = [feet[0], feet[1] + chest, feet[2]];
        // A frag as its blast goes through doors; a flashbang by the blast's plain line
        match frag {
            true => sim.frag_would_reach(b, who, body),
            false => dist3(b, body) < CONTACT_REACH && sim.blast_clear(None, b, body),
        }
    });
    if let Some(s) = (0..sim.players.len()).find(|&s| (frag || !own.contains(&s)) && sim.players[s].active && alive(sim, s) && near(crate::sim::Actor::Player(s), sim.players[s].player.pos)) {
        return Some(format!("slot {s} is in or near the blast"));
    }
    let hostage = sim.rules.as_ref().filter(|_| frag).and_then(|r| r.hostages.iter().find(|h| h.care != crate::sim::rules::Care::Out && sim.npcs.get(h.npc).is_some_and(|n| !n.health.is_dead() && near(crate::sim::Actor::Npc(h.npc), [n.pos[0], n.floor, n.pos[2]]))));
    hostage.map(|_| "a hostage is in or near the blast".to_string())
}

/// The doorway portals every leaf of whose door stands shut (or less than half open) or is locked:
/// a searching team's members do not open these themselves, the door entry does. A door blown open
/// is open, so it is not here (only its lock would, and a blown door is not locked): a double door
/// with one leaf open (and not locked) is a way through too.
pub(super) fn shut_portals(sim: &Sim) -> Vec<bool> {
    let portals = sim.level.portals().len();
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
    (0..sim.level.rooms().rooms.len())
        .filter(|&i| sim.level.rooms().rooms[i].flash_space == crate::map::FlashSpace::Open)
        .filter_map(|i| sim.visibility.number_of(i))
        .collect()
}

/// The hostages going with one of `slots` (by character)
pub(super) fn hostages_with(sim: &Sim, slots: &[usize]) -> Vec<usize> {
    sim.rules.as_ref().map_or(Vec::new(), |r| r.hostages.iter().filter(|h| matches!(h.care, crate::sim::rules::Care::Following(s) if slots.contains(&s))).map(|h| h.npc).collect())
}

/// Whether character `i` is a terrorist still up
pub(in crate::sim) fn terrorist_up(sim: &Sim, i: usize) -> bool {
    sim.npcs.get(i).is_some_and(|n| n.mind.is_some() && n.in_play() && !n.health.is_dead()) && !sim.is_hostage(i)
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

/// One team as its search stands (see `Squad::search_spy`)
#[derive(Clone, Debug)]
pub struct TeamSpy {
    pub number: u32,
    /// The members on their feet
    pub men: usize,
    pub searching: bool,
    /// Where the sector it is going to is, and the house it is in
    pub target: Option<([f32; 3], Option<u32>)>,
    pub leader: Option<[f32; 3]>,
    pub fighting: bool,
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

    /// How many terrorists still up stand in a sector the search holds swept (the search lab's
    /// measure; nothing in the game reads it)
    pub fn up_in_swept(&self, sim: &Sim) -> usize {
        let (Some(sweep), Some(nav)) = (&self.sweep, &self.nav) else { return 0 };
        (0..sim.npcs.len()).filter(|&i| terrorist_up(sim, i)).filter(|&i| {
            let n = &sim.npcs[i];
            let feet = [n.pos[0], n.floor, n.pos[2]];
            nav.patch_at(sim, feet).and_then(|p| sweep.sector_of_patch(p)).or_else(|| sweep.nearest(feet)).is_some_and(|s| matches!(sweep.state(s), SectorState::Swept { .. }))
        }).count()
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
    pub(super) fn keep_sweep(&mut self, sim: &Sim) {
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
            let grid = &nav.grid;
            let house = houses::houses(grid.len(), |i| grid.links_of(i).map(|l| l.0), |i| !open.contains(&grid.room_of(i)));
            sweep.set_doorways(houses::doorways(grid.len(), |i| grid.links_of(i).map(|l| (l.0, l.2)), |i| grid.at(i), &house));
            sweep.set_houses(house);
            if !by_patches {
                // The corners beside the doorways: the room map's, when the squad holds one, else
                // made here the same way, so every team's search has them
                let made;
                let edges = match &self.tactical {
                    Some(st) => &st.maps.rooms.edges,
                    None => {
                        made = crate::sim::tactical::rooms::door_edges(sim);
                        &made
                    }
                };
                let corners = room_corners(edges, sim.world.params().radius, &open);
                sweep.set_corners(&nav.patches, &corners, |corner, door, reach| corner_stand(sim, nav, &open, corner, door, reach));
            }
            self.sweep = Some(sweep);
        }
    }

    /// This team begins to search (see `start_search`); the memory of the sectors is the caller's
    pub(super) fn begin_search(&mut self, sim: &Sim, careful: bool) -> &'static str {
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
            // Ordered over a plan's search it is the player's own: the plan's end of it is gone
            run.until = None;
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
        for &slot in &slots {
            let p = &sim.players[slot];
            let count = |name: &str| p.gear.items.iter().zip(p.grenade_counts()).filter(|(i, _)| i.def.name.eq_ignore_ascii_case(name)).map(|(_, n)| n).sum::<u32>();
            // (with no kit the game's loadout counts frags)
            let frag = if p.gear.items.is_empty() { p.grenades_left } else { count("FragGrenade") };
            self.note_team(sim, "Search", "carries", format!("slot={slot} flash={} frag={frag} smoke={}", count("Flashbang"), count("SmokeGrenade")));
        }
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
        // Of several players each sends his own team and those no one leads
        if let Some(asker) = self.asking {
            let his = |t: &&Squad| t.led.is_none() || (t.led == Some(asker) && scope != SearchScope::AllAi);
            let named = |t: &&Squad| !matches!(scope, SearchScope::Team(n) if n != t.team.number);
            return self.others.iter().filter(his).filter(named).map(|t| t.team.number).collect();
        }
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

    /// Each team as its search stands, for a lab's measures (nothing in the game reads it)
    pub fn search_spy(&self, sim: &Sim) -> Vec<TeamSpy> {
        let sweep = self.sweep.as_ref();
        self.teams().map(|t| {
            let up = t.up(sim);
            let run = t.team.search.as_ref();
            TeamSpy {
                number: t.team.number,
                men: up.len(),
                searching: run.is_some(),
                target: run.and_then(|r| r.target).zip(sweep).map(|(s, m)| (m.sector(s).at, m.house_of(s))),
                leader: up.first().map(|&l| sim.players[l].player.pos),
                fighting: t.members.iter().any(|m| up.contains(&m.slot) && m.target.is_some()),
            }
        }).collect()
    }

    /// How many sectors of the mission are not swept, once a search has been ordered
    pub fn sectors_left(&self) -> Option<usize> {
        self.sweep.as_ref().map(|m| m.len() - m.swept_count())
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

    pub(super) fn finish_search(&mut self, sim: &mut Sim, why: &'static str, hold: bool, player: bool) {
        let Some(run) = self.team.search.take() else { return };
        // A door entry that is under way is dropped: its steps, and what the team was told by them
        if let Some(e) = &run.entry {
            self.abort_entry(sim, e);
        }
        // The room of a clear that was held is let go, entry or none
        self.drop_steps(&[]);
        for n in self.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
            n.bar(&[]);
            n.bar_links(&Default::default());
            n.forbid_ladders(false);
            n.costly_places(&Default::default(), false);
            n.crowded_places(&Default::default(), false);
        }
        self.team.mode = run.saved_mode;
        self.team.speed = run.saved_speed;
        self.team.search_end = Some(why);
        // The player's own team, finished or stopped, stays where it is until his next order; another
        // team goes back to its plan at once (the step the search paused starts again), a hostage it
        // found going with it along its plan
        // A plan's own search gives the team back to its plan; one stopped by order holds it as any search does
        let planned = run.until.is_some() && why != "stop";
        self.team.search_hold = player && !planned && matches!(why, "swept" | "gave_up" | "stop" | "done" | "escort");
        self.team.release_order();
        if hold && !planned {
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

    pub(super) fn set_mode_searching(&mut self, mode: crate::plan::RoeMode) -> String {
        let said = self.set_mode(mode);
        if let Some(run) = self.team.search.as_mut() {
            run.saved_mode = mode;
        }
        said
    }

    pub(super) fn set_speed_searching(&mut self, speed: crate::plan::RoeSpeed) -> String {
        let said = self.set_speed(speed);
        if let Some(run) = self.team.search.as_mut() {
            run.saved_speed = speed;
        }
        said
    }

    /// A terrorist still up whom an operative of any team sees makes the sector he is in one to search
    /// again, swept or not, and keeps it so while he is seen: walking past him (or being shot by him)
    /// is not clearing it. Then every living operative of every team, and the player (`human`; none
    /// while the game is only watched), walks the sectors they stand in.
    pub(super) fn mark_walked(&mut self, sim: &Sim, human: Option<usize>, sweep: &mut SweepMap) {
        let now = sim.time;
        self.mark_contacts(sim, sweep);
        #[cfg(test)]
        let blind_walk = self.walk_sweeps_blind;
        #[cfg(not(test))]
        let blind_walk = false;
        let seen = |a: V3, b: V3| blind_walk || sight_clear(sim, a, b);
        // Who has gone through which doorway, and who has died by one
        for team in self.teams() {
            for m in &team.members {
                let (at, up) = (sim.players[m.slot].player.pos, alive(sim, m.slot));
                sweep.man(m.slot, up, at, now);
                if up {
                    sweep.pass(team.team.number, at);
                }
            }
        }
        // The men played, each of his own team
        let played: Vec<(usize, u32)> = human.map(|h| (h, self.team.number)).into_iter().chain(self.others.iter().filter_map(|t| Some((t.led?, t.team.number)))).collect();
        for &(slot, number) in &played {
            let (at, up) = (sim.players[slot].player.pos, alive(sim, slot));
            sweep.man(slot, up, at, now);
            if up {
                sweep.pass(number, at);
            }
        }
        for team in self.teams() {
            let number = team.team.number;
            for m in team.members.iter().filter(|m| alive(sim, m.slot)) {
                sweep.sweep_near_seen(sim.players[m.slot].player.pos, sim.eye(m.slot), now, number, seen);
            }
        }
        for &(slot, number) in played.iter().filter(|p| alive(sim, p.0)) {
            sweep.sweep_near_seen(sim.players[slot].player.pos, sim.eye(slot), now, number, seen);
        }
        self.tell_swept(sim, sweep);
    }

    /// Each sector swept since the last call goes into the log of the team that swept it, with how
    /// (walk or look) and from where, so a round's log shows which man called a room clear wrongly
    fn tell_swept(&mut self, sim: &Sim, sweep: &mut SweepMap) {
        for c in sweep.take_given() {
            let [x, y, z] = c.at.map(|v| v.round() as i32);
            self.note_team_number(sim, c.by, "Search", "corner_given_up", format!("sector={} room={} at={x},{y},{z} why={}", c.sector, sweep.sector(c.sector).room, c.why));
        }
        for t in sweep.take_swept() {
            let [x, y, z] = t.from.map(|v| v.round() as i32);
            self.note_team_number(sim, t.by, "Search", "sector_swept", format!("sector={} room={} how={} from={x},{y},{z} corners={}", t.sector, sweep.sector(t.sector).room, t.how, sweep.corners_of(t.sector)));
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
                    if sim.npcs.get(i).is_some_and(|n| n.mind.is_some() && n.in_play() && !n.health.is_dead()) && !seen.iter().any(|c| c.1 == i) {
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
        self.note_fire(sim, events);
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

    /// What this tick fired, threw and felled: into the log (each grenade thrown, each shot of a
    /// searching team's man and whom it was aimed at), and each operative who fell into the
    /// search's memory, with the terrorist whose shot ended on him
    fn note_fire(&mut self, sim: &Sim, events: &[Event]) {
        let Some(mut sweep) = self.sweep.take() else { return };
        let mut lines: Vec<(u32, &'static str, String)> = Vec::new();
        let mut told = sweep.thrown_told;
        for t in sim.thrown.iter().filter(|t| t.flying.id > sweep.thrown_told) {
            told = told.max(t.flying.id);
            let Some(team) = self.teams().find(|s| s.team.search.as_ref().is_some_and(|r| r.own.contains(&t.owner))) else { continue };
            let why = team.team.search.as_ref().map_or("fight".to_string(), |r| match &r.entry {
                _ if r.smoke.is_some_and(|s| s.slot == t.owner && s.kind.is_none()) => "smoke/under_fire".to_string(),
                _ if r.smoke.is_some_and(|s| s.slot == t.owner) => format!("halt/{}", r.halt.as_ref().map_or("over", |h| h.why)),
                Some(e) => format!("{}/{}", e.kind, e.why),
                None => "fight".to_string(),
            });
            let what = t.def.as_ref().map_or("FragGrenade", |d| d.name.as_str());
            let [x, y, z] = t.grenade.pos.map(|v| v.round() as i32);
            lines.push((team.team.number, "thrown", format!("who=p{} what={what} at={x},{y},{z} why={why}", t.owner)));
        }
        sweep.thrown_told = told;
        // A terrorist's shot that ends by a searching team's man: the team is under fire
        let now = sim.time;
        self.hear_shots_at(sim, events, now);
        for team in &mut self.others {
            team.hear_shots_at(sim, events, now);
        }
        for event in events {
            match event {
                Event::Shot { player, .. } => {
                    let man = self.teams().filter(|s| s.team.search.is_some()).find_map(|s| s.members.iter().find(|m| m.slot == *player).map(|m| (s.team.number, m.target())));
                    if let Some((number, target)) = man {
                        let at = target.map_or("none".to_string(), |n| format!("n{n}"));
                        lines.push((number, "shot", format!("slot={player} aimed_at={at}")));
                    }
                }
                Event::Kill { victim, .. } => {
                    let ours = self.teams().any(|s| s.team.search.as_ref().is_some_and(|r| r.own.contains(victim)));
                    if !ours {
                        continue;
                    }
                    let body = &sim.players[*victim].player;
                    let height = sim.world.params().body_height(body.crouched);
                    let shooter = events.iter().find_map(|e| match e {
                        Event::CharacterShot { npc, end, .. } if to_body_line(*end, body.pos, height) <= SHOT_AT_WITHIN => Some(*npc),
                        _ => None,
                    });
                    let from = shooter.and_then(|n| sim.npcs.get(n)).map(|n| [n.pos[0], n.floor, n.pos[2]]);
                    sweep.fell(*victim, body.pos, from, shooter, sim.time);
                }
                _ => {}
            }
        }
        self.sweep = Some(sweep);
        for (number, what, detail) in lines {
            self.note_team_number(sim, number, "Search", what, detail);
        }
    }

    /// The last of `events` that is a terrorist's shot at one of this searching team's men, kept
    fn hear_shots_at(&mut self, sim: &Sim, events: &[Event], now: f32) {
        let Some(run) = self.team.search.as_mut() else { return };
        for event in events {
            let Event::CharacterShot { npc, end, .. } = event else { continue };
            let at_ours = run.own.iter().any(|&s| {
                let p = &sim.players[s].player;
                alive(sim, s) && to_body_line(*end, p.pos, sim.world.params().body_height(p.crouched)) <= SHOT_AT_WITHIN
            });
            if at_ours {
                run.shot_at = sim.npcs.get(*npc).map(|n| (now, [n.pos[0], n.floor, n.pos[2]]));
            }
        }
    }

    /// How many terrorists are still up: a search that swept everything does not call the area secure
    /// while any is. The count is the mission's where it has rules (the count the player is told),
    /// else the terrorists on the level who are not down.
    pub(in crate::sim) fn terrorists_up(sim: &Sim) -> usize {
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
        // The team's men on their feet, the player's own among them
        let men = up.len() + human.filter(|&h| alive(sim, h) && !up.contains(&h)).iter().count();
        // On a revisit pass a sector is walked point by point (see `SweepMap::goal`)
        let goal_since = Self::walk_since(&run, run.reason);
        // Another team's messages say which team it is
        let who = human.is_none().then(|| team_name(number));
        let up_n = Squad::terrorists_up(sim);
        run.had_up |= up_n > 0;
        // A hostage has come to go with one of its members: the search ends there, the hostage found
        let slots: Vec<usize> = self.members.iter().map(|m| m.slot).collect();
        run.own = slots.iter().copied().chain(human).collect();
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
            n.bar_links(&run.way_bar);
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
                if let Some(n) = sim.npcs.get(i).filter(|n| n.mind.is_some() && n.in_play() && !n.health.is_dead()) {
                    let at = [n.pos[0], n.floor, n.pos[2]];
                    match run.contacts.iter_mut().find(|c| c.0 == i) {
                        Some(c) => c.1 = at,
                        None => run.contacts.push((i, at)),
                    }
                }
            }
        }
        // Out of the view of terrorists known of
        let halted = self.danger(sim, &up, &mut run, sweep, feet);
        // Off the ground of the teams before it, and behind one in front until that is clear
        let behind_one = !halted && self.crowd(sim, &up, &mut run, sweep, feet);
        // Smoke to cross open ground under fire
        let smoking = !halted && !behind_one && self.call_smoke(sim, &up, &mut run, feet);
        // A door entry that was under way: given up if it runs on past its limit, or settled when its
        // steps are done
        let had_steps = self.team.has_steps() || self.search_entry_runs();
        let mut settled = false;
        if let Some(e) = run.entry.clone() {
            // (a doorway with no door is open)
            let way_open = |sim: &Sim| {
                let mut doors = sim.doors.iter().enumerate().filter(|(_, d)| d.portal == Some(e.portal as usize)).peekable();
                doors.peek().is_none() || doors.any(|(i, _)| !crate::door::counts_shut(&sim.door_states[i]) && !sim.gadgets.locked.contains(&i))
            };
            let name = e.door.map_or("-".to_string(), |d| sim.doors[d].name.clone());
            // par+: rainbow_ai
            if self.entry_man_down(sim) {
                self.abort_entry(sim, &e);
                run.entry = None;
                self.bar_portal(&mut run, sim, e.door, e.portal, "man_down", feet);
            } else if had_steps && now - e.since > ENTRY_CAP {
                self.abort_entry(sim, &e);
                run.entry = None;
                if way_open(sim) {
                    // The door is open: only the steps ran on. The team goes on by it.
                    self.search_says(sim, "entered", format!("door={name} portal={} opened=true cut=true", e.portal));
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
                let opened = way_open(sim);
                let tries = run.tries.iter().find(|t| t.0 == e.portal).map_or(0, |t| t.1);
                self.search_says(sim, "entered", format!("door={name} portal={} opened={opened}", e.portal));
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
        if run.entry.is_none() && !halted && !behind_one && !smoking && !had_steps && !settled && !climbing && run.target.is_some() {
            // or he walks up to it by the level file's way, where the navigator had none and so waits at no door
            let waiting = self.members.iter().find(|m| m.slot == leader).and_then(|m| m.nav.as_ref().and_then(|n| n.door_waiting())
                .or_else(|| sim.players[leader].door_met.filter(|&d| m.way.is_some() && super::team::door_is_shut(sim, d))));
            if let Some(door) = waiting.filter(|&d| d < sim.doors.len()) {
                if sim.doors[door].portal.is_some_and(|p| sweep.door_taken(p as u32, number)) {
                    waiting_other = true;
                    if run.door_wait != Some(door) {
                        run.door_wait = Some(door);
                        self.search_says(sim, "wait_door", format!("door={} portal={:?}", sim.doors[door].name, sim.doors[door].portal));
                    }
                } else {
                    run.door_wait = None;
                    self.meet_door(sim, &up, &mut run, sweep, door, feet);
                }
            } else {
                run.door_wait = None;
                if !self.members.iter().any(|m| up.contains(&m.slot) && m.target.is_some()) {
                    self.meet_open(sim, &up, &mut run, sweep, feet);
                }
            }
        }
        // Working at something with limits of its own, fighting, or on a ladder: not stalled, and
        // no new pick while a climb is under way. A door entry has limits of its own (and `ENTRY_CAP`
        // over them); a fight that does not end is only waited for `BUSY_CAP` (a target that never
        // clears must not freeze the search).
        let entering = self.team.has_steps() || self.search_entry_runs();
        // With `contact_return_fire`, an elite member answering a shooter he does not see is
        // fighting too: the team holds and answers, not leads on (`shooter::apply`)
        let answering = sim.contact_return_fire && self.elite.as_ref().is_some_and(|st| st.answering_unseen(sim));
        let fighting = answering || self.members.iter().any(|m| alive(sim, m.slot) && (m.target.is_some() || sim.players[m.slot].ladder.is_some()));
        if fighting {
            run.busy_since.get_or_insert(now);
        } else {
            run.busy_since = None;
        }
        // With the ordered search a leader who stands only to wait for a man far behind him is not
        // stalled either; a wait that does not end is only waited for `BUSY_CAP`, as a fight is
        if sim.ordered_search && sim.double_doors && self.team.leader_waits {
            run.wait_since.get_or_insert(now);
        } else {
            run.wait_since = None;
        }
        let straggling = run.wait_since.is_some_and(|since| now - since < BUSY_CAP);
        let busy = entering || halted || behind_one || smoking || waiting_other || straggling || (fighting && (climbing || run.busy_since.is_some_and(|since| now - since < BUSY_CAP)));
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
                run.vantage = run.vantage.filter(|v| sweep.is_unseen_point(t, v.0));
                if let Order::Go { point, reached } = self.order {
                    // Come to a point that is still not seen, something standing between: it is looked
                    // at from another place near it
                    if reached && run.vantage.is_none() && goal_since.is_none() && flat(feet, point) <= WALKED_NEAR && !sweep.only_corners_left(t) && sweep.is_unseen_point(t, point) {
                        let up_to_eye = sim.eye(leader)[1] - feet[1];
                        let doors: f32 = sim.door_states.iter().map(|d| d.open).sum();
                        if let Some(from) = unless_failed(&mut run.no_vantage, (point, feet, doors), || vantage(sim, &nav, point, feet, up_to_eye)) {
                            run.vantage = Some((point, from));
                            self.order = Order::Go { point: from, reached: false };
                            run.progress = Progress::new(feet, now);
                        }
                    }
                }
                if let Order::Go { point, .. } = self.order {
                    // (the first pass keeps the point it is going to until that is seen: no change of mind on the way)
                    let keeps = goal_since.is_none() && (sweep.is_unseen_point(t, point) || run.vantage.is_some_and(|v| v.1 == point));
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
        // Come to where a corner can be seen, and it is still not: they look toward it, the one try
        // it gets (see `SweepMap::try_corner`)
        if let (Some(t), None, Order::Go { point, reached: true }) = (run.target.filter(|_| !busy && goal_since.is_none()), &run.entry, self.order) {
            if let Some(corner) = sweep.corner_at(t, point).filter(|_| sweep.only_corners_left(t)) {
                for m in self.members.iter_mut().filter(|m| up.contains(&m.slot) && m.target.is_none() && m.seen.is_empty()) {
                    m.listen = Some((yaw_of(sub(corner, sim.eye(m.slot))), now + LISTEN_FOR));
                }
                if sweep.try_corner(t, point, now, number) {
                    self.tell_swept(sim, sweep);
                }
            }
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
        // again (not in a door entry or on a ladder, which finish first). The ordered search weighs it
        // as it walks, and turns only where it is near for this team (see `near_pick`)
        if sweep.fresh_hot() && run.entry.is_none() && !climbing {
            if let Some(t) = run.target.filter(|&t| !sweep.is_hot(t)) {
                if sim.ordered_search {
                    // (no flood for a sector too far off to turn it, but for the last few: they are
                    // gone to however far)
                    let beside = sweep.beside_teams(number, men, t) + 1;
                    run.rethink |= up_n == 1 || !sweep.known_sectors().is_empty()
                        || (0..sweep.len()).any(|s| s != t && sweep.is_hot(s) && may_turn(flat(feet, sweep.sector(s).at), run.cost, beside));
                } else {
                    run.target = None;
                    run.progress.hold(now);
                    self.order = Order::Go { point: feet, reached: true };
                    self.search_says(sim, "repick", format!("sector={t} why=hot"));
                }
            }
        }
        // A man died at a doorway into the house the team is on its way to: it looks for another
        if run.entry.is_none() && !climbing && sim.ordered_search {
            let own = nav.grid.locate(feet, &sim.standing_rooms(feet, None).0).and_then(|n| sweep.house_at(n));
            if let Some(t) = run.target.filter(|&t| sweep.house_of(t).is_some_and(|h| Some(h) != own && sweep.fresh_falls().iter().any(|&d| sweep.doorways()[d].house == h))) {
                run.target = None;
                (run.flood, run.rethink) = (None, false);
                run.progress.hold(now);
                self.order = Order::Go { point: feet, reached: true };
                self.search_says(sim, "repick", format!("sector={t} why=doorway"));
            }
        }
        if let Some(t) = run.target.filter(|_| run.flood.is_none() || run.rethink) {
            if busy {
                run.progress.hold(now);
            } else {
                // Headway keeps its hold on the sector: a long walk to a far one is not let go
                if (if sim.rooms_fully_seen { run.progress.note_new(feet, now) } else { run.progress.note(feet, now) }) {
                    run.claim_until = run.claim_until.max(now + CLAIM_FOR);
                }
                if run.progress.stalled(now, false) {
                    // (with only corners left, it is the corners that are given up: the room is searched)
                    let gave_up = (!sweep.only_corners_left(t)).then(|| {
                        sweep.stalled_on(t, number, now + COOL_FOR);
                        record_stall(&mut run.cooled, &mut run.stalls, number, t, now)
                    });
                    sweep.give_up_corners_of(gave_up.is_none().then_some(t), now, number, "stall");
                    self.tell_swept(sim, sweep);
                    run.target = None;
                    run.progress.hold(now);
                    self.order = Order::Go { point: feet, reached: true };
                    if let Some(gave_up) = gave_up {
                        self.search_says(sim, "stall", format!("sector={t} gave_up={gave_up}"));
                    }
                }
            }
        }
        // Its hold on the sector it is going to: kept while it is busy or makes headway; run out
        // (neither for the whole hold, which the stall rule mostly ends first), the sector is let go as
        // after a stall (the second time for good), so that no team is sent to one sector again and again
        if busy {
            run.claim_until = run.claim_until.max(now + CLAIM_FOR);
        } else if let Some(t) = run.target.filter(|_| (run.flood.is_none() || run.rethink) && now >= run.claim_until) {
            let gave_up = (!sweep.only_corners_left(t)).then(|| {
                sweep.stalled_on(t, number, now + COOL_FOR);
                record_stall(&mut run.cooled, &mut run.stalls, number, t, now)
            });
            sweep.give_up_corners_of(gave_up.is_none().then_some(t), now, number, "lapsed");
            self.tell_swept(sim, sweep);
            run.target = None;
            run.progress.hold(now);
            self.order = Order::Go { point: feet, reached: true };
            if let Some(gave_up) = gave_up {
                self.search_says(sim, "lapsed", format!("sector={t} gave_up={gave_up}"));
            }
        }
        if let Some(asked) = run.asked.as_mut() {
            asked.walk(feet);
        }
        // par+: rainbow_ai
        // The few left, and two teams bound for one room: the farther one picks again
        if self.splits(sim, &run, up_n) && run.entry.is_none() && run.flood.is_none() && !busy
            && let Some(t) = run.target.filter(|&t| yields_room(sweep, number, t, feet, &run, now))
        {
            self.search_says(sim, "repick", format!("sector={t} why=shared"));
            run.target = None;
            run.progress.hold(now);
            run.next_look = now;
            self.order = Order::Go { point: feet, reached: true };
        }
        // With nowhere to go, the leader's place is priced to every sector
        if (run.target.is_none() || run.rethink) && run.flood.is_none() && !busy && now >= run.next_look {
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
                    // (ordered: by another doorway than another team's, or one a man died at)
                    // (kept as it is while it walks: its members go by it)
                    // (a flood that weighs a hot sector prices by the doorways as they are now, and the
                    // team takes them over only if it turns)
                    let walking = run.target.is_some();
                    let bar = if sim.ordered_search { self.way_bar(sweep, &nav, &run, start, now) } else { Default::default() };
                    if !walking {
                        run.way_bar = bar.clone();
                    }
                    let blockers = Blockers::capture(&sim.world, sim.panes.len(), &[]).bar(run.barred.clone()).forbid_ladders(!run.ladders).bar_links(bar.clone()).costly(sweep.danger.current());
                    run.asked = walking.then(|| Rethink::new(feet, bar));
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
        // Where a walking team's flood was asked from is behind it now. With the sector it was going to
        // swept or let go meanwhile, the flood is made again from where the team stands
        let asked = done.as_ref().and_then(|_| run.asked.take());
        if asked.is_some() && run.target.is_none() {
            done = None;
            run.rethink = false;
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
            // par+: rainbow_ai
            // With few left, a room another team is going to is left to it while there are others
            // to search (`splitsearch`): the unswept first, else what the revisit pass has still to do
            let mut apart: Vec<(u32, usize, f32)> = Vec::new();
            if self.splits(sim, &run, up_n) {
                let mut wanted: Vec<usize> = (0..sweep.len()).filter(|&s| may_go(sweep, number, s, cost_at, now, &run.cooled)).collect();
                if wanted.is_empty() {
                    let left = run.revisit.as_ref().map(|r| r.1.as_slice()).unwrap_or_default();
                    wanted = left.iter().copied().filter(|&s| first_of(sweep, &[s], number, cost_at, now, &run.cooled).is_some()).collect();
                }
                apart = rooms_of_others(sweep, number, &wanted).into_iter().map(|s| (number, s, now + NO_ROUTE_WAIT)).collect();
                run.cooled.extend_from_slice(&apart);
            }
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
                    // (ordered, the team keeps to its house and apart from the others: see `ordered_pick`)
                    match nearest {
                        Pick::Go { .. } if sim.ordered_search => {
                            let weighed = asked.as_ref().zip(run.target);
                            self.ordered_pick(sim, &mut run, sweep, &nav, &p.flood.paths, cost_at, weighed, feet, men, now).unwrap_or(nearest)
                        }
                        other => other,
                    }
                }
            };
            let mut over: Option<&'static str> = None;
            let mut idle = false;
            // Weighing a hot sector on its way, it turns only for one that pulls it, and never halts
            run.rethink = false;
            let was = run.target;
            match choice {
                Pick::Go { s, cost, reason } if was.is_none() => self.go_to_sector(sim, &mut run, sweep, s, cost, reason, feet, now, cost_at),
                Pick::Go { s, cost, reason: reason @ ("hot" | "known") } if was != Some(s) => {
                    self.search_says(sim, "repick", format!("sector={} why=hot", was.map_or("none".to_string(), |t| t.to_string())));
                    if let Some(asked) = &asked {
                        run.way_bar = asked.bar.clone();
                    }
                    self.go_to_sector(sim, &mut run, sweep, s, cost, reason, feet, now, cost_at);
                }
                _ if was.is_some() => {}
                Pick::Go { .. } => {}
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
                        idle = true;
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
                    idle = true;
                }
                Pick::Swept => over = Some("swept"),
            }
            // Nothing it may go to for now, and a terrorist still up: it does not stand and wait, it
            // goes over the swept ground again, what was only looked at first
            if idle && up_n > 0 {
                if let Some((s, cost)) = self.next_revisit(sim, &mut run, sweep, cost_at, men, now, sim.search_mend) {
                    self.go_to_sector(sim, &mut run, sweep, s, cost, "revisit", feet, now, cost_at);
                }
            }
            // Everything is swept and a terrorist is still up, unseen: before it ends, the team goes
            // round once more, to the sectors swept longest ago first
            // (with the search hint on, once that round is made and five or fewer are up, the rooms they
            // are in and beside come first)
            let rechecked = run.revisit_used && run.revisit.as_ref().is_none_or(|(_, list)| list.is_empty());
            if over == Some("swept") && up_n > 0 && self.search_hint && up_n <= HINT_AT_MOST && rechecked {
                if let Some((s, cost)) = self.hint_pick(sim, &nav, &mut run, sweep, cost_at, "recheck", men, now) {
                    self.go_to_sector(sim, &mut run, sweep, s, cost, "hint", feet, now, cost_at);
                    over = None;
                }
            }
            if over == Some("swept") && up_n > 0 {
                if let Some((s, cost)) = self.next_revisit(sim, &mut run, sweep, cost_at, men, now, sim.search_mend) {
                    self.go_to_sector(sim, &mut run, sweep, s, cost, "revisit", feet, now, cost_at);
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
                } else if let Some((s, cost)) = self.search_hint.then(|| self.hint_pick(sim, &nav, &mut run, sweep, cost_at, "unreached", men, now)).flatten() {
                    self.go_to_sector(sim, &mut run, sweep, s, cost, "hint", feet, now, cost_at);
                    over = None;
                } else if !pass_done {
                    if let Some((s, cost)) = self.next_revisit(sim, &mut run, sweep, cost_at, men, now, sim.search_mend) {
                        self.go_to_sector(sim, &mut run, sweep, s, cost, "revisit", feet, now, cost_at);
                        over = None;
                    } else if run.revisit.as_ref().is_some_and(|(_, list)| !list.is_empty()) {
                        run.next_look = next_retry(&run.cooled, number, now).unwrap_or(now + NO_ROUTE_WAIT);
                        over = None;
                    }
                }
            }
            ended = over;
            // (the rooms left to the others were left for this pick only)
            run.cooled.retain(|c| !apart.contains(c));
            // The doorway it means to go in by, for the other teams
            // (not for a flood that did not turn the team: its ways are from where the team no longer is)
            if let Some(t) = run.target.filter(|_| sim.ordered_search && !(asked.is_some() && run.target == was)) {
                let door = houses::way_in(sweep.doorways(), |n| sweep.house_at(n), p.flood.paths.came(), sweep.sector(t).node);
                sweep.intend(number, door);
                if let Some(d) = door.filter(|d| sweep.killed(now).contains(d)) {
                    let way = &sweep.doorways()[d];
                    let [x, y, z] = way.mids[0].map(|v| v.round() as i32);
                    let by = way.portal.map_or(format!("at={x},{y},{z}"), |p| format!("portal={p}"));
                    self.search_says(sim, "entry_way", format!("house={} {by} why=no_other_way", way.house));
                }
            }
        }
        // The map knows where it is going and which doorway it is going in by, for the other teams
        sweep.hold(number, run.target, run.claim_until);
        sweep.set_bound(number, run.target.map(|t| flat(feet, sweep.goal(t, None))));
        sweep.enter(number, run.entry.as_ref().map(|e| e.portal));
        if sim.ordered_search {
            // The house it is going into, else the one it keeps to while something there is not swept
            let kept = run.house.filter(|&h| (0..sweep.len()).any(|s| sweep.house_of(s) == Some(h) && !matches!(sweep.state(s), SectorState::Swept { .. })));
            sweep.post(number, run.target.and_then(|t| sweep.house_of(t)).or(kept), men);
        }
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

    /// The grid links the team keeps off from place `start` (`houses::way_bars`): the ways in at the doorways of the
    /// houses it is not in that other teams use, or a man died at
    fn way_bar(&self, sweep: &SweepMap, nav: &Navigation, run: &SearchRun, start: u32, now: f32) -> std::collections::HashSet<(u32, u32)> {
        let doors = sweep.doorways();
        let own = sweep.house_at(start);
        let outside = |list: Vec<usize>| list.into_iter().filter(|&d| Some(doors[d].house) != own).collect::<Vec<_>>();
        let closed = |p: u32| run.barred.get(p as usize).copied().unwrap_or(false) || (!run.ladders && ladder_of(p).is_some());
        let grid = &nav.grid;
        houses::way_bars(doors, &outside(sweep.used_by_others(self.team.number)), &outside(sweep.killed(now)), grid.len(), |i| grid.links_of(i).map(|l| (l.0, l.2)), start, closed, |i| sweep.house_at(i).is_some())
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
    fn hint_pick(&mut self, sim: &Sim, nav: &Navigation, run: &mut SearchRun, sweep: &SweepMap, cost_at: impl Fn(u32) -> f32 + Copy, why: &'static str, men: usize, now: f32) -> Option<(usize, f32)> {
        let since = *run.hint_since.get_or_insert(now);
        let list = Self::hint_sectors(sim, nav, sweep, run, cost_at);
        let (s, cost) = self.first_wanted(sim, run, sweep, &list, cost_at, men, now)?;
        self.search_says(sim, "hint", format!("sector={s} room={} why={why} sectors={} since={since:.0}", sweep.sector(s).room, list.len()));
        Some((s, cost))
    }

    /// The team sets out for sector `s`, which costs `cost` to walk to, for `reason`
    #[allow(clippy::too_many_arguments)]
    fn go_to_sector(&mut self, sim: &Sim, run: &mut SearchRun, sweep: &SweepMap, s: usize, cost: f32, reason: &'static str, feet: V3, now: f32, cost_at: impl Fn(u32) -> f32) {
        let point = sweep.goal(s, Self::walk_since(run, reason));
        self.front = yaw_of(sub(point, feet));
        self.order = Order::Go { point, reached: false };
        run.target = Some(s);
        // (ordered: the house it goes into it keeps to; the open ground next in its order leaves the old one)
        match sweep.house_of(s) {
            Some(house) => run.house = Some(house),
            None if matches!(reason, "order" | "nearest" | "join") => run.house = None,
            None => {}
        }
        run.reason = reason;
        run.cost = cost;
        run.claim_until = now + CLAIM_FOR;
        run.progress = Progress::new(feet, now);
        run.waits = false;
        let near = near_free(sweep, self.team.number, s, cost_at, now, &run.cooled).map_or("-".to_string(), |c| format!("{c:.0}"));
        self.search_says(sim, "pick", format!("sector={s} cost={cost:.0} reason={reason} near={near}"));
    }

    /// The next sector with the ordered search (`Sim::ordered_search`): one the known places put a
    /// terrorist in that no other team is at, however far; else, of its house, or of all that
    /// is in no house of another team's, or the one place it joins the others (`search::ground`), the
    /// near one (`search::near_pick`; a hot one with a terrorist up in it counts as nearer), the
    /// floor's order (see `search::floor_plan`) settling near ties. What is swept is done with; what
    /// it gave up or no way leads to any more is left out of the order, and said. The order goes on
    /// while its next is in that ground; else it is made again from where the team stands. None when
    /// nothing is left.
    #[allow(clippy::too_many_arguments)]
    fn ordered_pick(&mut self, sim: &Sim, run: &mut SearchRun, sweep: &SweepMap, nav: &Navigation, paths: &crate::sim::nav::Paths, cost_at: impl Fn(u32) -> f32 + Copy, weighed: Option<(&Rethink, usize)>, feet: V3, men: usize, now: f32) -> Option<Pick> {
        let number = self.team.number;
        let go = |s: usize, reason| Some(Pick::Go { s, cost: cost_at(sweep.sector(s).node), reason });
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
        // Where the known places put one of the last few, a team goes wherever it is
        if let Some(s) = told_pick(sweep, number, men, run.house, cost_at, now, &run.cooled) {
            return go(s, "hot");
        }
        let (house, mut within) = match ground(sweep, number, men, run.house, cost_at, now, &run.cooled) {
            Ground::House(house, within) => (Some(house), within),
            Ground::Clear(within) => (None, within),
            Ground::Join(s) => {
                run.plan.clear();
                return go(s, "join");
            }
            Ground::Nothing => return None,
        };
        let holds = run.plan.first().is_some_and(|s| within.contains(s)) && house.is_none_or(|h| run.plan.iter().all(|&s| sweep.house_of(s) == Some(h)));
        if !holds {
            if let Some(&first) = run.plan.first() {
                if let Some(why) = passed_over(sweep, number, first, cost_at, now, &run.cooled) {
                    self.say_passed(sim, run, first, why);
                }
            }
            self.plan_floor(sim, run, sweep, nav, paths, cost_at, feet, now, &within);
        }
        // A terrorist up known near by pulls it out of its house too
        let seen: Vec<(usize, usize)> = sweep.sightings().iter().filter_map(|c| nav.patch_at(sim, c.1).and_then(|p| sweep.sector_of_patch(p)).map(|s| (c.0, s))).collect();
        let lure = lures(sweep, &seen, |i| terrorist_up(sim, i), &[]);
        let pulled: Vec<usize> = lure.iter().copied().filter(|&s| !within.contains(&s) && may_go(sweep, number, s, cost_at, now, &run.cooled) && !(sweep.house_of(s) != run.house && sweep.house_taken(number, men, s))).collect();
        within.extend(pulled);
        // (weighed as it walks, the sector it goes to is one of those to beat)
        let mut near: Box<dyn Fn(u32) -> f32 + '_> = Box::new(cost_at);
        if let Some((asked, t)) = weighed {
            if !within.contains(&t) && may_go(sweep, number, t, cost_at, now, &run.cooled) {
                within.push(t);
            }
            let present = sweep.sector(t).node;
            near = Box::new(move |node| asked.weigh(cost_at(node), node == present));
        }
        let (s, reason) = near_pick(sweep, number, men, &within, &run.plan, &lure, near)?;
        go(s, reason)
    }

    /// The order of what the team sweeps next of the ground `within` (see `ordered_pick`,
    /// `search::next_stage`), and what it says of it: the floor's height and which part of it (`rooms`
    /// or `open` air), its sectors in order, and those of them no way leads to
    #[allow(clippy::too_many_arguments)]
    fn plan_floor(&mut self, sim: &Sim, run: &mut SearchRun, sweep: &SweepMap, nav: &Navigation, paths: &crate::sim::nav::Paths, cost_at: impl Fn(u32) -> f32 + Copy, feet: V3, now: f32, within: &[usize]) {
        let number = self.team.number;
        run.plan.clear();
        let nodes: std::collections::HashSet<u32> = within.iter().map(|&s| sweep.sector(s).node).collect();
        let cost_in = |node: u32| if nodes.contains(&node) { cost_at(node) } else { f32::INFINITY };
        let Some(stage) = next_stage(sweep, number, feet, cost_in, now, &run.cooled) else { return };
        let (entry, parent) = sector_tree(&paths.cost, paths.came(), |n| nav.patch_of_node(n).and_then(|p| sweep.sector_of_patch(p)), sweep.len());
        let (mut order, mut cut) = floor_plan(sweep, number, stage, &entry, &parent, now, &run.cooled, true);
        order.retain(|s| within.contains(s));
        cut.retain(|s| within.contains(s));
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
    #[allow(clippy::too_many_arguments)]
    pub(super) fn next_revisit(&mut self, sim: &Sim, run: &mut SearchRun, sweep: &SweepMap, cost_at: impl Fn(u32) -> f32 + Copy, men: usize, now: f32, mended: bool) -> Option<(usize, f32)> {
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
        if !self.splits(sim, run, Squad::terrorists_up(sim)) {
            return self.first_wanted(sim, run, sweep, list, cost_at, men, now);
        }
        // par+: rainbow_ai. The pass leaves another team's room while it has others to walk
        let may: Vec<usize> = list.iter().copied().filter(|&s| first_of(sweep, &[s], number, cost_at, now, &run.cooled).is_some()).collect();
        let theirs = rooms_of_others(sweep, number, &may);
        let list: Vec<usize> = may.into_iter().filter(|s| !theirs.contains(s)).collect();
        self.first_wanted(sim, run, sweep, &list, cost_at, men, now)
    }

    /// par+: rainbow_ai
    /// Whether the team keeps apart by rooms (`splitsearch`): an elite team searching on a
    /// player's order with few terrorists left
    fn splits(&self, sim: &Sim, run: &SearchRun, up_n: usize) -> bool {
        self.ai == super::RainbowAi::Elite && self.switches.splitsearch && sim.ordered_search && run.until.is_none() && up_n <= HINT_AT_MOST
    }

    /// Of `list`, in the order it is wanted, the sector the team goes to, and its cost: the first it
    /// may go to, or with the ordered search one no other team is at before any that one is (`choose`)
    #[allow(clippy::too_many_arguments)]
    fn first_wanted(&self, sim: &Sim, run: &SearchRun, sweep: &SweepMap, list: &[usize], cost_at: impl Fn(u32) -> f32 + Copy, men: usize, now: f32) -> Option<(usize, f32)> {
        let number = self.team.number;
        let may = |s: usize| first_of(sweep, &[s], number, cost_at, now, &run.cooled);
        if !sim.ordered_search {
            return list.iter().find_map(|&s| may(s));
        }
        let list: Vec<usize> = list.iter().copied().filter(|&s| may(s).is_some()).collect();
        choose(sweep, number, men, run.house, &list, cost_at).map(|s| (s, cost_at(sweep.sector(s).node)))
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
        // par+: rainbow_ai
        if self.switches.searchentry {
            self.break_off_entry();
        }
        let slots: Vec<usize> = self.members.iter().map(|m| m.slot).collect();
        let doors: Vec<usize> = (0..sim.doors.len()).filter(|&d| sim.doors[d].portal == Some(e.portal as usize)).collect();
        sim.disarm_entry(&slots, &doors);
    }

    /// What goes through the doorway `d` (turned to the team's side), and why (see `search::entry`).
    /// Known behind it is a terrorist any team has seen there, or a man killed in or from there. A
    /// room nobody has looked into gets a flashbang while the team has more than `FLASH_KEPT`; no
    /// flashbang goes where another team's man stands.
    /// At an `open` doorway a room a terrorist was seen in, dead since or not, counts as looked into
    /// while nothing is heard from it: the why then says which look it was, "looked" or "sighted"
    #[allow(clippy::too_many_arguments)]
    fn choose_entry(&self, sim: &Sim, up: &[usize], run: &SearchRun, sweep: &SweepMap, d: &Doorway, locked: bool, open: bool) -> (Entry, &'static str) {
        let Some(nav) = self.nav.as_deref() else { return (Entry::Open, "no_grid") };
        let behind = |at: V3| in_room_behind(sim, nav, d, at);
        let seen = run.contacts.iter().copied().chain(sweep.sightings().iter().map(|s| (s.0, s.1))).any(|(i, at)| sim.npcs.get(i).is_some_and(|n| !n.health.is_dead()) && behind(at))
            || sweep.known_inside(behind);
        let killed = sweep.falls().iter().any(|f| behind(f.at) || f.from.is_some_and(|from| behind(from) && f.shooter.is_none_or(|n| terrorist_up(sim, n))));
        // A friend behind it (anyone of the operatives, a hostage) is as a hostage: nothing that hurts goes in
        let friends = (0..sim.players.len()).any(|s| sim.players[s].active && alive(sim, s) && behind(sim.players[s].player.pos))
            || sim.rules.as_ref().is_some_and(|r| r.hostages.iter().any(|h| h.care != crate::sim::rules::Care::Out && sim.npcs.get(h.npc).is_some_and(|n| !n.health.is_dead() && behind(n.pos))));
        let careful_of_friends = hostages_possible(sim) || friends;
        // (no frag is planned: one thrown level at a doorway has come back and killed the stack)
        let gear = Gear { frag: false, ..self.door_gear(sim, up) };
        let how = entry(careful_of_friends, locked, seen || killed, run.careful, gear);
        let why = if seen { "known" } else if killed { "killed" } else if careful_of_friends { "friends" } else { "shut" };
        if locked {
            return (how, why);
        }
        let (how, why) = if how == Entry::Open && !seen && !killed && gear.flash && self.flashes(sim, up) > FLASH_KEPT {
            let sighted = || open && run.contacts.iter().map(|c| c.1).chain(sweep.sightings().iter().map(|s| s.1)).any(behind) && !sweep.heard_lately(sim.time, behind);
            if sweep.looked_into(behind) {
                (how, "looked")
            } else if sighted() {
                (how, "sighted")
            } else {
                (Entry::Flash, "unlooked")
            }
        } else {
            (how, why)
        };
        if how == Entry::Flash && other_team_behind(sim, nav, &run.own, d) {
            return (Entry::Open, "mates");
        }
        (how, why)
    }

    /// Smoke, where the team is shot at on open ground and a man carries it: the throw is begun
    /// (`throw_smoke` makes it), and the team holds where it is while it runs. Whether one is under
    /// way.
    fn call_smoke(&mut self, sim: &Sim, up: &[usize], run: &mut SearchRun, feet: V3) -> bool {
        let now = sim.time;
        if run.smoke.is_none() {
            // (without its cloud a smoke grenade goes off as a frag does)
            let Some((_, from)) = run.shot_at.filter(|&(t, _)| sim.smoke_cloud && run.entry.is_none() && run.target.is_some() && smoke_now(Some(t), now, true, run.next_smoke)) else { return false };
            let Some(nav) = self.nav.as_ref() else { return false };
            let open = nav.grid.locate(feet, &sim.standing_rooms(feet, None).0).is_some_and(|n| open_rooms(sim).contains(&nav.grid.room_of(n)));
            let carries = |s: usize| sim.players[s].gear.items.iter().zip(sim.players[s].grenade_counts()).any(|(i, n)| i.def.is_smoke() && n > 0);
            let Some(&slot) = up.iter().find(|&&s| carries(s)).filter(|_| open) else { return false };
            let far = flat(from, feet);
            let way = (far * 0.5).min(SMOKE_REACH) / far.max(1.0);
            let at = [feet[0] + (from[0] - feet[0]) * way, feet[1], feet[2] + (from[2] - feet[2]) * way];
            run.smoke = Some(SmokeThrow::new(slot, at, now));
            self.search_says(sim, "smoke", format!("who=p{slot} at={:.0},{:.0},{:.0}", at[0], at[1], at[2]));
        }
        self.order = Order::Go { point: feet, reached: true };
        true
    }

    /// One tick of the smoke throw under way: the grenade taken out, wound up, let go and the gun
    /// taken again. It ends when the cloud has had time to stand, and at `SMOKE_LIMIT` whatever
    /// came of it.
    pub(super) fn throw_smoke(&mut self, sim: &mut Sim) {
        let now = sim.time;
        let Some(run) = self.team.search.as_mut() else { return };
        let Some(mut throw) = run.smoke else { return };
        // (a flashbang or frag is wound to the power its flight was worked out with, and has its own wait)
        let (wind, wait) = match throw.kind {
            Some(_) => ((room::THROW_POWER + 0.02) * crate::grenade::CHARGE_SECONDS, room::AFTER_FRAG),
            None => (SMOKE_WIND, SMOKE_WAIT),
        };
        let over = throw.released.is_some_and(|t| now - t >= wait) || now - throw.since >= SMOKE_LIMIT || !alive(sim, throw.slot);
        if over {
            sim.disarm_entry(&[throw.slot], &[]);
            run.smoke = None;
            run.next_smoke = now + SMOKE_REST;
            run.progress.hold(now);
            return;
        }
        let p = &sim.players[throw.slot];
        let to = sub(throw.at, sim.eye(throw.slot));
        let mut script = team::Script { slot: throw.slot, yaw: yaw_of(to), pitch: 0.0, grenade: false, fire: false, gun: false, use_key: false, back: false, ahead: false, as_he_is: false, lean: 0, keep_pace: false, reload: false };
        let holding = p.equipped_grenade && throw.kind.map_or(p.gear.def().is_smoke(), |k| super::team::holding_kind(p, k));
        if p.throw.is_some_and(|t| t.thrown) {
            throw.released.get_or_insert(now);
        }
        if throw.released.is_some() {
            script.gun = p.equipped_grenade && p.throw.is_none() && now - throw.pressed >= 0.3;
        } else if let Some(wound) = throw.wound {
            // Let go once wound up
            script.fire = now - wound < wind;
        } else if holding && p.throw.is_none() && !sim.changing(throw.slot) {
            throw.wound = Some(now);
            script.fire = true;
        } else {
            // (with it coming out he waits: another press would take out the next kind)
            script.grenade = !holding && p.throw.is_none() && now - throw.pressed >= 0.3;
        }
        // Called off if a man has come into its way
        if let Some(kind) = throw.kind.filter(|_| throw.released.is_none()) {
            if holding && throw_barred(sim, &run.own, kind, throw.slot, throw.at).is_some() {
                sim.disarm_entry(&[throw.slot], &[]);
                run.smoke = None;
                return;
            }
            sim.players[throw.slot].throw_from_eye = true;
        }
        if script.gun || script.grenade {
            throw.pressed = now;
        }
        run.smoke = Some(throw);
        self.scripts.push(script);
    }

    /// Keep the team's ways out of the view of the terrorists known of, and stop it short of a view
    /// its way still runs into, or where one of its men has just fallen: whether it is stopped. No
    /// stop outlasts `PATIENCE`.
    fn danger(&mut self, sim: &mut Sim, up: &[usize], run: &mut SearchRun, sweep: &mut SweepMap, feet: V3) -> bool {
        let now = sim.time;
        let Some(map) = self.nav.clone() else { return false };
        let eyes = danger::eyes(sim, sweep, now);
        let places = sweep.danger.places(sim, &map.grid, &eyes, now);
        for n in self.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
            n.costly_places(&places, false);
        }
        let fighting = self.members.iter().any(|m| up.contains(&m.slot) && m.target.is_some());
        let climbing = self.members.iter().any(|m| alive(sim, m.slot) && sim.players[m.slot].ladder.is_some());
        let leader = up[0];
        if run.stopping.is_some_and(|(_, from)| run.halt.is_none() && flat(feet, from) > CAME_ON) {
            run.stopping = None;
        }
        if run.halt.is_none() {
            if now < run.waved || climbing || run.entry.is_some() || self.team.has_steps() {
                return false;
            }
            let fall = sweep.falls().iter().rev().find(|f| run.own.contains(&f.who) && f.t > run.fall_seen && now - f.t < DANGER_FOR);
            let found = if let Some(f) = fall {
                run.fall_seen = f.t;
                f.from.map(|from| (Eye { npc: f.shooter, feet: from, seen: false }, "fell", Vec::new()))
            } else if fighting {
                None
            } else {
                let ahead = self.members.iter().find(|m| m.slot == leader).and_then(|m| m.nav.as_ref()).map(|n| danger::stretch(feet, n.way_ahead())).unwrap_or_default();
                eyes.iter().filter(|e| e.seen && !danger::in_view(sim, e.feet, feet)).find_map(|e| {
                    let seen: Vec<V3> = ahead.iter().copied().filter(|&p| danger::in_view(sim, e.feet, p)).collect();
                    (!seen.is_empty()).then(|| (*e, "seen", seen))
                })
            };
            let Some((eye, why, way)) = found else { return false };
            // A way round is looked for first; the stop is for the one that still runs into view
            if let (Some(npc), "seen") = (eye.npc, why) {
                // (no way can be found round a view not yet worked out)
                if !sweep.danger.knows(npc) {
                    return false;
                }
                run.looked.retain(|l| now - l.1 < DANGER_FOR);
                if !run.looked.iter().any(|l| l.0 == npc) {
                    run.looked.push((npc, now));
                    for n in self.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
                        n.costly_places(&places, true);
                    }
                    return false;
                }
            }
            // The man with the longest gun takes the edge, the others out of view
            let length_of = |s: usize| sim.players[s].arms.weapon().map_or(0.0, |w| length(w.muzzle));
            let nearest = |from: V3, wanted: &dyn Fn(u32) -> bool| {
                (0..map.grid.len() as u32)
                    .filter(|&i| flat(map.grid.at(i), from) <= CAME_ON && (map.grid.at(i)[1] - from[1]).abs() <= CONTACT_BAND)
                    .map(|i| (flat(map.grid.at(i), from).to_bits(), i))
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .find(|&(_, i)| wanted(i))
                    .map(|(_, i)| map.grid.at(i))
            };
            let men: Vec<usize> = up.iter().copied().filter(|&s| self.mine(s)).collect();
            let edge = men.iter().copied().max_by(|&a, &b| length_of(a).total_cmp(&length_of(b)).then(b.cmp(&a))).and_then(|s| {
                let from = way.first().copied().unwrap_or(sim.players[s].player.pos);
                nearest(from, &|i| danger::in_view(sim, eye.feet, map.grid.at(i))).map(|at| (s, at))
            });
            let cover = men.iter().copied().filter(|&s| edge.is_none_or(|e| e.0 != s) && danger::in_view(sim, eye.feet, sim.players[s].player.pos))
                .filter_map(|s| nearest(sim.players[s].player.pos, &|i| !places.contains(&i) && !danger::in_view(sim, eye.feet, map.grid.at(i))).map(|at| (s, at)))
                .collect();
            if run.stopping.is_none() {
                run.stopping = Some((now, feet));
            }
            let npc = eye.npc.map_or("none".to_string(), |n| format!("n{n}"));
            let at = eye.feet.map(|v| v.round() as i32);
            run.halt = Some(Halt { since: now, eye, why, way, edge, edge_since: None, cover, thrown: false });
            self.search_says(sim, "halt", format!("why={why} of={npc} at={},{},{}", at[0], at[1], at[2]));
        }
        let Some(mut halt) = run.halt.take() else { return false };
        let dead = halt.eye.npc.is_some_and(|n| sim.npcs.get(n).is_none_or(|n| n.health.is_dead()));
        let over = if dead {
            Some("down")
        } else if run.stopping.is_some_and(|(since, _)| now - since >= PATIENCE) {
            run.waved = now + DANGER_FOR;
            run.stopping = None;
            Some("patience")
        } else if halt.why == "fell" && now - halt.since >= DANGER_FOR {
            Some("cold")
        } else {
            // (where he is now known to be)
            if let Some(e) = halt.eye.npc.and_then(|n| eyes.iter().find(|e| e.npc == Some(n))) {
                halt.eye = *e;
            }
            (halt.why == "seen" && !halt.way.iter().any(|&p| danger::in_view(sim, halt.eye.feet, p))).then_some("clear")
        };
        if let Some(why) = over {
            self.search_says(sim, "resume", format!("why={why} after={:.0}", now - halt.since));
            if let Some(t) = run.target {
                let since = Self::walk_since(run, run.reason);
                self.order = Order::Go { point: sweep.goal(t, since), reached: false };
            }
            run.progress = Progress::new(feet, now);
            return false;
        }
        if let Some((s, at)) = halt.edge {
            if flat(sim.players[s].player.pos, at) <= CELL {
                halt.edge_since.get_or_insert(now);
            }
        }
        // Nothing to shoot at from the edge: a grenade, if a man can put one there safely
        let waited = halt.edge_since.unwrap_or(halt.since + EDGE_WAIT);
        if !halt.thrown && !fighting && run.smoke.is_none() && now - waited >= EDGE_WAIT {
            let target = halt.eye.feet;
            let carries = |s: usize, kind: Option<Grenade>| {
                sim.players[s].gear.items.iter().zip(sim.players[s].grenade_counts()).any(|(i, n)| n > 0 && kind.map_or(i.def.is_smoke(), |k| super::team::is_kind(&i.def, k)))
            };
            let mut men: Vec<usize> = up.iter().copied().filter(|&s| self.mine(s)).collect();
            men.sort_by_key(|&s| halt.edge.is_none_or(|e| e.0 != s));
            let kinds = [Some(Grenade::Flashbang), (!run.careful).then_some(Grenade::FragGrenade)];
            let lethal = kinds.into_iter().flatten().find_map(|kind| {
                men.iter().copied().find(|&s| {
                    let level = [target[0], sim.eye(s)[1], target[2]];
                    carries(s, Some(kind)) && sight_clear(sim, sim.eye(s), level) && throw_barred(sim, &run.own, kind, s, level).is_none()
                }).map(|s| (s, Some(kind), [target[0], sim.eye(s)[1], target[2]]))
            });
            let smoke = || men.iter().copied().find(|&s| sim.smoke_cloud && carries(s, None)).map(|s| {
                let far = flat(target, feet);
                let way = (far * 0.5).min(SMOKE_REACH) / far.max(1.0);
                (s, None, [feet[0] + (target[0] - feet[0]) * way, feet[1], feet[2] + (target[2] - feet[2]) * way])
            });
            if let Some((slot, kind, at)) = lethal.or_else(smoke) {
                halt.thrown = true;
                run.smoke = Some(SmokeThrow { kind, ..SmokeThrow::new(slot, at, now) });
                let what = kind.map_or("SmokeGrenade", |k| if k == Grenade::Flashbang { "Flashbang" } else { "FragGrenade" });
                self.search_says(sim, "halt_throw", format!("who=p{slot} what={what}"));
            }
        }
        run.halt = Some(halt);
        run.progress.hold(now);
        self.order = Order::Go { point: feet, reached: true };
        true
    }

    /// Keep the team's ways off the ground of the teams before it, and stop it while one is on the
    /// next stretch of its way: whether it is stopped. No wait outlasts `roads::WAIT`.
    fn crowd(&mut self, sim: &Sim, up: &[usize], run: &mut SearchRun, sweep: &mut SweepMap, feet: V3) -> bool {
        let now = sim.time;
        let Some(map) = self.nav.clone() else { return false };
        let number = self.team.number;
        let before = sweep.roads.before(number);
        if now >= run.roads_next || before != run.roads_seen {
            run.roads_next = now + danger::REPLAN;
            // A team before it has set out, or gone another way: its own way is looked for again
            let crowded = sweep.roads.crowded(&map.grid, number, &open_rooms(sim));
            let look = before != run.roads_seen && !crowded.is_empty();
            run.roads_seen = before;
            for n in self.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
                n.crowded_places(&crowded, look);
            }
        }
        let leader = up[0];
        let mut way: Vec<V3> = self.members.iter().find(|m| m.slot == leader).and_then(|m| m.nav.as_ref()).map(|n| n.way_ahead().collect()).unwrap_or_default();
        // (standing, it has no way being walked: the one it had is what it is about to walk)
        let waited = run.gap.standing(now);
        if waited && way.is_empty() {
            way = sweep.roads.way_of(number).unwrap_or_default();
        }
        let men: Vec<V3> = up.iter().map(|&s| sim.players[s].player.pos).collect();
        let outside = self.outdoors(sim, &[feet]) == [true];
        let ahead = sweep.roads.in_front(number, feet, &way, &men).filter(|_| outside);
        let engaged = run.shot_at.is_some_and(|(t, _)| now - t < UNDER_FIRE)
            || self.members.iter().any(|m| up.contains(&m.slot) && (m.target.is_some() || !m.seen.is_empty()));
        let climbing = self.members.iter().any(|m| alive(sim, m.slot) && sim.players[m.slot].ladder.is_some());
        let stands = run.gap.stand(ahead, !engaged && !climbing && run.entry.is_none() && run.target.is_some() && !self.team.has_steps(), now);
        sweep.roads.put(Road { team: number, way: roads::about_to(feet, way.into_iter()), men, target: run.target, waits: ahead.filter(|_| stands) });
        if stands {
            if !waited {
                self.search_says(sim, "gap", format!("for={}", ahead.unwrap_or(0)));
            }
            run.progress.hold(now);
            self.order = Order::Go { point: feet, reached: true };
        } else if waited {
            if let Some(t) = run.target {
                let since = Self::walk_since(run, run.reason);
                self.order = Order::Go { point: sweep.goal(t, since), reached: false };
            }
            run.progress = Progress::new(feet, now);
        }
        stands
    }

    /// The men of a stopped team on their places: the edge and cover
    pub(super) fn halt_spots(&mut self, sim: &Sim) {
        let Some(halt) = self.team.search.as_ref().and_then(|r| r.halt.as_ref()) else { return };
        let eye = halt.eye.feet;
        let spots: Vec<team::Spot> = halt.edge.iter().chain(&halt.cover)
            .filter(|p| alive(sim, p.0))
            .map(|&(slot, at)| team::Spot { slot, at, face: [eye[0], eye[1] + sim.world.params().body_height(true), eye[2]], pitch: true })
            .collect();
        self.spots.extend(spots);
    }

    /// Which of the places at `feet` are in the open air, by the walk grid's rooms
    pub fn outdoors(&self, sim: &Sim, feet: &[V3]) -> Vec<bool> {
        let open = open_rooms(sim);
        let Some(map) = self.nav.as_ref() else { return vec![false; feet.len()] };
        feet.iter().map(|&at| map.grid.locate(at, &sim.standing_rooms(at, None).0).is_some_and(|n| open.contains(&map.grid.room_of(n)))).collect()
    }

    /// A test's way to have the team meet shut door `door` on its way
    #[cfg(test)]
    pub(super) fn meet_door_now(&mut self, sim: &Sim, door: usize) {
        let sweep = self.sweep.take().expect("the search's memory");
        let mut run = self.team.search.take().expect("a search");
        run.shut = shut_portals(sim);
        run.barred = vec![false; run.shut.len()];
        run.target = Some(0);
        let up = self.up(sim);
        let feet = sim.players[up[0]].player.pos;
        self.meet_door(sim, &up, &mut run, &sweep, door, feet);
        self.team.search = Some(run);
        self.sweep = Some(sweep);
    }

    /// The leader has stopped short of the shut door `door`: the entry that suits what is known behind
    /// it and what the team carries is queued (see `choose_entry`). A locked door with nothing to
    /// open it is barred for this team, and so is one it has no way to enter by.
    fn meet_door(&mut self, sim: &Sim, up: &[usize], run: &mut SearchRun, sweep: &SweepMap, door: usize, feet: V3) {
        let Some(portal) = sim.doors[door].portal.filter(|&p| p < run.shut.len() && run.shut[p] && !run.barred[p]) else { return };
        let locked = sim.doors.iter().enumerate().any(|(i, d)| d.portal == Some(portal) && sim.gadgets.locked.contains(&i));
        let Some((doorway, _)) = self.room_behind(sim, up, door) else {
            self.bar_portal(run, sim, Some(door), portal as u32, "no_doorway", feet);
            return;
        };
        let (how, why) = self.choose_entry(sim, up, run, sweep, &doorway, locked, false);
        if how == Entry::Barred {
            let gear = self.door_gear(sim, up);
            let why = if gear.charge { "locked_hostages" } else { "locked_no_breacher" };
            self.bar_portal(run, sim, Some(door), portal as u32, why, feet);
            return;
        }
        run.shotgun_only = locked && (hostages_possible(sim) || (0..sim.players.len()).any(|s| sim.players[s].active && alive(sim, s) && behind(&doorway, sim.players[s].player.pos)));
        // par+: rainbow_ai
        // A plain entry is the planner's where it has one: no steps of the search's own are queued
        let steps = if how == Entry::Open && self.ask_entry(sim, portal as u32, Some(door)) {
            Vec::new()
        } else {
            let Some(steps) = self.queue_entry(sim, up, door, how) else {
                self.bar_portal(run, sim, Some(door), portal as u32, "no_way_to_enter", feet);
                return;
            };
            steps
        };
        match run.tries.iter_mut().find(|t| t.0 == portal as u32) {
            Some(t) => t.1 += 1,
            None => run.tries.push((portal as u32, 1)),
        }
        self.begin_entry(sim, run, Some(door), portal as u32, how, why, false, steps, feet);
    }

    /// The leader's way goes through an open doorway, he is near it and it is in front of him: where
    /// a grenade is called for behind it (see `choose_entry`), the team throws it and clears the room,
    /// once a doorway
    fn meet_open(&mut self, sim: &Sim, up: &[usize], run: &mut SearchRun, sweep: &SweepMap, feet: V3) {
        let Some(&leader) = up.first() else { return };
        let Some(nav) = self.members.iter().find(|m| m.slot == leader).and_then(|m| m.nav.as_ref()) else { return };
        let ahead: Vec<usize> = (0..sim.level.portals().len())
            .filter(|&p| nav.crosses(p as u32))
            .filter(|&p| !run.shut.get(p).copied().unwrap_or(false) && !run.barred.get(p).copied().unwrap_or(false) && !run.thrown_at.contains(&(p as u32)))
            .collect();
        for portal in ahead {
            let Some(d) = portal_doorway(sim, portal).map(|d| d.toward(feet)) else { continue };
            if d.depth(feet) >= 0.0 || flat(feet, d.centre) > room::DOORWAY_NEAR || (feet[1] - d.centre[1]).abs() > CONTACT_BAND || sweep.door_taken(portal as u32, self.team.number) {
                continue;
            }
            let (how, why) = self.choose_entry(sim, up, run, sweep, &d, false, true);
            // No flashbang for a room already seen: told once a doorway, with which look counted
            if matches!(why, "looked" | "sighted") && !run.seen_into.contains(&(portal as u32)) {
                run.seen_into.push(portal as u32);
                self.search_says(sim, "no_flash", format!("portal={portal} why={why}"));
            }
            // par+: rainbow_ai
            // A doorway with nothing to throw, into a room no team has looked into, is the planner's
            let planner = self.switches.searchentry && self.switches.entries && self.order != Order::Hold && how == Entry::Open && why != "mates";
            let unlooked = planner && !self.nav.as_deref().is_some_and(|n| sweep.looked_into(|at| in_room_behind(sim, n, &d, at)));
            let door = || sim.doors.iter().position(|x| x.portal == Some(portal));
            if unlooked && self.ask_entry(sim, portal as u32, door()) {
                let door = door();
                self.begin_entry(sim, run, door, portal as u32, how, why, true, Vec::new(), feet);
                return;
            }
            // (a friend in there is no reason to throw: something known there, or a room not looked into)
            if !matches!(how, Entry::Flash | Entry::Frag) || !matches!(why, "known" | "killed" | "unlooked") {
                continue;
            }
            let door = door();
            let Some(steps) = self.queue_through(sim, up, d.centre, d.inside(room::CLEAR_REACH), door, how) else { continue };
            self.begin_entry(sim, run, door, portal as u32, how, why, true, steps, feet);
            return;
        }
    }

    /// An entry's steps are queued: the team stops where it is, and the log says what it does
    #[allow(clippy::too_many_arguments)]
    fn begin_entry(&mut self, sim: &Sim, run: &mut SearchRun, door: Option<usize>, portal: u32, how: Entry, why: &'static str, open: bool, steps: Vec<crate::plan::Step>, feet: V3) {
        let kind = match how {
            Entry::Open => "open",
            Entry::Flash => "flash",
            Entry::Frag => "frag",
            Entry::Breach => "breach",
            Entry::Barred => "barred",
        };
        if matches!(how, Entry::Flash | Entry::Frag) {
            run.thrown_at.push(portal);
        }
        self.mark_searchs(&steps);
        run.entry = Some(Entering { door, portal, since: sim.time, steps, kind, why });
        run.progress.hold(sim.time);
        // The way they were on is let go; they come back to it when the room is cleared
        for n in self.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
            n.interrupt();
        }
        self.order = Order::Go { point: feet, reached: true };
        let name = door.map_or("-".to_string(), |d| sim.doors[d].name.clone());
        self.search_says(sim, "entry", format!("door={name} portal={portal} kind={kind} why={why} open={open}"));
    }

    /// The team will not go through the doorway `portal` again: it is barred for this search. Where it
    /// was going is let go, and the sectors are priced again without it.
    fn bar_portal(&mut self, run: &mut SearchRun, sim: &Sim, door: Option<usize>, portal: u32, why: &str, feet: V3) {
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
        let name = door.map_or("-".to_string(), |d| sim.doors[d].name.clone());
        self.search_says(sim, "barred", format!("door={name} portal={portal} why={why}"));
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

/// What a place to look from was looked for by: the point, where the team stood and how far the doors stood open
type VantageKey = (V3, V3, f32);

/// `find`, unless it found nothing the last time for the same `key`: it goes over the whole grid
fn unless_failed(failed: &mut Option<VantageKey>, key: VantageKey, find: impl FnOnce() -> Option<V3>) -> Option<V3> {
    if *failed == Some(key) {
        return None;
    }
    let found = find();
    *failed = found.is_none().then_some(key);
    found
}

/// The place of the grid near `point`, level with it, that an eye `eye` above the floor sees it
/// from, both there and where a man coming from `feet` stops (as near it as counts as there), the
/// one nearest the point that is not where the team already stands
fn vantage(sim: &Sim, nav: &Navigation, point: V3, feet: V3, eye: f32) -> Option<V3> {
    let top = [point[0], point[1] + LOOK_UP, point[2]];
    let sees = |at: V3| sight_clear(sim, [at[0], at[1] + eye, at[2]], top);
    nav.grid.points().map(|(_, at, _)| at)
        .filter(|&at| flat(at, point) <= WALKED_NEAR && (at[1] - point[1]).abs() <= STEP && flat(at, feet) > POINT_ARRIVE)
        .filter(|&at| {
            let short = POINT_ARRIVE / flat(at, feet);
            sees(at) && sees([at[0] + (feet[0] - at[0]) * short, at[1], at[2] + (feet[2] - at[2]) * short])
        })
        .min_by(|&a, &b| flat(a, point).total_cmp(&flat(b, point)))
}

/// The place of the walk grid, on `corner`'s floor band and within `reach`, that
/// a standing man sees it from: the one nearest `door`, its doorway, so that he looks into the
/// corner from the way in and does not walk up to it. None for a corner that lies outside the level or in the
/// open, which is no corner of a room
fn corner_stand(sim: &Sim, nav: &Navigation, open: &[u32], corner: V3, door: V3, reach: f32) -> Option<V3> {
    let top = [corner[0], corner[1] + LOOK_UP, corner[2]];
    if sim.level.rooms().locate(top, None).is_none_or(|r| open.contains(&(r as u32))) {
        return None;
    }
    let eye = sim.world.params().eye_height;
    let mut near: Vec<(u32, V3)> = nav.grid.within(corner, reach, crate::net::tactics::FLOOR).map(|i| (i, nav.grid.at(i))).collect();
    // Of two as near, the first of the grid
    near.sort_unstable_by(|&(i, a), &(j, b)| flat(a, door).total_cmp(&flat(b, door)).then(i.cmp(&j)));
    let near: Vec<V3> = near.into_iter().map(|(_, at)| at).collect();
    near.into_iter().find(|&at| sight_clear(sim, [at[0], at[1] + eye, at[2]], top))
}

/// Whether an operative at `a` sees `b` as he walks past: a line of sight, which a shut door
/// stops as a wall does (a bullet's line goes through a thin door)
pub(super) fn sight_clear(sim: &Sim, a: V3, b: V3) -> bool {
    let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
    sim.bot_sight_reach(a, b) >= d - crate::sim::tactical::planner::LINE_SLACK
}
