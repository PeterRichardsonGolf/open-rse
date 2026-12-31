//! `rrlab campaign`: plays every mission of a campaign from start to end in watch mode (the
//! player's man under the AI, every team running its plan: `Squad::observe`), headless, and says
//! why a mission did not win. A tool: nothing in the game reads it.
//!
//! The run is sampled each tick (`Watcher`) into a short list of notes (a team's step changed, a
//! hostage joined); `analyse` is pure, a note list in and the first thing that went wrong out.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::objectives::State;
use crate::score::{self, Ai, Mission};
use crate::sim::Sim;
use crate::sim::squad::Squad;

type V3 = [f32; 3];

/// A team that stays on one plan step this long, in game seconds, is reported as stuck there (the
/// tool's own bar for what is worth looking at, not a game rule)
pub const SIT_SECONDS: f32 = 60.0;
/// The game seconds a mission is played for when `--seconds` does not say
pub const DEFAULT_SECONDS: f32 = 900.0;
/// Ticks between the full snapshots of the objectives and hostages (about half a second)
const SNAPSHOT_EVERY: u32 = 30;
/// The last ticks of a run in which the terrorists left are read: a setting of this dev report, no game rule
const END_TICKS: f32 = 2.0;

/// One thing the watcher saw
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// A team's plan step changed (or was first seen): the step's index, its name, and whether the plan is done
    Step { t: f32, team: u32, index: usize, name: &'static str, done: bool },
    /// A hostage (the character's number) was first taken along by an operative
    Joined { t: f32, npc: usize },
    /// The team's last living man (his slot) went down: the team has no live member from `t`.
    /// `men` are the team's slots; `last` and `killer` are what the fight log says
    /// (`name_killers`): the latest of their deaths and who killed him, when it says.
    Wiped { t: f32, team: u32, men: Vec<usize>, last: usize, killer: Option<String> },
}

/// A hostage as the run left it
#[derive(Clone, Debug, PartialEq)]
pub struct HostageEnd {
    pub npc: usize,
    /// Rescued: at the extraction zone alive
    pub out: bool,
    pub dead: bool,
    pub at: V3,
    pub room: Option<u32>,
}

/// A team as the run left it
#[derive(Clone, Debug, PartialEq)]
pub struct TeamEnd {
    pub number: u32,
    /// The plan step it was on (its index and name) and for how long
    pub index: usize,
    pub name: &'static str,
    pub sat: f32,
    /// Its plan was carried out
    pub done: bool,
    /// When its last man went down, if he did
    pub wiped: Option<f32>,
}

/// The first thing that went wrong, as the analysis names it
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub t: f32,
    pub kind: &'static str,
    pub detail: String,
}

/// What a run's notes say
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Analysis {
    pub teams: Vec<TeamEnd>,
    /// Every team step that was sat on for `SIT_SECONDS` or more: (team, step index, name, since, seconds)
    pub sits: Vec<(u32, usize, &'static str, f32, f32)>,
    pub first_problem: Option<Problem>,
    /// Reported beside the first: the terrorists left whose fall would complete an objective, when they are not first, or
    /// the problem after them when they are
    pub also: Option<Problem>,
}

/// The notes of a run that ended at `end` read: where each team ended and how long it sat there,
/// the long sits, and the first problem in time order. A team sat on a step for `SIT_SECONDS` is a
/// problem from the moment it had sat that long; a hostage never taken along, or an objective
/// still to do, in a mission not won, is one from `end`. A team wiped (`Note::Wiped`) is one from
/// the moment its last man went down, and from then its last step is no sit.
pub fn analyse(notes: &[Note], end: f32, hostages: &[HostageEnd], goals: &[(String, State)], won: bool) -> Analysis {
    analyse_left(notes, end, hostages, goals, won, 0)
}

/// As `analyse`, with `left` terrorists still up whose fall would complete an objective still to do (a `COMPLETES` from the
/// condition of killing them all, see `kill_completes_pending`): in a mission not won they are a problem from `end`, ahead of
/// a hostage never taken along and an objective not done, which their fall would settle
pub fn analyse_left(notes: &[Note], end: f32, hostages: &[HostageEnd], goals: &[(String, State)], won: bool, left: usize) -> Analysis {
    let mut per_team: BTreeMap<u32, Vec<(f32, usize, &'static str, bool)>> = BTreeMap::new();
    let mut wiped: BTreeMap<u32, f32> = BTreeMap::new();
    let mut problems: Vec<Problem> = Vec::new();
    for n in notes {
        match n {
            Note::Step { t, team, index, name, done } => per_team.entry(*team).or_default().push((*t, *index, name, *done)),
            Note::Wiped { t, team, last, killer, .. } => {
                wiped.insert(*team, *t);
                let how = killer.as_ref().map_or("down".to_string(), |k| format!("killed by {k}"));
                problems.push(Problem { t: *t, kind: "team_wiped", detail: format!("team {team} wiped at {t:.0} s: its last man, p{last}, {how}") });
            }
            Note::Joined { .. } => {}
        }
    }
    let mut out = Analysis::default();
    // A team wiped before it was seen on any step stands on none
    for (team, t) in &wiped {
        per_team.entry(*team).or_insert_with(|| vec![(*t, 0, "none", false)]);
    }
    for (team, steps) in &per_team {
        // A wiped team stands on its last step from then on: what it did not do after is no sit
        let wipe = wiped.get(team).copied();
        for (k, &(t, index, name, done)) in steps.iter().enumerate() {
            let until = steps.get(k + 1).map_or(end, |next| next.0).min(wipe.unwrap_or(f32::INFINITY));
            let sat = (until - t).max(0.0);
            if !done && !is_post(name) && sat >= SIT_SECONDS {
                out.sits.push((*team, index, name, t, sat));
                problems.push(Problem {
                    t: t + SIT_SECONDS,
                    kind: "team_sat",
                    detail: format!("team {team} sat {sat:.0} s on step {index} ({name}) from {t:.0} s"),
                });
            }
            if k + 1 == steps.len() {
                out.teams.push(TeamEnd { number: *team, index, name, sat, done, wiped: wipe });
            }
        }
    }
    if !won {
        for h in hostages.iter().filter(|h| !h.out && !h.dead) {
            if !notes.iter().any(|n| matches!(n, Note::Joined { npc, .. } if *npc == h.npc)) {
                let room = h.room.map_or("no room".to_string(), |r| format!("room {r}"));
                problems.push(Problem { t: end, kind: "hostage_never_joined", detail: format!("hostage {} never joined, left in {room}", h.npc) });
            }
        }
        // After a hostage never taken along, ahead of an objective still to do
        if left > 0 {
            let s = if left == 1 { "" } else { "s" };
            problems.push(Problem { t: end, kind: "terrorists_left", detail: format!("{left} terrorist{s} left, whose fall completes an objective still to do") });
        }
        for (id, state) in goals {
            if *state == State::Pending {
                problems.push(Problem { t: end, kind: "objective_not_done", detail: format!("objective {id} never done") });
            }
        }
    }
    out.sits.sort_by(|a, b| a.3.total_cmp(&b.3));
    problems.sort_by(|a, b| a.t.total_cmp(&b.t));
    // The terrorists left are reported beside the first problem: or, first themselves, the problem after them
    out.also = match problems.iter().position(|p| p.kind == "terrorists_left") {
        Some(0) => problems.get(1).cloned(),
        Some(k) => problems.get(k).cloned(),
        None => None,
    };
    out.first_problem = problems.into_iter().next();
    out
}

/// Names the killer of each wiped team's last man from the run's fight log: a terrorist as `n<k>`,
/// an operative as `p<slot>`, else the death's cause
pub fn name_killers(notes: &mut [Note], log: &crate::sim::fightlog::FightLog) {
    use crate::sim::fightlog::{DeathCause, FightEvent};
    for n in notes {
        let Note::Wiped { men, last, killer, .. } = n else { continue };
        // The last of the team's men to die, by the log's ticks (the latest logged on a tie)
        let death = log.events.iter().filter_map(|e| match e {
            FightEvent::Death { tick, victim, killer, cause, .. } if men.contains(victim) => Some((*tick, *victim, *killer, *cause)),
            _ => None,
        }).max_by_key(|d| d.0);
        if let Some((_, victim, _, _)) = death {
            *last = victim;
        }
        *killer = death.map(|(_, _, who, cause)| (who, cause)).map(|(who, cause)| match (cause, who) {
            (DeathCause::Terrorist, Some(k)) => format!("n{k}"),
            (DeathCause::FriendlyFire, Some(k)) => format!("p{k}"),
            (cause, _) => cause.name().to_string(),
        });
    }
}

/// What a team is doing, as the go-code presser sees it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holding {
    /// On its way, or on a step that ends by itself
    Moving,
    /// Waiting for this go code: at a `WaitFor`, on a post, or stacked at a door
    Waiting(i32),
    /// Holding a Cover, Defend or Snipe post
    Post,
    /// Its plan is carried out
    Done,
}

/// The go code the human of watch mode would press now (the original's J/K/L/M): when no team is
/// still moving and at least one waits on a code, the lowest code any team waits for
pub fn go_to_press(teams: &[Holding]) -> Option<usize> {
    if teams.contains(&Holding::Moving) {
        return None;
    }
    teams.iter().filter_map(|t| match t {
        Holding::Waiting(code @ 0..=3) => Some(*code as usize),
        _ => None,
    }).min()
}

/// The go codes that are too early to press: a team one of them lets go would work an object before it stops again that the
/// mission wants worked after another (`PREDECESSOR`), and that other one is still ahead in another team's plan. `plans` are
/// the teams' steps from the one they are on. The briefing tells a player that order
fn too_early(plans: &[&[crate::plan::Step]], file: &crate::objectives::VicCond) -> BTreeSet<i32> {
    use crate::objectives::{LinkKind, Test};
    use crate::plan::Step;
    // The code a step waits for, and the object it works
    let code = |step: &Step| match step {
        Step::WaitFor { code } | Step::Cover { code, .. } | Step::Defend { code, .. } | Step::Snipe { code, .. }
        | Step::GrenadeRoom { n: code, .. } | Step::BreachDoor { n: code, .. } if *code >= 0 => Some(*code),
        _ => None,
    };
    let works = |step: &Step, cond: usize| match (step, file.conds.get(cond).map(|c| &c.test)) {
        (Step::ManipulateObject { name }, Some(Test::Object { name: object, .. })) => name.eq_ignore_ascii_case(object),
        _ => false,
    };
    plans.iter().enumerate().filter_map(|(k, plan)| {
        let (first, rest) = plan.split_first()?;
        let released = code(first)?;
        let early = rest.iter().take_while(|s| code(s).is_none()).any(|s| file.links.iter()
            .filter(|l| l.kind == LinkKind::Predecessor && works(s, l.to))
            .any(|l| plans.iter().enumerate().any(|(j, other)| j != k && other.iter().any(|o| works(o, l.from)))));
        early.then_some(released)
    }).collect()
}

/// Posts a team holds until it is told otherwise: not a team stuck
fn is_post(name: &str) -> bool {
    matches!(name, "Cover" | "Defend" | "Snipe")
}

/// Whether the runner plays the human who presses the go codes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoMode {
    Auto,
    None,
}

