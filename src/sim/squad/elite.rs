//! The elite operatives (`rainbow_ai elite`, ours): the glue between the squad and the brain's
//! rules (`sim::brain`). Each tick it reads the game for every member, asks the rules what his
//! legs and his gun do, and turns that `Decision` into the keys he presses.
//!
//! Under `rainbow_ai original` none of this is built or read: `Squad::think` and `Squad::tick`
//! take the original's paths. The mission plan's steps, go codes, rules of engagement and speed,
//! and the player's orders, are kept: elite carries them out its own way, and the player's hold,
//! regroup and go always win.
//!
//! Each part has a switch (`Switches`) so that it can be measured alone. A part switched off
//! (and, for now, every part, as none is built yet) plays close to the original bot's way, with
//! three differences: no rear guard backing up toward the man ahead, a step aside from a friend
//! in the line of fire made at a walk toward a point beside him rather than by holding a side
//! key, and a leader whose team's speed has him crouch stands up to fight.

mod act;
mod aim;
mod cover;
mod engage;
mod entry;
mod moving;
mod muzzle;
mod react;
mod sense;
mod shooter;
mod teamwork;

use super::{Squad, Thought};
pub(super) use entry::DoorWay;
use crate::net::bot::Bot;
use crate::sim::brain::hash01;
use crate::sim::brain::skill::{EliteSkill, Stats, gunner_skill, skill_of};
use crate::sim::brain::utility::{self, Behaviour, Held};
use crate::sim::characters::Gait;
use crate::sim::tactical::route::Work;
use crate::sim::tactical::sightings::Known;
use crate::sim::{Event, Input, Sim};
use crate::telemetry::AiEvent;

type V3 = [f32; 3];

/// The settings of a game played alone that shape its team (`Squad::take_settings`): who drives
/// it and with which elite parts, whether it builds the tactical maps, and our team additions
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TeamSettings {
    pub ai: RainbowAi,
    pub switches: Switches,
    /// `tactical_maps` (on whenever the elite drives)
    pub tactical_maps: bool,
    /// `team_wait_arcs`
    pub wait_arcs: bool,
    /// `snipe_anywhere`
    pub snipe_anywhere: bool,
    /// `team_search_hint`
    pub search_hint: bool,
    /// `team_search_known`
    pub search_known: bool,
}

impl TeamSettings {
    /// The settings as a game starts them, the team driven by `ai` with `switches`' parts
    pub fn starting(ai: RainbowAi, switches: Switches) -> TeamSettings {
        TeamSettings { ai, switches, tactical_maps: ai == RainbowAi::Elite, wait_arcs: false, snipe_anywhere: false, search_hint: true, search_known: true }
    }
}

/// Who drives the player's teammates: the original bot, or the elite operatives
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RainbowAi {
    #[default]
    Original,
    Elite,
}

/// The setting's values, as `RainbowAi::of` takes them
pub const RAINBOW_AI_NAMES: [&str; 2] = ["original", "elite"];

impl RainbowAi {
    /// The setting's value by its name, `original` or `elite`
    pub fn of(name: &str) -> Option<RainbowAi> {
        match name.trim().to_ascii_lowercase().as_str() {
            "original" => Some(RainbowAi::Original),
            "elite" => Some(RainbowAi::Elite),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            RainbowAi::Original => "original",
            RainbowAi::Elite => "elite",
        }
    }
}