/// Whether the watcher reads the terrorists left this tick: the mission ended, or the run is in
/// its last `END_TICKS` ticks. `ticks` is the ticks played so far, this one included: the game's
/// clock, a sum of many small ticks, reads short of the run's length at its end on a long run
fn end_sample(ended: bool, ticks: u32, deadline: f32) -> bool {
    ended || ticks as f32 >= (deadline / crate::sim::TICK).round() - END_TICKS
}

/// Whether a character counts as a terrorist left, as the score counts them: armed (it has a
/// mind) and not dead, given up or not
pub fn terrorist_left(n: &crate::sim::characters::Npc) -> bool {
    n.mind.is_some() && !n.health.is_dead()
}

/// Each terrorist left: its number, name and feet, its dev lines and the search's sector there
fn left_lines(sim: &Sim, squad: &Squad) -> Vec<String> {
    sim.npcs.iter().enumerate().filter(|(_, n)| terrorist_left(n)).map(|(i, n)| {
        let feet = [n.pos[0], n.floor, n.pos[2]];
        let mut t = format!("n{i} {} at ({:.0}, {:.0}, {:.0}){}", n.name, feet[0], feet[1], feet[2], if n.surrendered() { ", gave up" } else { "" });
        for line in sim.stuck_lines(i) {
            t += &format!("\n{line}");
        }
        if let Some(line) = squad.search_at(sim, feet) {
            t += &format!("\n    search: {line}");
        }
        t
    }).collect()
}

fn alive(sim: &Sim, slot: usize) -> bool {
    sim.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0)
}

/// A team on a post that go code `code` ends: it waits for the code, unless the post is the plan's `last` step.
/// Nothing comes after that one, so a player leaves the team to hold it.
fn post_holding(code: i32, last: bool) -> Holding {
    if last { Holding::Post } else { Holding::Waiting(code) }
}

/// What a team's plan is doing now
fn holding_of(t: &crate::sim::squad::team::TeamState) -> Holding {
    use crate::plan::Step;
    match t.current() {
        Some(Step::WaitFor { code }) => Holding::Waiting(*code),
        // A post held for a go code waits on it like a `WaitFor`: the HUD shows its letter
        Some(step) if is_post(crate::sim::squad::team::step_name(step)) => match t.post_code() {
            Some(code) => post_holding(code, t.plan_index() + 1 >= t.plan.len()),
            None if t.at_post() => Holding::Post,
            None => Holding::Moving,
        },
        Some(_) => t.door_code().map_or(Holding::Moving, Holding::Waiting),
        None if t.plan_index() >= t.plan.len() => Holding::Done,
        None => Holding::Moving,
    }
}

/// Samples a run each tick, through `score::play_watched`. The run is in watch mode from its
/// start and never hands a man over to a player, so no takeover outside watch mode is seen here.
#[derive(Default)]
pub struct Watcher {
    pub notes: Vec<Note>,
    last: BTreeMap<u32, (usize, &'static str, bool)>,
    /// Each team's men up when last seen, and the teams wiped
    up: BTreeMap<u32, Vec<usize>>,
    wiped: BTreeSet<u32>,
    joined: BTreeSet<usize>,
    ticks: u32,
    pub hostages: Vec<HostageEnd>,
    pub goals: Vec<(String, State)>,
    pub hostages_total: u32,
    pub hostages_out: u32,
    pub hostages_dead: u32,
    pub operatives: usize,
    /// The go codes the stand-in human pressed: when, and which (0 to 3)
    pub presses: Vec<(f32, usize)>,
    /// Hostages seen to die: the first tick each was dead
    pub hostage_deaths: Vec<HostageDeath>,
    pub go: Option<usize>,
    pressed_at: f32,
    me: usize,
    /// The terrorists left at the end, each with its dev lines (`Sim::stuck_lines`) and the
    /// search's sector where it stands
    pub terrorists_left: Vec<String>,
    /// The game seconds the run is played for: the list above is read in its last ticks
    pub deadline: f32,
    /// Killing the terrorists left would complete an objective still to do (`kill_completes_pending`)
    pub kill_completes: bool,
    /// The unmet conditions the win needs, goals or not, by their description
    pub win_needs: Vec<String>,
}

/// Whether the condition of killing all the terrorists (`NUMBER ALL`), still pending in `states`, `COMPLETES` a condition of
/// `file` still pending: then the terrorists left stand between the run and that objective
pub fn kill_completes_pending(file: &crate::objectives::VicCond, states: &[State]) -> bool {
    use crate::objectives::LinkKind;
    file.links.iter().any(|l| l.kind == LinkKind::Completes
        && file.conds.get(l.from).is_some_and(kills_all)
        && states.get(l.from) == Some(&State::Pending)
        && states.get(l.to) == Some(&State::Pending))
}

/// Whether condition `c` is that of killing all the terrorists
fn kills_all(c: &crate::objectives::Cond) -> bool {
    use crate::objectives::{Class, Count, Happening, Test};
    matches!(c.test, Test::Humans { class: Class::Terrorists, happening: Some(Happening::Killed), number: Count::All })
}

/// The report's words for a mission not won, `why`, with what its win still needs
fn with_needs(why: String, needs: &[String]) -> String {
    if needs.is_empty() {
        why
    } else {
        format!("{why}; the win still needs {}", needs.join(", "))
    }
}

/// A hostage's death as the watcher saw it
#[derive(Clone, Debug, PartialEq)]
pub struct HostageDeath {
    pub t: f32,
    pub npc: usize,
    pub at: V3,
    pub room: Option<u32>,
    /// The enemy's kill (`Npc::felled_by_enemy`)
    pub by_enemy: bool,
}

impl Watcher {
    /// A watcher for the run of the man in `me`; `go` plays the human who presses the go codes
    pub fn new(me: usize, go: GoMode) -> Watcher {
        Watcher { me, go: (go == GoMode::Auto).then_some(0), pressed_at: f32::NEG_INFINITY, deadline: f32::INFINITY, ..Default::default() }
    }