/// Which parts of the elite brain are on. A part switched off plays close to the original bot's
/// way (the module's notes say where it differs), so that the scorer can measure what each part
/// is worth alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches {
    /// Sight by the terrorists' own rules
    pub sight: bool,
    /// Hearing of shots and sounds by how far they carry
    pub hearing: bool,
    /// The most dangerous terrorist first
    pub targets: bool,
    /// Firing when a shot can hit
    pub fire: bool,
    /// Watching doorways and corners on the move
    pub watch: bool,
    /// Reacting to unseen fire and to grenades
    pub react: bool,
    /// Taking cover
    pub cover: bool,
    /// Reloading in cover
    pub reload: bool,
    /// Covering a downed or crossing teammate
    pub mate: bool,
    /// Never crossing a teammate's line of fire
    pub lanes: bool,
    /// The team's roles
    pub roles: bool,
    /// The team's own room entries
    pub entries: bool,
    /// The answer to a shooter no one sees: keep looking where the shots come from, crouch, fire
    /// short bursts there, and one member closes to see him
    pub shooter: bool,
    /// No flash stuns an operative (left out, the original's rule holds: a strong flash stuns
    /// for a second)
    pub stun: bool,
    /// No friendly fire from the team's bullets and blasts, and no holding fire for a friend in
    /// the line (he steps aside as before, and fires while he does); a hostage still holds him
    pub friends: bool,
    /// An engaged member never stops to fire: he fires on the move, on to his goal or to the
    /// side across the threat's line, and the stop of the leash and of the fire choice go (a man
    /// the plan or an order holds at a post stays; so does one in cover)
    pub push: bool,
    /// The Rainbow side (the player and his teammates) handles guns as the `modern` handling
    /// does, whatever the `handling` setting says (the sim's `modern_handling`; read where the
    /// game's rules are made, not by the squad)
    pub handling: bool,
    /// After an elite room entry the team holds until every live man in the room has made his
    /// clear call (or the classic limit has passed), then the room is cleared and it goes on
    pub clearwait: bool,
    /// Whether what the player sees and hears goes into the team's record, as a teammate's call
    /// (the `elite_player_senses` setting). It is a setting, not a part to measure, so `parse`
    /// leaves it alone.
    pub player_senses: bool,
}

impl Switches {
    /// Every part on
    pub const ALL: Switches = Switches {
        sight: true, hearing: true, targets: true, fire: true, watch: true, react: true, cover: true, reload: true, mate: true, lanes: true, roles: true,
        entries: true, shooter: true, stun: true, friends: true, push: true, handling: true, clearwait: true, player_senses: true,
    };

    /// The parts' names, as `parse` takes them
    pub const NAMES: [&'static str; 18] = ["sight", "hearing", "targets", "fire", "watch", "react", "cover", "reload", "mate", "lanes", "roles", "entries", "shooter", "stun", "friends", "push", "handling", "clearwait"];

    /// Every part on but those named in `list` (separated by commas or spaces), which are off.
    /// `player_senses` is as `ALL` has it.
    pub fn parse(list: &str) -> Result<Switches, String> {
        let mut s = Switches::ALL;
        for name in list.split([',', ' ', '\t']).map(str::trim).filter(|n| !n.is_empty()) {
            let part = match name.to_ascii_lowercase().as_str() {
                "sight" => &mut s.sight,
                "hearing" => &mut s.hearing,
                "targets" => &mut s.targets,
                "fire" => &mut s.fire,
                "watch" => &mut s.watch,
                "react" => &mut s.react,
                "cover" => &mut s.cover,
                "reload" => &mut s.reload,
                "mate" => &mut s.mate,
                "lanes" => &mut s.lanes,
                "roles" => &mut s.roles,
                "entries" => &mut s.entries,
                "shooter" => &mut s.shooter,
                "stun" => &mut s.stun,
                "friends" => &mut s.friends,
                "push" => &mut s.push,
                "handling" => &mut s.handling,
                "clearwait" => &mut s.clearwait,
                _ => return Err(format!("no elite part is called {name:?}; the parts are {}", Switches::NAMES.join(", "))),
            };
            *part = false;
        }
        Ok(s)
    }
}

impl Default for Switches {
    /// Every part on; the player's senses off, as the setting starts
    fn default() -> Switches {
        Switches { player_senses: false, ..Switches::ALL }
    }
}

/// Ours: an elite member looks round every this many ticks, each on a tick of his own by his
/// slot. Every 2 ticks is 33 ms, below the quickest reaction an elite operative has.
pub const ELITE_SCAN_EVERY: u64 = 2;

/// Ours: the route planner's work a tick under elite: the searches' expansions as the planner
/// has them, and half its body checks, which keeps the slowest tick on the largest maps under
/// a millisecond. Nothing waits on the planner, so a slower answer costs no walking.
pub const ELITE_WORK: Work = Work { expansions: 320, body_checks: 80 };

/// Salts for the brain's draws, one for each kind, mixed with the run's seed
const SALT_GUNNER: u64 = 0x6775_6e6e_6572;

/// What a member does with a door this tick: the team's own entries ask for these
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DoorAct {
    /// Press use on it
    Use(usize),
    /// Set it moving to an opening (0 shut, 1 open)
    Aim(usize, f32),
}

/// What a member's brain decided for a tick: where his legs take him and how, where he looks,
/// and what his gun does
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Decision {
    /// The behaviour his legs are in
    pub legs: Behaviour,
    /// Where he goes, if anywhere
    pub goal: Option<V3>,
    /// Whether the move is a short one: straight there, with no route searched
    pub short: bool,
    pub gait: Gait,
    /// Where he looks when no target and no route says
    pub look: Option<V3>,
    /// The terrorist he fights (an index into `Sim::npcs`) and the point he aims at
    pub target: Option<(usize, V3)>,
    pub fire: bool,
    /// The fire mode he wants his gun in
    pub mode: Option<crate::weapon::Mode>,
    /// Whether he stays where he is
    pub stop: bool,
    pub crouch: bool,
    /// Leaning: -1 left, 0 not, 1 right
    pub peek: i8,
    pub door: Option<DoorAct>,
    pub reload: bool,
    /// Whether he presses the key that brings out his gun
    pub gun: bool,
    /// Whether the step he takes is made with the gun kept on `look`, the legs walking under it
    /// (a step aside from a friend, which an elite member fires through)
    pub strafe: bool,
}

impl Default for Decision {
    fn default() -> Decision {
        Decision {
            legs: Behaviour::Follow, goal: None, short: false, gait: Gait::Run, look: None, target: None, fire: false, mode: None, stop: true, crouch: false,
            peek: 0, door: None, reload: false, gun: false, strafe: false,
        }
    }
}

/// An elite member's mind
pub struct MemberMind {
    pub slot: usize,
    pub skill: EliteSkill,
    /// The behaviour his legs hold, and since when
    pub held: Option<Held>,
    /// What turns his gun and presses his trigger
    gunner: Bot,
    /// What each part keeps for him between ticks
    sense: sense::SenseState,
    engage: engage::EngageState,
    moving: moving::MoveState,
    react: react::ReactState,
    cover: cover::CoverState,
    shooter: shooter::ShooterState,
}

/// The team's mind: its roles and its entry planner (empty until they are built)
#[allow(dead_code)]
#[derive(Default)]
pub struct TeamMind {
    work: teamwork::TeamworkState,
    entry: entry::EntryState,
    /// The point man's way, the places the file watches and the rooms it has looked into
    moving: moving::TeamMoves,
}

/// The elite brain's state for one team, built when the team turns elite
pub struct EliteState {
    /// One for each member, in the squad's order
    minds: Vec<MemberMind>,
    #[allow(dead_code)]
    team: TeamMind,
    /// The squad's tick it was built at
    built_at: u64,
    /// The player's slot this tick
    human: usize,
    /// Members to be put somewhere else, and doors aimed, this tick
    moves: Vec<(usize, V3)>,
    door_aims: Vec<(usize, usize, f32)>,
    /// Where each terrorist is aimed at (`aim`)
    marks: aim::Marks,
}

impl EliteState {
    fn new(built_at: u64) -> EliteState {
        EliteState { minds: Vec::new(), team: TeamMind::default(), built_at, human: usize::MAX, moves: Vec::new(), door_aims: Vec::new(), marks: Default::default() }
    }

    /// Every member's mind, in the squad's order
    pub fn minds(&self) -> &[MemberMind] {
        &self.minds
    }

    /// Whether a living member answers a shooter he does not see (`shooter`): he keeps where the
    /// shots come from
    pub(in crate::sim::squad) fn answering_unseen(&self, sim: &Sim) -> bool {
        self.minds.iter().any(|m| super::alive(sim, m.slot) && m.shooter.origin().is_some())
    }