    pub fn observe(&mut self, sim: &mut Sim, squad: &mut Squad) {
        let now = sim.time;
        self.hostage_deaths_seen(sim);
        if self.go.is_some() && now - self.pressed_at >= crate::sim::squad::team::GO_CODE_WINDOW {
            let holding: Vec<Holding> = squad.teams().filter(|t| t.team.number != u32::MAX && t.members().iter().any(|m| alive(sim, m.slot))).map(|t| holding_of(&t.team)).collect();
            let plans: Vec<&[crate::plan::Step]> = squad.teams().filter(|t| t.team.number != u32::MAX && t.members().iter().any(|m| alive(sim, m.slot)))
                .map(|t| t.team.plan.get(t.team.plan_index()..).unwrap_or_default()).collect();
            let early = sim.rules.as_ref().map(|r| too_early(&plans, &r.tracker.file)).unwrap_or_default();
            let ready: Vec<Holding> = holding.iter().map(|h| match h {
                Holding::Waiting(code) if early.contains(code) => Holding::Post,
                h => *h,
            }).collect();
            // With nothing else to press an early one goes out all the same
            if let Some(code) = go_to_press(&ready).or_else(|| go_to_press(&holding)) {
                squad.command(sim, self.me, crate::sim::squad::Command::GoCode(code as u8));
                self.presses.push((now, code));
                self.pressed_at = now;
            }
        }
        for (k, team) in squad.teams().enumerate() {
            let number = team.team.number;
            if number == u32::MAX || team.members().is_empty() || self.wiped.contains(&number) {
                continue;
            }
            // The team's men: its members, and for the first team the man the player plays
            let men: Vec<usize> = (k == 0).then_some(self.me).into_iter().chain(team.members().iter().map(|m| m.slot)).collect();
            let up: Vec<usize> = men.iter().copied().filter(|&s| alive(sim, s)).collect();
            if up.is_empty() {
                // No man up: the team is wiped from now, its last man the last seen up
                let last = self.up.get(&number).and_then(|u| u.last().copied()).or(men.last().copied()).unwrap_or(self.me);
                self.wiped.insert(number);
                self.notes.push(Note::Wiped { t: now, team: number, men, last, killer: None });
                continue;
            }
            self.up.insert(number, up);
            let current = team.team.current();
            let done = current.is_none() && team.team.plan_index() >= team.team.plan.len();
            let name = match current {
                Some(step) => crate::sim::squad::team::step_name(step),
                None if done => "done",
                None => "none",
            };
            let key = (team.team.plan_index(), name, done);
            if self.last.get(&number) != Some(&key) {
                self.last.insert(number, key);
                self.notes.push(Note::Step { t: now, team: number, index: key.0, name, done });
            }
        }
        if let Some(rules) = sim.rules.as_ref() {
            for h in &rules.hostages {
                if matches!(h.care, crate::sim::rules::Care::Following(_)) && self.joined.insert(h.npc) {
                    self.notes.push(Note::Joined { t: now, npc: h.npc });
                }
            }
        }
        self.ticks += 1;
        let ended = sim.rules.as_ref().is_some_and(|r| r.ended.is_some());
        if self.ticks % SNAPSHOT_EVERY == 1 || ended {
            self.snapshot(sim);
        }
        // The terrorists left, read once at the end (the last ticks before the time runs out,
        // or the tick the mission ends), so the list is the end's and costs nothing before
        if end_sample(ended, self.ticks, self.deadline) {
            self.terrorists_left = left_lines(sim, squad);
        }
    }

    fn hostage_deaths_seen(&mut self, sim: &Sim) {
        let Some(rules) = sim.rules.as_ref() else { return };
        for h in &rules.hostages {
            let n = &sim.npcs[h.npc];
            if n.health.is_dead() && !self.hostage_deaths.iter().any(|d| d.npc == h.npc) {
                let at = [n.pos[0], n.floor, n.pos[2]];
                self.hostage_deaths.push(HostageDeath { t: sim.time, npc: h.npc, at, room: sim.world.floor_room(at), by_enemy: n.felled_by_enemy });
            }
        }
    }

    /// Where the objectives and hostages stand now
    fn snapshot(&mut self, sim: &Sim) {
        self.operatives = sim.players.iter().filter(|p| p.active).count();
        if let Some(status) = sim.mission_status() {
            self.goals = status.goals;
            self.hostages_total = status.hostages_total;
            self.hostages_out = status.hostages_out;
            self.hostages_dead = status.hostages_dead;
        }
        if let Some(rules) = sim.rules.as_ref() {
            let needs = rules.tracker.win_needs();
            self.win_needs = needs.iter().map(|&i| rules.tracker.file.conds[i].description.clone()).collect();
            self.kill_completes = kill_completes_pending(&rules.tracker.file, &rules.tracker.states)
                || needs.iter().any(|&i| kills_all(&rules.tracker.file.conds[i]));
            self.hostages = rules.hostages.iter().map(|h| {
                let n = &sim.npcs[h.npc];
                let at = [n.pos[0], n.floor, n.pos[2]];
                HostageEnd { npc: h.npc, out: h.care == crate::sim::rules::Care::Out, dead: n.health.is_dead(), at, room: sim.world.floor_room(at) }
            }).collect();
        }
    }
}

/// One mission played at one seed
#[derive(Clone, Debug)]
pub struct Row {
    pub campaign: String,
    pub mission: String,
    pub seed: u64,
    /// `won`, `lost`, `timed out`, or `error`
    pub result: &'static str,
    /// The failure's string id, the error, or the first problem
    pub why: String,
    pub seconds: f32,
    pub goals: Vec<(String, State)>,
    pub hostages_total: u32,
    pub hostages_out: u32,
    pub hostages_left: Vec<HostageEnd>,
    pub operatives: usize,
    pub operatives_dead: usize,
    pub terrorists_left: usize,
    pub stuck_events: usize,
    /// The men's yields and collision-offs (`score::Played::people`)
    pub people: [usize; 2],
    pub analysis: Analysis,
    /// The go codes pressed for the team: (game seconds, code 0 to 3)
    pub go_presses: Vec<(f32, usize)>,
    /// Each hostage that died: the death, and the last hit on it in the fight log (shooter's id, part, result)
    pub hostage_deaths: Vec<(HostageDeath, Option<(String, String, String)>)>,
    /// The terrorists still up at the end, with their dev lines (`Watcher::terrorists_left`)
    pub left_lines: Vec<String>,
    /// What each operative carried at the start (`score::carried`)
    pub kits: Vec<score::Carried>,
    /// What happened over and over in the run (see `tally`): `door <name> by <who>`
    pub repeating: Vec<String>,
}

impl Row {
    pub fn failed(campaign: &str, mission: &str, seed: u64, why: String) -> Row {
        Row { campaign: campaign.into(), mission: mission.into(), seed, result: "error", why, seconds: 0.0, goals: Vec::new(), hostages_total: 0, hostages_out: 0,
            hostages_left: Vec::new(), operatives: 0, operatives_dead: 0, terrorists_left: 0, stuck_events: 0, people: [0; 2], analysis: Analysis::default(), go_presses: Vec::new(), hostage_deaths: Vec::new(), left_lines: Vec::new(), kits: Vec::new(), repeating: Vec::new() }
    }

    /// Whether the mission was won
    pub fn won(&self) -> bool {
        self.result == "won"
    }