    /// The squad's tick the state was built at
    pub fn built_at(&self) -> u64 {
        self.built_at
    }
}

impl MemberMind {
    fn new(slot: usize, stats: &Stats, seed: u64, sim: &Sim, facing: (f32, f32)) -> MemberMind {
        let skill = skill_of(stats);
        // The gunner keeps dice of its own; they are seeded from the brain's draw
        let dice = (jitter(seed, slot, 0, SALT_GUNNER) * (1u32 << 24) as f32) as u64;
        let mut gunner = Bot::gunner(gunner_skill(&skill, sim.sight, super::FIELD), dice);
        gunner.face_now(facing.0, facing.1);
        MemberMind {
            slot, skill, held: None, gunner, sense: Default::default(), engage: Default::default(), moving: Default::default(), react: Default::default(),
            cover: Default::default(), shooter: Default::default(),
        }
    }

    /// Where his gun faces (degrees of yaw and pitch)
    pub fn facing(&self) -> (f32, f32) {
        self.gunner.facing()
    }
}

/// How much further than its view's range an elite operative at `slot` sees as he stands and moves
/// now (crouched, running): for what judges from outside the squad what he could see (the scorer)
pub fn elite_sight_factor(sim: &Sim, slot: usize) -> f32 {
    sense::viewer_factor(sim, slot)
}

/// A draw of the brain's for member `slot` at `tick`, of the kind `salt`, in this run of seed `seed`
pub(super) fn jitter(seed: u64, slot: usize, tick: u64, salt: u64) -> f32 {
    hash01(slot as u64, tick, salt ^ seed)
}

/// What the team's record holds that member `member` (a slot) may know at `now`: empty with no
/// record. A caller reads `firsthand` and `age`, never that a contact is there alone. The parts
/// that use the record (targets, watching, cover) are still to come.
#[allow(dead_code)]
pub(super) fn known_threats(sq: &Squad, member: usize, now: f32) -> Vec<Known> {
    sq.sightings.as_ref().map_or_else(Vec::new, |s| s.known(member, now))
}

/// The room step's hook at a shut door (the Open stage of a grenade into a room): what the
/// original's step does this tick (see `entry::open`)
#[allow(clippy::too_many_arguments)]
pub(super) fn entry(sq: &mut Squad, sim: &Sim, d: &crate::sim::tactical::doorway::Doorway, doors: &[usize], opener: usize, thrower: usize, kind: crate::plan::Grenade) -> DoorWay {
    entry::open(sq, sim, d, doors, opener, thrower, kind)
}

/// Set a door moving to an opening for `slot` (`Sim::set_door_aim`): only the door the member
/// looked at on the last tick, in reach, and only while the sim's doors are free (`frees_doors`).
/// One refused is left as it is.
pub(super) fn aim_door(sim: &mut Sim, slot: usize, door: usize, amount: f32) {
    sim.set_door_aim(slot, door, amount);
}

impl Squad {
    /// Whether the sim's doors are free to stop part open for this team: under elite, whose
    /// members aim doors (`aim_door`). A frame carries it into the sim's rules.
    pub fn frees_doors(&self) -> bool {
        self.ai == RainbowAi::Elite
    }

    /// The living men the elite AI drives, in every team: none while another bot drives. The man
    /// the player plays is not one, unless the player only watches (then the man watched is).
    pub fn elite_men(&self, sim: &Sim, human: usize) -> Vec<usize> {
        if self.ai != RainbowAi::Elite {
            return Vec::new();
        }
        let mut slots: Vec<usize> = self.members.iter().map(|m| m.slot).chain(self.others.iter().flat_map(|t| t.members.iter().map(|m| m.slot))).collect();
        slots.retain(|&s| super::alive(sim, s) && (self.observing || s != human));
        slots.sort_unstable();
        slots.dedup();
        slots
    }

    /// Gives the team (and every other team) the settings `s`, the run's `seed` for the elite
    /// brain's draws. The game calls it every frame, and `rrlab campaign` once at the start; the
    /// same settings again change nothing.
    pub fn take_settings(&mut self, s: &TeamSettings, seed: u64) {
        self.set_switches(s.switches);
        self.set_ai(s.ai, seed);
        self.tactical_on = s.tactical_maps;
        self.set_wait_arcs(s.wait_arcs);
        self.set_snipe_anywhere(s.snipe_anywhere);
        self.set_search_hint(s.search_hint);
        self.set_search_known(s.search_known);
    }