    /// The table line: mission, seed, result, time, why
    pub fn line(&self) -> String {
        format!("{:<14} seed {:<3} {:<9} {:>5.0} s  {}", self.mission, self.seed, self.result, self.seconds, self.why)
    }
}

/// How a campaign run is made
#[derive(Clone, Debug)]
pub struct Options {
    pub difficulty: crate::mission::Difficulty,
    pub ai: Ai,
    pub cheats: crate::cheats::Line,
    pub seconds: f32,
    pub go: GoMode,
    /// Whether the teams finish the mission by themselves once their plans are over (`watch_late_finish`)
    pub late_finish: bool,
    /// Orders to try in place of the watch-mode plan of ours, in its form (`plan::watch`)
    pub orders: Option<String>,
}

/// The campaign's missions as the game's list names them, each with its difficulty file, in the
/// list's order. `only` (when not empty) keeps the missions whose name is among it, in any case.
/// Reads through the install in use (`gamedata`); a mission with no difficulty file comes back as
/// an error text beside its name.
pub fn missions(difficulty: crate::mission::Difficulty, only: &[String]) -> Result<Vec<(String, Result<Mission, String>)>, String> {
    let path = crate::gamedata::resolve(Path::new("data/mission/mission.lst")).ok_or("no data/mission/mission.lst")?;
    let text = String::from_utf8_lossy(&std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?).into_owned();
    let listed = crate::shell::content::campaign_missions(&text);
    if listed.is_empty() {
        return Err(format!("{} lists no campaign missions", path.display()));
    }
    Ok(listed.into_iter().filter_map(|(mis, _)| {
        let stem = Path::new(&mis).file_stem()?.to_string_lossy().into_owned();
        if !only.is_empty() && !only.iter().any(|o| o.eq_ignore_ascii_case(&stem)) {
            return None;
        }
        let found = crate::mission::find(Path::new(&stem), difficulty)
            .map(|file| Mission { label: stem.clone(), file: PathBuf::from(file) })
            .ok_or_else(|| format!("no difficulty file for {stem}"));
        Some((stem, found))
    }).collect())
}

/// Plays `m` at `seed`: set up as a game played alone has it (`score::live_mission_game`: the
/// plan's kits dealt, the live rules), cheats on, the player's man put under the AI, then run to
/// the mission's end or `o.seconds`
pub fn run_mission(campaign: &str, m: &Mission, seed: u64, o: &Options) -> Row {
    let switches = score::elite_switches("", false).unwrap_or_default();
    let mut game = match score::live_mission_game_on(m, seed, o.ai, switches, o.difficulty, &|file, rule| crate::plan::watch::start(file, None, o.orders.as_deref(), rule)) {
        Ok(g) => g,
        Err(e) => return Row::failed(campaign, &m.label, seed, e),
    };
    let me = game.slot;
    let kits = score::carried(&game.sim, &game.squad, me);
    if !o.cheats.is_empty() {
        game.sim.apply_cheats(o.cheats, me);
    }
    if game.squad.observe(&mut game.sim, me).is_none() {
        return Row::failed(campaign, &m.label, seed, "could not start watch mode (the lead is not up)".into());
    }
    game.squad.set_late_finish(o.late_finish);
    let mut watcher = Watcher::new(me, o.go);
    watcher.deadline = o.seconds;
    // With RR_LAB_EVENTS set to a folder, each run writes its squad's events, each hostage's state once a
    // second and the fight log there, as JSON lines (a dev's look at one run)
    let dump = std::env::var_os("RR_LAB_EVENTS").map(std::path::PathBuf::from);
    let (mut lines, mut seen, mut next) = (Vec::new(), 0, 0.0);
    // Doors and sound requests told over and over (there is no sound device to watch)
    game.sim.door_notes.on = true;
    let mut tally = crate::tally::Tally::default();
    let played = score::play_watched(game, o.seconds, o.ai == Ai::Elite, &mut |sim, squad, events| {
        watcher.observe(sim, squad);
        listen(&mut tally, sim, me, events);
        if dump.is_some() {
            // Each landing from a fall, as the sim tells it
            for e in events {
                if let crate::sim::Event::Log(line) = e && line.contains("lands from a fall") {
                    lines.push(format!("{{\"event\":\"fall\",\"line\":{}}}", quote(line)));
                }
            }
            let at = |name: &str| -> String {
                let q = match name.split_at(1) {
                    ("p", k) => k.parse::<usize>().ok().and_then(|k| sim.players.get(k)).map(|p| p.player.pos),
                    ("n", k) => k.parse::<usize>().ok().and_then(|k| sim.npcs.get(k)).map(|n| [n.pos[0], n.floor, n.pos[2]]),
                    _ => None,
                };
                q.map_or("null".to_string(), |q| format!("[{:.0},{:.0},{:.0}]", q[0], q[1], q[2]))
            };
            for e in squad.events.get(seen..).unwrap_or_default() {
                lines.push(e.to_json());
                if let crate::telemetry::AiEvent::People { who, whom, .. } = e {
                    lines.push(format!("{{\"event\":\"people_at\",\"who\":{},\"whom\":{}}}", at(who), whom.as_deref().map_or("null".to_string(), at)));
                }
            }
            seen = squad.events.len();
            if sim.time >= next {
                next = sim.time + 1.0;
                for h in sim.rules.as_ref().map_or(&[][..], |r| r.hostages.as_slice()) {
                    let n = &sim.npcs[h.npc];
                    let bumped: Vec<String> = n.people.bumped.iter().map(|w| match *w {
                        crate::sim::people::Who::Player(s) => { let q = sim.players[s].player.pos; format!("\"p{s}@{:.0},{:.0},{:.0}\"", q[0], q[1], q[2]) }
                        crate::sim::people::Who::Npc(k) => { let q = sim.npcs[k].pos; format!("\"n{k}@{:.0},{:.0},{:.0}\"", q[0], sim.npcs[k].floor, q[2]) }
                    }).collect();
                    lines.push(format!("{{\"t\":{:.2},\"event\":\"hostage\",\"npc\":{},\"care\":{},\"at\":[{:.0},{:.0},{:.0}],\"walking\":{},\"yielding\":{},\"collides\":{},\"bumped\":[{}],\"dead\":{}}}",
                        sim.time, h.npc, quote(&format!("{:?}", h.care)), n.pos[0], n.floor, n.pos[2], n.walking, n.people.yielding.is_some(), n.people.collides, bumped.join(","), n.health.is_dead()));
                }
            }
        }
    });
    if let Some(dir) = &dump {
        let text = format!("{}\n{}", lines.join("\n"), played.log.to_jsonl());
        let _ = std::fs::write(dir.join(format!("{}-s{seed}.jsonl", m.label)), text);
    }
    let result = match played.outcome {
        "won" => "won",
        "lost" => "lost",
        _ => "timed out",
    };
    let hostage_deaths = watcher.hostage_deaths.iter().map(|d| {
        let hit = played.log.events.iter().rev().find_map(|e| match e {
            crate::sim::fightlog::FightEvent::Hit { shooter, victim: crate::eventlog::Actor::Npc(n), part, result, .. } if *n == d.npc => Some((shooter.id(), part.clone(), result.clone())),
            _ => None,
        });
        (d.clone(), hit)
    }).collect();
    name_killers(&mut watcher.notes, &played.log);
    let left = if watcher.kill_completes { played.terrorists - played.terrorists_down } else { 0 };
    let analysis = analyse_left(&watcher.notes, played.seconds, &watcher.hostages, &watcher.goals, result == "won", left);
    let why = match (result, &played.failure, &analysis.first_problem) {
        ("won", _, _) => String::new(),
        ("lost", Some(id), _) => format!("failed by {id}"),
        ("lost", None, _) => "the whole team went down".to_string(),
        _ => timed_out_why_also(analysis.clone(), &watcher.terrorists_left),
    };
    let why = if result == "won" { why } else { with_needs(why, &watcher.win_needs) };
    Row {
        campaign: campaign.into(),
        mission: m.label.clone(),
        seed,
        result,
        why,
        seconds: played.seconds,
        goals: watcher.goals.clone(),
        hostages_total: watcher.hostages_total,
        hostages_out: watcher.hostages_out,
        hostages_left: watcher.hostages.iter().filter(|h| !h.out && !h.dead).cloned().collect(),
        operatives: watcher.operatives,
        operatives_dead: played.deaths.len(),
        terrorists_left: played.terrorists - played.terrorists_down,
        stuck_events: played.stuck.len(),
        people: played.people,
        analysis,
        go_presses: watcher.presses.clone(),
        hostage_deaths,
        left_lines: watcher.terrorists_left.clone(),
        kits,
        repeating: repeats_of(&tally),
    }
}

/// Why a run that ran out of time failed: its first problem, then the terrorists still up with
/// what the dev checks say of each (`Sim::stuck_lines`, the sector they stand in)
/// `timed_out_why` of `analysis`'s first problem, with the problem it reports beside it (`Analysis::also`)
pub fn timed_out_why_also(analysis: Analysis, left: &[String]) -> String {
    let why = timed_out_why(analysis.first_problem.as_ref(), left);
    match analysis.also {
        Some(p) => format!("{why}; also {} at {:.0} s: {}", p.kind, p.t, p.detail),
        None => why,
    }
}

pub fn timed_out_why(first: Option<&Problem>, left: &[String]) -> String {
    let them = format!("{} terrorist{} left: {}", left.len(), if left.len() == 1 { "" } else { "s" }, left.join("; "));
    match (first, left.is_empty()) {
        (Some(p), true) => format!("{} at {:.0} s: {}", p.kind, p.t, p.detail),
        (Some(p), false) => format!("{} at {:.0} s: {}; {them}", p.kind, p.t, p.detail),
        (None, false) => format!("ran out of time with {them}"),
        (None, true) => "ran out of time with nothing stuck".to_string(),
    }
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 32 => out.push(' '),
            c => out.push(c),
        }
    }
    out + "\""
}

fn state_word(s: State) -> &'static str {
    match s {
        State::Pending => "pending",
        State::Met => "met",
        State::Failed => "failed",
        State::Disabled => "disabled",
    }
}

/// The report as JSON: the run's settings, then a record for each mission and seed
pub fn report_json(rows: &[Row], o: &Options, cheats: &str, build: &str) -> String {
    let won = rows.iter().filter(|r| r.won()).count();
    let mut s = format!("{{\"build\":{},\"go\":{},\"ai\":{},\"difficulty\":{},\"cheats\":{},\"seconds\":{},\"won\":{won},\"played\":{},\"missions\":[",
        quote(build), quote(if o.go == GoMode::Auto { "auto" } else { "none" }), quote(o.ai.name()), quote(&format!("{:?}", o.difficulty).to_lowercase()), quote(cheats), o.seconds, rows.len());
    for (k, r) in rows.iter().enumerate() {
        if k > 0 {
            s.push(',');
        }
        let goals: Vec<String> = r.goals.iter().map(|(id, st)| format!("{{\"id\":{},\"state\":{}}}", quote(id), quote(state_word(*st)))).collect();
        let left: Vec<String> = r.hostages_left.iter().map(|h| format!("{{\"npc\":{},\"room\":{},\"at\":[{:.0},{:.0},{:.0}]}}", h.npc, h.room.map_or("null".into(), |x| x.to_string()), h.at[0], h.at[1], h.at[2])).collect();
        let teams: Vec<String> = r.analysis.teams.iter().map(|t| format!("{{\"team\":{},\"step\":{},\"name\":{},\"sat\":{:.0},\"done\":{},\"wiped\":{}}}", t.number, t.index, quote(t.name), t.sat, t.done, t.wiped.map_or("null".to_string(), |w| format!("{w:.1}")))).collect();
        let sits: Vec<String> = r.analysis.sits.iter().map(|(team, i, n, since, secs)| format!("{{\"team\":{team},\"step\":{i},\"name\":{},\"since\":{since:.0},\"seconds\":{secs:.0}}}", quote(n))).collect();
        let problem = |p: Option<&Problem>| p.map_or("null".to_string(), |p| format!("{{\"t\":{:.0},\"kind\":{},\"detail\":{}}}", p.t, quote(p.kind), quote(&p.detail)));
        let (first, also) = (problem(r.analysis.first_problem.as_ref()), problem(r.analysis.also.as_ref()));
        let go: Vec<String> = r.go_presses.iter().map(|(t, c)| format!("{{\"t\":{t:.1},\"code\":{}}}", quote(["A", "B", "C", "D"][*c % 4]))).collect();
        let deaths: Vec<String> = r.hostage_deaths.iter().map(|(d, hit)| {
            let hit = hit.as_ref().map_or("null".to_string(), |(who, part, result)| format!("{{\"shooter\":{},\"part\":{},\"result\":{}}}", quote(who), quote(part), quote(result)));
            format!("{{\"t\":{:.1},\"npc\":{},\"at\":[{:.0},{:.0},{:.0}],\"room\":{},\"by_enemy\":{},\"last_hit\":{hit}}}", d.t, d.npc, d.at[0], d.at[1], d.at[2], d.room.map_or("null".into(), |x| x.to_string()), d.by_enemy)
        }).collect();
        let kits: Vec<String> = r.kits.iter().map(|k| {
            let guns: Vec<String> = k.guns.iter().map(|g| quote(g)).collect();
            let grenades: Vec<String> = k.grenades.iter().map(|(n, c)| format!("{{\"name\":{},\"count\":{c}}}", quote(n))).collect();
            let a = &k.armour;
            format!("{{\"slot\":{},\"guns\":[{}],\"grenades\":[{}],\"armour\":{{\"chest\":{},\"abdomen\":{},\"legs\":{},\"head\":{}}}}}", k.slot, guns.join(","), grenades.join(","),
                quote(a.chest.name()), quote(a.abdomen.name()), quote(a.legs.name()), quote(a.head.name()))
        }).collect();
        s.push_str(&format!(
            "{{\"campaign\":{},\"mission\":{},\"seed\":{},\"result\":{},\"why\":{},\"seconds\":{:.1},\"objectives\":[{}],\"hostages\":{{\"total\":{},\"out\":{},\"left\":[{}]}},\
\"operatives\":{{\"total\":{},\"dead\":{}}},\"terrorists_left\":{},\"member_stuck\":{},\"yields\":{},\"collision_offs\":{},\"teams\":[{}],\"sits\":[{}],\"first_problem\":{},\"also_problem\":{},\"go_presses\":[{}],\"hostage_deaths\":[{}],\"terrorists_left_lines\":[{}],\"kits\":[{}],\"repeating\":[{}]}}",
            quote(&r.campaign), quote(&r.mission), r.seed, quote(r.result), quote(&r.why), r.seconds, goals.join(","), r.hostages_total, r.hostages_out, left.join(","),
            r.operatives, r.operatives_dead, r.terrorists_left, r.stuck_events, r.people[0], r.people[1], teams.join(","), sits.join(","), first, also, go.join(","), deaths.join(","), r.left_lines.iter().map(|l| quote(l)).collect::<Vec<_>>().join(","), kits.join(","), r.repeating.iter().map(|l| quote(l)).collect::<Vec<_>>().join(",")));
    }
    s.push_str("]}");
    s
}

/// Takes a tick's door notes and sound requests into `tally` (there is no sound device here)
fn listen(tally: &mut crate::tally::Tally, sim: &mut Sim, me: usize, events: &[crate::sim::Event]) {
    use crate::sim::{Event, SoundBy};
    let (clock, t) = (f64::from(sim.time), sim.time);
    for n in std::mem::take(&mut sim.door_notes.list) {
        let note = crate::sim::doornote::tally_note(sim, me, &n);
        tally.add(clock, t, note);
    }
    let fired: Vec<SoundBy> = events.iter().filter_map(|e| match e {
        Event::Shot { player, .. } => Some(SoundBy::Player(*player)),
        Event::CharacterShot { npc, .. } => Some(SoundBy::Npc(*npc)),
        _ => None,
    }).collect();
    for e in events {
        let (name, by) = match e {
            Event::Sound { name, by, .. } | Event::BlastSound { name, by, .. } => (name, *by),
            _ => continue,
        };
        let (by, periodic) = crate::sound::maker(by, &fired);
        tally.add(clock, t, crate::sound::SoundNote { name: name.clone(), by, state: "start", why: None, distance: 0.0, looped: false, periodic }.note());
    }
}

/// What a run's `tally` found repeating, a line each
fn repeats_of(tally: &crate::tally::Tally) -> Vec<String> {
    tally.repeating().iter().map(|(event, name, by)| format!("{event} {name} by {by}")).collect()
}

/// The closing line: how many were won
pub fn summary(rows: &[Row]) -> String {
    let mut out = format!("{} of {} won", rows.iter().filter(|r| r.won()).count(), rows.len());
    for r in rows.iter().filter(|r| !r.repeating.is_empty()) {
        out.push_str(&format!("\nrepeating in {} seed {}: {}", r.mission, r.seed, r.repeating.join("; ")));
    }
    out
}

/// What `rrlab campaign` was asked
#[derive(Clone, Debug, PartialEq)]
pub struct Args {
    pub game_dir: Option<PathBuf>,
    pub campaigns: Vec<String>,
    pub only: Vec<String>,
    pub difficulty: crate::mission::Difficulty,
    pub ai: Ai,
    pub cheats: String,
    pub seconds: f32,
    pub seeds: usize,
    pub jobs: usize,
    pub out: Option<String>,
    pub check: bool,
    pub go: GoMode,
    /// Whether the teams finish the mission by themselves once their plans are over (`watch_late_finish`)
    pub late_finish: bool,
    /// A file of orders to try (`Options::orders`)
    pub orders: Option<PathBuf>,
}

/// `rrlab campaign`'s options from its words
pub fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut a = Args { game_dir: None, campaigns: Vec::new(), only: Vec::new(), difficulty: crate::mission::Difficulty::Medium, ai: Ai::Original, cheats: String::new(),
        seconds: DEFAULT_SECONDS, seeds: 1, jobs: 1, out: None, check: false, go: GoMode::Auto, late_finish: true, orders: None };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} expects a value"));
        match arg.as_str() {
            "--game-dir" => a.game_dir = Some(PathBuf::from(value()?)),
            "--campaign" => a.campaigns.push(value()?),
            "--only" => a.only.push(value()?),
            "--difficulty" => {
                let v = value()?;
                a.difficulty = crate::mission::Difficulty::parse(&v).ok_or_else(|| format!("--difficulty is easy, medium or hard, not {v}"))?;
            }
            "--ai" => a.ai = match value()?.as_str() {
                "original" => Ai::Original,
                "elite" => Ai::Elite,
                other => return Err(format!("--ai is original or elite, not {other}")),
            },
            "--cheats" => a.cheats = value()?,
            "--seconds" => a.seconds = value()?.parse().ok().filter(|s: &f32| s.is_finite() && *s > 0.0).ok_or("--seconds expects a positive number")?,
            "--seeds" => a.seeds = value()?.parse().ok().filter(|&n| n > 0).ok_or("--seeds expects a positive integer")?,
            "--jobs" => a.jobs = value()?.parse().ok().filter(|&n| n > 0).ok_or("--jobs expects a positive integer")?,
            "--go" => a.go = match value()?.as_str() {
                "auto" => GoMode::Auto,
                "none" => GoMode::None,
                other => return Err(format!("--go is auto or none, not {other}")),
            },
            "--out" => a.out = Some(value()?),
            "--no-late-finish" => a.late_finish = false,
            "--orders" => a.orders = Some(PathBuf::from(value()?)),
            "--check" => a.check = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(a)
}