    /// The settings the team has now (`take_settings`)
    pub fn team_settings(&self) -> TeamSettings {
        TeamSettings { ai: self.ai, switches: self.switches, tactical_maps: self.tactical_on, wait_arcs: self.wait_arcs, snipe_anywhere: self.snipe_anywhere, search_hint: self.search_hint, search_known: self.search_known }
    }

    /// Turn the team (and every other team) to `ai`, with the run's `seed` for the brain's draws.
    /// Called every frame: the elite state is built only when the team turns elite, and dropped
    /// when it turns back, so the same value again changes nothing.
    pub fn set_ai(&mut self, ai: RainbowAi, seed: u64) {
        if self.ai != ai || (ai == RainbowAi::Elite) != self.elite.is_some() {
            self.ai = ai;
            self.seed = seed;
            self.elite = (ai == RainbowAi::Elite).then(|| EliteState::new(self.ticks));
            self.planner.per_tick = if ai == RainbowAi::Elite { ELITE_WORK } else { crate::sim::tactical::planner::WORK_PER_TICK };
        }
        for t in &mut self.others {
            t.set_ai(ai, seed);
        }
    }

    /// Whether a waiting teammate faces the arcs of its rank (`team_wait_arcs`), for this team and
    /// every other
    pub fn set_wait_arcs(&mut self, on: bool) {
        self.wait_arcs = on;
        for t in &mut self.others {
            t.set_wait_arcs(on);
        }
    }

    /// Whether a Snipe order needs no point to aim at (`snipe_anywhere`), for this team and every other
    pub fn set_snipe_anywhere(&mut self, on: bool) {
        self.snipe_anywhere = on;
        for t in &mut self.others {
            t.set_snipe_anywhere(on);
        }
    }

    /// Whether a searching team is given rough areas to clear first (`team_search_hint`), for this
    /// team and every other
    pub fn set_search_hint(&mut self, on: bool) {
        self.search_hint = on;
        for t in &mut self.others {
            t.set_search_hint(on);
        }
    }

    /// Whether a searching team knows where the last two terrorists are (`team_search_known`), for
    /// this team and every other
    pub fn set_search_known(&mut self, on: bool) {
        self.search_known = on;
        for t in &mut self.others {
            t.set_search_known(on);
        }
    }

    /// Set which parts of the elite brain are on, for this team and every other
    pub fn set_switches(&mut self, switches: Switches) {
        self.switches = switches;
        for t in &mut self.others {
            t.set_switches(switches);
        }
    }

    /// The roster's stats of the operative at `slot`, which his elite skill comes from (50 each
    /// when none are set)
    pub fn set_stats(&mut self, slot: usize, stats: Stats) {
        match self.stats.iter_mut().find(|(s, _)| *s == slot) {
            Some(e) => e.1 = stats,
            None => self.stats.push((slot, stats)),
        }
        for t in &mut self.others {
            t.set_stats(slot, stats);
        }
    }

    fn stats_of(&self, slot: usize) -> Stats {
        self.stats.iter().find(|(s, _)| *s == slot).map_or_else(Stats::default, |(_, s)| *s)
    }

    /// A mind for every member, in the squad's order: kept for those who had one, new for one
    /// who joined (a player who left the body he had, after a takeover), gone for one who left
    fn sync_minds(&mut self, sim: &Sim) {
        let seed = self.seed;
        let made: Vec<(usize, Stats, (f32, f32))> = self.members.iter().map(|m| (m.slot, self.stats_of(m.slot), m.gunner.facing())).collect();
        let Some(st) = self.elite.as_mut() else { return };
        let mut old = std::mem::take(&mut st.minds);
        for (slot, stats, facing) in made {
            match old.iter().position(|m| m.slot == slot) {
                Some(i) => st.minds.push(old.swap_remove(i)),
                None => st.minds.push(MemberMind::new(slot, &stats, seed, sim, facing)),
            }
        }
    }