/// The cheat words of `--cheats`; a word the console does not know is an error
pub fn cheat_line(words: &str) -> Result<crate::cheats::Line, String> {
    for w in words.split_whitespace() {
        if crate::cheats::Code::of_word(w).is_none() {
            return Err(format!("--cheats: {w} is not a cheat word"));
        }
    }
    Ok(crate::cheats::Line::of_words(words.split_whitespace()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(t: f32, team: u32, index: usize, name: &'static str, done: bool) -> Note {
        Note::Step { t, team, index, name, done }
    }

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn the_arguments_are_read() {
        let a = parse_args(&words("--campaign Rainbow-Six --only cl01 --difficulty hard --ai elite --cheats teamgod --seconds 120 --seeds 3 --jobs 2 --out r.json --check")).unwrap();
        assert_eq!((a.campaigns, a.only, a.ai, a.seconds, a.seeds, a.jobs, a.check), (vec!["Rainbow-Six".to_string()], vec!["cl01".to_string()], Ai::Elite, 120.0, 3, 2, true));
        assert_eq!(a.difficulty, crate::mission::Difficulty::Hard);
        let d = parse_args(&[]).unwrap();
        assert_eq!((d.seconds, d.seeds, d.jobs, d.ai, d.difficulty), (DEFAULT_SECONDS, 1, 1, Ai::Original, crate::mission::Difficulty::Medium));
        assert!(parse_args(&words("--difficulty extreme")).is_err());
        assert!(parse_args(&words("--seeds 0")).is_err());
        assert!(parse_args(&words("--bogus")).is_err());
        assert!(parse_args(&words("--seconds")).is_err());
    }

    #[test]
    fn go_is_auto_unless_none_is_asked() {
        assert_eq!(parse_args(&[]).unwrap().go, GoMode::Auto);
        assert_eq!(parse_args(&words("--go none")).unwrap().go, GoMode::None);
        assert_eq!(parse_args(&words("--go auto")).unwrap().go, GoMode::Auto);
        assert!(parse_args(&words("--go sometimes")).is_err());
    }

    // A sniper whose plan ends with his post is not called off it: BT04's and RM02's shoot from theirs
    #[test]
    fn no_code_is_pressed_for_a_post_that_ends_a_plan() {
        assert_eq!(go_to_press(&[post_holding(2, true), Holding::Done]), None);
        assert_eq!(go_to_press(&[post_holding(2, false), Holding::Done]), Some(2), "more of the plan follows");
        assert_eq!(go_to_press(&[post_holding(2, true), Holding::Waiting(2)]), Some(2), "another team waits for it");
    }

    // CL14: Gold stands stacked at a door with its flashbang until Alpha is given
    #[test]
    fn a_team_stacked_at_a_door_waits_for_its_go_code() {
        use crate::sim::squad::team::tests::stacked_for_bravo;
        let (early, late) = stacked_for_bravo();
        assert_eq!(holding_of(&early), Holding::Moving, "on its way to the door");
        assert_eq!(holding_of(&late), Holding::Waiting(1));
    }

    // CL15: the computer must be off before the bombs are worked, and the team at the bomb waits on a lower code
    #[test]
    fn a_code_is_too_early_while_the_object_its_team_works_must_come_after_another_teams() {
        use crate::plan::Step;
        let file = crate::objectives::VicCond::parse("OBJECT_CONDITION\nDESCRIPTION A\nOBJECT \"Computer\"\nGOAL_TYPE PRIMARY_GOAL\nRESULT PARTIAL_SUCCESS\nOBJECT_CONDITION\nDESCRIPTION B\nOBJECT \"BombC\"\nGOAL_TYPE PRIMARY_GOAL\nRESULT PARTIAL_SUCCESS\nPREDECESSOR 0 1\n");
        let wait = |code| Step::WaitFor { code };
        let work = |name: &str| Step::ManipulateObject { name: name.into() };
        let post = Step::Cover { at: [0.0; 3], watch: [0.0; 3], code: 1 };
        let computer = [wait(3), wait(-1), work("computer")];
        assert_eq!(too_early(&[&[wait(1), wait(-1), work("BombC")], &computer], &file), BTreeSet::from([1]));
        assert_eq!(too_early(&[&[wait(1), post.clone(), work("BombC")], &computer], &file), BTreeSet::new(), "he stops on the way");
        assert_eq!(too_early(&[&[post, work("BombC")], &computer], &file), BTreeSet::from([1]), "off his post");
        assert_eq!(too_early(&[&[wait(1), work("BombC")], &[wait(3)]], &file), BTreeSet::new(), "the computer is done");
        assert_eq!(too_early(&[&[wait(1), work("Computer"), work("BombC")]], &file), BTreeSet::new(), "his own order");
    }

    #[test]
    fn the_lowest_code_any_team_waits_for_is_pressed_when_none_is_moving() {
        use Holding::*;
        assert_eq!(go_to_press(&[Waiting(2), Waiting(1), Done]), Some(1));
        assert_eq!(go_to_press(&[Waiting(3), Post]), Some(3), "a team on a post does not hold the code back");
        assert_eq!(go_to_press(&[Waiting(0), Moving]), None, "a team still moving");
        assert_eq!(go_to_press(&[Done, Post]), None, "nobody waits");
        assert_eq!(go_to_press(&[]), None);
        assert_eq!(go_to_press(&[Waiting(-1), Waiting(4)]), None, "no code to press");
    }

    #[test]
    fn a_team_on_a_post_is_not_stuck_and_the_first_problem_is_what_is_left() {
        let notes = [step(0.0, 1, 0, "MoveTo", false), step(10.0, 1, 1, "Defend", false), step(5.0, 2, 0, "Cover", false), step(8.0, 3, 0, "Snipe", false)];
        let goals = vec![("OBJ_B".to_string(), State::Pending)];
        let a = analyse(&notes, 900.0, &[], &goals, false);
        assert!(a.sits.is_empty(), "{:?}", a.sits);
        assert_eq!(a.first_problem.map(|p| p.kind), Some("objective_not_done"));
        // The same wait for a code is still a sit
        let waits = [step(0.0, 1, 0, "WaitFor", false)];
        assert_eq!(analyse(&waits, 900.0, &[], &[], false).first_problem.map(|p| p.kind), Some("team_sat"));
    }

    #[test]
    fn a_cheat_word_must_be_known() {
        assert!(cheat_line("teamgod teamshadow hostagegod").is_ok_and(|l| !l.is_empty()));
        assert!(cheat_line("teamgod explore").is_ok_and(|l| !l.is_empty()));
        assert!(cheat_line("teamgod nonsense").is_err());
    }

    #[test]
    fn a_team_that_sat_on_one_step_is_the_first_problem() {
        let notes = [step(0.0, 1, 0, "MoveTo", false), step(20.0, 1, 1, "WaitFor", false), step(30.0, 2, 0, "MoveTo", false), step(200.0, 2, 1, "BreachDoor", false)];
        let a = analyse(&notes, 300.0, &[], &[], false);
        // Team 1 sat 280 s on step 1 from 20 s; team 2 sat 170 s on step 0 from 30 s; team 2's bar is crossed at 90 s, team 1's at 80 s
        assert_eq!(a.sits.len(), 3, "team 2 also sat 100 s on step 1 to the end");
        let p = a.first_problem.unwrap();
        assert_eq!((p.kind, p.t), ("team_sat", 80.0), "team 1's sit crossed the bar first, at 20 + 60");
        let team1 = a.teams.iter().find(|t| t.number == 1).unwrap();
        assert_eq!((team1.index, team1.name, team1.sat), (1, "WaitFor", 280.0));
    }

    // A team whose men are all down is wiped from then: its frozen step is no sit, and the wipe is
    // a problem of its own, with the killer of its last man
    #[test]
    fn a_wiped_team_is_named_and_never_a_sit() {
        let notes = [step(0.0, 0, 25, "MoveTo", false), step(31.0, 0, 26, "MoveTo", false), Note::Wiped { t: 32.0, team: 0, men: vec![3], last: 3, killer: Some("n7".into()) },
            step(40.0, 1, 0, "MoveTo", false), step(60.0, 1, 1, "done", true)];
        let a = analyse(&notes, 900.0, &[], &[], false);
        assert!(a.sits.is_empty(), "{:?}", a.sits);
        let p = a.first_problem.expect("the wipe is a problem");
        assert_eq!((p.kind, p.t), ("team_wiped", 32.0));
        assert!(p.detail.starts_with("team 0 wiped at 32 s") && p.detail.contains("n7"), "{}", p.detail);
        let team0 = a.teams.iter().find(|t| t.number == 0).unwrap();
        assert_eq!((team0.index, team0.sat, team0.wiped), (26, 1.0, Some(32.0)));
        // A sit before the wipe, while men were up, still counts
        let notes = [step(0.0, 0, 3, "WaitFor", false), Note::Wiped { t: 100.0, team: 0, men: vec![1], last: 1, killer: None }];
        let a = analyse(&notes, 900.0, &[], &[], false);
        assert_eq!(a.sits, vec![(0, 3, "WaitFor", 0.0, 100.0)]);
        assert!(a.first_problem.is_some_and(|p| p.kind == "team_sat"));
    }

    // The watcher notes a team wiped once, the tick its last man is down, and no step of it after
    #[test]
    fn the_watcher_notes_a_team_wiped_when_its_last_man_is_down() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let me = sim.add_player([0.0, 0.0, -350.0]).unwrap();
        let mut squad = Squad::new(None);
        squad.enlist_at(&mut sim, me, &[[120.0, 0.0, -350.0]], 1);
        let mate = squad.members()[0].slot;
        let mut w = Watcher::new(me, GoMode::None);
        w.observe(&mut sim, &mut squad);
        assert!(!w.notes.iter().any(|n| matches!(n, Note::Wiped { .. })));
        sim.players[me].hp = 0.0;
        sim.time = 5.0;
        w.observe(&mut sim, &mut squad);
        assert!(!w.notes.iter().any(|n| matches!(n, Note::Wiped { .. })), "one man is still up");
        sim.players[mate].hp = 0.0;
        sim.time = 9.0;
        w.observe(&mut sim, &mut squad);
        sim.time = 12.0;
        w.observe(&mut sim, &mut squad);
        let wiped: Vec<&Note> = w.notes.iter().filter(|n| matches!(n, Note::Wiped { .. })).collect();
        assert_eq!(wiped, vec![&Note::Wiped { t: 9.0, team: 0, men: vec![me, mate], last: mate, killer: None }]);
        assert!(!w.notes.iter().any(|n| matches!(n, Note::Step { t, .. } if *t > 9.0)));
    }

    #[test]
    fn a_wiped_teams_last_man_is_named_with_his_killer_from_the_fight_log() {
        use crate::sim::fightlog::{DeathCause, FightEvent, FightLog};
        let death = |victim, killer, cause| FightEvent::Death { tick: 1, victim, killer, cause, feet: [0.0; 3], eye: [0.0; 3], crouched: false, reloading: false, killer_feet: None, killer_room: None, pierced: Vec::new(), line: None };
        let mut log = FightLog::default();
        log.events = vec![death(2, Some(7), DeathCause::Terrorist), death(3, Some(1), DeathCause::FriendlyFire), death(4, None, DeathCause::Grenade)];
        let mut notes = vec![
            Note::Wiped { t: 1.0, team: 0, men: vec![2], last: 2, killer: None },
            Note::Wiped { t: 1.0, team: 1, men: vec![3], last: 3, killer: None },
            Note::Wiped { t: 1.0, team: 2, men: vec![4], last: 4, killer: None },
            Note::Wiped { t: 1.0, team: 3, men: vec![5], last: 5, killer: None },
        ];
        name_killers(&mut notes, &log);
        let killers: Vec<Option<String>> = notes.iter().map(|n| match n { Note::Wiped { killer, .. } => killer.clone(), _ => None }).collect();
        assert_eq!(killers, vec![Some("n7".into()), Some("p1".into()), Some("grenade".into()), None]);
    }

    // The last man is the one the fight log says died last of the team's men, whatever their slots
    #[test]
    fn a_wiped_teams_last_man_is_the_last_of_its_men_to_die() {
        use crate::sim::fightlog::{DeathCause, FightEvent, FightLog};
        let death = |tick, victim, killer| FightEvent::Death { tick, victim, killer: Some(killer), cause: DeathCause::Terrorist, feet: [0.0; 3], eye: [0.0; 3], crouched: false, reloading: false, killer_feet: None, killer_room: None, pierced: Vec::new(), line: None };
        let mut log = FightLog::default();
        log.events = vec![death(10, 6, 1), death(20, 2, 5), death(15, 4, 3), death(30, 9, 8)];
        // Seen down the same tick: the watcher's guess is the highest slot; slot 2 died last
        let mut notes = vec![Note::Wiped { t: 1.0, team: 0, men: vec![2, 4, 6], last: 6, killer: None }];
        name_killers(&mut notes, &log);
        assert_eq!(notes[0], Note::Wiped { t: 1.0, team: 0, men: vec![2, 4, 6], last: 2, killer: Some("n5".into()) });
    }

    // A team wiped before it was ever seen on a step is still one of the run's teams
    #[test]
    fn a_team_wiped_before_its_first_step_is_among_the_teams() {
        let notes = [step(0.0, 1, 0, "MoveTo", false), Note::Wiped { t: 0.0, team: 2, men: vec![5], last: 5, killer: None }];
        let a = analyse(&notes, 900.0, &[], &[], false);
        let two = a.teams.iter().find(|t| t.number == 2).expect("team 2 in the teams");
        assert_eq!((two.wiped, two.done, two.sat), (Some(0.0), false, 0.0));
        let o = Options { difficulty: crate::mission::Difficulty::Medium, ai: Ai::Original, cheats: Default::default(), seconds: 900.0, go: GoMode::None, late_finish: false, orders: None };
        let mut row = Row::failed("c", "m", 1, String::new());
        row.analysis = a;
        assert!(report_json(&[row], &o, "", "b").contains("\"team\":2,"));
    }

    // Through watch mode, as the campaign plays: the man the player played is one of his team's
    // men under the AI, and the team is wiped when he and his mate are both down
    #[test]
    fn a_watched_team_is_wiped_when_its_last_man_is_down() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let me = sim.add_player([0.0, 0.0, -350.0]).unwrap();
        let mut squad = Squad::new(None);
        squad.enlist_at(&mut sim, me, &[[120.0, 0.0, -350.0]], 1);
        let mate = squad.members()[0].slot;
        assert!(squad.observe(&mut sim, me).is_some(), "watching begins");
        let mut w = Watcher::new(me, GoMode::None);
        w.observe(&mut sim, &mut squad);
        sim.players[mate].hp = 0.0;
        sim.time = 4.0;
        w.observe(&mut sim, &mut squad);
        assert!(!w.notes.iter().any(|n| matches!(n, Note::Wiped { .. })), "the watched man is still up");
        sim.players[me].hp = 0.0;
        sim.time = 7.0;
        w.observe(&mut sim, &mut squad);
        let wiped: Vec<&Note> = w.notes.iter().filter(|n| matches!(n, Note::Wiped { .. })).collect();
        assert_eq!(wiped.len(), 1, "{wiped:?}");
        assert!(matches!(wiped[0], Note::Wiped { t, last, .. } if *t == 7.0 && *last == me), "{wiped:?}");
    }

    #[test]
    fn a_finished_plan_is_not_a_sit() {
        let notes = [step(0.0, 1, 0, "MoveTo", false), step(10.0, 1, 1, "done", true)];
        let a = analyse(&notes, 500.0, &[], &[], false);
        assert!(a.sits.is_empty() && a.first_problem.is_none());
        assert!(a.teams[0].done);
    }

    #[test]
    fn a_hostage_never_taken_along_is_named_with_its_room() {
        let h = |npc, out, dead, room| HostageEnd { npc, out, dead, at: [0.0; 3], room };
        let hostages = [h(4, false, false, Some(7)), h(5, true, false, None), h(6, false, true, None), h(8, false, false, Some(2))];
        let notes = [Note::Joined { t: 40.0, npc: 8 }];
        let a = analyse(&notes, 100.0, &hostages, &[], false);
        let p = a.first_problem.unwrap();
        assert_eq!((p.kind, p.t), ("hostage_never_joined", 100.0));
        assert!(p.detail.contains("hostage 4") && p.detail.contains("room 7"), "{}", p.detail);
        // A mission won has no such problem
        assert!(analyse(&notes, 100.0, &hostages, &[], true).first_problem.is_none());
    }

    /// CL01's staff member is never taken along in the original either: its objective is met when the last terrorist falls
    /// (`COMPLETES`). With terrorists left whose fall would complete a pending objective, they are the first problem, not the
    /// hostage; with none left, or none whose fall completes anything, the hostage stays first
    /// CL01's conditions: two rescues, met only by the extraction zone, and killing all the terrorists, which completes both
    #[test]
    fn a_kill_all_condition_that_completes_a_pending_objective_is_found() {
        let file = crate::objectives::VicCond::parse("HUMAN_CLASS_CONDITION HOSTAGES\nDESCRIPTION A\nGOAL_TYPE PRIMARY_GOAL\nHAS_REACHED_EXTRACTION_ZONE 1\nNUMBER ALL\nRESULT PARTIAL_SUCCESS\n\
            HUMAN_CLASS_CONDITION TERRORISTS\nDESCRIPTION B\nHAS_BEEN_KILLED 1\nNUMBER ALL\nRESULT NO_RESULT\nCOMPLETES 1 0\n");
        assert!(kill_completes_pending(&file, &[State::Pending, State::Pending]));
        assert!(!kill_completes_pending(&file, &[State::Met, State::Pending]), "nothing left for it to complete");
        assert!(!kill_completes_pending(&file, &[State::Pending, State::Met]), "the kill condition is met already");
        // Killing some of them (NUMBER 5) is not killing those left
        let some = crate::objectives::VicCond::parse("HUMAN_CLASS_CONDITION HOSTAGES\nDESCRIPTION A\nGOAL_TYPE PRIMARY_GOAL\nHAS_REACHED_EXTRACTION_ZONE 1\nNUMBER ALL\nRESULT PARTIAL_SUCCESS\n\
            HUMAN_CLASS_CONDITION TERRORISTS\nDESCRIPTION B\nHAS_BEEN_KILLED 1\nNUMBER 5\nRESULT NO_RESULT\nCOMPLETES 1 0\n");
        assert!(!kill_completes_pending(&some, &[State::Pending, State::Pending]));
        let none = crate::objectives::VicCond::parse("HUMAN_CLASS_CONDITION HOSTAGES\nDESCRIPTION A\nGOAL_TYPE PRIMARY_GOAL\nHAS_REACHED_EXTRACTION_ZONE 1\nNUMBER ALL\nRESULT PARTIAL_SUCCESS\n");
        assert!(!kill_completes_pending(&none, &[State::Pending]));
    }

    /// Terrorists left whose fall would complete an objective are reported with the other problem: after a hostage never
    /// taken along (which their fall would not bring out), and ahead of an objective still to do. With none left the
    /// problems are as before
    #[test]
    fn terrorists_left_whose_fall_completes_an_objective_are_reported_beside_a_hostage_never_taken_along() {
        let hostages = [HostageEnd { npc: 1, out: false, dead: false, at: [0.0; 3], room: Some(103) }];
        let goals = vec![("VC_M01_FREE_STAFF_MEMBER".to_string(), State::Pending)];
        let a = analyse_left(&[], 400.0, &hostages, &goals, false, 1);
        let (first, also) = (a.first_problem.unwrap(), a.also.expect("the terrorists left are reported too"));
        assert_eq!((first.kind, also.kind, also.t), ("hostage_never_joined", "terrorists_left", 400.0));
        assert!(also.detail.contains("1 terrorist"), "{}", also.detail);
        // The hostage joined (or came out): the terrorists left are first, the objective beside them
        let joined = [Note::Joined { t: 40.0, npc: 1 }];
        let a = analyse_left(&joined, 400.0, &hostages, &goals, false, 1);
        assert_eq!((a.first_problem.map(|p| p.kind), a.also.map(|p| p.kind)), (Some("terrorists_left"), Some("objective_not_done")));
        let a = analyse_left(&[], 400.0, &hostages, &goals, false, 0);
        assert_eq!((a.first_problem.map(|p| p.kind), a.also), (Some("hostage_never_joined"), None));
        assert!(analyse_left(&[], 400.0, &hostages, &goals, true, 1).first_problem.is_none());
        // A team that sat earlier is still first
        let notes = [Note::Step { t: 0.0, team: 0, index: 1, name: "WaitFor", done: false }];
        assert_eq!(analyse_left(&notes, 400.0, &hostages, &goals, false, 1).first_problem.map(|p| p.kind), Some("team_sat"));
        // The reason names both
        let why = timed_out_why_also(analyse_left(&[], 400.0, &hostages, &goals, false, 1), &[]);
        assert!(why.starts_with("hostage_never_joined at 400 s") && why.contains("also terrorists_left at 400 s"), "{why}");
    }

    #[test]
    fn an_objective_still_pending_is_a_problem_only_when_not_won() {
        let goals = vec![("OBJ_A".to_string(), State::Met), ("OBJ_B".to_string(), State::Pending)];
        let a = analyse(&[], 50.0, &[], &goals, false);
        assert!(a.first_problem.is_some_and(|p| p.kind == "objective_not_done" && p.detail.contains("OBJ_B")));
        assert!(analyse(&[], 50.0, &[], &goals, true).first_problem.is_none());
    }

    #[test]
    fn the_report_is_json_with_a_record_a_mission() {
        let o = Options { difficulty: crate::mission::Difficulty::Medium, ai: Ai::Original, cheats: Default::default(), seconds: 900.0, go: GoMode::None, late_finish: false, orders: None };
        let mut row = Row::failed("Rainbow Six", "cl01", 1, "no \"file\"".into());
        row.result = "lost";
        let json = report_json(&[row], &o, "teamgod", "abc");
        assert!(json.starts_with("{\"build\":\"abc\"") && json.contains("\"won\":0,\"played\":1") && json.contains("no \\\"file\\\""), "{json}");
        assert_eq!(json.matches('{').count(), json.matches('}').count());
    }

    // The report says what each operative carried at the start, so a run can be checked
    #[test]
    fn the_report_names_each_operatives_kit() {
        let o = Options { difficulty: crate::mission::Difficulty::Medium, ai: Ai::Elite, cheats: Default::default(), seconds: 900.0, go: GoMode::None, late_finish: false, orders: None };
        let mut row = Row::failed("Rainbow Six", "tm01", 1, String::new());
        let heavy = crate::gfcm::BodyArmor { chest: crate::gfcm::Armor::Heavy, ..Default::default() };
        row.kits = vec![score::Carried { slot: 0, guns: vec!["tw_mp5a2".into(), "tw_92fs".into()], grenades: vec![("Flashbang".into(), 2)], armour: heavy }];
        let json = report_json(&[row], &o, "", "abc");
        assert!(json.contains("\"kits\":[{\"slot\":0,\"guns\":[\"tw_mp5a2\",\"tw_92fs\"],\"grenades\":[{\"name\":\"Flashbang\",\"count\":2}],\"armour\":{\"chest\":\"heavy armor\",\"abdomen\":\"light armor\",\"legs\":\"light armor\",\"head\":\"light armor\"}}]"), "{json}");
        assert_eq!(json.matches('{').count(), json.matches('}').count());
    }

    // The report counts the men's yields and collision-offs (`Sim::human_collision`), so a run shows the rule at work
    #[test]
    fn the_report_counts_yields_and_collision_offs() {
        let o = Options { difficulty: crate::mission::Difficulty::Medium, ai: Ai::Original, cheats: Default::default(), seconds: 900.0, go: GoMode::None, late_finish: false, orders: None };
        let mut row = Row::failed("Rainbow Six", "cl02", 1, String::new());
        row.people = [7, 2];
        let json = report_json(&[row], &o, "", "abc");
        assert!(json.contains("\"member_stuck\":0,\"yields\":7,\"collision_offs\":2,"), "{json}");
    }

    // A run that times out with terrorists left names them and what the dev checks say of each
    #[test]
    fn a_time_out_names_the_terrorists_left() {
        let left = vec!["n16 guard11a at (21617, 32957, 27714)\n    BODY INSIDE SOLID: 4 faces".to_string()];
        let why = timed_out_why(None, &left);
        assert!(why.starts_with("ran out of time with 1 terrorist left: n16 guard11a"), "{why}");
        assert!(why.contains("BODY INSIDE SOLID"), "{why}");
        let p = Problem { t: 70.0, kind: "team_sat", detail: "team 1 sat".into() };
        assert!(timed_out_why(Some(&p), &left).starts_with("team_sat at 70 s: team 1 sat; 1 terrorist left: n16"));
        assert_eq!(timed_out_why(None, &[]), "ran out of time with nothing stuck");
        assert_eq!(with_needs("lost".into(), &[]), "lost");
        assert_eq!(with_needs("lost".into(), &["A".into(), "B".into()]), "lost; the win still needs A, B");
    }

    // A terrorist is left as the score counts it: armed (a mind) and not dead, so one who gave up
    // is still left and an unarmed one is not (review I6)
    #[test]
    fn a_terrorist_is_left_as_the_score_counts_it() {
        use crate::sim::characters::Npc;
        let armed = || Npc { terrorist: true, mind: Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3)), ..Npc::default() };
        assert!(terrorist_left(&armed()));
        let mut dead = armed();
        dead.health.state = crate::combat::NpcState::Dead { motion: "x", start: 0.0 };
        assert!(!terrorist_left(&dead));
        assert!(!terrorist_left(&Npc { terrorist: true, ..Npc::default() }));
    }

    // The terrorists left are read only at the end: the mission's end, or the run's last ticks;
    // never before when no deadline is set (review I6, I8)
    #[test]
    fn the_terrorists_left_are_read_only_at_the_end() {
        assert!(end_sample(true, 600, 900.0));
        assert!(!end_sample(false, 600, 900.0));
        assert!(end_sample(false, 54_000 - 1, 900.0));
        assert!(!end_sample(false, u32::MAX, f32::INFINITY));
    }

    // The game's clock is a sum of many small ticks, so on a long run it reads a little short of
    // the run's length at its last tick (899.8 s on a 900 s run). The terrorists left are still
    // read then: the end is told by the ticks the watcher has seen, not by the clock
    #[test]
    fn the_terrorists_left_are_read_at_the_last_tick_whatever_the_clock_reads() {
        use crate::sim::characters::Npc;
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let me = sim.add_player([0.0, 0.0, -350.0]).unwrap();
        let mut squad = Squad::new(None);
        sim.npcs.push(Npc { terrorist: true, name: "left".into(), mind: Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3)), ..Npc::default() });
        let mut w = Watcher::new(me, GoMode::None);
        w.deadline = 1.0;
        let ticks = (w.deadline / crate::sim::TICK).round() as u32;
        for i in 1..=ticks {
            // The clock runs a fifth of the run behind the ticks played
            sim.time = i as f32 * crate::sim::TICK * 0.8;
            w.observe(&mut sim, &mut squad);
            if i + 3 <= ticks {
                assert!(w.terrorists_left.is_empty(), "read at tick {i} of {ticks}, before the end");
            }
        }
        assert_eq!(w.terrorists_left.len(), 1, "{:?}", w.terrorists_left);
        assert!(w.terrorists_left[0].starts_with("n0 left at"), "{:?}", w.terrorists_left);
    }

    #[test]
    fn the_summary_lists_what_repeated_in_each_mission() {
        let mut row = Row::failed("data", "EW03", 2, String::new());
        assert_eq!(summary(std::slice::from_ref(&row)), "0 of 1 won");
        row.repeating = vec!["door 300_door5 by terrorist n55".into(), "sound x.wav by n4".into()];
        assert_eq!(summary(&[row, Row::failed("data", "CL01", 1, String::new())]),
            "0 of 2 won\nrepeating in EW03 seed 2: door 300_door5 by terrorist n55; sound x.wav by n4");
    }

    #[test]
    fn a_run_notes_doors_and_sounds_told_over_and_over() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        sim.add_player([0.0, 0.0, 0.0]);
        let mut tally = crate::tally::Tally::default();
        let sound = crate::sim::Event::Sound { name: "x.wav".into(), at: None, gain: 1.0, by: Some(crate::sim::SoundBy::Npc(3)) };
        for _ in 0..12 {
            sim.time += 0.1;
            sim.door_notes.on = true;
            sim.door_notes.push(sim.time, 0, &crate::door::DoorState::default(), crate::sim::doornote::DoorBy::Blast(None), "open");
            listen(&mut tally, &mut sim, 0, std::slice::from_ref(&sound));
        }
        assert_eq!(repeats_of(&tally), ["door door 0 by blast", "sound x.wav by n3"]);
    }
}