    /// The elite brain's tick for this team: sense, the team's roles and entry planner, then for
    /// each member the behaviours' scores, the held choice, that behaviour's decision, the gun
    /// over it, the guards, and the keys
    pub(super) fn think_elite(&mut self, sim: &Sim, human: usize) -> Thought {
        let now = sim.time;
        let mut thought = Thought { inputs: vec![Input::default(); sim.players.len()], moves: Vec::new(), door_aims: Vec::new() };
        if self.elite.is_none() {
            self.elite = Some(EliteState::new(self.ticks));
        }
        self.sync_minds(sim);
        let up: Vec<usize> = (0..self.members.len()).filter(|&k| super::alive(sim, self.members[k].slot)).collect();
        {
            let st = self.elite.as_mut().expect("the elite state");
            st.human = human;
            for (k, m) in self.members.iter_mut().enumerate() {
                if !up.contains(&k) {
                    m.doing = super::Doing::Down;
                } else {
                    st.minds[k].gunner.advance();
                }
            }
        }
        let seen = sense::sense(self, sim, human);
        if self.switches.roles {
            teamwork::roles(self, sim);
        }
        if self.switches.entries {
            entry::step(self, sim);
        }
        // The legs: each behaviour scores itself, and the held choice is kept or changed
        let mut decisions = vec![Decision::default(); self.members.len()];
        for &k in &up {
            let mut scores: Vec<(Behaviour, f32)> = Vec::new();
            if self.switches.react {
                scores.extend(react::score(self, sim, k));
            }
            if self.switches.cover {
                scores.extend(cover::score(self, sim, k));
            }
            if self.switches.mate {
                scores.extend(teamwork::score(self, sim, k));
            }
            let slot = self.members[k].slot;
            let st = self.elite.as_mut().expect("the elite state");
            let mind = &mut st.minds[k];
            let held = utility::choose(&scores, mind.held, now);
            if mind.held.is_some_and(|h| h.what != held.what) {
                self.events.push(AiEvent::Behaviour { t: now, slot, what: held.what.name() });
            }
            mind.held = Some(held);
            decisions[k].legs = held.what;
        }
        moving::follow(self, sim, human, &mut decisions);
        if self.switches.entries {
            entry::apply(self, sim, &mut decisions);
        }
        engage::engage(self, sim, &seen, &mut decisions);
        if self.switches.cover || self.switches.reload {
            cover::apply(self, sim, &mut decisions);
        }
        if self.switches.react {
            react::apply(self, sim, &mut decisions);
        }
        if self.switches.entries {
            entry::door_work(self, sim, &mut decisions);
        }
        if self.switches.shooter {
            shooter::apply(self, sim, &mut decisions);
        }
        if self.switches.lanes {
            teamwork::guard(self, sim, &mut decisions);
        }
        for &k in &up {
            let input = act::act(self, sim, k, &decisions[k]);
            thought.inputs[self.members[k].slot] = input;
        }
        let st = self.elite.as_mut().expect("the elite state");
        thought.moves.append(&mut st.moves);
        thought.door_aims.append(&mut st.door_aims);
        thought
    }

    /// After the game's tick: what the members heard of this tick's shots and sounds, and where the
    /// shots of a shooter they may not see came from
    pub(super) fn elite_after_tick(&mut self, sim: &Sim, human: usize, events: &[Event]) {
        sense::hear(self, sim, human, events);
        if self.switches.shooter {
            shooter::note(self, sim, events);
        }
    }

    /// The elite brain's state, for the debug view: none under the original
    pub fn elite_view(&self) -> Option<&EliteState> {
        self.elite.as_ref()
    }

    /// Whether an elite team holds at a door for the player's go (its status says HOLDING)
    pub(super) fn entry_holds(&self) -> bool {
        self.elite.as_ref().is_some_and(|st| st.team.entry.holding())
    }

    /// Whether an elite team's entry holds the team for the clear calls: its plan waits too
    pub(super) fn entry_clear_wait(&self) -> bool {
        self.elite.as_ref().is_some_and(|st| st.team.entry.clear_wait)
    }

    /// A test's way to have the entry hold the team for the clear calls
    #[cfg(test)]
    pub(super) fn set_clear_wait(&mut self, on: bool) {
        if let Some(st) = self.elite.as_mut() {
            st.team.entry.clear_wait = on;
        }
    }

    /// Ends an elite team's entry under way (an order of the player's does)
    pub(super) fn end_entry(&mut self) {
        if let Some(st) = self.elite.as_mut() {
            st.team.entry.running = None;
        }
    }
}

#[cfg(test)]
mod tests;
