//! The rules of a single-player mission: the victory and failure conditions the mission's file
//! names (see `objectives`) watching the level, and the hostages, who follow an operative, are
//! told to stay, and are rescued when they reach the extraction zone.
//!
//! The sim keeps one `MissionRules` while a mission is played alone (`Sim::rules`), and each tick
//! it counts the terrorists and hostages down, moves the hostages that follow, and lets the
//! conditions say how the mission stands. What the original does is read from its data where it
//! says; where it does not (how near a hostage must be for an operative to take them along, how
//! they keep up) the numbers here are ours and named so.

use std::collections::HashSet;

use crate::mission::{Kind, Stance, Zone};
use crate::sim::characters::Gait;
use crate::sim::dist3;
use crate::sim::squad::follow;
use crate::objectives::{Facts, Outcome, State, Tracker, VicCond};

use super::terrorist::{RUN_SPEED, TURN_RATE, WALK_SPEED, kneels, turn_toward};
use super::{Event, Sim};

type V3 = [f32; 3];

/// How near an operative must come to a hostage for them to follow (ours)
pub const PICKUP: f32 = 150.0;
/// The same when the operative's team is escorting (its ROE), who go to hostages that are further
pub const ESCORT_PICKUP: f32 = 450.0;
/// How near a use press must be to a hostage to reach them
pub const USE_REACH: f32 = 200.0;
/// How near a following hostage stops to an operative in recordings older than version 85
pub const FOLLOW_GAP: f32 = 130.0;
/// How near, along the floor, every follower of the original stands to the one it follows, and how
/// far above or below it still counts as near (from recording version 85)
pub const FOLLOW_CLOSE: f32 = 120.0;
pub const FOLLOW_HEIGHT: f32 = 180.0;
/// The same when the operative is in the extraction zone: they come in to them
pub const ZONE_GAP: f32 = 50.0;
/// Further from the operative than this, a hostage hurries
/// A hostage who stands by his man looks round, each time after a draw from this range of seconds
const LOOK_EVERY: (f32, f32) = (10.0, 40.0);
/// How long after he joins an operative's team every terrorist may shoot at a hostage
const ESCORTED_FAIR: f32 = 2.0;
/// The follow level of a team on Escort
const ESCORT_LEVEL: u8 = 1;
const HURRY_BEYOND: f32 = 500.0;
/// How far the nearest operative can be for a hostage to look for another when theirs falls
const LOSE_HEART: f32 = 900.0;
/// How far off a hostage that cannot get on from where it stands looks for a clear spot to go on from
/// (`Sim::hostage_backs_out`): three places of the walking grid
const BACK_OUT: f32 = 120.0;
/// Seconds between a following hostage's looks for a way to their operative
const REPATH: f32 = 0.5;
/// How far the operative must have gone from where the way ends for a new way to be looked for
const MOVED: f32 = 150.0;
/// How far a hostage's way is let go off the floor they stand on
const STEP: f32 = 61.0;
/// How near the next point of a way a hostage must be for it to be reached
const ARRIVE: f32 = 30.0;

/// What a character of the mission is to the rules
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Terrorist,
    Hostage,
    /// Scenery: one the mission's plan has take its own life (`KillSelf`), an executed hostage
    /// lying dead from the start. It is neither a terrorist to kill nor a hostage to lose.
    Corpse,
}

/// What a hostage is doing about the operatives
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Care {
    /// Where they were found
    Waiting,
    /// Going with the operative (a player slot) who has them
    Following(usize),
    /// Taken into the team of a terrorist (the character's number) by his `EscortHostage` step: goes with him
    Taken(usize),
    /// Told to stay where they are
    Staying,
    /// At the extraction zone: rescued
    Out,
}

#[derive(Clone, Debug)]
pub struct Hostage {
    /// Which of the sim's characters
    pub npc: usize,
    pub care: Care,
    path: Vec<(V3, Option<u32>)>,
    /// Where the operative was when the way was looked for
    goal: V3,
    repath_at: f32,
    /// Since when its steps have got it no nearer where it is going
    blocked_since: Option<f32>,
    /// It stopped, its way blocked, until the operative moves on
    stopped: bool,
    /// Since when it has been at an end of its ladder with no room to get off, and the way it climbs back once it has given
    /// that end up (1 up, -1 down), until it is off
    no_room_since: Option<f32>,
    turned_back: Option<i32>,
    /// Its two stuck anchors (`STUCK_ANCHORS`): the point each was set at and how long it has been near it while walking
    /// (`Sim::area_floors`)
    anchors: [(V3, f32); 2],
    /// It is stuck: it stands and asks for a new way, at most once in `REPATH`, until one is found that is not the way it
    /// was last stuck on (`Sim::area_floors`)
    stuck: bool,
    /// When it next asks for a way while stuck
    stuck_ask: f32,
    /// The way it was given the last time it was stuck: given the same way again it stands
    stuck_way: Option<Vec<(V3, Option<u32>)>>,
    /// Where it was given the same way again, and how many spots near there it has been told to back out to
    /// (`Sim::hostage_backs_out`)
    backs: (V3, usize),
    /// It pressed on with a step this tick (`walk_hostage`), moved or not: what its stuck anchors count
    pressed: bool,
    /// Its fright at shots (`Sim::hostage_fright`)
    pub fright: super::hostage::Fright,
    /// A line of its own it will say (a cue of `original_ai::HOSTAGE_CUES`) at this time
    voice_due: Option<(f32, usize)>,
    /// The Escort team it went with (its plan number), the men in front of it in that team's file when it joined (it stays
    /// behind the last of them still up: a man's fall takes him out of the file and nothing else), in what order it joined,
    /// and who it went with (`escort_sight`)
    team: Option<u32>,
    ahead: Vec<usize>,
    order: u32,
    rescuer: Option<usize>,
    /// Where the one in front of it in the file stands this tick
    lead: Option<V3>,
    /// Whether the one in front of it in the file is on a ladder
    lead_climbs: bool,
    /// Who is in front of it in the file: another's place is not his (`trail`)
    front: Option<Place>,
    /// Back in his own team with nobody left to follow: the one cover step he has (`Sim::hostage_returns`)
    takes_cover: Option<super::hostage::Panic>,
    /// Where the man it follows was when it last saw him off a ladder (`Sim::follow_floor`)
    trail: Option<V3>,
    /// Its way is none of the grid's: it walks straight at where it is going
    blind: bool,
    /// Its follow step (`Sim::escort_follow`)
    fol: super::squad::follow::State,
    /// The one in front of it in the file is the file's first man
    first: bool,
    /// When it first joined an operative's team
    escorted_since: Option<f32>,
    /// When it next looks round
    look_at: Option<f32>,
    /// Being stuck gave it a way round: it goes by its own ways till it has closed up, not by the follow step
    detour: bool,
    /// The climb onto a ledge it is in (`Sim::hostages_climb`)
    climb: Option<crate::ledge::Ledge>,
    /// For the event log only: where the man it follows is, and whether this tick it has him to go after (not beside him,
    /// not told to wait)
    log_man: Option<V3>,
    log_wants: bool,
    /// For the event log only: where it last moved from and when, and whether that stop has been told
    log_still: Option<(V3, f32)>,
    log_told: bool,
    /// For the event log only: the first point of the last way looked for, none where none was found
    log_way: Option<V3>,
}

impl Hostage {
    /// Puts him in operative team `number`'s file (for the tests)
    #[cfg(test)]
    pub(crate) fn joins_team(&mut self, number: u32) {
        self.team = Some(number);
    }

    /// Put in another's care: the way to them, the place it was looked for, the latch of a way that is blocked and the stop it
    /// brought are all forgotten, so that none of the old owner's follow state carries over
    pub fn set_care(&mut self, care: Care) {
        self.care = care;
        self.reset_follow();
        if !matches!(care, Care::Following(_)) {
            (self.team, self.rescuer) = (None, None);
            self.ahead.clear();
        }
    }

    fn reset_follow(&mut self) {
        self.path.clear();
        self.goal = [0.0; 3];
        self.repath_at = 0.0;
        self.blocked_since = None;
        self.stopped = false;
        self.anchors = [([0.0; 3], 0.0); 2];
        self.stuck = false;
        self.stuck_ask = 0.0;
        self.stuck_way = None;
        self.backs = ([0.0; 3], 0);
        self.pressed = false;
        self.lead = None;
        self.lead_climbs = false;
        self.trail = None;
        self.front = None;
        self.blind = false;
        self.fol = Default::default();
        self.detour = false;
    }
}

/// An operative team as the hostages see it, kept by the caller that holds the teams (`Sim::escort_teams`)
#[derive(Clone, Debug, PartialEq)]
pub struct EscortTeam {
    /// The plan's number for the team
    pub number: u32,
    /// Whether the team is on the Escort rule
    pub escort: bool,
    /// Its men by slot, in file: the one in front first
    pub members: Vec<usize>,
}

/// One place in an escort team's file
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Man(usize),
    Hostage(usize),
}

/// The rules in force
#[derive(Clone)]
pub struct MissionRules {
    pub kind: Kind,
    pub tracker: Tracker,
    /// What each of the sim's characters is, by index
    pub roles: Vec<Role>,
    pub hostages: Vec<Hostage>,
    pub extraction: Option<Zone>,
    /// How near an operative takes a hostage along (`PICKUP`, or `ESCORT_PICKUP` while escorting)
    pub pickup: f32,
    /// Whether hostages follow of their own accord when an operative comes near. Off, only a use press does.
    pub auto_follow: bool,
    /// When each rescuer (by slot) last said a come line to a hostage
    last_come: Vec<(usize, f32)>,
    /// How many hostages have joined a team: the order they did
    joined: u32,
    /// When the mission ended, in sim time
    pub ended: Option<f32>,
    /// Facts as of the last tick, for the status
    pub(in crate::sim) facts: Facts,
}

impl MissionRules {
    pub fn new(kind: Kind, conditions: VicCond, roles: Vec<Role>, extraction: Option<Zone>) -> MissionRules {
        let hostages = roles.iter().enumerate().filter(|(_, r)| **r == Role::Hostage)
            .map(|(npc, _)| Hostage { npc, care: Care::Waiting, path: Vec::new(), goal: [0.0; 3], repath_at: 0.0, blocked_since: None, stopped: false, no_room_since: None, turned_back: None, anchors: [([0.0; 3], 0.0); 2], stuck: false, stuck_ask: 0.0, stuck_way: None, backs: ([0.0; 3], 0), pressed: false, fright: Default::default(), voice_due: None, team: None, ahead: Vec::new(), order: 0, rescuer: None, lead: None, lead_climbs: false, front: None, takes_cover: None, trail: None, blind: false, fol: Default::default(), first: false, escorted_since: None, look_at: None, detour: false, climb: None, log_man: None, log_wants: false, log_still: None, log_told: false, log_way: None })
            .collect();
        MissionRules { kind, tracker: Tracker::new(conditions), roles, hostages, extraction, pickup: PICKUP, auto_follow: true, last_come: Vec::new(), joined: 0, ended: None, facts: Facts::default() }
    }
}

/// The one a hostage walks behind (`Sim::hostage_front`)
#[derive(Clone, Copy)]
struct Front {
    id: usize,
    man: follow::Man,
    crouched: bool,
    climbs: bool,
    /// The side he keeps behind his own man in front, 0 for the file's first
    side: u8,
    hostage: bool,
}

/// How a mission stands, for what is drawn
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub outcome: Outcome,
    /// Seconds played, stopped when the mission ended
    pub secs: u32,
    pub terrorists_left: usize,
    pub terrorists_total: usize,
    pub hostages_total: u32,
    pub hostages_out: u32,
    pub hostages_dead: u32,
    /// The string table's id of the objective to show now
    pub objective: Option<String>,
    /// Each objective's id, with whether it is met, failed or still to do
    pub goals: Vec<(String, State)>,
    /// What the failure that ended the mission says (a string table id), when it says
    pub failure: Option<String>,
}

fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

impl Sim {
    /// The mission's rules take effect from now
    pub fn start_rules(&mut self, rules: MissionRules) {
        self.rules_start = Some(Box::new(rules.clone()));
        self.rules = Some(Box::new(rules));
    }

    /// Something was done to the mission's object of this name (a bomb disarmed, a phone bugged,
    /// a panel planted on): the conditions that look for it come about. For the gadgets to call.
    pub fn objective_event(&mut self, name: &str) {
        let now = self.time;
        if let Some(r) = self.rules.as_mut() {
            r.tracker.verdicts = self.mission_verdicts;
            r.tracker.object_event(name, now);
        }
    }

    /// Whether the player's team is escorting (its ROE): hostages are taken along from further
    pub fn set_escorting(&mut self, on: bool) {
        if let Some(r) = self.rules.as_mut() {
            r.pickup = if on { ESCORT_PICKUP } else { PICKUP };
        }
    }

    /// The hostages (by character) operative team `team`, whose men are `members`, holds: each
    /// standing that follows one of its men or goes in its escort file
    pub fn hostages_held(&self, team: u32, members: &[usize]) -> Vec<usize> {
        let Some(r) = self.rules.as_ref() else { return Vec::new() };
        r.hostages.iter().filter(|h| match h.care {
            Care::Following(s) => members.contains(&s) || h.team == Some(team),
            _ => false,
        }).map(|h| h.npc).filter(|&n| !self.npcs[n].health.is_dead()).collect()
    }

    /// The living hostages that follow one of `members` (or `team`'s own), each with the operative he follows
    pub fn hostages_following(&self, team: u32, members: &[usize]) -> Vec<(usize, Option<usize>)> {
        let Some(r) = self.rules.as_ref() else { return Vec::new() };
        r.hostages.iter().filter_map(|h| match h.care {
            Care::Following(s) if members.contains(&s) || h.team == Some(team) => Some((h.npc, members.contains(&s).then_some(s))),
            _ => None,
        }).filter(|&(n, _)| !self.npcs[n].health.is_dead()).collect()
    }

    /// Where the one stands that hostage `npc`, in a team's file, walks behind (a man of the team or another hostage)
    pub(crate) fn hostage_lead(&self, npc: usize) -> Option<V3> {
        self.rules.as_ref()?.hostages.iter().find(|h| h.npc == npc)?.lead
    }

    /// Two hostages, the first two characters, following `man`, each behind the place given for it (for the tests)
    #[cfg(test)]
    pub(crate) fn escort_two(&mut self, man: usize, leads: [V3; 2]) {
        let roles = vec![Role::Hostage; 2];
        let mut rules = MissionRules::new(Kind::HostageRescue, VicCond::parse(""), roles, None);
        for (h, lead) in rules.hostages.iter_mut().zip(leads) {
            (h.care, h.lead) = (Care::Following(man), Some(lead));
        }
        self.rules = Some(Box::new(rules));
    }

    /// Tells a hostage (by character) to follow an operative, or to stay. A hostage already out is left.
    pub fn tell_hostage(&mut self, npc: usize, care: Care) {
        if let Some(h) = self.rules.as_mut().and_then(|r| r.hostages.iter_mut().find(|h| h.npc == npc)) {
            if h.care != Care::Out {
                h.set_care(care);
            }
        }
    }

    /// The mission's notices raised since the last call (`objectives::Notice`); none without a mission's rules
    pub fn take_notices(&mut self) -> Vec<crate::objectives::Notice> {
        self.rules.as_mut().map(|r| r.tracker.take_notices()).unwrap_or_default()
    }

    /// How many terrorists have given up and live
    pub fn terrorists_surrendered(&self) -> usize {
        self.npcs.iter().filter(|n| n.terrorist && !n.health.is_dead() && n.surrendered()).count()
    }

    /// How the mission stands, when there are rules
    pub fn mission_status(&self) -> Option<Status> {
        let r = self.rules.as_ref()?;
        let f = &r.facts;
        let goals = r.tracker.goals().into_iter().map(|(_, c, s)| (c.description.clone(), s)).collect();
        let failure = match r.tracker.outcome {
            Outcome::Failed(Some(i)) => r.tracker.file.conds.get(i).map(|c| c.failure_text.clone().unwrap_or_else(|| c.description.clone())),
            _ => None,
        };
        Some(Status {
            outcome: r.tracker.outcome,
            secs: r.ended.unwrap_or(self.time).max(0.0) as u32,
            terrorists_left: (f.terrorists_total - f.terrorists_down.min(f.terrorists_total)) as usize,
            terrorists_total: f.terrorists_total as usize,
            hostages_total: f.hostages_total,
            hostages_out: f.hostages_rescued,
            hostages_dead: f.hostages_dead,
            objective: r.tracker.current().map(|c| c.description.clone()),
            goals,
            failure,
        })
    }

    /// The mission's listed goals for its results: each one's string table id, whether it is one of the mission's
    /// objectives (else an additional goal), and where it stands
    pub fn listed_goals(&self) -> Vec<(String, bool, crate::objectives::State, Option<String>)> {
        self.rules.as_ref().map(|r| r.tracker.listed().into_iter().map(|(_, c, s)| (c.description.clone(), c.primary, s, c.failure_text.clone())).collect()).unwrap_or_default()
    }

    /// A use press by an operative: a hostage in reach and ahead of them is taken along, or told to
    /// stay if already going. Whether one was.
    pub fn use_hostage(&mut self, slot: usize, look: V3) -> bool {
        let Some((npc, care)) = self.hostage_in_reach(slot, look) else { return false };
        let to = if care == Care::Following(slot) { Care::Staying } else { Care::Following(slot) };
        self.tell_hostage(npc, to);
        true
    }

    /// The hostage a use press by `slot` would reach: the nearest within reach, not behind them, on
    /// their floor, and how it is with them now
    pub fn hostage_in_reach(&self, slot: usize, look: V3) -> Option<(usize, Care)> {
        let r = self.rules.as_ref()?;
        // From version 91 a hostage is no use target (the use key finds doors and objects only): the team's
        // Escort rule takes it along and lets it go
        if r.ended.is_some() || self.escort_sight {
            return None;
        }
        let me = self.players[slot].player.pos;
        let ahead = [look[0], look[2]];
        let norm = (ahead[0] * ahead[0] + ahead[1] * ahead[1]).sqrt().max(1e-3);
        let pick = r.hostages.iter().filter(|h| h.care != Care::Out && !self.npcs[h.npc].health.is_dead() && self.npcs[h.npc].in_play() && (!self.hostage_follow || self.npcs[h.npc].escortable)).filter_map(|h| {
            let n = &self.npcs[h.npc];
            let to = [n.pos[0] - me[0], n.pos[2] - me[2]];
            let d = (to[0] * to[0] + to[1] * to[1]).sqrt();
            // Within reach, and not behind them
            let facing = (to[0] * ahead[0] + to[1] * ahead[1]) / (d.max(1e-3) * norm);
            (d <= USE_REACH && (facing > 0.3 || d < 60.0) && (n.floor - me[1]).abs() < 150.0).then_some((h.npc, d, h.care))
        }).min_by(|a, b| a.1.total_cmp(&b.1));
        pick.map(|(npc, _, care)| (npc, care))
    }

    /// One tick of the rules: the hostages, then the conditions
    pub fn rules_tick(&mut self, dt: f32, ev: &mut Vec<Event>) {
        let Some(mut rules) = self.rules.take() else { return };
        if rules.ended.is_none() || self.play_on {
            self.hostages_tick(&mut rules, dt, ev);
        }
        // Won or lost, nothing after it changes the outcome
        if rules.ended.is_none() {
            // The cheat word that turns the victory conditions off: none is watched
            if !self.cheats.is(crate::cheats::Code::Explore) {
                self.conditions_tick(&mut rules);
            }
        }
        self.rules = Some(rules);
    }

    /// The operatives still up: their slots
    fn operatives(&self) -> Vec<usize> {
        (0..self.players.len()).filter(|&s| self.players[s].active && self.players[s].respawn_at.is_none()).collect()
    }

    /// How many operatives are up now, also after the mission's end, when its rules count no more
    pub fn men_standing(&self) -> usize {
        self.operatives().len()
    }

    fn conditions_tick(&mut self, rules: &mut MissionRules) {
        let mut f = Facts::default();
        let mut watched: Vec<String> = Vec::new();
        for c in &rules.tracker.file.conds {
            if let crate::objectives::Test::ActorAt { name, .. } = &c.test {
                watched.push(name.to_ascii_lowercase());
            }
        }
        for (i, n) in self.npcs.iter().enumerate() {
            let role = rules.roles.get(i).copied();
            let dead = n.health.is_dead();
            let name = n.name.to_ascii_lowercase();
            match role {
                Some(Role::Terrorist) => {
                    f.terrorists_total += 1;
                    // One that has given up counts as down from then on, once, as the original
                    // counts him: shot after, he is not counted again
                    f.terrorists_down += (dead || n.surrendered()) as u32;
                    // The team's: one an operative killed, or one who gave up. A terrorist's or nobody's kill is
                    // the enemy's (`felled_by_enemy`)
                    f.terrorists_by_team += (n.surrendered() || (dead && !n.felled_by_enemy)) as u32;
                    if !dead && n.mind.as_ref().is_some_and(|m| m.target.is_some() || m.known.iter().any(|k| k.sign == super::terrorist::Sign::Seen && k.who.is_some_and(|w| w < super::terrorist::HOSTAGE_WHO))) {
                        f.team_seen = true;
                    }
                }
                Some(Role::Hostage) => {
                    f.hostages_total += 1;
                    f.hostages_dead += dead as u32;
                    f.hostages_dead_by_enemy += (dead && n.felled_by_enemy) as u32;
                }
                Some(Role::Corpse) | None => {}
            }
            if dead {
                f.dead.insert(name.clone());
            }
            if watched.contains(&name) {
                f.places.push((name, [n.pos[0], n.floor, n.pos[2]]));
            }
        }
        f.places.extend(self.vehicle_places().filter(|(name, _)| watched.contains(name)));
        for h in &rules.hostages {
            // In the zone: a dead one is in it no more (`mission_verdicts`)
            if h.care == Care::Out && !(self.mission_verdicts && self.npcs[h.npc].health.is_dead()) {
                f.hostages_rescued += 1;
                f.extracted.insert(self.npcs[h.npc].name.to_ascii_lowercase());
            }
        }
        for p in self.players.iter().filter(|p| p.active) {
            f.team_total += 1;
            if p.respawn_at.is_none() {
                f.team_alive += 1;
                if rules.extraction.is_some_and(|z| z.contains(p.player.pos)) {
                    f.team_extracted += 1;
                }
            }
        }
        f.team_seen |= self.seen_by_a_hostage(rules);
        // Seen is something that stays so: the tracker latches it as it comes about
        let now = self.time;
        let before: Vec<State> = rules.tracker.listed().into_iter().map(|(_, _, st)| st).collect();
        rules.tracker.timed = self.timed_goals;
        rules.tracker.verdicts = self.mission_verdicts;
        // As the original, the whole team down is asked before anything else
        let down = f.team_total > 0 && f.team_alive == 0;
        if down && self.mission_verdicts {
            rules.tracker.team_lost();
        }
        rules.tracker.update(&f, now);
        if down {
            rules.tracker.team_lost();
        }
        // The results' timeline: each listed goal that came about or failed this tick
        let changed: Vec<String> = rules.tracker.listed().into_iter().zip(before).filter(|((_, _, now), was)| now != was).filter_map(|((_, c, now), _)| match now {
            State::Met => Some(format!("{} met", c.description)),
            State::Failed => Some(format!("{} failed", c.description)),
            _ => None,
        }).collect();
        for what in changed {
            self.tally_moment(super::tally::Happening::Objective, None, what);
        }
        if rules.tracker.outcome != Outcome::Going {
            rules.ended = Some(now);
        }
        rules.facts = f;
    }

    /// Whether a living hostage or civilian in play has an operative in full sight, where the mission asks whether
    /// the team has been seen (`mission_verdicts`)
    fn seen_by_a_hostage(&self, rules: &MissionRules) -> bool {
        if !self.mission_verdicts || !rules.tracker.waits_to_be_seen() {
            return false;
        }
        let ops = self.operatives();
        (0..self.npcs.len())
            .filter(|&i| rules.roles.get(i) == Some(&Role::Hostage) && !self.npcs[i].health.is_dead() && self.npcs[i].in_play())
            .any(|i| ops.iter().any(|&s| self.hostage_sees(i, crate::eventlog::Actor::Player(s))))
    }

    fn hostages_tick(&mut self, rules: &mut MissionRules, dt: f32, ev: &mut Vec<Event>) {
        let ops = self.operatives();
        let now = self.time;
        let feet_of = |s: &Sim, slot: usize| s.players[slot].player.pos;
        let mut seeds_done = false;
        // Made before anyone needs it, not in the middle of a rescue
        if self.hostages_climb() && !rules.hostages.is_empty() {
            self.ensure_nav();
            seeds_done = true;
        }
        // What its fright goes by: who has gone down since the last tick, and whom a bullet narrowly missed
        let missed = std::mem::take(&mut self.hostage_missed);
        let fallen = if self.hostage_fright {
            let down = self.down_now();
            self.hostage_downs.fresh(down)
        } else {
            Vec::new()
        };
        for k in 0..rules.hostages.len() {
            let i = rules.hostages[k].npc;
            rules.hostages[k].log_wants = false;
            if self.npcs[i].health.is_dead() || self.npcs[i].drop.is_some() {
                self.drop_off_ladder(i, dt);
                if !self.npcs[i].health.is_dead() {
                    continue;
                }
            }
            if self.npcs[i].health.is_dead() || !self.npcs[i].in_play() || self.npc_falling(i) || rules.hostages[k].care == Care::Out {
                continue;
            }
            self.npcs[i].stock_pose = self.stock_ai_rest;
            // One seated in a vehicle or a chair of the level takes fright too
            if self.hostage_fright {
                self.hostage_fright_tick(rules, k, dt, missed.contains(&i), &fallen, ev);
            }
            if self.npcs[i].seated {
                continue;
            }
            // Its own line, said when it is due
            if let Some((due, cue)) = rules.hostages[k].voice_due && now >= due {
                rules.hostages[k].voice_due = None;
                self.hostage_says(i, cue, ev);
            }
            // A cowering start squats: the cower is only ever put on by a plan's Cower step
            if self.hostage_follow && self.npcs[i].stance == Some(Stance::Cower) {
                self.npcs[i].stance = Some(Stance::Squat);
            }
            // On a ledge's face it does nothing else till the climb is over
            if let Some(ledge) = rules.hostages[k].climb.take() {
                rules.hostages[k].climb = self.hostage_climbs_on(i, ledge, dt);
                continue;
            }
            let feet = [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]];
            // Out at the extraction zone
            let before_join = rules.hostages[k].care;
            if rules.extraction.is_some_and(|z| z.contains(feet)) && rules.hostages[k].care != Care::Staying && self.npcs[i].ladder.is_none() {
                rules.hostages[k].care = Care::Out;
                rules.hostages[k].path.clear();
                self.npcs[i].walking = false;
                self.npcs[i].stance = Some(Stance::Stand);
                ev.push(Event::Log(format!("t={now:.2} hostage {} is out", self.npcs[i].name)));
                continue;
            }
            // The nearest operative
            let nearest = |from: V3, within: f32| ops.iter().map(|&s| (s, flat(feet_of(self, s), from))).filter(|(_, d)| *d <= within).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(s, _)| s);
            // A team's men, and a terrorist team on its Escort rule, are what a hostage joins (`escort_sight`)
            let by_team = self.escort_sight && self.escort_known;
            let by_radius = if by_team { None } else { nearest(feet, rules.pickup).filter(|&s| (feet_of(self, s)[1] - feet[1]).abs() < 150.0) };
            let heart = nearest(feet, LOSE_HEART);
            // Before anything of its own: with nobody left to follow it goes back to its own team
            if self.hostage_returns && self.hostage_left_alone(&rules.hostages[k], &ops, heart.is_some()) {
                self.hostage_goes_back(rules, k, ev);
            }
            // A captive who sees an operative of an Escort team goes with him, his captor up or not
            if self.escort_follow && self.escort_sight && by_team && self.npcs[i].escortable && matches!(rules.hostages[k].care, Care::Taken(_)) {
                self.hostage_joins_by_sight(rules, k, &ops, by_team, ev);
            }
            match rules.hostages[k].care {
                Care::Waiting if rules.auto_follow && (!self.hostage_follow || self.npcs[i].escortable) => {
                    if self.escort_sight {
                        self.hostage_joins_by_sight(rules, k, &ops, by_team, ev);
                    }
                    // With no teams held (a server) the operatives' radius takes them, as before version 91
                    if rules.hostages[k].care == Care::Waiting && let Some(s) = by_radius {
                        rules.hostages[k].set_care(Care::Following(s));
                        ev.push(Event::Log(format!("t={now:.2} hostage {} follows operative {s}", self.npcs[i].name)));
                    }
                }
                // In an Escort team's file: it follows the one in front of it, which the file's changes retarget; with the team
                // off the Escort rule it is left behind, and with no one in front of it it is handed back
                Care::Following(_) if by_team => self.hostage_in_file(rules, k, &ops, ev),
                Care::Following(s) if !ops.contains(&s) => {
                    // Theirs has fallen: another near takes them on, or they wait
                    rules.hostages[k].set_care(heart.map_or(Care::Waiting, Care::Following));
                }
                _ => {}
            }
            // Taken along again, its plan is emptied: the panic and the startle are over
            if before_join == Care::Waiting && rules.hostages[k].care != Care::Waiting {
                let f = &mut rules.hostages[k].fright;
                (f.panic, f.startled_until) = (None, 0.0);
                self.npcs[i].panicking = false;
                rules.hostages[k].takes_cover = None;
                self.npcs[i].cover_point = None;
            }
            // With a terrorist's team (`EscortHostage`), the hostage goes after him as after an operative; his fall frees them,
            // and so does his team leaving the Escort rule (`escort_sight`)
            if let Care::Taken(t) = rules.hostages[k].care && (self.npcs.get(t).is_none_or(|n| n.health.is_dead()) || (self.escort_sight && !self.terrorist_escorts(t))) {
                // A captor who falls or gives up leaves it to the rest of his team (`hostage_returns`)
                let next = (self.hostage_returns && !self.captor_up(t)).then(|| self.captors(t).into_iter().find(|&c| self.terrorist_escorts(c))).flatten();
                rules.hostages[k].set_care(next.map_or(Care::Waiting, Care::Taken));
            }
            if self.escort_follow && rules.hostages[k].escorted_since.is_some_and(|since| now - since > ESCORTED_FAIR) {
                self.npcs[i].fair_game = true;
            }
            // On a ladder it does nothing but climb, whoever it is with by now
            if self.npcs[i].ladder.is_some() {
                self.hostage_climbs_ladder(&mut rules.hostages[k], dt, ev);
                continue;
            }
            // Startled, it stands where it is
            if now < rules.hostages[k].fright.startled_until {
                self.npcs[i].walking = false;
                continue;
            }
            let panics = rules.hostages[k].care == Care::Waiting && rules.hostages[k].fright.panic.is_some();
            let covers = rules.hostages[k].care == Care::Waiting && rules.hostages[k].takes_cover.is_some();
            // Taken along, whom it walks after
            let ahead = match rules.hostages[k].care {
                Care::Taken(t) => Some(self.captive_front(rules, t, i)),
                _ => None,
            };
            let to = match rules.hostages[k].care {
                Care::Following(s) => rules.hostages[k].lead.unwrap_or_else(|| feet_of(self, s)),
                Care::Taken(t) => {
                    let n = &self.npcs[ahead.unwrap_or(t)];
                    [n.pos[0], n.floor, n.pos[2]]
                }
                _ => match if panics {
                    let h = &mut rules.hostages[k];
                    let (panic, to) = self.hostage_cover_run(h, h.fright.panic, dt);
                    h.fright.panic = panic.map(|(p, _)| p);
                    self.npcs[i].panicking &= h.fright.panic.is_some();
                    to
                } else if covers {
                    // The one cover step: over with its run, and after `COVER_LIFE` at the latest
                    let h = &mut rules.hostages[k];
                    let step = h.takes_cover.filter(|p| now < p.since + super::original_ai::COVER_LIFE);
                    let (step, to) = self.hostage_cover_run(h, step, dt);
                    h.takes_cover = step.filter(|&(_, over)| !over).map(|(p, _)| p);
                    to
                } else {
                    None
                } {
                    Some(to) => to,
                    None => {
                        self.npcs[i].walking = false;
                        continue;
                    }
                },
            };
            // A man on a ladder is nowhere to walk to: it goes for where he was last off one
            let to = if self.follow_floor {
                let h = &mut rules.hostages[k];
                let climbs = match h.care {
                    Care::Following(s) if h.lead.is_none() => self.players[s].ladder.is_some(),
                    Care::Following(_) => h.lead_climbs,
                    Care::Taken(t) => self.npcs[ahead.unwrap_or(t)].ladder.is_some(),
                    _ => false,
                };
                if !climbs {
                    h.trail = Some(to);
                }
                h.trail.unwrap_or(feet)
            } else {
                to
            };
            let escorted = matches!(rules.hostages[k].care, Care::Following(_) | Care::Taken(_));
            let front = if self.escort_follow && escorted { self.hostage_front(rules, k, ahead) } else { None };
            // He crouches with the man in front
            let crouch = front.is_some_and(|f| f.crouched);
            if crouch && matches!(self.npcs[i].stance, None | Some(Stance::Stand | Stance::Squat)) {
                self.npcs[i].stance = Some(Stance::Squat);
            } else if self.hostage_follow && self.hostage_gets_up(i) {
                // From version 85 a hostage in a posture gets up from it with its motion first, and
                // does not walk till it stands
                self.npcs[i].walking = false;
                continue;
            }
            // A panic's run is a run all the way, and so is a run to cover
            let d = if panics || covers { f32::INFINITY } else { flat(feet, to) };
            // With the operative in the zone they come all the way in, where they are out
            let in_zone = rules.extraction.is_some_and(|z| z.contains(to));
            // Behind a man who is off a ladder he goes by the follow step; into the zone he comes all the way as ever
            let own_way = rules.hostages[k].stuck || rules.hostages[k].detour;
            let step = front.filter(|f| !in_zone && !f.climbs && !own_way).map(|f| self.hostage_follow_step(&mut rules.hostages[k].fol, i, &f));
            // A point too near for his walk to move him to is no step: his own way takes him, stuck or not as ever
            let step = step.filter(|s| !matches!(s, follow::Step::Walk { target, .. } if flat(*target, feet) < ARRIVE));
            let man_at = to;
            let mut to = to;
            let mut hurry = d > HURRY_BEYOND;
            let mut straight = false;
            match step {
                Some(follow::Step::Stand) => {
                    self.npcs[i].walking = false;
                    let h = &mut rules.hostages[k];
                    h.path.clear();
                    (h.fol.forward, h.fol.ran) = (false, false);
                    self.hostage_looks_round(h, i);
                    continue;
                }
                Some(follow::Step::Walk { target, run, press, .. }) => {
                    (to, hurry, straight) = (target, run, true);
                    // A step over a ledge may take him down it
                    rules.hostages[k].blind = !press;
                }
                Some(follow::Step::Path { goal }) => {
                    let f = front.map_or(feet, |f| f.man.at);
                    hurry = front.is_some_and(|f| f.man.runs) || follow::run_test(dist3(feet, f), rules.hostages[k].fol.ran);
                    to = goal;
                }
                None => {}
            }
            let gap = if in_zone { ZONE_GAP } else { FOLLOW_GAP };
            let close = if step.is_some() {
                false
            } else if self.hostage_follow && !in_zone {
                // 120 along the floor and under 180 of height between them
                d < FOLLOW_CLOSE && (feet[1] - to[1]).abs() < FOLLOW_HEIGHT
            } else {
                d < gap
            };
            // Until in the zone themselves, unless right beside them
            if close && (!in_zone || d < ARRIVE / 2.0 || rules.extraction.is_some_and(|z| z.contains(feet))) {
                self.npcs[i].walking = false;
                rules.hostages[k].path.clear();
                rules.hostages[k].detour = false;
                continue;
            }
            rules.hostages[k].log_man = Some(match rules.hostages[k].care {
                Care::Following(s) => feet_of(self, s),
                _ => to,
            });
            rules.hostages[k].log_wants = true;
            // Under `Sim::area_floors` a hostage held up is stuck as the original's walkers are, by its own anchors whatever its
            // way (`stuck_by_anchors`, counted only while it pressed on with a step): it asks for a new way at once, and again
            // at most once in `REPATH`, whether or not the man it follows moves on. With none, or given the way it was stuck on
            // the time before (the walking grid and its area's floors disagree there), it stands
            if self.area_floors {
                let pos = self.npcs[i].pos;
                let h = &mut rules.hostages[k];
                if std::mem::take(&mut h.pressed) && stuck_by_anchors(&mut h.anchors, pos, dt) {
                    (h.stuck, h.stuck_ask) = (true, now);
                }
                // Held up by people, its collision went off for it to walk through them: it goes on its way, whatever way that is
                if h.stuck && self.wall_strips && !self.npcs[i].people.collides {
                    (h.stuck, h.stuck_way) = (false, None);
                }
                if h.stuck {
                    // Its way out is to the man himself
                    let to = man_at;
                    let asks = now >= h.stuck_ask;
                    let found = if asks { self.hostage_way(feet, to, &mut seeds_done) } else { None };
                    let h = &mut rules.hostages[k];
                    if asks {
                        h.stuck_ask = now + REPATH;
                        h.log_way = found.as_ref().and_then(|w| w.first()).map(|p| p.0);
                    }
                    match found {
                        Some(way) if h.stuck_way.as_ref() != Some(&way) => {
                            h.blind = false;
                            h.stuck_way = Some(way.clone());
                            (h.path, h.goal, h.repath_at, h.stuck, h.detour) = (way, to, now + REPATH, false, self.escort_follow);
                        }
                        // Given the same way again it backs out to a clear spot near it, and looks for its way from there
                        Some(_) if self.hostage_backs_out => {
                            if flat(h.backs.0, feet) > BACK_OUT {
                                h.backs = (feet, 0);
                            }
                            let (stuck, nth) = h.backs;
                            let spot = self.clear_spot_near(stuck, feet, nth);
                            let h = &mut rules.hostages[k];
                            // Each time another one; with none, or every one tried, it stands
                            let Some((tried, at)) = spot else {
                                h.path.clear();
                                self.npcs[i].walking = false;
                                continue;
                            };
                            h.backs.1 = tried;
                            h.path = vec![(at, None)];
                            h.detour = self.escort_follow;
                            (h.goal, h.repath_at, h.stuck_way, h.stuck) = (to, now + REPATH, None, false);
                        }
                        _ => {
                            h.path.clear();
                            self.npcs[i].walking = false;
                            continue;
                        }
                    }
                }
            }
            // A way to the operative, looked for again as they move on
            let goal = rules.hostages[k].goal;
            // Off a ladder he is over or under where he got on
            let moved_on = flat(goal, to) > MOVED || self.follow_floor && (goal[1] - to[1]).abs() > STEP;
            if step.is_some() {
                let h = &mut rules.hostages[k];
                (h.fol.forward, h.fol.ran) = (true, hurry);
                h.look_at = None;
            }
            let h = &rules.hostages[k];
            if straight {
                let h = &mut rules.hostages[k];
                if !h.detour && (!h.stopped || moved_on) {
                    (h.path, h.goal, h.stopped) = (vec![(to, None)], to, false);
                }
            } else if !(step.is_some() && h.detour) && ((h.path.is_empty() && !h.stopped) || (now >= h.repath_at && moved_on)) {
                // With no way found, straight at them
                let found = self.hostage_way(feet, to, &mut seeds_done);
                let h = &mut rules.hostages[k];
                h.log_way = found.as_ref().and_then(|w| w.first()).map(|p| p.0);
                h.blind = found.is_none();
                let path = found.unwrap_or_else(|| vec![(to, None)]);
                h.repath_at = now + REPATH;
                h.stopped = false;
                h.blocked_since = None;
                h.goal = to;
                h.path = path;
            }
            let h = &mut rules.hostages[k];
            if let Some((index, up)) = h.path.first().and_then(|p| p.1).and_then(super::nav::ladder_of) {
                h.pressed = self.hostage_at_ladder(&mut h.path, i, (index, up), hurry, dt, ev);
                h.blocked_since = None;
                continue;
            }
            let before = h.path.first().map(|p| (p.0, flat(p.0, feet)));
            h.climb = h.path.first().and_then(|p| self.hostage_starts_climb(i, p.0, dt));
            if h.climb.is_some() {
                h.pressed = false;
                continue;
            }
            let keep = self.follow_floor && h.blind;
            self.npcs[i].panicking = h.fright.panic.is_some();
            h.pressed = self.walk_hostage(&mut h.path, i, hurry, keep, dt, ev);
            // A hostage whose steps get it no nearer for a while stops where it is, and waits for the
            // operative to move on, rather than walking into a wall for ever
            let n = &self.npcs[i];
            // Under `Sim::area_floors` its anchors say when it is stuck
            if self.area_floors {
                continue;
            }
            // Toward the same point as before the step
            let after = h.path.first().filter(|p| before.is_some_and(|b| b.0 == p.0)).map(|p| flat(p.0, [n.pos[0], n.floor, n.pos[2]]));
            match (before, after) {
                (Some((_, b)), Some(a)) if n.walking && b - a < 0.25 * WALK_SPEED * crate::motion::scale(self.motion_clock) * dt => {
                    let since = *h.blocked_since.get_or_insert(now);
                    if now - since > HOSTAGE_BLOCKED {
                        h.path.clear();
                        h.stopped = true;
                        h.blocked_since = None;
                        self.npcs[i].walking = false;
                    }
                }
                _ => h.blocked_since = None,
            }
        }
        // One stepping aside is on the move, whatever his own way had to say
        if self.yield_legs {
            for h in &rules.hostages {
                if let Some(n) = self.npcs.get_mut(h.npc).filter(|n| n.people.stepped && !n.health.is_dead()) {
                    n.walking = true;
                }
            }
        }
        self.log_hostage_stops(rules);
    }

    /// Tells the event log of a hostage that has had a man to go after for `HOSTAGE_LOG_AFTER` seconds and not moved, and
    /// once more when it goes on. It changes nothing in the game
    fn log_hostage_stops(&mut self, rules: &mut MissionRules) {
        let now = self.time;
        for h in &mut rules.hostages {
            let Some(n) = self.npcs.get(h.npc) else { continue };
            let at = [n.pos[0], n.floor, n.pos[2]];
            let area = n.walk_rooms.area();
            let moved = h.log_still.is_some_and(|(from, _)| flat(from, at) > HOSTAGE_LOG_MOVED);
            if moved && h.log_told {
                self.note_hostage(h.npc, true, at, area, h.stuck, h.log_way, h.log_man.unwrap_or(at));
                h.log_told = false;
            }
            // Once told, the stop lasts until it moves, whether or not it still has him to go after
            if moved || (!h.log_wants && !h.log_told) {
                h.log_still = None;
            }
            if !h.log_wants {
                continue;
            }
            let (_, since) = *h.log_still.get_or_insert((at, now));
            if !h.log_told && now - since >= HOSTAGE_LOG_AFTER {
                self.note_hostage(h.npc, false, at, area, h.stuck, h.log_way, h.log_man.unwrap_or(at));
                h.log_told = true;
            }
        }
    }

    /// A way for a hostage standing at `feet` to `to` across the walking grid (made the first time one is wanted this tick, as
    /// `seeds_done` says), or None where the grid has none
    fn hostage_way(&mut self, feet: V3, to: V3, seeds_done: &mut bool) -> Option<Vec<(V3, Option<u32>)>> {
        if !*seeds_done {
            self.ensure_nav();
            *seeds_done = true;
        }
        let there = self.visibility.player_rooms(&self.level, to, None);
        let floor = super::nav::Grid::floor(&self.world, to, &there);
        let there = floor.map(|f| self.world.floor_rooms(f)).unwrap_or(there);
        let rooms = self.rooms_at(feet, None);
        floor.and_then(|f| if self.hostages_climb() { self.ledge_nav.as_ref() } else { self.nav.as_ref() }?.path(&self.world, feet, &rooms, f, &there, &self.blocked_portals))
    }

    /// The next spot for a hostage at `feet` to back out to, the first `nth` of those round `stuck` tried, and how many are
    /// tried with it: the places of the walking grid within `BACK_OUT` of there, nearest first, that a body can stand at
    /// without a wall strip of the level's file pushing it off, but for those it is at already
    fn clear_spot_near(&self, stuck: V3, feet: V3, nth: usize) -> Option<(usize, V3)> {
        let sht = self.sht.as_ref()?;
        let grid = if self.hostages_climb() { self.ledge_nav.as_ref() } else { self.nav.as_ref() }?;
        let height = self.world.params().height;
        let mut spots: Vec<(f32, u32, V3)> = grid.within(stuck, BACK_OUT, STEP).map(|i| (i, grid.at(i))).map(|(i, at)| (flat(at, stuck), i, at))
            .filter(|&(_, _, at)| sht.area_of(at).is_some() && super::sweep::push_out(sht, at, at, super::sweep::RADIUS, height).is_none())
            .collect();
        spots.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        spots.iter().enumerate().skip(nth).find(|(_, s)| flat(s.2, feet) > ARRIVE).map(|(k, s)| (k + 1, s.2))
    }

    /// Whether a following hostage climbs the ledges on its way as the men do. Part of `wall_strips`
    fn hostages_climb(&self) -> bool {
        self.wall_strips && self.ledge_climb
    }

    /// `walker_starts_climb` for a hostage, where hostages climb
    fn hostage_starts_climb(&mut self, i: usize, next: V3, dt: f32) -> Option<crate::ledge::Ledge> {
        if !self.hostages_climb() {
            return None;
        }
        self.walker_starts_climb(i, next, dt)
    }

    /// The climb of character `i` onto a ledge on its way to `next`, more than a step over its feet: turned that way, with
    /// the ledge in front of it, it works it as a man's use key does (`Sim::ai_presses_climb`)
    pub(super) fn walker_starts_climb(&mut self, i: usize, next: V3, dt: f32) -> Option<crate::ledge::Ledge> {
        let n = &self.npcs[i];
        if next[1] - n.floor <= STEP {
            return None;
        }
        let (dx, dz) = (next[0] - n.pos[0], next[2] - n.pos[2]);
        let far = dx.hypot(dz);
        if far < 1.0 {
            return None;
        }
        let facing = [dx / far, dz / far];
        let feet = [n.pos[0], n.floor, n.pos[2]];
        // Stairs rise as much over a climb's reach: only a strip of the level's file with a ledge there is climbed
        let radius = if self.hostage_strip_ways { 0.9 * super::sweep::RADIUS } else { super::sweep::RADIUS };
        // A strip within a climb's reach counts; with `Sim::yield_legs` so does one anywhere further on his line to the point,
        // where nothing blocks that line. The ledge itself must be in reach
        let strip = self.ledge_strip_ahead(n.walk_rooms.area(), feet, facing, next[1], radius)
            || (self.yield_legs && self.ledge_strip_on(n.walk_rooms.area(), feet, next, radius));
        if !strip {
            return None;
        }
        let own = Self::rooms_of_body(&self.visibility, &self.level, &self.world, self.sht.as_ref(), self.culling, feet, &mut self.npcs[i].walk_rooms);
        let before = Self::enter_rooms(&mut self.world, &mut self.applied_rooms, own);
        let ledge = self.world.ledge_ahead(feet, facing, crate::ladder::WALL_RADIUS, if self.ledge_measure { crate::ledge::DROP } else { 0.0 });
        Self::leave_rooms(&mut self.world, &mut self.applied_rooms, before);
        let (_, h) = ledge?;
        let band = crate::ledge::Band::of(h, self.ledge_measure)?;
        let travel = crate::ledge::travel(band)?;
        // Not yet turned to it, it walks on at the ledge's face, turning as it goes
        let want = facing[0].atan2(facing[1]).to_degrees();
        let off = (want - self.npcs[i].yaw).to_radians();
        if off.cos() < (TURN_RATE * dt).to_radians().cos() {
            return None;
        }
        self.npcs[i].yaw = want;
        Some(crate::ledge::Ledge::new(band, travel, facing, h))
    }

    /// Moves hostage `i` on a climb or a ladder from `from` to `to`: its room as any move does, its area by the links it
    /// crosses alone, as in the original: the floor under it on the way is not looked at
    pub(crate) fn climb_moves(&mut self, i: usize, from: V3, to: V3) {
        let npc = &mut self.npcs[i];
        let was = npc.walk_rooms.area();
        Sim::advance_body(&self.visibility, &self.level, self.sht.as_ref(), &mut npc.walk_rooms, from, to);
        if let (true, Some(sht), Some(was)) = (self.falls_hurt && self.area_floors, self.sht.as_ref(), was) {
            npc.walk_rooms.follow(sht.step_area(was, from, to), to);
        }
    }

    /// Hostage `i` has stepped off a ladder: its room is found again where it stands
    pub(crate) fn ladder_left(&mut self, i: usize) {
        let npc = &mut self.npcs[i];
        let at = [npc.pos[0], npc.floor, npc.pos[2]];
        let area = npc.walk_rooms.area().filter(|_| self.falls_hurt && self.area_floors);
        npc.walk_rooms = Default::default();
        if let Some(area) = area {
            npc.walk_rooms.follow(area, at);
        }
    }

    /// A tick of character `i`'s climb, as a man's goes (`Sim::climb_on`): the motion carries it up and forward, and at its end it
    /// stands on the floor there. What is left of the climb.
    pub(crate) fn hostage_climbs_on(&mut self, i: usize, mut ledge: crate::ledge::Ledge, dt: f32) -> Option<crate::ledge::Ledge> {
        let step = ledge.advance(dt);
        let n = &self.npcs[i];
        let from = [n.pos[0], n.floor, n.pos[2]];
        let up = from[1] + step.rise;
        // The walls are tried at the height it is still to rise to, so the ledge's own face does not stop it
        let raised = [from[0], up + step.still_to_rise, from[2]];
        let own = Self::rooms_of_body(&self.visibility, &self.level, &self.world, self.sht.as_ref(), self.culling, from, &mut self.npcs[i].walk_rooms);
        let before = Self::enter_rooms(&mut self.world, &mut self.applied_rooms, own);
        let mut body = crate::collision::Player::new(raised);
        self.world.move_flat(&mut body, step.flat);
        Self::leave_rooms(&mut self.world, &mut self.applied_rooms, before);
        let to = [body.pos[0], up, body.pos[2]];
        let npc = &mut self.npcs[i];
        npc.pos = [to[0], npc.pos[1] + step.rise, to[2]];
        npc.floor = to[1];
        npc.walking = false;
        // The floor at the climb's end is looked for from the area the links left it in
        self.climb_moves(i, from, to);
        let npc = &mut self.npcs[i];
        if !ledge.over() {
            // At the climb's own frame, whatever the clock a gesture is shown by
            npc.gesture = Some((ledge.band.motion(), self.time - ledge.frame() / 30.0));
            return Some(ledge);
        }
        npc.gesture = None;
        let (_, floor) = Sim::walk_in_own_rooms(&mut self.world, &mut self.applied_rooms, &self.visibility, &self.level, self.sht.as_ref(), self.culling, self.area_floors, self.link_floor, npc, [0.0; 2], dt);
        let floor = floor.unwrap_or(npc.floor);
        npc.pos[1] += floor - npc.floor;
        npc.floor = floor;
        None
    }

    /// Hostage `k` joined operative `s`'s team: the rescuer says a come line (a third each of come1, come2, come3), once in ten
    /// seconds, and the hostage its own line a second on: a Self-control under 70 says esc cue 2 or 3, else 0 or 1, by a coin.
    /// Part of `escort_sight`.
    fn hostage_joins_lines(&mut self, rules: &mut MissionRules, k: usize, s: usize) {
        let now = self.time;
        let u = self.voice_draw(s, SALT_COME);
        let last = rules.last_come.iter().position(|(slot, _)| *slot == s);
        if last.is_none_or(|at| now - rules.last_come[at].1 >= COME_GUARD) {
            let pick = if u < 0.33 { 0 } else if u < 0.67 { 1 } else { 2 };
            self.rescue_lines.push((s, crate::voice::K_COME + pick));
            match last {
                Some(at) => rules.last_come[at].1 = now,
                None => rules.last_come.push((s, now)),
            }
        }
        let coin = usize::from(self.voice_draw(rules.hostages[k].npc, SALT_JOIN_COIN) >= 0.5);
        let base = if self.hostage_courage(rules.hostages[k].npc) < SELF_CONTROL_LOW { 2 } else { 0 };
        rules.hostages[k].voice_due = Some((now + 1.0, base + coin));
    }

    /// Hostage `k` was left behind by operative `s`: the rescuer says stay1 or stay2 by a coin, and the hostage its own line
    /// a second on (Self-control under 70 says cue 6 or 7, else 4 or 5, by a coin). Part of `escort_sight`.
    fn hostage_left_lines(&mut self, rules: &mut MissionRules, k: usize, s: usize) {
        let now = self.time;
        self.rescue_lines.push((s, crate::voice::K_STAY + u8::from(self.voice_draw(s, SALT_STAY) >= 0.5)));
        self.hostage_left_lines_own(rules, k);
    }

    /// Hostage `k` is left behind with no rescuer to speak: its own line alone, a second on
    fn hostage_left_lines_own(&mut self, rules: &mut MissionRules, k: usize) {
        let now = self.time;
        let coin = usize::from(self.voice_draw(rules.hostages[k].npc, SALT_LEAVE_COIN) >= 0.5);
        let base = if self.hostage_courage(rules.hostages[k].npc) < SELF_CONTROL_LOW { 6 } else { 4 };
        rules.hostages[k].voice_due = Some((now + 1.0, base + coin));
    }

    /// Hostage `i`'s Self-control: as the difficulty leaves it by `Sim::hostage_fright`, else its file's
    fn hostage_courage(&self, i: usize) -> f32 {
        let n = &self.npcs[i];
        n.hostage_by_level.filter(|_| self.hostage_fright).map_or(n.hostage_self_control, |b| b.0)
    }

    /// A tick of hostage `k`'s fright (`Sim::hostage_fright`): its fear, a bullet that narrowly missed it (`missed`), and
    /// the one fear check of its life. `fallen` is who has gone down since the last tick.
    fn hostage_fright_tick(&mut self, rules: &mut MissionRules, k: usize, dt: f32, missed: bool, fallen: &[crate::eventlog::Actor], ev: &mut Vec<Event>) {
        use super::hostage;
        let i = rules.hostages[k].npc;
        let now = self.time;
        if let Some((_, limit)) = self.npcs[i].hostage_by_level {
            self.npcs[i].health.limit = limit.clamp(1, 255) as u8;
        }
        let downs = fallen.iter().filter(|&&a| a != crate::eventlog::Actor::Npc(i) && self.hostage_sees(i, a)).count() as u32;
        let n = &self.npcs[i];
        let health = (n.health.hp, n.health.wounds);
        let f = &mut rules.hostages[k].fright;
        f.guard.tick(dt);
        if let Some(t) = f.panicked.as_mut() {
            *t += dt;
        }
        let long = f.panicked.is_some_and(|t| t > hostage::FAIR_GAME_AFTER);
        let hit = f.seen.replace(health).filter(|&(hp, wounds)| health.0 < hp || health.1 > wounds).map(|_| health.1);
        let threat = self.npcs[i].terrorist_threat;
        let captive = hostage::captive(threat, self.npcs[i].held_by_plan, rules.hostages[k].care, long);
        self.npcs[i].fair_game |= long;
        self.npcs[i].hands_up = self.stock_ai_rest && captive && self.npcs[i].ladder.is_none() && self.npcs[i].drop.is_none();
        let mut draws = 0;
        let mut fear = rules.hostages[k].fright.fear;
        let mut seen_a_fall = rules.hostages[k].fright.seen_a_fall;
        hostage::frighten(&mut fear, hit, downs, &mut seen_a_fall, captive, dt, &mut || {
            draws += 1;
            self.voice_draw(i, SALT_FEAR + draws)
        });
        (rules.hostages[k].fright.fear, rules.hostages[k].fright.seen_a_fall) = (fear, seen_a_fall);
        if missed {
            match rules.hostages[k].fright.panic {
                // Well into a panic, a near miss starts it over
                Some(p) if now - p.since >= super::original_ai::PANIC_NEAR_MISS => {
                    rules.hostages[k].fright.panic = None;
                    self.hostage_panics(rules, k, ev);
                }
                _ if self.voice_draw(i, SALT_NEAR_MISS) < hostage::NEAR_MISS_PANICS => self.hostage_panics(rules, k, ev),
                _ => {}
            }
        }
        let level = fear.trunc() as i32 - self.hostage_courage(i) as i32;
        let f = &mut rules.hostages[k].fright;
        if f.checked || level <= 0 {
            return;
        }
        f.checked = true;
        if level >= hostage::PANIC_LEVEL {
            if f.panic.is_none() {
                self.hostage_panics(rules, k, ev);
            }
        } else if f.panic.is_none() && now >= f.startled_until {
            self.hostage_screams(rules, k, ev);
            if !self.hostage_sits(i) {
                self.hostage_startles(rules, k, ev);
            }
        }
    }

    fn hostage_sits(&self, i: usize) -> bool {
        matches!(self.npcs[i].stance, Some(Stance::SitInChair | Stance::Slouch))
    }

    /// Hostage `k` panics: it leaves whom it follows and runs for cover. One that sits only says a panic line or screams, by
    /// a coin; one already panicking only says a panic line.
    fn hostage_panics(&mut self, rules: &mut MissionRules, k: usize, ev: &mut Vec<Event>) {
        let i = rules.hostages[k].npc;
        let now = self.time;
        if rules.hostages[k].fright.panic.is_none() {
            if self.hostage_sits(i) {
                if self.voice_draw(i, SALT_SITS) < 0.5 {
                    self.hostage_screams(rules, k, ev);
                    return;
                }
            } else {
                rules.hostages[k].set_care(Care::Waiting);
                self.npcs[i].cover_point = None;
                let f = &mut rules.hostages[k].fright;
                (f.panic, f.startled_until) = (Some(super::hostage::Panic { since: now, run: None }), 0.0);
                f.panicked.get_or_insert(0.0);
                rules.hostages[k].takes_cover = None;
                ev.push(Event::Log(format!("t={now:.2} hostage {} panics", self.npcs[i].name)));
            }
        }
        let cue = super::hostage::panic_cue(self.voice_draw(i, SALT_PANIC_LINE));
        self.hostage_says_guarded(&mut rules.hostages[k], cue, ev);
    }

    fn hostage_screams(&mut self, rules: &mut MissionRules, k: usize, ev: &mut Vec<Event>) {
        let i = rules.hostages[k].npc;
        let cue = super::hostage::scream_cue(self.voice_draw(i, SALT_SCREAM) >= 0.5);
        if rules.hostages[k].fright.guard.free() {
            ev.push(Event::Log(format!("t={:.2} hostage {} screams", self.time, self.npcs[i].name)));
        }
        self.hostage_says_guarded(&mut rules.hostages[k], cue, ev);
    }

    /// The startle: a motion by its posture, where the game has it, and its line with it
    fn hostage_startles(&mut self, rules: &mut MissionRules, k: usize, ev: &mut Vec<Event>) {
        let i = rules.hostages[k].npc;
        let now = self.time;
        let motion = super::hostage::startle_motion(self.npcs[i].stance, self.voice_draw(i, SALT_STARTLE));
        let seconds = self.characters.as_ref().and_then(|c| c.frames_of(motion)).map(|f| f / 30.0);
        if seconds.is_some() {
            self.npcs[i].gesture = Some((motion, now));
        }
        rules.hostages[k].fright.startled_until = now + seconds.unwrap_or(0.0);
        ev.push(Event::Log(format!("t={now:.2} hostage {} startles", self.npcs[i].name)));
        let cue = super::hostage::startle_cue(self.voice_draw(i, SALT_STARTLE_LINE) >= 0.5);
        self.hostage_says(i, cue, ev);
    }

    /// A line that waits for the hostage's voice guard, which then counts down from the line's length (nothing for a line
    /// the game lacks) and a gap
    fn hostage_says_guarded(&mut self, h: &mut Hostage, cue: usize, ev: &mut Vec<Event>) {
        if !h.fright.guard.free() {
            return;
        }
        let length = self.hostage_line(h.npc, cue)
            .and_then(|name| crate::gamedata::open(crate::gamedata::resolve(&std::path::Path::new("data/sound").join(name))?).ok())
            .and_then(|mut file| {
                let mut all = Vec::new();
                std::io::Read::read_to_end(&mut file, &mut all).ok()?;
                crate::sound::wav_seconds(&all)
            });
        h.fright.guard.said(length.unwrap_or(0.0));
        self.hostage_says(h.npc, cue, ev);
    }

    /// Where hostage `h`, on the run to cover `step` (a panic, or the one cover step of `hostage_returns`), goes this
    /// tick: to the cover its search gave from where it stood. The step as it goes on, with whether its run is over, and
    /// no place while it waits there.
    fn hostage_cover_run(&mut self, h: &mut Hostage, step: Option<super::hostage::Panic>, dt: f32) -> (Option<(super::hostage::Panic, bool)>, Option<V3>) {
        let i = h.npc;
        let now = self.time;
        let feet = [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]];
        let Some(mut panic) = step else { return (None, None) };
        let mut run = match panic.run {
            Some(run) => run,
            None => {
                self.ensure_nav();
                let rooms = self.line_rooms(feet, None);
                self.npcs[i].cover_point = None;
                let run = self.cover_search(i, &mut h.fright.cover_history, &mut h.path, feet, &rooms, feet, super::original_ai::COVER_REACH_EMPTY);
                self.npcs[i].cover_point = run.point;
                (h.goal, h.repath_at, h.stopped, h.blocked_since) = (run.to, now + REPATH, false, None);
                run
            }
        };
        // Held up too long on the way it gives the run up, and searches anew
        let done = super::terrorist::run_tick(&mut run, &mut h.path, feet, self.npcs[i].yaw, now) || h.stopped;
        panic.run = (!done).then_some(run);
        let step = Some((panic, done));
        if done {
            h.stopped = false;
            return (step, None);
        }
        if let Some((_, face)) = run.there {
            self.npcs[i].stance = Some(if run.crouch { Stance::Kneel } else { Stance::Stand });
            if let Some(face) = face {
                self.npcs[i].yaw = turn_toward(self.npcs[i].yaw, face, TURN_RATE * dt);
            }
            return (step, None);
        }
        (step, Some(run.to))
    }

    /// The name of hostage `i`'s line of cue `cue`, the man's or the woman's by its file's Sex
    fn hostage_line(&self, i: usize, cue: usize) -> Option<String> {
        let template = super::original_ai::HOSTAGE_CUES.get(cue)?;
        Some(format!("English/h{}{}.wav", super::hostage::voice_letter(self.npcs[i].female), &template[2..]))
    }

    /// Hostage `i` says the line of cue `cue` (`original_ai::HOSTAGE_CUES`) in its own voice, the man's or the woman's by its
    /// file's Sex; a file the game lacks plays nothing
    fn hostage_says(&mut self, i: usize, cue: usize, ev: &mut Vec<Event>) {
        self.hostage_voice(i, cue, &|name| crate::gamedata::resolve(&std::path::Path::new("data/sound").join(name)).is_some(), ev);
    }

    /// `hostage_says`, with `has` telling whether the game holds a file
    fn hostage_voice(&mut self, i: usize, cue: usize, has: &dyn Fn(&str) -> bool, ev: &mut Vec<Event>) {
        let Some(name) = self.hostage_line(i, cue) else { return };
        // What it stirs in those who hear it does not depend on the game holding the file
        let at = self.npcs[i].pos;
        self.emit_voice(&name, at, self.side_of(super::SoundBy::Npc(i)), Some(i));
        if !has(&name) {
            return;
        }
        ev.push(Event::Log(format!("t={:.2} hostage {} says {name}", self.time, self.npcs[i].name)));
        ev.push(Event::Sound { name, at: Some(at), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
    }

    /// What the rescuers said to the hostages since the last call
    pub fn take_rescue_lines(&mut self) -> Vec<(usize, u8)> {
        std::mem::take(&mut self.rescue_lines)
    }

    /// Whether character `t` is a terrorist who is up: alive, in play and not given up
    fn captor_up(&self, t: usize) -> bool {
        self.npcs.get(t).is_some_and(|n| n.in_play() && !n.health.is_dead() && n.mind.as_ref().is_none_or(|m| !m.surrendered()))
    }

    /// The terrorists up in terrorist `t`'s team
    fn captors(&self, t: usize) -> Vec<usize> {
        let Some(team) = self.npcs.get(t).and_then(|n| n.mind.as_ref()).map(|m| m.team) else {
            return if self.captor_up(t) { vec![t] } else { Vec::new() };
        };
        (0..self.npcs.len()).filter(|&c| self.npcs[c].mind.as_ref().is_some_and(|m| m.team == team) && self.captor_up(c)).collect()
    }

    /// Whether terrorist `t` has no mind for a hostage: gone to look at a point, in panic, or looking at a grenade
    fn captor_busy(&self, t: usize) -> bool {
        use super::terrorist::HeardStep;
        self.npcs[t].mind.as_ref().is_some_and(|m| {
            // By the follow rule a captor gone to look keeps him; one running to cover does not
            if self.escort_follow {
                return m.panic.is_some() || m.running().is_some_and(|r| r.there.is_none()) || m.grenade_look.is_some_and(|(_, until)| self.time < until);
            }
            m.seek.is_some() || m.seek_until.is_some() || matches!(m.heard_steps.last(), Some(HeardStep::Investigate { .. })) || m.panic.is_some() || m.grenade_look.is_some_and(|(_, until)| self.time < until)
        })
    }

    /// Whether hostage `h`'s team (not its own) has nobody left for it to follow (`hostage_returns`): an operative team with
    /// no operative up, or a terrorist team with no terrorist up or every one of them busy. `near` is whether an operative
    /// is near, for one that follows a man with no team held.
    fn hostage_left_alone(&self, h: &Hostage, ops: &[usize], near: bool) -> bool {
        match h.care {
            Care::Following(s) => match h.team {
                Some(number) => self.escort_teams.iter().find(|t| t.number == number).is_some_and(|t| !t.members.iter().any(|m| ops.contains(m))),
                None => !ops.contains(&s) && !near,
            },
            Care::Taken(t) => self.captors(t).iter().all(|&c| self.captor_busy(c)),
            _ => false,
        }
    }

    /// Hostage `k` goes back to its own team (`hostage_returns`): it has one step to take cover from where it stands, and
    /// from then on it counts as one who has panicked, whom terrorists may soon shoot at
    fn hostage_goes_back(&mut self, rules: &mut MissionRules, k: usize, ev: &mut Vec<Event>) {
        let i = rules.hostages[k].npc;
        let now = self.time;
        let h = &mut rules.hostages[k];
        h.set_care(Care::Waiting);
        (h.fright.panic, h.fright.startled_until) = (None, 0.0);
        h.fright.panicked.get_or_insert(0.0);
        h.takes_cover = Some(super::hostage::Panic { since: now, run: None });
        self.npcs[i].cover_point = None;
        ev.push(Event::Log(format!("t={now:.2} hostage {} has nobody left to follow and takes cover", self.npcs[i].name)));
    }

    /// Whether character `t` is a terrorist whose team is on the Escort rule (mode 7) and who is up
    fn terrorist_escorts(&self, t: usize) -> bool {
        self.npcs.get(t).is_some_and(|n| !n.health.is_dead() && n.mind.as_ref().is_some_and(|m| !m.surrendered() && m.mode() == super::original_ai::Mode::TerroristEscort))
    }

    /// Whether hostage `i` has `who` in its contacts: the sight test every character shares (the view of a character at its
    /// alertness, the cone and the close range, how visible the man is) and a clear line from its eyes to his chest. A
    /// glimpse, out past the sight, is no contact and never joins it.
    fn hostage_sees(&self, i: usize, who: crate::eventlog::Actor) -> bool {
        let Some((chest, his_feet)) = self.chest_of(who) else { return false };
        let (crouched, moving) = match who {
            crate::eventlog::Actor::Player(s) => (self.players[s].player.crouched, self.players[s].aim.pace != super::aim::Pace::Stopped),
            crate::eventlog::Actor::Npc(t) => (super::terrorist::kneels(self.npcs[t].stance), self.npcs[t].walking),
        };
        let n = &self.npcs[i];
        let (half, mut range) = super::terrorist::view_of(crate::mission::Alertness::Bored, self.sight);
        if self.wall_strips {
            // Low on the floor it sees further, as anyone does; none is waiting at a run
            range *= super::terrorist::sight_factor_original(n.stance, false);
        }
        let eye = if self.eye_heights() { self.npc_eye(n) } else { [n.pos[0], n.floor + self.world.params().eye_height, n.pos[2]] };
        if !super::terrorist::sees(half, range, eye, n.yaw, chest, super::terrorist::visibility(crouched, moving)) {
            return false;
        }
        if self.wall_strips {
            // Each one's rooms by his own feet: a standing man's height below kneeling eyes is under the floor
            let rooms = |feet: V3| self.line_rooms(feet, None);
            self.sees_by(super::Shooter::Character(i), eye, &rooms([n.pos[0], n.floor, n.pos[2]]), chest, &rooms(his_feet))
        } else {
            self.own_look_at(super::Shooter::Character(i), eye, chest, Some(who)).unwrap_or_else(|| self.sees_clear(eye, chest) && self.round_reaches_man(super::Shooter::Character(i), eye, chest, Some(who)))
        }
    }

    /// Hostage `k`, waiting, joins a man it has in its contacts whose team is on the Escort rule: an operative's (with the
    /// teams held, `by_team`) or a terrorist's (the mode 7), at any distance. It goes into the team's file where the
    /// placement puts it, and the rescuer and it say their lines. Part of `escort_sight`.
    fn hostage_joins_by_sight(&mut self, rules: &mut MissionRules, k: usize, ops: &[usize], by_team: bool, ev: &mut Vec<Event>) {
        let i = rules.hostages[k].npc;
        let now = self.time;
        let feet = [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]];
        // The operatives of Escort teams it sees, the nearest first
        let mut seen: Vec<(f32, usize, u32)> = Vec::new();
        if by_team {
            for t in self.escort_teams.iter().filter(|t| t.escort) {
                for &s in t.members.iter().filter(|s| ops.contains(s)) {
                    if self.hostage_sees(i, crate::eventlog::Actor::Player(s)) {
                        seen.push((flat(self.players[s].player.pos, feet), s, t.number));
                    }
                }
            }
            seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        let taken = matches!(rules.hostages[k].care, Care::Taken(_));
        let terrorist = (0..self.npcs.len()).filter(|&t| !taken && self.terrorist_escorts(t) && !(self.hostage_returns && self.captors(t).iter().all(|&c| self.captor_busy(c)))).filter(|&t| self.hostage_sees(i, crate::eventlog::Actor::Npc(t))).map(|t| (flat([self.npcs[t].pos[0], self.npcs[t].floor, self.npcs[t].pos[2]], feet), t)).min_by(|a, b| a.0.total_cmp(&b.0));
        match (seen.first().copied(), terrorist) {
            (Some((d, s, team)), t) if t.is_none_or(|t| d <= t.0) => {
                let members: Vec<usize> = self.escort_teams.iter().find(|t| t.number == team).map_or(Vec::new(), |t| t.members.iter().copied().filter(|m| ops.contains(m)).collect());
                let file = self.escort_file(rules, &members, team);
                // Gathered, every man within the close distance of the one in front: it goes in the middle; else behind the one it saw
                let gathered = members.windows(2).all(|w| flat(self.players[w[0]].player.pos, self.players[w[1]].player.pos) <= FOLLOW_CLOSE);
                let behind = file.iter().position(|p| *p == Place::Man(s)).map_or(file.len(), |at| at + 1);
                // No hostage leads: it stands behind at least the first man
                let index = if gathered { (file.len() as f32 * 0.5) as usize } else { behind }.max(1);
                let ahead: Vec<usize> = file.iter().take(index).filter_map(|p| if let Place::Man(m) = p { Some(*m) } else { None }).collect();
                let h = &mut rules.hostages[k];
                h.set_care(Care::Following(s));
                (h.team, h.ahead, h.rescuer) = (Some(team), ahead, Some(s));
                rules.joined += 1;
                rules.hostages[k].order = rules.joined;
                rules.hostages[k].escorted_since.get_or_insert(now);
                self.hostage_joins_lines(rules, k, s);
                ev.push(Event::Log(format!("t={now:.2} hostage {} joins operative {s}'s team {team} at {index}", self.npcs[i].name)));
            }
            (_, Some((_, t))) => {
                rules.hostages[k].set_care(Care::Taken(t));
                ev.push(Event::Log(format!("t={now:.2} hostage {} joins terrorist {t}'s team", self.npcs[i].name)));
            }
            _ => {}
        }
    }

    /// The file of Escort team `team`, whose men up are `members`: the men in order, and the hostages that went with it each at the
    /// place it joined at (the first to join first), the file's own changes moving them with it
    fn escort_file(&self, rules: &MissionRules, members: &[usize], team: u32) -> Vec<Place> {
        let mut file: Vec<Place> = members.iter().map(|&m| Place::Man(m)).collect();
        let mut along: Vec<(u32, usize)> = rules.hostages.iter().enumerate()
            .filter(|(_, h)| h.team == Some(team) && matches!(h.care, Care::Following(_)) && !self.npcs[h.npc].health.is_dead())
            .map(|(k, h)| (h.order, k)).collect();
        along.sort();
        for (_, k) in along {
            // Right behind the last of the men that were in front of it who are still in the file; with none left, in front of all
            let at = rules.hostages[k].ahead.iter().filter_map(|&m| file.iter().position(|p| *p == Place::Man(m))).max().map_or(0, |p| p + 1);
            file.insert(at, Place::Hostage(k));
        }
        file
    }

    /// The men of team `team`'s file (`escort_file`), a hostage as his character
    pub(super) fn file_men(&self, rules: &MissionRules, members: &[usize], team: u32) -> Vec<crate::eventlog::Actor> {
        use crate::eventlog::Actor;
        self.escort_file(rules, members, team).into_iter().map(|p| match p {
            Place::Man(m) => Actor::Player(m),
            Place::Hostage(k) => Actor::Npc(rules.hostages[k].npc),
        }).collect()
    }

    /// Hostage `k`, in an Escort team's file, this tick: it follows the one in front of it. With its team off the Escort rule (or
    /// gone) it is left behind, with the rescuer's and its own line; with no one in front of it (every man ahead fallen) it is handed
    /// back without a word. Never to a team that is not on the rule, and a new owner starts it afresh. Part of `escort_sight`.
    fn hostage_in_file(&mut self, rules: &mut MissionRules, k: usize, ops: &[usize], ev: &mut Vec<Event>) {
        let i = rules.hostages[k].npc;
        let now = self.time;
        let team = rules.hostages[k].team;
        let on = team.and_then(|n| self.escort_teams.iter().find(|t| t.number == n)).filter(|t| t.escort);
        let Some(on) = on else {
            if let Some(s) = rules.hostages[k].rescuer.filter(|s| ops.contains(s)) {
                self.hostage_left_lines(rules, k, s);
            } else {
                self.hostage_left_lines_own(rules, k);
            }
            rules.hostages[k].set_care(Care::Waiting);
            ev.push(Event::Log(format!("t={now:.2} hostage {} is left behind", self.npcs[i].name)));
            return;
        };
        let members: Vec<usize> = on.members.iter().copied().filter(|m| ops.contains(m)).collect();
        let file = self.escort_file(rules, &members, on.number);
        let at = file.iter().position(|p| *p == Place::Hostage(k)).unwrap_or(0);
        let Some(front) = at.checked_sub(1).map(|f| file[f]) else {
            rules.hostages[k].set_care(Care::Waiting);
            ev.push(Event::Log(format!("t={now:.2} hostage {} is handed back: no one is in front of it", self.npcs[i].name)));
            return;
        };
        let climbing: Vec<bool> = rules.hostages.iter().map(|h| self.npcs[h.npc].ladder.is_some()).collect();
        let lead = match front {
            Place::Man(m) => self.players[m].player.pos,
            Place::Hostage(j) => {
                let n = &self.npcs[rules.hostages[j].npc];
                [n.pos[0], n.floor, n.pos[2]]
            }
        };
        let man = file[..at].iter().rev().find_map(|p| if let Place::Man(m) = p { Some(*m) } else { None });
        let h = &mut rules.hostages[k];
        h.lead = Some(lead);
        h.first = at == 1;
        if h.front.replace(front) != Some(front) && self.follow_floor {
            h.trail = None;
            h.path.clear();
        }
        h.lead_climbs = match front {
            Place::Man(m) => self.players[m].ladder.is_some(),
            Place::Hostage(j) => climbing[j],
        };
        if let Some(m) = man {
            h.care = Care::Following(m);
            h.rescuer = Some(m);
        }
    }

    /// Whether hostage `i` is still getting up from its posture to follow: it plays the posture's
    /// stand-up motion once and stands when it ends. A posture with no motion of its own is
    /// stood at once. Part of `hostage_follow` (recording version 85).
    fn hostage_gets_up(&mut self, i: usize) -> bool {
        let now = self.time;
        let Some(stance) = self.npcs[i].stance.filter(|&s| s != Stance::Stand) else { return false };
        let Some(motion) = super::hostage::stand_up(stance) else {
            self.npcs[i].stance = Some(Stance::Stand);
            return false;
        };
        let length = self.characters.as_ref().map_or(0.0, |c| c.frames(motion)) / 30.0;
        match self.npcs[i].gesture {
            Some((m, start)) if m == motion => {
                if now - start < length {
                    return true;
                }
                self.npcs[i].gesture = None;
                self.npcs[i].stance = Some(Stance::Stand);
                false
            }
            _ if length <= 0.0 => {
                self.npcs[i].stance = Some(Stance::Stand);
                false
            }
            _ => {
                self.npcs[i].gesture = Some((motion, now));
                true
            }
        }
    }

    /// Where characters can walk, made when one has somewhere to go and none has needed it yet
    fn ensure_nav(&mut self) {
        let climbs = self.hostages_climb();
        if if climbs { self.ledge_nav.is_some() } else { self.nav.is_some() } {
            return;
        }
        let feet = self.npcs.iter().map(|n| [n.pos[0], n.floor, n.pos[2]])
            .chain(self.spawns.iter().copied())
            .chain(self.players.iter().filter(|p| p.active).map(|p| p.player.pos));
        let seeds: Vec<(V3, Vec<u32>)> = feet.map(|f| (f, self.rooms_at(f, None))).collect();
        if climbs {
            // With `hostage_ladders` its ways go over the ladders as a team man's do
            let ladders: &[crate::ladder::Ladder] = if self.hostage_ladders { &self.ladders } else { &[] };
            self.ledge_nav = Some(self.climbing_grid(&seeds, ladders));
        } else {
            self.nav = Some(super::nav::Grid::new(&self.world, &self.level, &self.visibility, &seeds));
        }
    }

    /// A walking grid whose ways go over `ladders` and up ledges
    pub(super) fn climbing_grid(&self, seeds: &[(V3, Vec<u32>)], ladders: &[crate::ladder::Ladder]) -> super::nav::Grid {
        let sht = self.sht.as_ref();
        if self.hostage_strip_ways {
            super::nav::Grid::with_ladders_by_strips(&self.world, &self.level, &self.visibility, seeds, ladders, sht)
        } else {
            super::nav::Grid::with_ladders(&self.world, &self.level, &self.visibility, seeds, ladders, true, sht)
        }
    }

    /// Whether terrorists' ways go over ladders and up ledges (`terrorist_climb`, with all a hostage's climb needs)
    pub(super) fn terrorists_climb(&self) -> bool {
        self.terrorist_climb && self.hostages_climb()
    }

    /// Character `i`, whose way goes on over ladder `index` (`up` or down) to the point at its head: at where the ladder
    /// is mounted it faces it, waits while anyone is on it, and gets on as a use press does
    pub(super) fn walker_at_ladder(&mut self, path: &mut Vec<(V3, Option<u32>)>, i: usize, (index, up): (usize, bool), dt: f32, ev: &mut Vec<Event>) -> AtLadder {
        let n = &self.npcs[i];
        let (feet, yaw) = ([n.pos[0], n.floor, n.pos[2]], n.yaw);
        let Some(l) = self.ladders.get(index) else {
            path.clear();
            return AtLadder::Stays;
        };
        // Over it already
        if (feet[1] - path[0].0[1]).abs() <= STEP {
            path.remove(0);
            return AtLadder::Stays;
        }
        let end = if up { crate::ladder::End::Bottom } else { crate::ladder::End::Top };
        let spot = l.mount_spot(end);
        if flat(feet, spot) >= ARRIVE {
            return AtLadder::Walk(spot);
        }
        let (dx, dz) = (l.mid[0] - feet[0], l.mid[2] - feet[2]);
        let yaw = turn_toward(yaw, dx.atan2(dz).to_degrees(), TURN_RATE * dt);
        let look = [yaw.to_radians().sin(), yaw.to_radians().cos()];
        let ready = l.reachable(feet, look).is_some_and(|(e, _)| e == end);
        let npc = &mut self.npcs[i];
        npc.walking = false;
        npc.yaw = yaw;
        npc.stance = Some(Stance::Stand);
        if !ready {
            // Not in a press's reach from here: on toward the strip itself
            return AtLadder::Walk(spot);
        }
        // Before `ladder_motions` she waits while anyone is on it
        if (self.ladder_travels().is_none() && self.ladder_taken(index, None, Some(i))) || self.held_by_stun(crate::eventlog::Actor::Npc(i)) {
            return AtLadder::Stays;
        }
        // Nothing is put away first: a hostage has nothing in her hands, and a terrorist's gun is not drawn on a ladder
        let on = self.ladder_begins(self.ladder_entry(index, end, feet), 0.0);
        // Refused, she walks on at the ladder as an operative does, so that she and the man in her way meet
        if let Some(to) = self.ladder_refused(crate::eventlog::Actor::Npc(i), index, end, feet) {
            return AtLadder::Walk(to);
        }
        self.note_ladder(i, on.index, true, end, ev);
        if let crate::ladder::Phase::Stow { at, .. } = on.phase {
            let n = &mut self.npcs[i];
            (n.pos, n.floor) = ([at[0], n.pos[1] + at[1] - n.floor, at[2]], at[1]);
        }
        self.npcs[i].ladder = Some(on);
        AtLadder::Stays
    }

    /// `walker_at_ladder` for a hostage. Whether it pressed on with a step
    fn hostage_at_ladder(&mut self, path: &mut Vec<(V3, Option<u32>)>, i: usize, ladder: (usize, bool), hurry: bool, dt: f32, ev: &mut Vec<Event>) -> bool {
        match self.walker_at_ladder(path, i, ladder, dt, ev) {
            AtLadder::Walk(to) => self.walk_hostage(&mut vec![(to, None)], i, hurry, self.follow_floor, dt, ev),
            AtLadder::Stays => false,
        }
    }

    /// A tick of hostage `h` on its ladder. It goes the way the man it follows goes, when he is on a ladder near it; else
    /// toward the point of its way at the ladder's other end
    fn hostage_climbs_ladder(&mut self, h: &mut Hostage, dt: f32, ev: &mut Vec<Event>) {
        let i = h.npc;
        let n = &self.npcs[i];
        let from = [n.pos[0], n.floor, n.pos[2]];
        let man = match h.care {
            Care::Following(s) => self.players.get(s).filter(|p| p.active && p.respawn_at.is_none()),
            _ => None,
        };
        let head = h.path.first().map(|p| p.0);
        let toward = man.filter(|p| p.ladder.is_some() && flat(p.player.pos, from) < LADDER_MATE)
            .map(|p| p.player.pos).or(head).or_else(|| man.map(|p| p.player.pos));
        let ticked = self.walker_on_ladder(i, toward, &mut h.turned_back, &mut h.no_room_since, &mut h.path, dt, ev);
        if ticked.is_some() {
            h.pressed = false;
        }
        if ticked == Some(true) {
            h.path.clear();
            // One that gave an end up stands where it came down until the man it follows moves on
            h.stopped = h.turned_back.take().is_some();
            h.blocked_since = None;
            h.anchors = Default::default();
        }
    }

    /// A tick of character `i` on its ladder, by the men's own climb (`Sim::ladder_tick`), toward the height of `toward`.
    /// `turned_back`, `no_room_since` and `path` are the climber's own. Whether it got off; none when there was no climb
    pub(super) fn walker_on_ladder(&mut self, i: usize, toward: Option<V3>, turned_back: &mut Option<i32>, no_room_since: &mut Option<f32>, path: &mut Vec<(V3, Option<u32>)>, dt: f32, ev: &mut Vec<Event>) -> Option<bool> {
        let on = self.npcs[i].ladder?;
        if self.ladders.get(on.index).is_none() {
            // (a phase the older rule never makes was made under the motions, though they have gone off since)
            let glides = matches!(on.phase, crate::ladder::Phase::Mount { .. } | crate::ladder::Phase::On { .. } | crate::ladder::Phase::Off { .. });
            if self.ladder_motions || !glides {
                self.drop_off_ladder(i, dt);
            } else {
                self.npcs[i].ladder = None;
            }
            return None;
        }
        if self.frozen && self.ladder_travels().is_some() {
            return None;
        }
        let n = &self.npcs[i];
        let from = [n.pos[0], n.floor, n.pos[2]];
        // One who gives way climbs away from the man he gives way to
        let away = self.npcs[i].people.yielding.filter(|_| self.npcs[i].people.steps_aside())
            .and_then(|y| self.people_body(y.for_whom)).map(|(him, _)| if him.feet[1] > from[1] { -1 } else { 1 });
        let mut dir = away.or(*turned_back).unwrap_or(match toward {
            Some(t) if t[1] > from[1] => 1,
            Some(_) => -1,
            None => if on.going_up { 1 } else { -1 },
        });
        // With no room to get off for as long as a navigator's stuck man is given, it climbs back (as `gives_the_ladder_up`)
        if let Some(end) = self.ladder_no_room(crate::eventlog::Actor::Npc(i)).filter(|_| turned_back.is_none()) {
            if self.time - *no_room_since.get_or_insert(self.time) >= 3.0 * crate::net::tactics::STALLED {
                dir = if end == crate::ladder::End::Top { -1 } else { 1 };
                *turned_back = Some(dir);
                path.clear();
            }
        } else {
            *no_room_since = None;
        }
        let mut met = Vec::new();
        let (next, to, _) = self.ladder_tick(crate::eventlog::Actor::Npc(i), on, from, dir, crate::ladder::speed(self.ladder_run) * crate::motion::scale(self.motion_clock), dt, &mut met);
        let l = &self.ladders[on.index];
        let face = -crate::ladder::face_yaw(l.out);
        let npc = &mut self.npcs[i];
        npc.yaw = crate::ladder::blend_yaw(npc.yaw, face, next.map_or(0.0, |o| crate::ladder::engaged(o.phase, self.time)));
        npc.pos = [to[0], npc.pos[1] + to[1] - npc.floor, to[2]];
        npc.floor = to[1];
        npc.walking = false;
        npc.ladder = next;
        // Off it without getting off (the rule that held him there went off): he falls
        let landed = matches!(on.phase, crate::ladder::Phase::Off { .. }) || matches!(on.phase, crate::ladder::Phase::End { .. }) && self.ladder_motions;
        if next.is_none() && !landed {
            npc.drop = Some(0.0);
        }
        if !met.is_empty() {
            npc.people.bumped = met;
        }
        self.climb_moves(i, from, to);
        if next.is_none() && let crate::ladder::Phase::Off { end, .. } | crate::ladder::Phase::End { end, .. } = on.phase {
            // Its room is found again where it stands, and a way from there looked for
            self.ladder_left(i);
            self.note_ladder(i, on.index, false, end, ev);
            return Some(true);
        }
        Some(false)
    }

    /// Tells the logs that character `i` gets on or off ladder `index` at `end`
    fn note_ladder(&mut self, i: usize, index: usize, gets_on: bool, end: crate::ladder::End, ev: &mut Vec<Event>) {
        let (what, way) = if gets_on { ("on", "from") } else { ("off", "at") };
        let side = if end == crate::ladder::End::Top { "top" } else { "foot" };
        let n = &self.npcs[i];
        let (ladder, at) = (self.ladders[index].name.clone(), [n.pos[0], n.floor, n.pos[2]]);
        let hostage = n.mind.is_none();
        let who = if hostage { format!("hostage {}", n.name) } else { format!("character {i}") };
        ev.push(Event::Log(format!("t={:.2} {who} gets {what} ladder {ladder} {way} the {side}", self.time)));
        if hostage {
            self.note_hostage_ladder(i, gets_on, end == crate::ladder::End::Top, ladder, at);
        }
    }

    /// One killed on a ladder lets go of it and drops to the floor under it, as a player does (`Sim::player_fell`)
    pub(super) fn drop_off_ladder(&mut self, i: usize, dt: f32) {
        let n = &mut self.npcs[i];
        if n.ladder.take().is_some() {
            n.drop = Some(0.0);
        }
        let Some(vel_y) = n.drop else { return };
        let mut body = crate::collision::Player { vel_y, on_ground: false, ..crate::collision::Player::new([n.pos[0], n.floor, n.pos[2]]) };
        let own = Self::rooms_of_body(&self.visibility, &self.level, &self.world, self.sht.as_ref(), self.culling, body.pos, &mut n.walk_rooms);
        let before = Self::enter_rooms(&mut self.world, &mut self.applied_rooms, own);
        self.world.step_body(&mut body, [0.0; 2], dt, super::characters::FALL_RADIUS);
        Self::leave_rooms(&mut self.world, &mut self.applied_rooms, before);
        n.pos[1] += body.pos[1] - n.floor;
        n.floor = body.pos[1];
        n.drop = (!body.on_ground).then_some(body.vel_y);
    }

    /// The speed a hostage walks at, hurried or not, crouched or not
    /// With `Sim::yield_legs`: the motion of hostage `i`'s own for walking `way` at a walk or (`hurry`) a run, where it
    /// is not its plain walk: backing, and ahead the Bored walk and the panic's walk and run. A hit leg comes before both,
    /// and a crouched hostage has neither
    pub(super) fn hostage_row(&self, i: usize, hurry: bool, way: super::terrorist::Way) -> Option<&'static str> {
        use super::terrorist::Way;
        let n = &self.npcs[i];
        // A hit leg comes before the crouch
        if !self.yield_legs || (self.escort_follow && n.stance == Some(Stance::Squat) && n.health.leg_wounds == 0) {
            return None;
        }
        let gait = if hurry { super::characters::Gait::Run } else { super::characters::Gait::Walk };
        let (wounded, panic) = (n.health.leg_wounds > 0, n.panicking);
        let bored = n.alertness == crate::mission::Alertness::Bored;
        // A panic's run is a motion of the hostage's own, not the terrorists'
        if way == Way::Ahead && hurry && panic && !wounded {
            return Some("hmu_rna");
        }
        let own = way == Way::Back || (!wounded && !hurry && (bored || panic));
        own.then(|| super::terrorist::leg_motion(gait, way, wounded, bored, panic))
    }

    /// The speed of `hostage_row`'s motion, where the game's files give it
    pub(super) fn hostage_row_speed(&self, i: usize, hurry: bool, way: super::terrorist::Way) -> Option<f32> {
        let speed = self.leg_pace?.speed(self.hostage_row(i, hurry, way)?)?;
        Some(speed * self.npc_slow(i))
    }

    pub(super) fn hostage_speed(&self, i: usize, hurry: bool) -> f32 {
        if let Some(own) = self.hostage_row_speed(i, hurry, super::terrorist::Way::Ahead) {
            return own;
        }
        let crouched = self.escort_follow && self.npcs[i].stance == Some(Stance::Squat);
        let own = match (crouched, hurry) {
            (false, true) => RUN_SPEED,
            (false, false) => WALK_SPEED,
            (true, true) => super::movement::crouched_speed(super::movement::Movement::Run),
            (true, false) => super::hostage::CROUCH_WALK,
        };
        own * crate::motion::scale(self.motion_clock) * self.npc_slow(i)
    }

    /// The one hostage `k` walks behind: the one in front of it in its Escort file, the operative it follows, or its
    /// captor (or the one `ahead` of it in the captors' file)
    fn hostage_front(&self, rules: &MissionRules, k: usize, ahead: Option<usize>) -> Option<Front> {
        let h = &rules.hostages[k];
        let npc = |t: usize| {
            let n = self.npcs.get(t)?;
            let at = [n.pos[0], n.floor, n.pos[2]];
            let man = follow::Man { at, view: n.yaw, on_foot: n.drop.is_none() && n.ladder.is_none(), held: n.walking, runs: n.walking && n.gait == Gait::Run };
            Some((man, kneels(n.stance), n.ladder.is_some()))
        };
        let player = |m: usize| {
            let p = self.players.get(m)?;
            Some((follow::Man::player(self, m, None), p.player.crouched, p.ladder.is_some()))
        };
        // A hostage's number as one to follow comes after the players'
        let after = self.players.len();
        let (id, (man, crouched, climbs), side, hostage) = match h.care {
            Care::Following(s) => match h.front {
                Some(Place::Hostage(j)) => {
                    let o = &rules.hostages[j];
                    (after + o.npc, npc(o.npc)?, o.fol.side, true)
                }
                front => {
                    let m = if let Some(Place::Man(m)) = front { m } else { s };
                    let side = if h.first || front.is_none() { 0 } else { self.escort_marks.iter().find(|x| x.0 == m).map_or(1, |x| x.1) };
                    (m, player(m)?, side, false)
                }
            },
            Care::Taken(t) => {
                let f = ahead.unwrap_or(t);
                let mind = self.npcs.get(f)?.mind.as_ref();
                let hostage = rules.hostages.iter().find(|o| o.npc == f);
                let side = match (hostage, mind) {
                    (Some(o), _) => o.fol.side,
                    (None, Some(m)) if !m.leads => m.fol.side,
                    _ => 0,
                };
                (after + f, npc(f)?, side, hostage.is_some())
            }
            _ => return None,
        };
        Some(Front { id, man, crouched, climbs, side, hostage })
    }

    /// Hostage character `i`'s follow step behind `front`
    fn hostage_follow_step(&self, st: &mut follow::State, i: usize, front: &Front) -> follow::Step {
        let n = &self.npcs[i];
        let ctx = follow::Ctx {
            sim: self,
            feet: [n.pos[0], n.floor, n.pos[2]],
            front: front.id,
            man: front.man,
            front_side: front.side,
            followed_hostage: front.hostage,
            front_way: None,
            level: ESCORT_LEVEL,
            // A hostage's walk behind a man is the plain one, which is the fastest team's pick
            speed: crate::plan::RoeSpeed::Blitz,
            place: if front.side == 0 { 1 } else { 2 },
            count: 2,
            no_straight: false,
            followers_run: true,
            me_hostage: true,
            hold: self.hostages_hold_back,
        };
        follow::step(st, &ctx)
    }

    /// Hostage `h`, character `i`, standing by his man, looks round now and then
    fn hostage_looks_round(&mut self, h: &mut Hostage, i: usize) {
        if !self.escort_follow {
            return;
        }
        let now = self.time;
        let next = now + LOOK_EVERY.0 + (LOOK_EVERY.1 - LOOK_EVERY.0) * self.voice_draw(i, SALT_LOOK);
        match h.look_at {
            None => h.look_at = Some(next),
            Some(at) if now >= at && !self.gesturing(i, now) => {
                let motion = super::original_ai::look_around_motion(self.npcs[i].alertness, kneels(self.npcs[i].stance), self.voice_draw(i, SALT_LOOK + 1));
                self.npcs[i].gesture = Some((motion, now));
                h.look_at = Some(next);
            }
            _ => {}
        }
    }

    /// A step along a way, opening the doors on it. With `keep_floor` a step that would leave it more than a step
    /// further down is not taken
    pub(super) fn walk_hostage(&mut self, path: &mut Vec<(V3, Option<u32>)>, i: usize, hurry: bool, keep_floor: bool, dt: f32, ev: &mut Vec<Event>) -> bool {
        // A hostage stepping aside (`Sim::human_collision`) runs only that: his way waits, its doors unopened
        if self.human_collision && self.npcs[i].people.stepped {
            return false;
        }
        // Round a vehicle in his way, as anyone walking
        let feet = [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]];
        let _ = super::vehicle::walk_round(&self.world.blockers, self.sht.as_ref(), path, self.npcs[i].touched_vehicle.take(), feet);
        // At a point of its way it goes on to the next in the same tick
        let at_ladder = |p: &(V3, Option<u32>)| p.1.and_then(super::nav::ladder_of).is_some();
        while self.wall_strips && path.len() > 1 && !at_ladder(&path[0]) && flat(path[0].0, self.npcs[i].pos) < ARRIVE && !(self.hostages_climb() && path[0].0[1] - self.npcs[i].floor > STEP) {
            path.remove(0);
        }
        let Some(&(next, doorway)) = path.first().filter(|p| !at_ladder(p)) else {
            self.npcs[i].walking = false;
            return false;
        };
        // On water he walks what he would run
        let hurry = hurry && !self.npcs[i].wading;
        let now = self.time;
        let rule = self.door_sounds;
        let full = self.hostage_speed(i, hurry);
        let row = self.hostage_row(i, hurry, super::terrorist::Way::Ahead).filter(|_| self.hostage_row_speed(i, hurry, super::terrorist::Way::Ahead).is_some());
        let npc = &mut self.npcs[i];
        let (dx, dz) = (next[0] - npc.pos[0], next[2] - npc.pos[2]);
        let left = (dx * dx + dz * dz).sqrt();
        // Every leaf of the doorway (a pair of leaves shares one)
        let leaves: Vec<usize> = doorway.map_or(Vec::new(), |p| (0..self.doors.len()).filter(|&k| self.doors[k].portal == Some(p as usize)).collect());
        // Those he waits at (`Sim::double_doors` lets him by an open leaf of a pair)
        let leaves = super::door_use::wanted(self.double_doors, &self.door_states, &self.world, leaves, feet, next);
        if leaves.iter().any(|&k| {
            let auto = self.auto_doors && self.doors[k].auto;
            self.door_states[k].open < 1.0 && (!auto || self.door_states[k].opening)
        }) {
            for &k in &leaves {
                if self.auto_doors && self.doors[k].auto {
                    continue;
                }
                if self.operating_door {
                    self.npc_open(i, k, ev);
                    continue;
                }
                let turned = if self.door_states[k].wants_opening() { super::door_use::leaves!(self).ai_open(k, Some(super::doornote::DoorBy::Npc(i))) } else { Vec::new() };
                for (k, opening) in turned {
                    let sound = super::door_sound_name(&self.doors, rule, self.auto_doors, k, opening);
                    let d = &self.doors[k];
                    if let Some(sound) = sound {
                        let at = d.center(self.door_states[k].open);
                        ev.push(Event::Sound { name: sound.clone(), at: Some(at), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
                        // By the original's hearing: a door's noise, the hostage's (see `Sim::emit_door`)
                        if self.original_hearing {
                            let (min, max) = self.ranges.get(&sound.to_ascii_lowercase()).copied().unwrap_or(super::hearing::DOOR_RANGE);
                            self.heard.push(super::hearing::Heard { at, min, max, kinds: super::hearing::Kind::Door.bit(), side: super::hearing::Side::Hostage, by: Some(i) });
                        }
                    }
                    let verb = if opening { "opens" } else { "shuts" };
                    ev.push(Event::Log(format!("t={now:.2} hostage {} {verb} door {}", self.npcs[i].name, d.name)));
                }
            }
            // A hostage walks back off a leaf it holds itself
            let back = leaves.iter().any(|&k| self.back_off(i, k, hurry, dt));
            let npc = &mut self.npcs[i];
            if !back {
                npc.yaw = turn_toward(npc.yaw, dx.atan2(dz).to_degrees(), TURN_RATE * dt);
            }
            npc.walking = back;
            return false;
        }
        if left < ARRIVE {
            path.remove(0);
            return false;
        }
        npc.yaw = turn_toward(npc.yaw, dx.atan2(dz).to_degrees(), TURN_RATE * dt);
        // No faster than the slowest of the team whose file it is in (`team_pace`)
        let speed = npc.pace.walk(full, hurry);
        let step = (speed * dt).min(left);
        // A man who reaches the leaf of an automatic door waits where he stands, keeping the plate
        // pressed, until the leaf is open, as the original's walkers do; walking on into the
        // half-open leaves put the hostage off the plate and back every other tick
        if self.hostage_leaf_wait && self.auto_doors {
            let from = [npc.pos[0], npc.floor, npc.pos[2]];
            let to = [from[0] + dx / left * step, from[1], from[2] + dz / left * step];
            let waits = (0..self.doors.len()).any(|k| {
                let state = &self.door_states[k];
                self.doors[k].auto && state.opening && state.open < 1.0 && self.world.leaf_blocks(from, to, k, 0.0)
            });
            if waits {
                npc.walking = false;
                return false;
            }
        }
        // Walked as a player walks, its body kept out of the walls and the doors' leaves
        // against the walls and floors of the rooms it stands in, whatever rooms the operatives are in (`Sim::body_rooms`)
        let d = [dx / left * step, dz / left * step];
        let from = [npc.pos[0], npc.floor, npc.pos[2]];
        let rooms = npc.walk_rooms.clone();
        let (to, own_floor) = if self.body_rooms {
            let (to, floor) = Sim::walk_in_own_rooms(&mut self.world, &mut self.applied_rooms, &self.visibility, &self.level, self.sht.as_ref(), self.culling, self.area_floors, self.link_floor, npc, d, dt);
            (to, Some(floor))
        } else {
            let (to, touched) = super::characters::walk_body(&self.world, npc, d, dt);
            npc.touched_vehicle = touched;
            (to, None)
        };
        let floor = own_floor.unwrap_or_else(|| self.world.ground_at(to[0], to[2], npc.floor + STEP)).unwrap_or(npc.floor);
        if keep_floor && npc.floor - floor > STEP {
            npc.walk_rooms = rooms;
            npc.walking = false;
            return true;
        }
        npc.pos[0] = to[0];
        npc.pos[2] = to[2];
        npc.pos[1] += floor - npc.floor;
        npc.floor = floor;
        if self.body_rooms {
            Sim::advance_body(&self.visibility, &self.level, self.sht.as_ref(), &mut npc.walk_rooms, from, [to[0], floor, to[2]]);
        }
        if !(self.escort_follow && npc.stance == Some(Stance::Squat)) {
            npc.stance = Some(Stance::Stand);
        }
        // Under `Sim::area_floors` it is walking only when the step took it somewhere: a step refused leaves it standing
        npc.walking = !self.area_floors || (to[0] - from[0]).hypot(to[2] - from[2]) > 0.0;
        npc.gait = if hurry { super::characters::Gait::Run } else { super::characters::Gait::Walk };
        if self.yield_legs {
            npc.legs = row;
        }
        true
    }
}

/// What a character at its way's ladder does this tick
pub(super) enum AtLadder {
    /// Walks to this point first
    Walk(V3),
    /// Stands: it turns, waits, has got on, or had no ladder left to climb
    Stays,
}

/// How near across the floor the man a hostage follows is, on a ladder as it is, for it to go the way he goes
const LADDER_MATE: f32 = 120.0;

/// Seconds a hostage tries to get nearer where it is going before it stops (ours: as long as a
/// terrorist tries before it gives up a point of its way)
const HOSTAGE_BLOCKED: f32 = 1.0;

/// For the event log only: how long a hostage stands before the log is told, and how far it goes before it counts as moving
const HOSTAGE_LOG_AFTER: f32 = 3.0;
const HOSTAGE_LOG_MOVED: f32 = 10.0;

/// The original's two stuck anchors of a walker, each (radius, seconds): one near its point that long is stuck
const STUCK_ANCHORS: [(f32, f32); 2] = [(2.5, 1.5), (17.5, 3.0)];

/// Whether a walker at `pos` that walked this `dt` is now stuck, as the original's walkers are found stuck, its `anchors`
/// moved on: an anchor further than its radius (in 3D) is set again where it is, its time at 0; else its time grows by `dt`,
/// and once it reaches the anchor's seconds the walker is stuck and both times go back to 0. The second anchor is looked at
/// only when the first does not find it stuck.
fn stuck_by_anchors(anchors: &mut [(V3, f32); 2], pos: V3, dt: f32) -> bool {
    for (k, &(radius, seconds)) in STUCK_ANCHORS.iter().enumerate() {
        let (at, time) = &mut anchors[k];
        let far = (0..3).map(|j| (at[j] - pos[j]).powi(2)).sum::<f32>() > radius * radius;
        if far {
            (*at, *time) = (pos, 0.0);
            continue;
        }
        *time += dt;
        if *time >= seconds {
            anchors[0].1 = 0.0;
            anchors[1].1 = 0.0;
            return true;
        }
    }
    false
}

/// Seconds a rescuer waits before saying a come line to another hostage, and the Self-control a hostage's file gives under
/// which it says its other pair of lines (carry.md 10.6)
const COME_GUARD: f32 = 10.0;
/// Tell the voice draws of one tick apart (`Sim::voice_draw`'s salt): which come line, the hostage's join coin, which stay line, its leave coin
const SALT_COME: u64 = 1;
const SALT_JOIN_COIN: u64 = 2;
const SALT_STAY: u64 = 3;
const SALT_LEAVE_COIN: u64 = 4;
const SALT_NEAR_MISS: u64 = 5;
const SALT_SITS: u64 = 6;
const SALT_PANIC_LINE: u64 = 7;
const SALT_SCREAM: u64 = 8;
const SALT_STARTLE: u64 = 9;
const SALT_STARTLE_LINE: u64 = 10;
/// The first of the salts of the fear's own draws
const SALT_FEAR: u64 = 16;
const SALT_LOOK: u64 = 200;
const SELF_CONTROL_LOW: f32 = 70.0;

/// A whole number from `lo` to `hi`, both in, from the run's own random numbers
pub fn draw(rng: &mut u64, lo: u32, hi: u32) -> u32 {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    lo + ((crate::util::next_rng(rng) >> 33) % (u64::from(hi - lo) + 1)) as u32
}

/// How many times the game tries for one terrorist's start before it gives up (the original tries
/// for as long as it takes; a level where no point can pass would never load)
const HUNT_TRIES: usize = 100_000;

/// The most terrorists the game has starts for: the hundredth is refused
pub const HUNT_STARTS: usize = 99;

/// Where a hunt's terrorists may start: the game's own rules (`StartRules::original`), or those
/// with our two hunt settings (`mission::HuntOptions`)
#[derive(Clone, Debug, PartialEq)]
pub struct StartRules {
    /// The most starts given: the game's 99, or more with `hunt_uncapped`
    pub most: usize,
    /// Ours (`hunt_safe_distance`): no start nearer than `clear` (map units, in a straight line)
    /// to any of these points (the team's start). With none, or a `clear` of 0, the game's rule.
    pub away_from: Vec<V3>,
    pub clear: f32,
    /// Ours: no start nearer than this (map units, straight line) to a start already given. The
    /// game only refuses the very same point, and a level's points can lie 50 units apart. 0 is the
    /// game's rule.
    pub apart: f32,
    /// The centres (x, z) of the mission's insertion zones when starts face away from the nearest
    /// one; empty, each faces a random way
    pub zones: Vec<[f32; 2]>,
    /// The insertion zones' boxes, already grown, that refuse a start; empty, none does
    pub boxes: Vec<ZoneBox>,
    /// By index of the level's rooms: whether the room carries the mission's `RoomFlags` bit value 2
    pub flagged: Vec<bool>,
}

/// How far an insertion zone's box grows on every side before it refuses a start (4 x 250)
pub const ZONE_GROW: f32 = 1000.0;

/// An insertion zone's box grown by `ZONE_GROW`, and the room of the area under the zone's centre
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoneBox {
    pub min: V3,
    pub max: V3,
    pub room: Option<usize>,
}

impl ZoneBox {
    /// The box of the zone with corners `min` and `max` (the lower and the higher), grown, whose room is `room`
    pub fn grown(min: V3, max: V3, room: Option<usize>) -> ZoneBox {
        ZoneBox { min: min.map(|c| c - ZONE_GROW), max: max.map(|c| c + ZONE_GROW), room }
    }

    fn holds(&self, p: V3) -> bool {
        (0..3).all(|k| p[k] >= self.min[k] && p[k] <= self.max[k])
    }
}

impl StartRules {
    /// The game's rule that keeps a hunt's terrorists out of the insertion zones: each zone's box
    /// (`zones`: the two corners) grown by `ZONE_GROW`, in the room of the area under its centre
    /// (`sht.area_at`), with `flags` the mission's `RoomFlags` by room number
    pub fn refuse_zones(&mut self, sht: &crate::sht::Sht, zones: &[([f32; 3], [f32; 3])], flags: &std::collections::HashMap<u32, u32>) {
        self.boxes = zones.iter().map(|&(min, max)| {
            let centre = [0, 1, 2].map(|k| (min[k] + max[k]) / 2.0);
            ZoneBox::grown(min, max, sht.area_at(centre).map(|(r, _)| r))
        }).collect();
        self.flagged = sht.rooms.iter().map(|r| r.number().and_then(|n| flags.get(&n)).is_some_and(|f| f & ROOM_FLAG_ZONE != 0)).collect();
    }

    /// Whether a start at `at` in room `room` is refused: it is in a zone's box and its room is that
    /// zone's or a flagged one
    fn refused_by_zone(&self, room: usize, at: V3) -> bool {
        let flagged = self.flagged.get(room).copied().unwrap_or(false);
        self.boxes.iter().any(|b| (flagged || b.room == Some(room)) && b.holds(at))
    }
}

/// The `RoomFlags` bit a room needs for the insertion zones' boxes to refuse a start in it
pub const ROOM_FLAG_ZONE: u32 = 2;

impl StartRules {
    /// The game's own rules: 99 starts at most, wherever the walking graph allows
    pub fn original() -> StartRules {
        StartRules { most: HUNT_STARTS, away_from: Vec::new(), clear: 0.0, apart: 0.0, zones: Vec::new(), boxes: Vec::new(), flagged: Vec::new() }
    }

    /// Whether a point is far enough from the team's start
    fn clear_of(&self, p: V3) -> bool {
        self.clear <= 0.0 || self.away_from.iter().all(|q| {
            let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
            d[0] * d[0] + d[1] * d[1] + d[2] * d[2] >= self.clear * self.clear
        })
    }
}

/// Whether point `n` of area `a` of room `r` can hold a hunt's terrorist by the game's rules: it is
/// not where one of the area's links ends, and it leads along the area's edges to where the
/// area's first link ends
fn hunt_point(sht: &crate::sht::Sht, r: usize, a: usize, n: usize) -> bool {
    let area = &sht.rooms[r].areas[a];
    let ends: Vec<Option<u32>> = area.links.iter().map(|&l| sht.links.get(l).and_then(|l| l.node_in(r, a))).collect();
    if ends.iter().any(|&e| e == Some(n as u32)) {
        return false;
    }
    let Some(Some(to)) = ends.first() else { return false };
    (*to as usize) < area.nodes.len() && joined(area, n, *to as usize)
}

/// How many points of the level a hunt's terrorist could start at under `rules` (`rules.most`
/// aside): the game's tests, and ours of the distance from the team's start
pub fn hunt_points(sht: &crate::sht::Sht, rules: &StartRules) -> usize {
    sht.rooms.iter().enumerate().map(|(r, room)| room.areas.iter().enumerate().map(|(a, area)| {
        (0..area.nodes.len()).filter(|&n| hunt_point(sht, r, a, n) && rules.clear_of(area.nodes[n].pos) && !rules.refused_by_zone(r, area.nodes[n].pos)).count()
    }).sum::<usize>()).sum()
}

/// Every point of the level a hunt's terrorist can stand at (`hunt_point`), with its room
pub fn hunt_points_of(sht: &crate::sht::Sht) -> Vec<(usize, V3)> {
    let mut points = Vec::new();
    for (r, room) in sht.rooms.iter().enumerate() {
        for (a, area) in room.areas.iter().enumerate() {
            points.extend((0..area.nodes.len()).filter(|&n| hunt_point(sht, r, a, n)).map(|n| (r, area.nodes[n].pos)));
        }
    }
    points
}

/// Whether `to` can be walked to from `from` along the area's edges
fn joined(area: &crate::sht::Area, from: usize, to: usize) -> bool {
    let mut seen = vec![false; area.nodes.len()];
    let mut open = vec![from];
    seen[from] = true;
    while let Some(n) = open.pop() {
        if n == to {
            return true;
        }
        for &(next, _) in &area.nodes[n].edges {
            let next = next as usize;
            if next < seen.len() && !seen[next] {
                seen[next] = true;
                open.push(next);
            }
        }
    }
    false
}

/// Where a Terrorist Hunt's or Lone Wolf's terrorists start, as the game picks them: for each, a
/// room of the level at random, one of its floor areas at random and one of that area's points at
/// random, tried again until the point is one no other terrorist has, is not where the area's
/// links end, and leads (along the area's edges) to where its first link ends; the terrorist then
/// faces a random way (in 256ths of a turn, as the missions' headings are). The draws come from
/// `rng`. Fewer come back when the level has no point that passes.
pub fn hunt_starts(sht: &crate::sht::Sht, count: usize, rng: &mut u64) -> Vec<(V3, f32)> {
    hunt_starts_with(sht, count, rng, &StartRules::original())
}

/// `hunt_starts` under `rules`: at most `rules.most`, and a point too near the team's start (ours,
/// `hunt_safe_distance`) is tried again as a taken one is. Under the game's rules the draws and
/// the starts are the game's. When too few points are far enough, fewer come back.
pub fn hunt_starts_with(sht: &crate::sht::Sht, count: usize, rng: &mut u64, rules: &StartRules) -> Vec<(V3, f32)> {
    let mut used: Vec<(usize, usize, usize)> = Vec::new();
    let mut starts = Vec::new();
    if sht.rooms.is_empty() {
        return starts;
    }
    for _ in 0..count.min(rules.most) {
        let mut found = None;
        for _ in 0..HUNT_TRIES {
            let r = draw(rng, 0, sht.rooms.len() as u32 - 1) as usize;
            let room = &sht.rooms[r];
            if room.areas.is_empty() {
                continue;
            }
            let a = draw(rng, 0, room.areas.len() as u32 - 1) as usize;
            let area = &room.areas[a];
            if area.nodes.is_empty() {
                continue;
            }
            let n = draw(rng, 0, area.nodes.len() as u32 - 1) as usize;
            if used.contains(&(r, a, n)) {
                continue;
            }
            let at = area.nodes[n].pos;
            let spaced = rules.apart <= 0.0 || starts.iter().all(|(q, _): &(V3, f32)| {
                let d = [at[0] - q[0], at[1] - q[1], at[2] - q[2]];
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2] >= rules.apart * rules.apart
            });
            if spaced && hunt_point(sht, r, a, n) && rules.clear_of(at) && !rules.refused_by_zone(r, at) {
                found = Some((r, a, n));
                break;
            }
        }
        let Some((r, a, n)) = found else { break };
        used.push((r, a, n));
        let at = sht.rooms[r].areas[a].nodes[n].pos;
        let heading = match facing_away(&rules.zones, at) {
            Some(h) => h,
            None => draw(rng, 0, 255) as f32,
        };
        starts.push((at, heading));
    }
    starts
}

/// The heading (256ths of a turn) of a start at `at` that faces straight away from the nearest of
/// the insertion zones' centres, as the original game faces its hunt's terrorists. None when there
/// is no zone, or the start is on a centre (the heading is then drawn).
fn facing_away(zones: &[[f32; 2]], at: V3) -> Option<f32> {
    const TWO_PI: f32 = 6.2831855;
    let dist = |c: &[f32; 2]| (at[0] - c[0]).powi(2) + (at[2] - c[1]).powi(2);
    let c = zones.iter().min_by(|a, b| dist(a).total_cmp(&dist(b)))?;
    let (x, z) = (at[0] - c[0], at[2] - c[1]);
    if x.abs() <= 0.0001 && z.abs() <= 0.0001 {
        return None;
    }
    let len = (x * x + z * z).sqrt();
    let (nx, nz) = (x / len, z / len);
    let mut theta = nz.clamp(-1.0, 1.0).acos();
    if nx < 0.0 {
        theta = TWO_PI - theta;
    }
    Some((theta * 256.0 / TWO_PI) as i32 as f32)
}

/// How many steps `hunt_starts_scaled` halves the gap's range in
const SCALE_STEPS: usize = 12;

/// `hunt_starts_with` with the widest gap that still starts every terrorist the game's own draw
/// would (`rules.apart` is ignored): the gap is searched between 0 and the diagonal of the box
/// holding the level's points, by bisection in `SCALE_STEPS` halvings, each trial drawing from a
/// copy of `rng` so that the same seed gives the same gap and starts. Feasible means as many
/// starts as at gap 0; a failed trial lowers the top of the range, so the answer is the widest
/// gap found that fits, never a drop in the count, and gap 0 (the game's draw) when none does.
/// Random draws make "fits" slightly noisy near the limit, which only costs a little width.
/// Returns the starts and the gap used, and leaves `rng` where the chosen trial ended.
pub fn hunt_starts_scaled(sht: &crate::sht::Sht, count: usize, rng: &mut u64, rules: &StartRules) -> (Vec<(V3, f32)>, f32) {
    let base = StartRules { apart: 0.0, ..rules.clone() };
    let first = *rng;
    let mut after = first;
    let mut best = hunt_starts_with(sht, count, &mut after, &base);
    let want = best.len();
    let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for node in sht.rooms.iter().flat_map(|r| &r.areas).flat_map(|a| &a.nodes) {
        for i in 0..3 {
            min[i] = min[i].min(node.pos[i]);
            max[i] = max[i].max(node.pos[i]);
        }
    }
    let mut gap = 0.0f32;
    if want >= 2 && min[0] <= max[0] {
        let (mut lo, mut hi) = (0.0f32, (0..3).map(|i| (max[i] - min[i]).powi(2)).sum::<f32>().sqrt());
        for _ in 0..SCALE_STEPS {
            let mid = (lo + hi) / 2.0;
            let mut trial = first;
            let got = hunt_starts_with(sht, count, &mut trial, &StartRules { apart: mid, ..base.clone() });
            if got.len() >= want {
                (lo, gap, best, after) = (mid, mid, got, trial);
            } else {
                hi = mid;
            }
        }
    }
    *rng = after;
    (best, gap)
}

/// The wound a team's plan has it die of at the start (`KillSelf BulletToChestFront`), if any
pub fn kills_itself(team: &crate::mission::Team) -> Option<&str> {
    team.plan.steps.iter().find_map(|l| {
        let mut words = l.split_whitespace();
        (words.next()? == "KillSelf").then(|| words.next()).flatten()
    })
}

/// The roles of a mission's characters, in the order `characters::place_terrorists` stands them
pub fn roles_of(teams: &[crate::mission::Team]) -> Vec<Role> {
    teams.iter().filter(|t| !t.starts.is_empty()).flat_map(|t| {
        let role = if kills_itself(t).is_some() { Role::Corpse } else if t.terrorists { Role::Terrorist } else { Role::Hostage };
        t.members.iter().map(move |_| role)
    }).collect()
}

/// The names of the characters that are not alive, in lowercase (for tests and the telemetry)
pub fn fallen(sim: &Sim) -> HashSet<String> {
    sim.npcs.iter().filter(|n| n.health.is_dead()).map(|n| n.name.to_ascii_lowercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::NpcState;
    use crate::mission::Difficulty;
    use crate::sim::characters::{Gait, Npc};
    use crate::sim::{Input, TICK};
    use std::rc::Rc;

    const HRC: &str = "HUMAN_CLASS_CONDITION HOSTAGES\nDESCRIPTION VC_GEN_RESCUE_ALL_HOSTAGES\nGOAL_TYPE PRIMARY_GOAL\nHAS_REACHED_EXTRACTION_ZONE 1\nNUMBER ALL\nRESULT PARTIAL_SUCCESS\n\
        HUMAN_CLASS_CONDITION TERRORISTS\nDESCRIPTION VC_GEN_KILL_ALL_TERRORISTS\nHAS_BEEN_KILLED 1\nNUMBER ALL\nRESULT NO_RESULT\nCOMPLETES 1 0\n\
        HUMAN_CLASS_CONDITION HOSTAGES\nDESCRIPTION VC_GEN_HOSTAGE_KILLED\nHAS_BEEN_KILLED 1\nNUMBER 1\nRESULT FAILURE\nFAILS_CONDITION 2 0\n";

    const RECON: &str = "OBJECT_CONDITION\nDESCRIPTION VC_GEN_BUG_PHONE\nOBJECT \"Telephone\"\nGOAL_TYPE PRIMARY_GOAL\nRESULT PARTIAL_SUCCESS\n\
        HUMAN_CLASS_CONDITION TEAM_MEMBERS\nDESCRIPTION VC_GEN_REACH_EXTRACTION_ZONE\nGOAL_TYPE PRIMARY_GOAL\nHAS_REACHED_EXTRACTION_ZONE 1\nNUMBER ALL\nRESULT PARTIAL_SUCCESS\nPREDECESSOR 0 1\n\
        TERRORIST_CASUALTY_COUNT\nDESCRIPTION VC_GEN_AVOID_TERRORISTS\nTHRESHOLD ANY\nKILLED_BY_TEAM 1\nRESULT FAILURE\nFAILS_CONDITION 2 0\n";

    fn npc(name: &str, at: V3) -> Npc {
        Npc { pos: at, floor: at[1], stance: Some(Stance::Kneel), name: name.into(), ..Npc::default() }
    }

    /// The demo room with a terrorist, a hostage, the operative at the south wall, and a zone at
    /// the north end; the rules' conditions as `text`
    fn room(text: &str, kind: Kind) -> Sim {
        use crate::collision::{CollisionWorld, Params};
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let npcs = vec![npc("Tango", [300.0, 0.0, 300.0]), npc("Hostage1", [0.0, 0.0, -250.0])];
        let mut sim = Sim::new(level, world, config, None, npcs);
        sim.add_player([0.0, 0.0, -350.0]);
        sim.god = true;
        sim.respawn = false;
        let zone = Zone::new([-100.0, 0.0, 300.0], [100.0, 0.0, 450.0]);
        sim.start_rules(MissionRules::new(kind, VicCond::parse(text), vec![Role::Terrorist, Role::Hostage], Some(zone)));
        sim
    }

    fn run(sim: &mut Sim, seconds: f32) {
        for _ in 0..(seconds / TICK) as usize {
            sim.tick(&[Input::default()], TICK);
        }
    }

    fn put(sim: &mut Sim, at: V3) {
        sim.players[0].player.pos = at;
    }

    fn kill(sim: &mut Sim, i: usize) {
        sim.npcs[i].health.hp = 0.0;
        sim.npcs[i].health.state = NpcState::Dead { motion: "thdu_1", start: sim.time };
    }

    fn care(sim: &Sim) -> Care {
        sim.rules.as_ref().unwrap().hostages[0].care
    }

    /// An operative and the hostage of his Escort team, 300 aside of him: it has joined him and walks up
    fn escorted(threat: bool) -> Sim {
        let mut sim = file_of(1, 60.0, 0);
        (sim.escort_follow, sim.hostage_follow) = (true, true);
        sim.npcs[1].terrorist_threat = threat;
        sim
    }

    #[test]
    fn a_captive_who_sees_an_escort_operative_leaves_his_captors() {
        for on in [false, true] {
            let mut sim = captors();
            sim.escort_follow = on;
            put(&mut sim, [400.0, 0.0, 150.0]);
            team_of(&mut sim, true, vec![0]);
            let at = sim.players[0].player.pos;
            face(&mut sim, 1, at);
            run(&mut sim, 0.3);
            assert_eq!(care(&sim), if on { Care::Following(0) } else { Care::Taken(0) }, "rule {on}");
        }
    }

    #[test]
    fn two_seconds_after_he_joins_an_operative_team_a_hostage_may_be_shot() {
        for on in [false, true] {
            let mut sim = escorted(true);
            sim.escort_follow = on;
            run(&mut sim, 1.0);
            assert!(matches!(care(&sim), Care::Following(_)) && !sim.npcs[1].fair_game);
            run(&mut sim, 2.0);
            assert_eq!(sim.npcs[1].fair_game, on);
        }
    }

    #[test]
    fn captors_who_run_to_cover_lose_him_and_captors_who_go_to_look_keep_him() {
        for on in [false, true] {
            // 0: they run to cover; 1: they go to look into a noise
            for how in 0..2 {
                let mut sim = captors();
                sim.escort_follow = on;
                for i in [0, 2] {
                    if how == 0 {
                        let until = sim.time + 60.0;
                        sim.npcs[i].mind.as_mut().unwrap().cover_run = Some(crate::sim::terrorist::CoverRun { to: [-400.0, 0.0, -400.0], point: None, crouch: false, cover: true, until, there: None });
                    } else {
                        busy(&mut sim, i, 0);
                    }
                }
                run(&mut sim, TICK * 1.1);
                let loses = if how == 0 { on } else { !on };
                assert_eq!(matches!(care(&sim), Care::Waiting), loses, "rule {on}, way {how}: {:?}", care(&sim));
            }
        }
    }

    #[test]
    fn two_hostages_behind_three_men_stand_at_places_of_their_own() {
        let mut sim = room(HRC, Kind::HostageRescue);
        (sim.escort_sight, sim.escort_known, sim.escort_follow) = (true, true, true);
        sim.npcs.push(npc("Hostage2", [-300.0, 0.0, -200.0]));
        sim.start_rules(MissionRules::new(Kind::HostageRescue, VicCond::parse(HRC), vec![Role::Terrorist, Role::Hostage, Role::Hostage], None));
        sim.add_player([0.0, 0.0, -200.0]);
        sim.add_player([0.0, 0.0, -50.0]);
        put(&mut sim, [0.0, 0.0, -350.0]);
        sim.npcs[1].pos = [300.0, 0.0, -200.0];
        for (i, s) in [(1, 1), (2, 1)] {
            let at = sim.players[s].player.pos;
            face(&mut sim, i, at);
        }
        // The first man leads and looks the way the file came from the south
        team_of(&mut sim, true, vec![2, 1, 0]);
        run(&mut sim, 10.0);
        let (a, b) = (sim.npcs[1].pos, sim.npcs[2].pos);
        assert!(sim.rules.as_ref().unwrap().hostages.iter().all(|h| matches!(h.care, Care::Following(_))));
        assert!(flat(a, b) > 40.0, "{a:?} {b:?}");
    }

    #[test]
    fn a_hostage_runs_beyond_400_and_one_behind_a_running_man_runs() {
        for on in [false, true] {
            let mut sim = escorted(true);
            sim.escort_follow = on;
            run(&mut sim, 0.1);
            let at = sim.npcs[1].pos;
            put(&mut sim, [at[0] - 450.0, 0.0, at[2]]);
            run(&mut sim, TICK * 3.0);
            assert!(sim.npcs[1].walking, "rule {on}");
            assert_eq!(sim.npcs[1].gait == Gait::Run, on, "rule {on} at 450");
        }
        let mut sim = escorted(true);
        run(&mut sim, 0.1);
        let at = sim.npcs[1].pos;
        put(&mut sim, [at[0] - 300.0, 0.0, at[2]]);
        run(&mut sim, TICK * 3.0);
        assert_eq!(sim.npcs[1].gait, Gait::Walk, "300 behind a standing man");
        let input = Input { forward: true, run: true, ..Input::default() };
        for _ in 0..(0.5 / TICK) as usize {
            sim.tick(&[input], TICK);
        }
        assert_eq!(sim.npcs[1].gait, Gait::Run, "behind a running man");
    }

    #[test]
    fn a_hostage_crouches_with_the_man_in_front_and_gets_up_with_him() {
        for on in [false, true] {
            let mut sim = escorted(true);
            sim.escort_follow = on;
            let down = Input { crouch: true, ..Input::default() };
            for _ in 0..(0.5 / TICK) as usize {
                sim.tick(&[down], TICK);
            }
            assert_eq!(sim.npcs[1].stance == Some(Stance::Squat), on, "rule {on}: {:?}", sim.npcs[1].stance);
            assert!(sim.npcs[1].walking, "rule {on}: he walks crouched");
            run(&mut sim, 3.0);
            assert_ne!(sim.npcs[1].stance, Some(Stance::Squat), "rule {on}");
        }
    }

    #[test]
    fn a_hostage_standing_by_his_man_looks_round() {
        for on in [false, true] {
            let mut sim = escorted(true);
            sim.escort_follow = on;
            run(&mut sim, 9.0);
            assert!(!sim.npcs[1].walking);
            let mut looks = 0;
            for _ in 0..(75.0 / TICK) as usize {
                let was = sim.npcs[1].gesture;
                sim.tick(&[Input::default()], TICK);
                if let Some((m, _)) = sim.npcs[1].gesture && sim.npcs[1].gesture != was && crate::sim::original_ai::is_look_around(m) {
                    looks += 1;
                }
            }
            assert_eq!(looks >= 1, on, "rule {on}: {looks}");
        }
    }

    #[test]
    fn once_close_a_hostage_stays_till_225_by_the_owners_rule() {
        for hold in [false, true] {
            let mut sim = escorted(true);
            sim.hostages_hold_back = hold;
            run(&mut sim, 5.0);
            assert!(!sim.npcs[1].walking);
            let at = sim.npcs[1].pos;
            put(&mut sim, [at[0] - 200.0, 0.0, at[2]]);
            run(&mut sim, TICK * 3.0);
            assert_eq!(sim.npcs[1].walking, !hold, "setting {hold}");
            put(&mut sim, [at[0] - 260.0, 0.0, at[2]]);
            run(&mut sim, TICK * 3.0);
            assert!(sim.npcs[1].walking, "setting {hold}: beyond 225");
        }
    }

    #[test]
    fn a_hostage_does_not_stay_behind_a_shut_door_or_on_another_floor() {
        for (shut, up) in [(false, 0.0), (true, 0.0), (false, 250.0)] {
            let mut sim = escorted(true);
            sim.hostages_hold_back = true;
            run(&mut sim, 5.0);
            assert!(!sim.npcs[1].walking);
            let at = sim.npcs[1].pos;
            let man = [at[0] - 160.0, up, at[2]];
            put(&mut sim, man);
            if shut {
                let x = at[0] - 80.0;
                sim.world = crate::collision::CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([x - 2.0, 0.0, at[2] - 50.0], [x + 2.0, 200.0, at[2] + 50.0]));
            }
            sim.tick(&[Input::default()], TICK);
            let stays = !shut && up == 0.0;
            assert_eq!(sim.npcs[1].walking, !stays, "shut {shut}, up {up}");
        }
    }

    #[test]
    fn a_hostage_who_joins_again_starts_his_follow_afresh() {
        let mut sim = escorted(true);
        sim.hostages_hold_back = true;
        run(&mut sim, 5.0);
        let h = &mut sim.rules.as_mut().unwrap().hostages[0];
        assert!(h.fol.close);
        h.detour = true;
        h.reset_follow();
        assert!(!h.fol.close && h.fol.following.is_none() && !h.detour);
    }

    #[test]
    fn a_hostage_far_from_everyone_waits() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.npcs[1].pos = [400.0, 0.0, -100.0];
        run(&mut sim, 1.0);
        assert_eq!(care(&sim), Care::Waiting);
        assert!(!sim.npcs[1].walking);
    }

    #[test]
    fn an_operative_coming_near_a_hostage_takes_them_along() {
        let mut sim = room(HRC, Kind::HostageRescue);
        // 100 away: near enough
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Following(0));
        // The operative walks off: the hostage comes after, and stops a little way behind
        for z in [-100.0, 100.0] {
            put(&mut sim, [0.0, 0.0, z]);
            run(&mut sim, 4.0);
        }
        let (h, p) = (sim.npcs[1].pos, sim.players[0].player.pos);
        let d = flat(h, p);
        assert!(d < FOLLOW_GAP + 40.0 && d > 40.0, "stopped {d} from them");
        assert!(!sim.npcs[1].walking);
    }

    /// With no way to the operative (they are past the room's east wall) the hostage walks into the
    /// wall: it stops there, out of the wall, instead of walking on the spot for ever
    #[test]
    fn a_hostage_with_no_way_through_a_wall_stops_against_it() {
        for rule in [false, true] {
            a_hostage_with_no_way_through_a_wall_stops_against_it_by(rule);
        }
    }

    /// `a_hostage_with_no_way_through_a_wall_stops_against_it`, with `Sim::area_floors` as `rule` says: before it the stop
    /// lasts till the man moves on, under it the hostage stands asking for a way again and again
    fn a_hostage_with_no_way_through_a_wall_stops_against_it_by(rule: bool) {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.area_floors = rule;
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Following(0));
        // East, away from the extraction zone, then past the east wall
        put(&mut sim, [300.0, 0.0, -250.0]);
        run(&mut sim, 4.0);
        put(&mut sim, [700.0, 0.0, -250.0]);
        run(&mut sim, 8.0);
        assert_eq!(care(&sim), Care::Following(0), "it gave up following, which shows nothing");
        let at = sim.npcs[1].pos;
        assert!(!sim.npcs[1].walking, "still walking at {at:?}");
        assert!(at[0] > 300.0 && at[0] <= 500.0 - 30.0, "not against the wall, out of it: {at:?}");
        run(&mut sim, 2.0);
        assert!(!sim.npcs[1].walking && flat(at, sim.npcs[1].pos) < 1.0, "set off again: {:?}", sim.npcs[1].pos);
    }

    /// A hostage sent on a way into the west wall while the man it follows stands still in the room: where it is 10 s on, with
    /// `Sim::area_floors` as `rule` says
    fn sent_into_a_wall(rule: bool) -> (V3, V3) {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.area_floors = rule;
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Following(0));
        put(&mut sim, [300.0, 0.0, -250.0]);
        run(&mut sim, 3.0);
        let man = sim.players[0].player.pos;
        assert!(flat(sim.npcs[1].pos, man) < FOLLOW_GAP + 1.0, "it came to the man first: {:?}", sim.npcs[1].pos);
        // Its way goes into the wall, and nothing the man does looks for another
        put(&mut sim, [300.0, 0.0, 250.0]);
        run(&mut sim, 0.2);
        let now = sim.time;
        let h = &mut sim.rules.as_mut().unwrap().hostages[0];
        h.path = vec![([-700.0, 0.0, 100.0], None)];
        h.goal = [300.0, 0.0, 250.0];
        h.repath_at = now + 1000.0;
        run(&mut sim, 10.0);
        (sim.npcs[1].pos, sim.players[0].player.pos)
    }

    /// Held up by men who stand in its way, a following hostage walks through them while its collision is off for that, and does
    /// not stand (`Sim::wall_strips`). The rule before stood for good, the way it was given being the same
    #[test]
    fn a_hostage_held_up_by_standing_men_walks_on_through_them() {
        for rule in [true, false] {
            let mut sim = room(HRC, Kind::HostageRescue);
            (sim.area_floors, sim.human_collision, sim.wall_strips, sim.hostage_follow) = (true, true, rule, true);
            run(&mut sim, 0.1);
            put(&mut sim, [300.0, 0.0, -250.0]);
            run(&mut sim, 3.0);
            // The man goes on along the line from the hostage to him, and three stand across it
            let n = sim.npcs[1].pos;
            let to = [n[0], 0.0, n[2] + 450.0];
            for x in [-70.0, 0.0, 70.0] {
                sim.add_player([n[0] + x, 0.0, n[2] + 150.0]);
            }
            put(&mut sim, to);
            // It was stuck on the same way once already
            for _ in 0..(12.0 / TICK) as usize {
                let (feet, man) = (sim.npcs[1].pos, sim.players[0].player.pos);
                let way = sim.hostage_way(feet, man, &mut false);
                let h = &mut sim.rules.as_mut().unwrap().hostages[0];
                if !h.stuck {
                    h.stuck_way = way;
                }
                run(&mut sim, TICK);
            }
            let d = flat(sim.npcs[1].pos, sim.players[0].player.pos);
            assert_eq!(d < FOLLOW_CLOSE, rule, "rule {rule}: it stands at {:?}, {d} from the man", sim.npcs[1].pos);
        }
    }

    /// A hostage whose way leads up a ledge climbs it as anyone does and goes on after the man it follows (`Sim::wall_strips`).
    /// The rule before left it standing at the foot
    #[test]
    fn a_following_hostage_climbs_a_ledge_on_its_way() {
        crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
        for rule in [true, false] {
            let mut sim = room(HRC, Kind::HostageRescue);
            (sim.area_floors, sim.human_collision, sim.wall_strips, sim.hostage_follow) = (true, true, rule, true);
            (sim.ledge_climb, sim.ledge_measure) = (true, true);
            sim.world.add_ledge(-100.0, 90.0, 490.0, 350.0);
            sim.spawns.push([0.0, 90.0, 100.0]);
            run(&mut sim, 0.1);
            assert_eq!(care(&sim), Care::Following(0));
            put(&mut sim, [0.0, 90.0, 150.0]);
            let mut climbed = false;
            for _ in 0..(12.0 / TICK) as usize {
                run(&mut sim, TICK);
                climbed |= sim.npcs[1].gesture.is_some_and(|g| g.0 == "tmcl_9");
            }
            let n = &sim.npcs[1];
            assert_eq!(climbed, rule, "rule {rule}: the climb's motion");
            assert_eq!((n.floor - 90.0).abs() < 1.0, rule, "rule {rule}: its feet are at {}", n.floor);
            assert_eq!(flat(n.pos, sim.players[0].player.pos) < FOLLOW_CLOSE + 1.0, rule, "rule {rule}: it stands at {:?}", n.pos);
            assert!(n.gesture.is_none(), "still in the motion");
        }
    }

    // UNLIMITED PRACTICE: the mission won, the man still walks and the hostage still comes after him; without it play stops.
    // The outcome stays what it was.
    #[test]
    fn with_unlimited_practice_play_goes_on_after_the_mission_is_won() {
        for on in [true, false] {
            let mut sim = room(HRC, Kind::HostageRescue);
            sim.play_on = on;
            run(&mut sim, 0.1);
            sim.tell_hostage(1, Care::Following(0));
            let ended = sim.time;
            sim.rules.as_mut().unwrap().ended = Some(ended);
            let (man, hostage) = (sim.players[0].player.pos, sim.npcs[1].pos);
            let ahead = Input { forward: true, ..Input::default() };
            (0..(3.0 / TICK) as usize).for_each(|_| drop(sim.tick(&[ahead], TICK)));
            let walked = flat(sim.players[0].player.pos, man);
            assert_eq!(walked > 50.0, on, "practice {on}: the man went {walked}");
            put(&mut sim, [0.0, 0.0, 300.0]);
            run(&mut sim, 5.0);
            let came = flat(sim.npcs[1].pos, hostage);
            assert_eq!(came > 50.0, on, "practice {on}: the hostage went {came}");
            assert_eq!(sim.rules.as_ref().unwrap().ended, Some(ended));
        }
    }

    /// The terrorist of `room` or `ladder_room` sent from `from` to `to`, blind to the player, by the walking grid
    fn send_guard(sim: &mut Sim, from: V3, to: V3) {
        let mut mind = crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 0.0, crate::sim::aim::MP5K, 30, 3);
        (sim.npcs[0].pos, sim.npcs[0].floor, sim.npcs[0].mind) = (from, from[1], Some(mind.clone()));
        run(sim, TICK);
        let rooms = sim.rooms_at(from, None);
        mind.path = sim.way_to(from, &rooms, to).unwrap_or_default();
        sim.npcs[0].mind = Some(mind);
    }

    fn guard_at(sim: &Sim, i: usize, to: V3) -> bool {
        let n = &sim.npcs[i];
        n.ladder.is_none() && flat(n.pos, to) < 80.0 && (n.floor - to[1]).abs() < 1.0
    }

    const GUARD_FOOT: V3 = [200.0, 0.0, -300.0];

    #[test]
    fn a_guard_climbs_a_ladder_on_his_way() {
        for rule in [true, false] {
            let (mut sim, _) = ladder_room(true);
            sim.terrorist_climb = rule;
            send_guard(&mut sim, GUARD_FOOT, UP);
            let (there, log) = run_until(&mut sim, 30.0, |s| guard_at(s, 0, UP));
            let n = &sim.npcs[0];
            assert_eq!(there, rule, "rule {rule}: he stands at {:?}, path {:?}; {log:?}", n.pos, n.mind.as_ref().map(|m| &m.path));
            assert_eq!(log.iter().any(|l| l.contains("gets on ladder hold from the foot")), rule, "{log:?}");
            assert_eq!(log.iter().any(|l| l.contains("gets off ladder hold at the top")), rule, "{log:?}");
        }
    }

    #[test]
    fn a_guard_climbs_down_a_ladder_on_his_way() {
        let (mut sim, _) = ladder_room(true);
        sim.terrorist_climb = true;
        send_guard(&mut sim, UP, GUARD_FOOT);
        assert!(run_until(&mut sim, 30.0, |s| guard_at(s, 0, GUARD_FOOT)).0, "{:?} {}", sim.npcs[0].pos, sim.npcs[0].floor);
    }

    #[test]
    fn a_guard_climbs_a_ledge_on_his_way() {
        crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
        for rule in [true, false] {
            let mut sim = room(HRC, Kind::HostageRescue);
            (sim.area_floors, sim.wall_strips, sim.ledge_climb, sim.ledge_measure, sim.terrorist_climb) = (true, true, true, true, rule);
            sim.world.add_ledge(-100.0, 90.0, 490.0, 350.0);
            sim.spawns.push([0.0, 90.0, 100.0]);
            let to = [200.0, 90.0, 100.0];
            send_guard(&mut sim, GUARD_FOOT, to);
            // The demo room's grid has no way up this ledge (a hostage goes straight at it for want of one)
            sim.npcs[0].mind.as_mut().unwrap().path = vec![(to, None)];
            let mut climbed = false;
            for _ in 0..(12.0 / TICK) as usize {
                run(&mut sim, TICK);
                climbed |= sim.npcs[0].gesture.is_some_and(|g| g.0 == "tmcl_9");
            }
            assert_eq!(climbed, rule, "rule {rule}: the climb's motion");
            assert_eq!(guard_at(&sim, 0, to), rule, "rule {rule}: he stands at {:?}", sim.npcs[0].pos);
            assert!(sim.npcs[0].gesture.is_none(), "still in the motion");
        }
    }

    // The strip of the level's file lies further along his line than a climb reaches, with the ledge itself in reach
    #[test]
    fn a_walker_presses_for_a_ledge_by_its_strip_anywhere_on_his_line() {
        crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
        // `from`: his place; `wall`: a wall stands further along, which leaves the whole line blocked
        for (rule, from, to, wall, want) in [
            (true, -80.0, 200.0, false, true),
            (false, -80.0, 200.0, false, false),
            (true, -80.0, -10.0, false, false),
            // A ledge within the climb's reach is pressed at whatever lies beyond
            (true, -60.0, 200.0, true, true),
            (false, -60.0, 200.0, true, true),
            // Out of reach, with the line blocked, it is not
            (true, -80.0, 200.0, true, false),
        ] {
            let mut sim = room(HRC, Kind::HostageRescue);
            (sim.area_floors, sim.wall_strips, sim.ledge_climb, sim.ledge_measure, sim.terrorist_climb) = (true, true, true, true, true);
            sim.yield_legs = rule;
            sim.world.add_ledge(-50.0, 90.0, 450.0, 300.0);
            // The level file's floors and its strip, at z 0: 80 ahead of him
            let floors = [[-500.0, -500.0, 500.0, 0.0, 0.0], [-500.0, 0.0, 500.0, 500.0, 90.0]];
            let strip = crate::sht::Wall { flags: 0, bottom: 0.0, top: 90.0, from: [-500.0, 0.0], to: [500.0, 0.0], normal: [0.0, 1.0] };
            let far = crate::sht::Wall { flags: 0, bottom: 90.0, top: 500.0, from: [-500.0, 150.0], to: [500.0, 150.0], normal: [0.0, 1.0] };
            let strips = if wall { vec![strip, far] } else { vec![strip] };
            sim.sht = Some(crate::sim::sweep::tests::area_over([-500.0, -500.0, 500.0, 500.0], &floors, strips).into());
            (sim.npcs[0].pos, sim.npcs[0].floor, sim.npcs[0].yaw) = ([0.0, 0.0, from], 0.0, 0.0);
            let climb = sim.walker_starts_climb(0, [0.0, 90.0, to], TICK);
            assert_eq!(climb.is_some(), want, "rule {rule}, from {from} to z {to}, wall {wall}");
        }
    }

    // On a ladder a guard does nothing but climb; killed there he drops to its foot
    #[test]
    fn a_guard_on_a_ladder_only_climbs_and_killed_there_drops() {
        let (mut sim, ladder) = ladder_room(true);
        sim.terrorist_climb = true;
        send_guard(&mut sim, GUARD_FOOT, UP);
        let mid = |s: &Sim| s.npcs[0].ladder.is_some() && s.npcs[0].floor > 100.0 && s.npcs[0].floor < 200.0;
        assert!(run_until(&mut sim, 20.0, mid).0, "{:?}", sim.npcs[0].pos);
        // The man stands in plain sight: the guard neither aims nor turns to him
        sim.npcs[0].mind.as_mut().unwrap().sight = 4000.0;
        put(&mut sim, GUARD_FOOT);
        let floor = sim.npcs[0].floor;
        run(&mut sim, 0.5);
        assert!(!sim.npcs[0].aiming && sim.npcs[0].floor > floor, "{} then {}", floor, sim.npcs[0].floor);
        kill(&mut sim, 0);
        sim.fell(0, crate::combat::Facing::Back);
        run(&mut sim, 3.0);
        let n = &sim.npcs[0];
        assert!(n.ladder.is_none() && !sim.ladder_busy(ladder, 0));
        assert!(n.floor.abs() < 1.0, "his body hangs at {:?}", n.pos);
    }

    // The climbs two mission plans have no way round: a patrol up out of the water by a ledge of 70, and a guard up a
    // tower by its ladder. A terrorist sent from the foot to the head. Needs the game's data.
    #[test]
    fn the_climbs_two_plans_need_are_walked_on_their_levels() {
        use crate::{mission, score};
        for (file, from, to) in [
            ("data/mission/BT03_RCNMed.mdf", [29750.0, 33517.0, 35904.0], [29624.0, 33587.0, 35661.0]),
            ("data/mission/RM13_ASLHard.mdf", [30495.0, 32437.0, 33470.0], [30843.0, 32867.0, 33467.0]),
        ] {
            if !std::path::Path::new(file).exists() {
                continue;
            }
            for rule in [false, true] {
                let m = score::Mission { label: file.into(), file: file.into() };
                let mut game = score::live_mission_game(&m, 1, score::Ai::Original, score::elite_switches("", false).unwrap(), mission::Difficulty::Hard).unwrap();
                let sim = &mut game.sim;
                sim.terrorist_climb = rule;
                (sim.god, sim.respawn) = (true, false);
                // The grid made with the mission went by the rules as they were then
                (sim.nav, sim.ready_nav) = (None, None);
                let inputs = vec![Input::default(); sim.players.len()];
                let guard = sim.npcs.iter().position(|n| n.mind.is_some() && n.in_play()).unwrap();
                for n in &mut sim.npcs {
                    n.mind = None;
                }
                let mind = crate::sim::terrorist::Mind::new(mission::Alertness::Bored, 0.4, 0.3, 0.0, crate::sim::aim::MP5K, 30, 3);
                let n = &mut sim.npcs[guard];
                (n.pos, n.floor, n.mind, n.walk_rooms) = (from, from[1], Some(mind.clone()), Default::default());
                sim.tick(&inputs, TICK);
                let rooms = sim.rooms_at(from, None);
                let way = sim.way_to(from, &rooms, to);
                let mut mind = mind;
                mind.path = way.clone().unwrap_or_else(|| vec![(to, None)]);
                sim.npcs[guard].mind = Some(mind);
                let mut there = false;
                for _ in 0..(40.0 / TICK) as usize {
                    sim.tick(&inputs, TICK);
                    let n = &sim.npcs[guard];
                    there |= n.ladder.is_none() && flat(n.pos, to) < 80.0 && (n.floor - to[1]).abs() < 30.0;
                }
                let n = &sim.npcs[guard];
                assert_eq!(there, rule, "{file} rule {rule}: he is at {:?} floor {}; the way was {way:?}", n.pos, n.floor);
            }
        }
    }

    /// The demo room with a ledge 300 up north of z = -100 and a ladder strip of the level's file up its face; the hostage
    /// follows the man in slot 0
    fn ladder_room(rule: bool) -> (Sim, usize) {
        // The terrorists' condition alone: a hostage's death decides nothing, so play goes on past it
        let mut sim = room(&HRC[HRC.find("HUMAN_CLASS_CONDITION TERRORISTS").unwrap()..HRC.rfind("HUMAN_CLASS_CONDITION HOSTAGES").unwrap()], Kind::HostageRescue);
        (sim.area_floors, sim.human_collision, sim.wall_strips, sim.hostage_follow) = (true, true, true, true);
        (sim.ledge_climb, sim.ledge_measure, sim.hostage_ladders, sim.rainbow_deaths) = (true, true, rule, true);
        sim.world.add_wall(-100.0, 300.0, 490.0);
        sim.world.add_room_floor(1, 300.0, -100.0, 250.0);
        let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [-50.0, -100.0], to: [50.0, -100.0], normal: [0.0, -1.0] };
        let world = &sim.world;
        let ladder = crate::ladder::Ladder::from_wall("hold", &wall, world.params().height, crate::ladder::StripMotions::fallback(), true, |x, z, y| world.ground_at(x, z, y)).unwrap();
        sim.set_strip_ladders(Some(vec![ladder]));
        sim.set_ladder_walls(true);
        sim.spawns.push([0.0, 300.0, 100.0]);
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Following(0));
        (sim, 0)
    }

    const UP: V3 = [0.0, 300.0, 150.0];
    const DOWN: V3 = [0.0, 0.0, -350.0];

    /// Ticks until `done`, or `seconds` pass; whether it was, with the log lines
    fn run_until(sim: &mut Sim, seconds: f32, done: impl Fn(&Sim) -> bool) -> (bool, Vec<String>) {
        let mut log = Vec::new();
        for _ in 0..(seconds / TICK) as usize {
            for e in sim.tick(&[Input::default(), Input::default()], TICK) {
                if let crate::sim::Event::Log(line) = e {
                    log.push(line);
                }
            }
            if done(sim) {
                return (true, log);
            }
        }
        (false, log)
    }

    fn halfway(sim: &Sim) -> bool {
        sim.npcs[1].ladder.is_some() && sim.npcs[1].floor > 100.0 && sim.npcs[1].floor < 200.0
    }

    /// Off the ladder, on a floor at `y`, standing and alive
    fn assert_off_at(sim: &Sim, y: f32) {
        let n = &sim.npcs[1];
        assert!(n.ladder.is_none(), "still on the ladder at {:?}", n.pos);
        assert!((n.floor - y).abs() < 1.0, "her feet are at {} of {:?}, not {y}", n.floor, n.pos);
        assert!(n.stance.is_none_or(|s| s == Stance::Stand));
    }

    #[test]
    fn a_following_hostage_climbs_a_ladder_after_her_man_and_the_log_says_so() {
        for rule in [true, false] {
            let (mut sim, _) = ladder_room(rule);
            put(&mut sim, UP);
            let (there, log) = run_until(&mut sim, 30.0, |s| s.npcs[1].ladder.is_none() && flat(s.npcs[1].pos, UP) < FOLLOW_CLOSE + 1.0 && s.npcs[1].floor > 299.0);
            let h = &sim.rules.as_ref().unwrap().hostages[0];
            assert_eq!(there, rule, "rule {rule}: she stands at {:?} floor {} path {:?} stuck {} stopped {}", sim.npcs[1].pos, sim.npcs[1].floor, h.path, h.stuck, h.stopped);
            assert_eq!(log.iter().any(|l| l.contains("hostage Hostage1 gets on ladder hold from the foot")), rule, "{log:?}");
            assert_eq!(log.iter().any(|l| l.contains("hostage Hostage1 gets off ladder hold at the top")), rule, "{log:?}");
        }
    }

    /// Under `Sim::ladder_motions` a hostage gets on and off by the same motions as a man
    #[test]
    fn a_following_hostage_climbs_by_the_begin_and_end_motions() {
        if crate::ladder::LadderMotions::get(false).is_none() {
            return;
        }
        let (mut sim, _) = ladder_room(true);
        sim.ladder_motions = true;
        sim.players[0].player.pos = UP;
        let (mut began, mut ended) = (false, false);
        for _ in 0..(30.0 / TICK) as usize {
            sim.tick(&[Input::default(), Input::default()], TICK);
            let phase = sim.npcs[1].ladder.map(|l| l.phase);
            began |= matches!(phase, Some(crate::ladder::Phase::Begin { .. }));
            ended |= matches!(phase, Some(crate::ladder::Phase::End { .. }));
            if ended && phase.is_none() {
                break;
            }
        }
        assert!(began && ended && sim.npcs[1].floor > 299.0, "{began} {ended} at {:?}", sim.npcs[1].pos);
    }

    #[test]
    fn a_following_hostage_climbs_down_a_ladder_after_her_man() {
        let (mut sim, _) = ladder_room(true);
        put(&mut sim, UP);
        assert!(run_until(&mut sim, 30.0, |s| s.npcs[1].ladder.is_none() && s.npcs[1].floor > 299.0).0);
        run(&mut sim, 3.0);
        put(&mut sim, DOWN);
        let (there, log) = run_until(&mut sim, 30.0, |s| s.npcs[1].ladder.is_none() && s.npcs[1].floor < 1.0);
        assert!(there, "she stands at {:?}", sim.npcs[1].pos);
        assert!(log.iter().any(|l| l.contains("gets on ladder hold from the top")) && log.iter().any(|l| l.contains("gets off ladder hold at the foot")), "{log:?}");
    }

    /// Where the grid has no way, a follower walks straight at its man: never off a floor on to one further down
    #[test]
    fn a_follower_walking_straight_at_its_man_never_steps_off_a_floor() {
        for on in [true, false] {
            // No way over the ladder, so none down from the ledge
            let (mut sim, _) = ladder_room(false);
            sim.follow_floor = on;
            (sim.npcs[1].pos, sim.npcs[1].floor) = ([0.0, 300.0, 100.0], 300.0);
            put(&mut sim, DOWN);
            let (fell, _) = run_until(&mut sim, 10.0, |s| s.npcs[1].floor < 299.0);
            assert_eq!(fell, !on, "rule {on}: at {:?} floor {}", sim.npcs[1].pos, sim.npcs[1].floor);
        }
    }

    /// What a hostage wears slows its walk after its man
    #[test]
    fn a_hostage_walks_slower_for_what_it_wears() {
        let travel = |rule: bool| {
            let (mut sim, _) = ladder_room(false);
            sim.load_pace = rule;
            sim.npcs[1].gear_load = 320;
            (sim.npcs[1].pos, sim.npcs[1].floor) = ([250.0, 0.0, -350.0], 0.0);
            put(&mut sim, [-300.0, 0.0, -350.0]);
            run_until(&mut sim, 0.2, |_| false);
            let from = sim.npcs[1].pos;
            run_until(&mut sim, 0.5, |_| false);
            let went = flat(sim.npcs[1].pos, from);
            assert!(went > 50.0, "she went {went} to {:?}, {:?}", sim.npcs[1].pos, care(&sim));
            went
        };
        let (free, loaded) = (travel(false), travel(true));
        assert!((loaded / free - 1.0 / 1.4).abs() < 0.05, "{loaded} of {free}");
    }

    /// While the man it follows is on a ladder, a follower goes for where he last stood, not for where he hangs
    #[test]
    fn a_follower_goes_for_where_its_man_last_stood_while_he_is_on_a_ladder() {
        for on in [true, false] {
            let (mut sim, ladder) = ladder_room(true);
            sim.follow_floor = on;
            sim.add_player([200.0, 0.0, -300.0]);
            put(&mut sim, [0.0, 0.0, -350.0]);
            run(&mut sim, 3.0);
            let stood = sim.npcs[1].pos;
            sim.players[0].ladder = Some(crate::ladder::OnLadder { index: ladder, phase: crate::ladder::Phase::On { y: 250.0 }, lateral: 0.0, going_up: true });
            sim.players[0].player.pos = [0.0, 250.0, -110.0];
            run_until(&mut sim, 3.0, |_| false);
            let went = flat(sim.npcs[1].pos, stood);
            assert_eq!(went < 1.0, on, "rule {on}: she went {went} to {:?}", sim.npcs[1].pos);
        }
    }

    /// The man led may be any slot, one the player does not play
    #[test]
    fn a_hostage_follows_any_man_up_a_ladder() {
        let (mut sim, _) = ladder_room(true);
        sim.add_player(UP);
        sim.tell_hostage(1, Care::Following(1));
        assert!(run_until(&mut sim, 30.0, |s| s.npcs[1].ladder.is_none() && s.npcs[1].floor > 299.0).0, "at {:?}", sim.npcs[1].pos);
    }

    #[test]
    fn a_hostage_waits_for_a_ladder_a_man_is_on_and_a_man_waits_for_the_one_she_is_on() {
        let (mut sim, ladder) = ladder_room(true);
        sim.add_player([0.0, 0.0, -150.0]);
        let on = crate::ladder::OnLadder { index: ladder, phase: crate::ladder::Phase::On { y: 150.0 }, lateral: 0.0, going_up: true };
        sim.players[1].ladder = Some(on);
        put(&mut sim, UP);
        assert!(!run_until(&mut sim, 10.0, |s| s.npcs[1].ladder.is_some()).0, "she got on beside him");
        assert!(sim.npcs[1].pos[2] > -180.0, "she walked to its foot: {:?}", sim.npcs[1].pos);
        sim.players[1].ladder = None;
        sim.players[1].player.pos = [200.0, 0.0, -300.0];
        assert!(!sim.ladder_busy(ladder, 1));
        assert!(run_until(&mut sim, 10.0, halfway).0);
        assert!(sim.ladder_busy(ladder, 1), "a man of a team waits for her");
        assert!(sim.ladder_busy(ladder, 0), "and so does the one she follows");
    }

    #[test]
    fn a_hostage_told_to_stay_handed_on_or_freed_on_a_ladder_climbs_off_it() {
        for what in ["told to stay", "handed to another", "her man fallen", "freed"] {
            let (mut sim, _) = ladder_room(true);
            sim.add_player([200.0, 0.0, -300.0]);
            put(&mut sim, UP);
            assert!(run_until(&mut sim, 20.0, halfway).0, "{what}");
            match what {
                "told to stay" => sim.tell_hostage(1, Care::Staying),
                "handed to another" => sim.tell_hostage(1, Care::Following(1)),
                "her man fallen" => sim.players[0].respawn_at = Some(f32::INFINITY),
                _ => sim.tell_hostage(1, Care::Taken(0)),
            }
            if what == "freed" {
                kill(&mut sim, 0);
            }
            assert!(run_until(&mut sim, 20.0, |s| s.npcs[1].ladder.is_none()).0, "{what}: at {:?}", sim.npcs[1].pos);
            // With another man to go to (told of one, or taken on by the one near), who stands below, she goes down to him
            let below = matches!(what, "handed to another" | "her man fallen");
            assert_off_at(&sim, if below { 0.0 } else { 300.0 });
            assert!(sim.npcs[1].health.hp > 0.0, "{what}");
        }
    }

    #[test]
    fn a_hostage_taken_off_a_ladder_in_the_air_falls() {
        if crate::test_data_missing() {
            return;
        }
        for what in ["the motions switched off", "the ladder gone"] {
            let (mut sim, _) = ladder_room(true);
            sim.ladder_motions = true;
            put(&mut sim, UP);
            assert!(run_until(&mut sim, 20.0, halfway).0, "{what}");
            // Nobody above to climb after
            sim.tell_hostage(1, Care::Staying);
            match what {
                "the ladder gone" => sim.set_strip_ladders(Some(Vec::new())),
                _ => sim.ladder_motions = false,
            }
            assert!(run_until(&mut sim, 3.0, |s| s.npcs[1].ladder.is_none() && s.npcs[1].floor.abs() < 1.0).0, "{what}: she hangs at {:?}", sim.npcs[1].pos);
        }
    }

    // A man standing on in her way to the ladder refuses her as he would a man: she walks on at it, and they are got
    // apart as any two who meet are
    #[test]
    fn a_following_hostage_refused_her_ladder_mount_walks_on_and_gets_up() {
        if crate::ladder::LadderMotions::get(false).is_none() {
            return;
        }
        let (mut sim, ladder) = ladder_room(true);
        sim.ladder_motions = true;
        let l = sim.ladders[ladder].clone();
        put(&mut sim, UP);
        // Behind the place of getting on, away from the wall
        let spot = l.mount_spot(crate::ladder::End::Bottom);
        let at = l.stand(0.0, 0.0);
        let d = [at[0] - spot[0], at[2] - spot[2]];
        let len = d[0].hypot(d[1]);
        (sim.god, sim.player_bodies) = (true, true);
        // He steps in behind her as she comes to where she would press use
        assert!(run_until(&mut sim, 20.0, |s| flat(s.npcs[1].pos, spot) < 40.0).0, "she did not come to the ladder");
        sim.add_player([at[0] + d[0] / len * 68.0, 0.0, at[2] + d[1] / len * 68.0]);
        let feet = [sim.npcs[1].pos[0], sim.npcs[1].floor, sim.npcs[1].pos[2]];
        assert!(sim.ladder_way_blocked(crate::eventlog::Actor::Npc(1), feet, at), "the man does not refuse her");
        assert!(sim.npcs[1].ladder.is_none());
        assert!(run_until(&mut sim, 20.0, |s| s.npcs[1].ladder.is_some()).0, "she stands at {:?}", sim.npcs[1].pos);
    }

    // Switched off, or the list replaced, in any phase: she is on it by the older rules or comes down
    #[test]
    fn a_hostage_on_a_ladder_that_changes_under_her_climbs_on_or_falls() {
        if crate::ladder::LadderMotions::get(false).is_none() {
            return;
        }
        for stage in ["begin", "climb", "end"] {
            let (mut sim, _) = ladder_room(true);
            sim.ladder_motions = true;
            put(&mut sim, UP);
            let in_stage = |s: &Sim| match s.npcs[1].ladder.map(|l| l.phase) {
                Some(crate::ladder::Phase::Begin { .. }) => stage == "begin",
                Some(crate::ladder::Phase::End { .. }) => stage == "end",
                Some(_) => stage == "climb" && halfway(s),
                None => false,
            };
            assert!(run_until(&mut sim, 20.0, in_stage).0, "{stage}");
            sim.tell_hostage(1, Care::Staying);
            sim.ladder_motions = false;
            run_until(&mut sim, 5.0, |_| false);
            let floor = sim.npcs[1].floor;
            assert!(sim.npcs[1].ladder.is_some() || floor.abs() < 2.0 || (floor - 300.0).abs() < 2.0, "{stage}: hangs at {:?}", sim.npcs[1].pos);
        }
    }

    // The motions switched off and her ladder gone before her next tick, while she is in the end motion: she falls
    #[test]
    fn a_hostage_in_the_end_motion_falls_when_motions_and_ladder_go_together() {
        if crate::ladder::LadderMotions::get(false).is_none() {
            return;
        }
        let (mut sim, _) = ladder_room(true);
        sim.ladder_motions = true;
        put(&mut sim, UP);
        let ending = |s: &Sim| s.npcs[1].ladder.is_some_and(|l| matches!(l.phase, crate::ladder::Phase::End { .. })) && s.npcs[1].floor > 100.0;
        assert!(run_until(&mut sim, 30.0, ending).0);
        sim.tell_hostage(1, Care::Staying);
        sim.ladder_motions = false;
        sim.set_strip_ladders(Some(Vec::new()));
        assert!(run_until(&mut sim, 3.0, |s| s.npcs[1].ladder.is_none() && s.npcs[1].floor.abs() < 1.0).0, "she hangs at {:?}", sim.npcs[1].pos);
    }

    // A hostage whose every landing the level blocks gives the way up as a man of the AI's does, and comes down
    #[test]
    fn a_hostage_with_no_room_to_get_off_comes_down_again() {
        if crate::ladder::LadderMotions::get(false).is_none() {
            return;
        }
        let (mut sim, _) = ladder_room(true);
        sim.ladder_motions = true;
        sim.world.add_wall(-75.0, 500.0, 490.0);
        put(&mut sim, UP);
        assert!(run_until(&mut sim, 30.0, |s| s.npcs[1].floor > 150.0 && s.npcs[1].ladder.is_some()).0, "never climbed");
        assert!(run_until(&mut sim, 30.0, |s| s.npcs[1].ladder.is_none()).0, "she hangs at {:?}", sim.npcs[1].pos);
        assert!(sim.npcs[1].floor < 10.0, "off at {:?}", sim.npcs[1].pos);
    }

    // Without the rule a replaced list leaves a hostage as before: off it, and no fall of hers
    #[test]
    fn without_the_ladder_motions_a_replaced_list_starts_no_fall() {
        let (mut sim, _) = ladder_room(true);
        put(&mut sim, UP);
        assert!(run_until(&mut sim, 20.0, halfway).0);
        sim.set_strip_ladders(Some(Vec::new()));
        run_until(&mut sim, 1.0, |_| false);
        assert!(sim.npcs[1].ladder.is_none() && sim.npcs[1].drop.is_none(), "{:?}", sim.npcs[1].drop);
    }

    #[test]
    fn a_hostages_ladder_climb_does_not_go_on_after_the_round_is_over() {
        if crate::ladder::LadderMotions::get(false).is_none() {
            return;
        }
        let (mut sim, _) = ladder_room(true);
        sim.ladder_motions = true;
        put(&mut sim, UP);
        assert!(run_until(&mut sim, 20.0, halfway).0);
        let (at, floor) = (sim.npcs[1].pos, sim.npcs[1].floor);
        sim.frozen = true;
        run_until(&mut sim, 2.0, |_| false);
        assert_eq!((sim.npcs[1].pos, sim.npcs[1].floor), (at, floor));
    }

    // Under `ladder_motions` nothing reserves a ladder: she gets on while a man is far up it
    #[test]
    fn under_the_ladder_motions_a_hostage_does_not_wait_for_a_ladder_a_man_is_on() {
        if crate::test_data_missing() {
            return;
        }
        let (mut sim, ladder) = ladder_room(true);
        sim.ladder_motions = true;
        sim.add_player([0.0, 0.0, -150.0]);
        sim.players[1].ladder = Some(crate::ladder::OnLadder { index: ladder, phase: crate::ladder::Phase::On { y: 250.0 }, lateral: 0.0, going_up: true });
        sim.players[1].player.pos = [0.0, 250.0, -122.5];
        put(&mut sim, UP);
        assert!(run_until(&mut sim, 10.0, |s| s.npcs[1].ladder.is_some()).0, "she waited at {:?}", sim.npcs[1].pos);
    }

    // A hostage on a ladder gives way as any man does: she climbs down from under the man she follows coming down
    #[test]
    fn a_hostage_on_a_ladder_climbs_away_from_a_senior_man() {
        if crate::test_data_missing() {
            return;
        }
        let (mut sim, ladder) = ladder_room(true);
        (sim.ladder_motions, sim.human_collision) = (true, true);
        put(&mut sim, UP);
        assert!(run_until(&mut sim, 20.0, halfway).0);
        let at = [sim.npcs[1].pos[0], sim.npcs[1].floor, sim.npcs[1].pos[2]];
        sim.add_player([200.0, 0.0, -300.0]);
        sim.players[1].player.pos = [at[0], at[1] + 160.0, at[2]];
        sim.players[1].ladder = Some(crate::ladder::OnLadder { index: ladder, phase: crate::ladder::Phase::On { y: at[1] + 160.0 }, lateral: 0.0, going_up: false });
        let back = Input { back: true, ..Input::default() };
        let mut least = at[1];
        for _ in 0..(3.0 / TICK) as usize {
            sim.tick(&[Input::default(), back], TICK);
            least = least.min(sim.npcs[1].floor);
        }
        assert!(least < at[1] - 20.0, "she stayed at {least}, from {}", at[1]);
    }

    #[test]
    fn a_hostage_killed_on_a_ladder_drops_to_the_floor() {
        let (mut sim, ladder) = ladder_room(true);
        put(&mut sim, UP);
        assert!(run_until(&mut sim, 20.0, halfway).0);
        kill(&mut sim, 1);
        sim.fell(1, crate::combat::Facing::Back);
        run(&mut sim, 3.0);
        let n = &sim.npcs[1];
        assert!(n.ladder.is_none() && !sim.ladder_busy(ladder, 0));
        assert!(n.floor.abs() < 1.0, "her body hangs at {:?}", n.pos);
        assert!(matches!(n.health.state, NpcState::Dead { motion, .. } if motion == crate::sim::characters::LADDER_FALL));
    }

    #[test]
    fn a_hostage_wounded_on_a_ladder_climbs_on() {
        let (mut sim, _) = ladder_room(true);
        put(&mut sim, UP);
        assert!(run_until(&mut sim, 20.0, halfway).0);
        sim.npcs[1].health.leg_wounds = 1;
        sim.npcs[1].health.state = NpcState::Reacting { motion: "thdu_1", start: sim.time };
        assert!(run_until(&mut sim, 20.0, |s| s.npcs[1].ladder.is_none()).0);
        assert_off_at(&sim, 300.0);
    }

    /// On a ladder she goes the way the man she follows goes on it: over her up, else down
    #[test]
    fn a_hostage_on_a_ladder_turns_back_with_the_man_she_follows() {
        let (mut sim, ladder) = ladder_room(true);
        put(&mut sim, UP);
        assert!(run_until(&mut sim, 20.0, halfway).0);
        let on = crate::ladder::OnLadder { index: ladder, phase: crate::ladder::Phase::On { y: 20.0 }, lateral: 0.0, going_up: false };
        sim.players[0].ladder = Some(on);
        put(&mut sim, [0.0, 20.0, -122.5]);
        assert!(run_until(&mut sim, 20.0, |s| s.npcs[1].ladder.is_none()).0);
        assert_off_at(&sim, 0.0);
    }

    #[test]
    fn a_man_who_runs_into_a_hostage_on_a_ladder_does_not_push_her_off_it() {
        let (mut sim, _) = ladder_room(true);
        put(&mut sim, UP);
        assert!(run_until(&mut sim, 20.0, halfway).0);
        let at = sim.npcs[1].pos;
        sim.add_player([at[0] + 10.0, sim.npcs[1].floor, at[2]]);
        run(&mut sim, TICK * 3.0);
        assert!((sim.npcs[1].pos[0] - at[0]).abs() < 0.1 && (sim.npcs[1].pos[2] - at[2]).abs() < 0.1, "pushed to {:?}", sim.npcs[1].pos);
    }

    /// M10 as a game plays it, with the hostage n17 alive in the ship's hold following the man in slot 0, the terrorists
    /// inert, and the ladder wall that is the hold's way out; none without the game data
    fn cl10_hold() -> Option<(Sim, usize, usize)> {
        let path = "data/map/cl10/cl10.map";
        if !std::path::Path::new(path).exists() {
            return None;
        }
        // Where she stands in the hold, for good, without the rule (the Rainbow Six mission's n17, whose file is a mod's)
        let at = [39763.0, 31857.0, 33161.0];
        let hostage = crate::net::proto::NpcSetup { pos: at, floor: at[1], yaw: 0.0, scale: [1.0; 3], stagger: 0.0, actor: None };
        let setup = crate::net::proto::Setup { map: path.to_string(), npcs: vec![hostage], ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        sim.use_live_ladders(&[]);
        crate::recording::Rules::live(&Default::default(), true, &[]).apply(&mut sim);
        let her = 0;
        for n in &mut sim.npcs {
            n.mind = None;
        }
        // The ladder up out of her hold: the nearest one that starts at her deck and climbs more than a ledge
        let ladder = (0..sim.ladders.len())
            .filter(|&k| (sim.ladders[k].bottom - at[1]).abs() < 60.0 && sim.ladders[k].top_floor - sim.ladders[k].bottom > 200.0)
            .min_by(|&a, &b| flat(sim.ladders[a].mid, at).total_cmp(&flat(sim.ladders[b].mid, at)))?;
        sim.add_player(at);
        sim.god = true;
        sim.respawn = false;
        let roles = vec![Role::Hostage];
        sim.start_rules(MissionRules::new(Kind::HostageRescue, VicCond::parse(""), roles, None));
        sim.tell_hostage(her, Care::Following(0));
        Some((sim, her, ladder))
    }

    /// Where the doctor of cl02 stood for good in some runs: at the end of a wall with a strip on each side, the first point
    /// of its way within reach already and the next one through the wall. Told to follow a man in the next room it backs out
    /// and goes after him (`Sim::hostage_backs_out`); the rule before left it standing
    #[test]
    fn a_hostage_stuck_at_a_walls_end_backs_out_and_goes_on() {
        let path = std::path::Path::new("data/map/cl02/cl02.map");
        if !path.exists() {
            return;
        }
        let strips = crate::sht::read_with_planes(path, &crate::map::read(path).unwrap()).unwrap();
        for at in [[33282.0, 32997.0, 27382.0f32], [33280.0, 32997.0, 27390.0], [33282.0, 32997.0, 27388.0]] {
            // By the follow step (`Sim::escort_follow`) he gets there too; without it only by backing out
            for (follow, rule) in [(false, false), (false, true), (true, true)] {
                let hostage = crate::net::proto::NpcSetup { pos: at, floor: at[1], yaw: 0.0, scale: [1.0; 3], stagger: 0.0, actor: None };
                let setup = crate::net::proto::Setup { map: path.display().to_string(), npcs: vec![hostage], ..crate::net::lab::demo_setup() };
                let mut sim = crate::net::setup::build_sim(&setup).unwrap();
                sim.sht = Some(strips.clone());
                crate::recording::Rules::live(&Default::default(), true, &[]).apply(&mut sim);
                (sim.hostage_backs_out, sim.escort_follow) = (rule, follow);
                sim.npcs[0].mind = None;
                sim.add_player([34241.0, 32977.0, 27211.0]);
                (sim.god, sim.respawn) = (true, false);
                sim.start_rules(MissionRules::new(Kind::HostageRescue, VicCond::parse(""), vec![Role::Hostage], None));
                sim.tell_hostage(0, Care::Following(0));
                let (came, _) = run_until(&mut sim, 20.0, |s| flat(s.npcs[0].pos, s.players[0].player.pos) < FOLLOW_GAP + 1.0);
                assert_eq!(came, rule, "rule {rule}, follow {follow}, from {at:?}: it stands at {:?}", sim.npcs[0].pos);
            }
        }
    }

    /// With no clear spot near it (here the level has no strips to tell one by) a hostage given the same way again stands, as it
    /// did before `Sim::hostage_backs_out`, and does not walk against the wall again and again
    #[test]
    fn a_hostage_with_no_spot_to_back_out_to_stands() {
        let mut sim = room(HRC, Kind::HostageRescue);
        (sim.area_floors, sim.hostage_backs_out) = (true, true);
        run(&mut sim, 0.1);
        put(&mut sim, [300.0, 0.0, -250.0]);
        run(&mut sim, 3.0);
        put(&mut sim, [300.0, 0.0, 250.0]);
        let (feet, man) = (sim.npcs[1].pos, sim.players[0].player.pos);
        let way = sim.hostage_way(feet, man, &mut false);
        assert!(way.is_some());
        let h = &mut sim.rules.as_mut().unwrap().hostages[0];
        (h.stuck, h.stuck_ask, h.stuck_way) = (true, 0.0, way);
        run(&mut sim, 4.0);
        assert!(sim.rules.as_ref().unwrap().hostages[0].stuck && flat(sim.npcs[1].pos, feet) < 1.0, "it is at {:?}", sim.npcs[1].pos);
    }

    /// The spots it is sent back out to are those round where it was first stuck, each once, wherever it has got to since
    #[test]
    fn a_hostage_is_sent_to_each_clear_spot_once() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.sht = Some(crate::sim::sweep::tests::area_over([-500.0, -500.0, 500.0, 500.0], &[[-500.0, -500.0, 500.0, 500.0, 0.0]], Vec::new()));
        run(&mut sim, 0.1);
        sim.ensure_nav();
        let first = [10.0, 0.0, 10.0];
        let (mut feet, mut nth, mut seen) = (first, 0, Vec::new());
        while let Some((next, at)) = sim.clear_spot_near(first, feet, nth) {
            assert!(!seen.contains(&at), "{at:?} twice");
            assert!(flat(at, feet) > ARRIVE && flat(at, first) <= BACK_OUT);
            seen.push(at);
            (nth, feet) = (next, [at[0] + 5.0, 0.0, at[2]]);
        }
        assert!(seen.len() > 4, "{seen:?}");
    }

    /// The man in slot 0 climbs ladder `ladder` from `end` by his own keys: put at the place it is got on, he presses use and
    /// holds forward or back till he is off it
    fn climb_by_keys(sim: &mut Sim, ladder: usize, end: crate::ladder::End) {
        let l = sim.ladders[ladder].clone();
        sim.players[0].player.pos = l.mount_spot(end);
        sim.players[0].player.on_ground = true;
        let yaw = crate::ladder::face_yaw(l.out);
        let mut keys = Input::default();
        keys.set_look(yaw, 0.0);
        sim.tick(&[keys], TICK);
        sim.tick(&[Input { use_key: true, ..keys }], TICK);
        assert!(sim.players[0].ladder.is_some(), "he did not get on {}", l.name);
        for _ in 0..(20.0 / TICK) as usize {
            let up = end == crate::ladder::End::Bottom;
            sim.tick(&[Input { forward: up, back: !up, ..keys }], TICK);
            if sim.players[0].ladder.is_none() {
                return;
            }
        }
        panic!("he stayed on {}", l.name);
    }

    /// The man in slot 0 walks on from the ladder's end he has just got off at, out of the way of who climbs after him
    /// (`Sim::ladder_motions`). His view is held to the wall: on from the top, back from the foot.
    fn walk_clear(sim: &mut Sim, ladder: usize, from: crate::ladder::End) {
        let mut keys = Input { run: true, ..Input::default() };
        keys.set_look(crate::ladder::face_yaw(sim.ladders[ladder].out), 0.0);
        (keys.forward, keys.back) = (from == crate::ladder::End::Bottom, from == crate::ladder::End::Top);
        for _ in 0..(0.5 / TICK) as usize {
            sim.tick(&[keys], TICK);
        }
    }

    #[test]
    fn on_cl10_the_hostage_in_the_hold_climbs_out_and_back_down_after_her_man() {
        // Without the rule she stays in the hold
        if let Some((mut sim, her, ladder)) = cl10_hold() {
            sim.hostage_ladders = false;
            let high = sim.ladders[ladder].top_floor;
            climb_by_keys(&mut sim, ladder, crate::ladder::End::Bottom);
            assert!(!run_until(&mut sim, 20.0, |s| s.npcs[her].ladder.is_some() || (s.npcs[her].floor - high).abs() < 30.0).0);
        }
        let Some((mut sim, her, ladder)) = cl10_hold() else { return };
        let (low, high) = (sim.ladders[ladder].bottom, sim.ladders[ladder].top_floor);
        climb_by_keys(&mut sim, ladder, crate::ladder::End::Bottom);
        walk_clear(&mut sim, ladder, crate::ladder::End::Bottom);
        let (up, log) = run_until(&mut sim, 40.0, |s| s.npcs[her].ladder.is_none() && (s.npcs[her].floor - high).abs() < 30.0);
        assert!(up, "{}: she stands at {:?}, floor {}, the deck at {high}; {log:?}", sim.ladders[ladder].name, sim.npcs[her].pos, sim.npcs[her].floor);
        run(&mut sim, 3.0);
        climb_by_keys(&mut sim, ladder, crate::ladder::End::Top);
        walk_clear(&mut sim, ladder, crate::ladder::End::Top);
        let (down, log) = run_until(&mut sim, 40.0, |s| s.npcs[her].ladder.is_none() && (s.npcs[her].floor - low).abs() < 30.0);
        assert!(down, "she stands at {:?}, floor {}, the hold at {low}; {log:?}", sim.npcs[her].pos, sim.npcs[her].floor);
    }

    /// Stairs that rise as much as a ledge over a climb's reach are walked: a climb is only for a wall strip of the level's
    /// file with a step or more between the floors beside it
    #[test]
    fn a_following_hostage_walks_up_stairs_and_climbs_only_a_ledge() {
        use crate::sht::Wall;
        crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
        for strip in [true, false] {
            let mut sim = room(HRC, Kind::HostageRescue);
            (sim.body_rooms, sim.area_floors, sim.wall_strips, sim.ledge_climb, sim.ledge_measure) = (true, true, true, true, true);
            sim.world.add_ledge(-100.0, 90.0, 490.0, 350.0);
            let walls = if strip { vec![Wall { flags: 0, bottom: 0.0, top: 90.0, from: [-500.0, -100.0], to: [500.0, -100.0], normal: [0.0, -1.0] }] } else { Vec::new() };
            sim.sht = Some(crate::sim::sweep::tests::area_over([-500.0, -500.0, 500.0, 500.0], &[[-500.0, -500.0, 500.0, -100.0, 0.0], [-500.0, -100.0, 500.0, 500.0, 90.0]], walls));
            sim.npcs[1].pos = [0.0, 0.0, -140.0];
            sim.npcs[1].yaw = 0.0;
            assert_eq!(sim.hostage_starts_climb(1, [0.0, 90.0, 100.0], TICK).is_some(), strip, "a strip there: {strip}");
        }
    }

    // A man the game plays presses at a ledge only where the level's file has a strip there; the player's own press
    // asks only for the height, as before
    #[test]
    fn a_man_the_game_plays_presses_climb_only_at_a_ledge_strip_the_player_anywhere() {
        if crate::test_data_missing() {
            return;
        }
        use crate::sht::Wall;
        for strip in [true, false] {
            let mut sim = room(HRC, Kind::HostageRescue);
            (sim.ledge_climb, sim.ledge_measure) = (true, true);
            sim.world.add_ledge(-100.0, 90.0, 490.0, 350.0);
            let walls = if strip { vec![Wall { flags: 0, bottom: 0.0, top: 90.0, from: [-500.0, -100.0], to: [500.0, -100.0], normal: [0.0, -1.0] }] } else { Vec::new() };
            sim.sht = Some(crate::sim::sweep::tests::area_over([-500.0, -500.0, 500.0, 500.0], &[[-500.0, -500.0, 500.0, -100.0, 0.0], [-500.0, -100.0, 500.0, 500.0, 90.0]], walls));
            put(&mut sim, [0.0, 0.0, -140.0]);
            sim.players[0].look.0 = crate::sim::quantize(0.0);
            sim.players[0].player.on_ground = true;
            assert!(sim.ledge_in_front(0), "the player's height ahead");
            assert_eq!(sim.ai_presses_climb(0), strip, "a strip there: {strip}");
        }
    }

    // A man the game plays looks for the strip with nine tenths of a body's radius: one that ends 34 units beside his line
    // is past him, and he presses
    #[test]
    fn the_strip_is_looked_for_with_nine_tenths_of_the_radius() {
        if crate::test_data_missing() {
            return;
        }
        use crate::sht::Wall;
        let mut sim = room(HRC, Kind::HostageRescue);
        (sim.ledge_climb, sim.ledge_measure) = (true, true);
        sim.world.add_ledge(-100.0, 90.0, 490.0, 350.0);
        let walls = vec![Wall { flags: 0, bottom: 0.0, top: 90.0, from: [-500.0, -100.0], to: [34.0, -100.0], normal: [0.0, -1.0] }];
        sim.sht = Some(crate::sim::sweep::tests::area_over([-500.0, -500.0, 500.0, 500.0], &[[-500.0, -500.0, 500.0, -100.0, 0.0], [-500.0, -100.0, 500.0, 500.0, 90.0]], walls));
        put(&mut sim, [0.0, 0.0, -140.0]);
        sim.players[0].look.0 = crate::sim::quantize(0.0);
        sim.players[0].player.on_ground = true;
        assert!(sim.ai_presses_climb(0), "the strip's end is past him");
    }

    // By the strips' rule a hostage's look for the strip has nine tenths of a body's radius, as a teammate's; before it,
    // a body's whole radius
    #[test]
    fn a_hostage_looks_for_the_strip_with_nine_tenths_of_the_radius_under_its_rule() {
        use crate::sht::Wall;
        crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
        for on in [false, true] {
            let mut sim = room(HRC, Kind::HostageRescue);
            (sim.body_rooms, sim.area_floors, sim.wall_strips, sim.ledge_climb, sim.ledge_measure) = (true, true, true, true, true);
            sim.hostage_strip_ways = on;
            sim.world.add_ledge(-100.0, 90.0, 490.0, 350.0);
            let walls = vec![Wall { flags: 0, bottom: 0.0, top: 90.0, from: [-500.0, -100.0], to: [34.0, -100.0], normal: [0.0, -1.0] }];
            sim.sht = Some(crate::sim::sweep::tests::area_over([-500.0, -500.0, 500.0, 500.0], &[[-500.0, -500.0, 500.0, -100.0, 0.0], [-500.0, -100.0, 500.0, 500.0, 90.0]], walls));
            sim.npcs[1].pos = [0.0, 0.0, -140.0];
            sim.npcs[1].yaw = 0.0;
            assert_eq!(sim.hostage_starts_climb(1, [0.0, 90.0, 100.0], TICK).is_some(), on, "rule {on}: the strip ends past nine tenths of the radius");
        }
    }

    // By the strips' rule the hostages' grid has no way up that nobody presses at or walks, and keeps those with a
    // strip: a hostage led to the foot of such a jump goes round. Before the rule the grid has them still
    #[test]
    fn the_hostages_grid_has_no_way_up_a_jump_with_no_strip_under_its_rule() {
        use crate::sim::sweep::{self, Sweep};
        let mut before = 0;
        for name in ["sp02", "td07", "mint", "CL13"] {
            let path = format!("data/map/{name}/{name}.map");
            if !std::path::Path::new(&path).exists() {
                eprintln!("SKIPPED: no {path}");
                continue;
            }
            let jumps = [false, true].map(|on| {
                let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
                let mut sim = crate::net::setup::build_sim(&setup).unwrap();
                sim.use_live_ladders(&[]);
                sim.set_original_slopes(crate::recording::live_original_slopes());
                sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
                sim.spawns = crate::levels::find_mission_spawns(std::path::Path::new(&path));
                (sim.wall_strips, sim.ledge_climb, sim.hostage_ladders, sim.hostage_strip_ways) = (true, true, true, on);
                sim.ensure_nav();
                let sht = sim.sht.as_ref().expect("the level's strips");
                let grid = sim.ledge_nav.as_ref().expect("the hostages' grid");
                let ups: Vec<(V3, V3)> = grid.transitions().filter(|&(at, to, door)| to[1] - at[1] > STEP && door.and_then(crate::sim::nav::ladder_of).is_none())
                    .map(|(at, to, _)| (at, to)).collect();
                assert!(!ups.is_empty(), "{name} rule {on}: no way up at all");
                ups.into_iter().filter(|&(at, to)| sht.area_of(at).is_some_and(|area| sweep::sweep_from(sht, Some(area), at, to, sweep::RADIUS) == Sweep::Clear)
                    && !crate::sim::nav::arrives(&sim.world, Some(sht), at, to)).count()
            });
            println!("JUMPS {name}: {} before the rule, {} under it", jumps[0], jumps[1]);
            before += jumps[0];
            assert_eq!(jumps[1], 0, "{name}: ways up nobody takes");
        }
        assert!(before > 0 || !std::path::Path::new("data/map/sp02/sp02.map").exists(), "before the rule there are such ways");
    }

    /// At a point of its way a hostage goes on to the next in the same tick (`Sim::wall_strips`): it never stands for a tick, in
    /// which it would seem to touch no one. The rule before stood for one at each point
    #[test]
    fn a_hostage_goes_on_from_a_point_of_its_way_without_standing_a_tick() {
        for rule in [true, false] {
            let mut sim = room(HRC, Kind::HostageRescue);
            (sim.area_floors, sim.human_collision, sim.wall_strips, sim.hostage_follow) = (true, true, rule, true);
            run(&mut sim, 0.1);
            put(&mut sim, [300.0, 0.0, -250.0]);
            run(&mut sim, 3.0);
            let n = sim.npcs[1].pos;
            put(&mut sim, [n[0], 0.0, n[2] + 450.0]);
            run(&mut sim, TICK);
            let h = &mut sim.rules.as_mut().unwrap().hostages[0];
            h.path = (1..=5).map(|k| ([n[0], 0.0, n[2] + 50.0 * k as f32], None)).collect();
            h.repath_at = 1000.0;
            run(&mut sim, 0.2);
            let mut stood = 0;
            for _ in 0..(0.6 / TICK) as usize {
                let before = sim.npcs[1].pos;
                run(&mut sim, TICK);
                stood += usize::from(sim.npcs[1].pos == before);
            }
            assert!(sim.npcs[1].pos[2] > n[2] + 100.0, "it walked");
            assert_eq!(stood == 0, rule, "rule {rule}: it stood for {stood} ticks");
        }
    }

    /// Under `Sim::area_floors` a hostage stands on its area's floors while the walking grid goes by the level's faces: here
    /// the level's floor runs on to the north half of the room where its `.sht` has none. Following the man there, the
    /// hostage stops at the edge of its area's floor: it is never walking while it does not move, then or later
    #[test]
    fn a_hostage_whose_way_runs_off_its_areas_floor_stands_and_never_walks_in_place() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.sht = Some(crate::sim::sweep::tests::area_over([-500.0, -500.0, 500.0, 500.0], &[[-500.0, -500.0, 500.0, 0.0, 0.0]], Vec::new()));
        // As every game of the rule's version walks a body (its own rooms' rule is older)
        (sim.body_rooms, sim.area_floors) = (true, true);
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Following(0));
        put(&mut sim, [0.0, 0.0, 300.0]);
        let mut in_place = 0;
        for _ in 0..(12.0 / TICK) as usize {
            let before = sim.npcs[1].pos;
            sim.tick(&[Input::default()], TICK);
            if sim.npcs[1].walking && flat(before, sim.npcs[1].pos) < 0.01 {
                in_place += 1;
            }
        }
        let at = sim.npcs[1].pos;
        assert!(at[2] <= 0.5, "it walked off its area's floor: {at:?}");
        assert!(!sim.npcs[1].walking, "still walking at {at:?}");
        assert_eq!(in_place, 0, "walking in place for {in_place} ticks at {at:?}");
    }

    /// Held up by a wall, a following hostage is stuck as the original's walkers are (2.5 units in 1.5 s, or 17.5 in 3 s):
    /// it asks for a new way at once and goes on, though the man it follows never moves on. Before the rule it stopped and
    /// waited for him to move 150 from where its way had ended.
    #[test]
    fn a_stuck_hostage_asks_for_a_new_way_without_waiting_for_the_man_to_move() {
        let (at, man) = sent_into_a_wall(true);
        assert!(flat(at, man) < FOLLOW_GAP + 1.0, "still held at {at:?}, {} from the man", flat(at, man));
        let (at, man) = sent_into_a_wall(false);
        assert!(flat(at, man) > 300.0 && at[0] < -300.0, "the rule before went on: {at:?}");
    }

    /// An operative walks off and back, and the hostage that follows stops `d` away: 130 before
    /// version 85, 120 as every follower of the original stops, from then. `slot` 1 is a man the
    /// squad drives, as an AI rescuer is, the first slot away.
    fn stopped_gap(follow: bool, slot: usize) -> f32 {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.hostage_follow = follow;
        if slot == 1 {
            sim.add_player([0.0, 0.0, -350.0]);
            sim.players[0].active = false;
        }
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Following(slot));
        for z in [-100.0, 100.0] {
            sim.players[slot].player.pos = [0.0, 0.0, z];
            run(&mut sim, 4.0);
        }
        assert!(!sim.npcs[1].walking);
        flat(sim.npcs[1].pos, sim.players[slot].player.pos)
    }

    #[test]
    fn escorted_hostages_keep_the_traced_spacing_for_a_player_and_an_ai_rescuer() {
        for slot in [0, 1] {
            let old = stopped_gap(false, slot);
            assert!((120.0..FOLLOW_GAP).contains(&old), "before version 85 it stops 130 away: {old}");
            let new = stopped_gap(true, slot);
            assert!(new < FOLLOW_CLOSE && new > FOLLOW_CLOSE - 12.0, "from version 85 it stops 120 away: {new}");
        }
        // More than 180 above or below the one it follows it is not close, whatever the flat gap
        for (up, walks) in [(100.0, false), (200.0, true)] {
            let mut sim = room(HRC, Kind::HostageRescue);
            sim.hostage_follow = true;
            run(&mut sim, 0.1);
            sim.players[0].player.pos = [0.0, up, -150.0];
            run(&mut sim, 0.05);
            assert_eq!(sim.npcs[1].walking, walks, "{up} above, 100 along");
        }
    }

    #[test]
    fn a_hostage_gets_up_from_its_posture_with_its_motion_before_it_follows() {
        let Some(chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let length = chars.frames_of("hmt_knup").expect("hmt_knup is loaded with the hostages' motions") / 30.0;
        for slot in [0, 1] {
            let mut sim = room(HRC, Kind::HostageRescue);
            sim.hostage_follow = true;
            sim.characters = Some(crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc").unwrap());
            sim.npcs[1].stance = Some(Stance::Kneel);
            if slot == 1 {
                sim.add_player([0.0, 0.0, -350.0]);
                sim.players[0].active = false;
            }
            run(&mut sim, 0.1);
            assert_eq!(care(&sim), Care::Following(slot));
            sim.players[slot].player.pos = [0.0, 0.0, 200.0];
            run(&mut sim, 0.05);
            // Getting up: the kneel's stand-up plays, the hostage neither stands nor walks yet
            let n = &sim.npcs[1];
            assert_eq!((n.gesture.map(|g| g.0), n.stance, n.walking), (Some("hmt_knup"), Some(Stance::Kneel), false), "slot {slot}");
            run(&mut sim, length * 0.5);
            assert!(!sim.npcs[1].walking && sim.npcs[1].stance == Some(Stance::Kneel));
            run(&mut sim, length * 0.5 + 0.5);
            assert!(sim.npcs[1].walking && sim.npcs[1].stance == Some(Stance::Stand), "slot {slot}: {:?}", sim.npcs[1].stance);
        }
        // Before version 85 it stood at once
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.npcs[1].stance = Some(Stance::Kneel);
        run(&mut sim, 0.1);
        sim.players[0].player.pos = [0.0, 0.0, 200.0];
        run(&mut sim, 0.5);
        assert!(sim.npcs[1].gesture.is_none() && sim.npcs[1].walking && sim.npcs[1].stance == Some(Stance::Stand));
    }

    #[test]
    fn a_hostage_with_no_stand_up_motion_stands_at_once() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.hostage_follow = true;
        sim.npcs[1].stance = Some(Stance::Slouch);
        run(&mut sim, 0.1);
        sim.players[0].player.pos = [0.0, 0.0, 200.0];
        run(&mut sim, 0.5);
        assert!(sim.npcs[1].gesture.is_none() && sim.npcs[1].walking && sim.npcs[1].stance == Some(Stance::Stand));
    }

    #[test]
    fn a_cowering_start_squats_and_is_never_a_cower() {
        for (follow, want) in [(true, Stance::Squat), (false, Stance::Cower)] {
            let mut sim = room(HRC, Kind::HostageRescue);
            sim.hostage_follow = follow;
            sim.npcs[1].stance = Some(Stance::Cower);
            // Left where it is: no one takes it along
            sim.rules.as_mut().unwrap().auto_follow = false;
            run(&mut sim, 0.1);
            assert_eq!(sim.npcs[1].stance, Some(want), "follow {follow}");
        }
    }

    // A hostage placed from a mission carries its actor file's "Is terrorist threat": TM03's Hostage 01-01
    // (HOS_hsm_tm03_crew01.hst, 1) is a threat, TM01's Hostage General (HOS_hsm_tm01_smith.hst, 0) is not
    #[test]
    fn a_placed_hostage_carries_its_files_terrorist_threat() {
        for (mission, name, threat) in [("tm03", "Hostage 01-01", true), ("tm01", "Hostage General", false)] {
            let Some((sim, _)) = campaign(mission) else {
                assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and {mission} could not be played");
                return;
            };
            let h = sim.npcs.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("{mission} has no {name}"));
            assert!(!h.terrorist);
            assert_eq!(h.terrorist_threat, threat, "{mission} {name}");
        }
    }

    #[test]
    fn a_hostage_whose_file_says_it_is_not_escortable_is_not_taken_along() {
        for slot in [0, 1] {
            for (follow, taken) in [(true, false), (false, true)] {
                let mut sim = room(HRC, Kind::HostageRescue);
                sim.hostage_follow = follow;
                sim.npcs[1].escortable = false;
                if slot == 1 {
                    sim.add_player([0.0, 0.0, -350.0]);
                    sim.players[0].active = false;
                }
                run(&mut sim, 0.2);
                assert_eq!(care(&sim) == Care::Following(slot), taken, "slot {slot} follow {follow}");
                // Nor by a use press
                let mut sim2 = room(HRC, Kind::HostageRescue);
                sim2.hostage_follow = follow;
                sim2.npcs[1].escortable = false;
                sim2.rules.as_mut().unwrap().auto_follow = false;
                assert_eq!(sim2.use_hostage(0, [0.0, 0.0, 1.0]), taken, "use press, follow {follow}");
            }
        }
    }

    #[test]
    fn a_hostage_stops_when_the_operative_does_and_moves_when_they_move() {
        let mut sim = room(HRC, Kind::HostageRescue);
        run(&mut sim, 0.1);
        put(&mut sim, [0.0, 0.0, 200.0]);
        run(&mut sim, 0.5);
        assert!(sim.npcs[1].walking, "the hostage sets out");
        let before = sim.npcs[1].pos;
        run(&mut sim, 5.0);
        let after = sim.npcs[1].pos;
        assert!(flat(before, after) > 100.0, "it went on");
        run(&mut sim, 1.0);
        assert!(!sim.npcs[1].walking && flat(after, sim.npcs[1].pos) < 120.0);
    }

    #[test]
    fn a_use_press_tells_a_hostage_to_stay_and_again_to_come() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.rules.as_mut().unwrap().auto_follow = false;
        run(&mut sim, 0.5);
        assert_eq!(care(&sim), Care::Waiting);
        // Facing the hostage (+z from the south wall is toward the room: the hostage is at -250)
        assert!(sim.use_hostage(0, [0.0, 0.0, 1.0]));
        assert_eq!(care(&sim), Care::Following(0));
        assert!(sim.use_hostage(0, [0.0, 0.0, 1.0]));
        assert_eq!(care(&sim), Care::Staying);
        // A staying hostage does not come, whatever the operative does
        put(&mut sim, [0.0, 0.0, 200.0]);
        let at = sim.npcs[1].pos;
        run(&mut sim, 3.0);
        assert_eq!(sim.npcs[1].pos, at);
        // Out of reach, a use press finds none
        assert!(!sim.use_hostage(0, [0.0, 0.0, 1.0]));
    }

    #[test]
    fn taken_to_the_extraction_zone_a_hostage_is_rescued_and_the_mission_won() {
        let mut sim = room(HRC, Kind::HostageRescue);
        run(&mut sim, 0.1);
        assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Going);
        // The operative goes to the zone, and the hostage follows them there
        put(&mut sim, [0.0, 0.0, 330.0]);
        run(&mut sim, 12.0);
        let s = sim.mission_status().unwrap();
        assert_eq!((care(&sim), s.hostages_out), (Care::Out, 1), "hostage at {:?}", sim.npcs[1].pos);
        assert_eq!(s.outcome, Outcome::Complete);
        assert!(s.goals.iter().all(|(_, st)| *st == State::Met));
        // The clock stopped when it ended
        let secs = s.secs;
        run(&mut sim, 3.0);
        assert_eq!(sim.mission_status().unwrap().secs, secs);
    }

    #[test]
    fn a_hostage_told_to_stay_in_the_zone_is_not_rescued_until_they_come() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.npcs[1].pos = [0.0, 0.0, 350.0];
        sim.rules.as_mut().unwrap().hostages[0].care = Care::Staying;
        run(&mut sim, 1.0);
        assert_eq!(care(&sim), Care::Staying);
    }

    #[test]
    fn killing_the_last_terrorist_wins_a_hostage_mission_the_hostage_still_held() {
        let mut sim = room(HRC, Kind::HostageRescue);
        kill(&mut sim, 0);
        run(&mut sim, 0.1);
        let s = sim.mission_status().unwrap();
        assert_eq!((s.outcome, s.terrorists_left), (Outcome::Complete, 0));
    }

    #[test]
    fn a_win_does_not_wait_for_the_team_to_be_in_the_extraction_zone() {
        // The zone is defined and the team stands well outside it; the "required for game end" line of
        // the mission file is not read into the rules, so the verdict comes with the last kill and the
        // mission ends at that moment (the debriefing waits its 3 seconds after: `quick_menu::AFTER_WIN`)
        let mut sim = room(HRC, Kind::HostageRescue);
        assert!(sim.rules.as_ref().unwrap().extraction.is_some_and(|z| !z.contains(sim.players[0].player.pos)));
        kill(&mut sim, 0);
        run(&mut sim, 0.1);
        let r = sim.rules.as_ref().unwrap();
        assert_eq!(r.tracker.outcome, Outcome::Complete);
        assert!(r.ended.is_some_and(|at| at <= sim.time), "{:?}", r.ended);
        assert!(!r.extraction.unwrap().contains(sim.players[0].player.pos));
    }

    #[test]
    fn the_men_standing_are_counted_after_the_mission_has_ended_too() {
        let mut sim = room(HRC, Kind::HostageRescue);
        kill(&mut sim, 0);
        run(&mut sim, 0.1);
        assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Complete);
        let standing = sim.men_standing();
        assert!(standing > 0);
        sim.players[0].respawn_at = Some(1.0e9);
        run(&mut sim, 0.1);
        assert_eq!(sim.men_standing(), standing - 1);
    }

    #[test]
    fn a_surrendered_terrorist_counts_as_neutralized_at_once_and_never_twice() {
        use crate::collision::{CollisionWorld, Params};
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let npcs = vec![npc("Tango", [300.0, 0.0, 300.0]), npc("Tango2", [-300.0, 0.0, 300.0]), npc("Hostage1", [0.0, 0.0, -250.0])];
        let mut sim = Sim::new(level, world, config, None, npcs);
        sim.add_player([0.0, 0.0, -350.0]);
        (sim.god, sim.respawn) = (true, false);
        sim.start_rules(MissionRules::new(Kind::HostageRescue, VicCond::parse(HRC), vec![Role::Terrorist, Role::Terrorist, Role::Hostage], None));
        let mut gave_up = crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 0.0, crate::sim::aim::MP5K, 30, 3);
        gave_up.spent = Some(crate::sim::terrorist::Spent::Surrendered);
        sim.npcs[0].mind = Some(gave_up);
        run(&mut sim, 0.1);
        let s = sim.mission_status().unwrap();
        assert_eq!((s.outcome, s.terrorists_left), (Outcome::Going, 1));
        // Shot after he gave up, he is not counted again
        kill(&mut sim, 0);
        run(&mut sim, 0.1);
        assert_eq!(sim.rules.as_ref().unwrap().facts.terrorists_down, 1);
        assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Going);
        // The other down too: every terrorist is neutralized
        kill(&mut sim, 1);
        run(&mut sim, 0.1);
        let s = sim.mission_status().unwrap();
        assert_eq!((s.outcome, s.terrorists_left), (Outcome::Complete, 0));
    }

    #[test]
    fn play_ends_at_the_win_and_a_hostage_killed_after_it_changes_nothing() {
        let mut sim = room(HRC, Kind::HostageRescue);
        kill(&mut sim, 0);
        run(&mut sim, 0.1);
        assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Complete);
        let (at, secs) = (sim.time, sim.mission_status().unwrap().secs);
        kill(&mut sim, 1);
        run(&mut sim, 2.0);
        let s = sim.mission_status().unwrap();
        assert_eq!((s.outcome, s.hostages_dead, s.secs), (Outcome::Complete, 0, secs), "{s:?}");
        assert!(sim.time > at, "only the clock runs");
    }

    #[test]
    fn nothing_the_player_does_after_the_end_lands() {
        let mut sim = room(HRC, Kind::HostageRescue);
        kill(&mut sim, 0);
        run(&mut sim, 0.1);
        let (pos, ammo) = (sim.players[0].player.pos, sim.players[0].ammo);
        let fire = Input { fire: true, forward: true, ..Input::default() };
        for _ in 0..60 {
            sim.tick(&[fire], TICK);
        }
        assert_eq!((sim.players[0].player.pos, sim.players[0].ammo), (pos, ammo), "no step and no shot after the end");
    }

    #[test]
    fn the_trigger_lets_go_when_play_ends_so_the_firing_sound_stops() {
        // Fire held down as the hostage falls (a loss), and as the last terrorist falls (a win):
        // the sim stops taking input at the end, so a held trigger must not stay held
        for victim in [1, 0] {
            let mut sim = room(HRC, Kind::HostageRescue);
            let fire = Input { fire: true, ..Input::default() };
            sim.tick(&[fire], TICK);
            assert!(sim.firing(0), "firing before the end");
            kill(&mut sim, victim);
            for _ in 0..30 {
                sim.tick(&[fire], TICK);
            }
            assert!(sim.mission_status().unwrap().outcome != Outcome::Going, "play ended");
            assert!(!sim.firing(0), "victim {victim}: the gun still counts as firing after the end");
            sim.tick(&[Input::default()], TICK);
            assert!(!sim.firing(0));
        }
    }

    #[test]
    fn a_hostage_felled_by_a_terrorist_counts_as_the_enemys_kill() {
        let enemy = "HOSTAGE_CASUALTY_COUNT\n DESCRIPTION E\n KILLED_BY_ENEMY 1\n THRESHOLD ANY\n RESULT FAILURE\n";
        let team = "HOSTAGE_CASUALTY_COUNT\n DESCRIPTION T\n KILLED_BY_TEAM 1\n THRESHOLD ANY\n RESULT FAILURE\n";
        for (text, felled, lost) in [(enemy, true, true), (enemy, false, false), (team, true, false), (team, false, true)] {
            let mut sim = room(text, Kind::HostageRescue);
            kill(&mut sim, 1);
            sim.npcs[1].felled_by_enemy = felled;
            run(&mut sim, 0.1);
            let out = sim.mission_status().unwrap().outcome;
            assert_eq!(matches!(out, Outcome::Failed(_)), lost, "{text} felled by enemy {felled}: {out:?}");
        }
    }

    #[test]
    fn a_hostage_and_the_last_terrorist_killed_in_one_frame_lose_the_mission() {
        let mut sim = room(HRC, Kind::HostageRescue);
        kill(&mut sim, 0);
        kill(&mut sim, 1);
        run(&mut sim, 0.1);
        assert!(matches!(sim.mission_status().unwrap().outcome, Outcome::Failed(Some(_))));
    }

    #[test]
    fn a_hostage_killed_fails_the_mission_with_the_conditions_own_words() {
        let mut sim = room(HRC, Kind::HostageRescue);
        kill(&mut sim, 1);
        run(&mut sim, 0.1);
        let s = sim.mission_status().unwrap();
        assert!(matches!(s.outcome, Outcome::Failed(Some(_))));
        assert_eq!(s.failure.as_deref(), Some("VC_GEN_HOSTAGE_KILLED"));
        assert_eq!(s.hostages_dead, 1);
        // Once failed, killing the terrorist does not win it
        kill(&mut sim, 0);
        run(&mut sim, 0.1);
        assert!(matches!(sim.mission_status().unwrap().outcome, Outcome::Failed(_)));
    }

    #[test]
    fn the_victory_conditions_word_stops_the_conditions_from_ending_the_mission() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.apply_cheats(crate::cheats::Line::of_words(["explore"]), 0);
        kill(&mut sim, 1);
        run(&mut sim, 0.1);
        assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Going);
        // Said again, they count again
        sim.apply_cheats(crate::cheats::Line::of_words(["explore"]), 0);
        run(&mut sim, 0.1);
        assert!(matches!(sim.mission_status().unwrap().outcome, Outcome::Failed(Some(_))));
    }

    #[test]
    fn every_operative_down_fails_the_mission() {
        let mut sim = room(HRC, Kind::HostageRescue);
        run(&mut sim, 0.1);
        sim.players[0].respawn_at = Some(sim.time);
        run(&mut sim, 0.1);
        assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Failed(None));
    }

    #[test]
    fn a_dead_operatives_hostage_goes_to_another_who_is_near() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.add_player([100.0, 0.0, -250.0]).unwrap();
        run(&mut sim, 0.1);
        let first = match care(&sim) {
            Care::Following(s) => s,
            other => panic!("{other:?}"),
        };
        sim.players[first].respawn_at = Some(sim.time);
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Following(1 - first));
    }

    #[test]
    fn a_recon_needs_its_object_used_then_the_team_at_the_zone_and_is_lost_by_a_kill() {
        let mut sim = room(RECON, Kind::Recon);
        put(&mut sim, [0.0, 0.0, 350.0]);
        run(&mut sim, 0.1);
        // At the zone, but the telephone is not bugged
        assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Going);
        assert_eq!(sim.mission_status().unwrap().objective.as_deref(), Some("VC_GEN_BUG_PHONE"));
        sim.objective_event("telephone");
        run(&mut sim, 0.1);
        assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Complete);
        // The other way: a terrorist killed first
        let mut sim = room(RECON, Kind::Recon);
        kill(&mut sim, 0);
        run(&mut sim, 0.1);
        assert!(matches!(sim.mission_status().unwrap().outcome, Outcome::Failed(Some(2))));
    }

    #[test]
    fn a_terrorist_that_sees_the_team_is_seen_for_the_recons_conditions() {
        let seen = "HUMAN_CLASS_CONDITION TEAM_MEMBERS\nDESCRIPTION VC_GEN_DONT_BE_SEEN\nHAS_BEEN_SEEN 1\nNUMBER ANY\nRESULT FAILURE\n";
        let mut sim = room(seen, Kind::Recon);
        sim.npcs[0].mind = Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3));
        sim.npcs[0].mind.as_mut().unwrap().target = Some(0);
        run(&mut sim, 0.1);
        assert!(matches!(sim.mission_status().unwrap().outcome, Outcome::Failed(Some(0))));
    }

    #[test]
    fn the_gadgets_hook_reaches_the_conditions_only_in_a_mission_with_rules() {
        let mut sim = room(RECON, Kind::Recon);
        sim.objective_event("Telephone");
        assert_eq!(sim.rules.as_ref().unwrap().tracker.states[0], State::Met);
        // With no rules it is no harm
        sim.rules = None;
        sim.objective_event("Telephone");
        assert!(sim.mission_status().is_none());
    }

    #[test]
    fn escorting_takes_hostages_along_from_further_off() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.npcs[1].pos = [0.0, 0.0, -350.0 + 300.0];
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Waiting);
        sim.set_escorting(true);
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Following(0));
    }

    #[test]
    fn a_hostage_whose_team_is_not_yet_woken_follows_no_one() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.npcs[1].pos = [0.0, 0.0, -350.0 + 300.0];
        sim.npcs[1].inactive = true;
        sim.set_escorting(true);
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Waiting);
        assert!(sim.hostage_in_reach(0, [0.0, 0.0, 1.0]).is_none() && sim.hostage_in_reach(0, [0.0, 0.0, -1.0]).is_none());
        sim.npcs[1].inactive = false;
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Following(0));
    }

    /// The operatives `members` are one team on the Escort rule or not
    fn team_of(sim: &mut Sim, escort: bool, members: Vec<usize>) {
        sim.escort_teams = vec![EscortTeam { number: 1, escort, members }];
    }

    /// Hostage character `i` faces the point `at`
    fn face(sim: &mut Sim, i: usize, at: V3) {
        sim.npcs[i].yaw = (at[0] - sim.npcs[i].pos[0]).atan2(at[2] - sim.npcs[i].pos[2]).to_degrees();
    }

    #[test]
    fn from_version_91_the_use_key_does_not_toggle_a_hostage_and_a_team_leaving_escort_lets_it_go() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.escort_sight = true;
        sim.escort_known = true;
        sim.npcs[1].pos = [0.0, 0.0, -250.0];
        let at = sim.players[0].player.pos;
        face(&mut sim, 1, at);
        // Near, ahead, on the floor: before 91 a use press takes it along; now it is no use target
        assert!(sim.hostage_in_reach(0, [0.0, 0.0, 1.0]).is_none() && !sim.use_hostage(0, [0.0, 0.0, 1.0]));
        assert_eq!(care(&sim), Care::Waiting);
        // Near and not escorting: nobody takes it (no radius)
        team_of(&mut sim, false, vec![0]);
        run(&mut sim, 0.5);
        assert_eq!(care(&sim), Care::Waiting);
        // The team on Escort, which it sees: it joins; the team leaves Escort: it is let go
        team_of(&mut sim, true, vec![0]);
        run(&mut sim, 0.5);
        assert_eq!(care(&sim), Care::Following(0));
        // The rescuer says a come line, the hostage a line of its own a second on (its file's Self-control, 50 by default, is under 70: cue 2 or 3)
        let said = sim.take_rescue_lines();
        assert!(matches!(said[..], [(0, k)] if (crate::voice::K_COME..crate::voice::K_COME + 3).contains(&k)), "{said:?}");
        let due = sim.rules.as_ref().unwrap().hostages[0].voice_due.unwrap();
        assert!((2..4).contains(&due.1) && due.0 > sim.time, "{due:?}");
        team_of(&mut sim, false, vec![0]);
        run(&mut sim, 0.1);
        assert_eq!(care(&sim), Care::Waiting);
        // Left: stay1 or stay2, and its own cue 6 or 7
        let said = sim.take_rescue_lines();
        assert!(matches!(said[..], [(0, k)] if (crate::voice::K_STAY..crate::voice::K_STAY + 2).contains(&k)), "{said:?}");
        let due = sim.rules.as_ref().unwrap().hostages[0].voice_due.unwrap();
        assert!((6..8).contains(&due.1), "{due:?}");
        // With no teams held (a server) the old radius and the use press stand
        sim.escort_known = false;
        run(&mut sim, 0.5);
        assert_eq!(care(&sim), Care::Following(0));
    }

    #[test]
    fn a_hostage_joins_an_escort_operative_it_sees_at_any_distance_whoever_leads_the_team() {
        // Slot 0 is any operative: the player's, a teammate's or an AI team's watched. Version 91: its
        // team on Escort takes the hostage it sees from further than the old radius; not on Escort, not.
        for (escort_sight, escort, joins) in [(true, true, true), (true, false, false), (false, true, false)] {
            let mut sim = room(HRC, Kind::HostageRescue);
            sim.npcs[1].pos = [400.0, 0.0, -100.0];
            let at = sim.players[0].player.pos;
        face(&mut sim, 1, at);
            assert!(flat(sim.players[0].player.pos, [400.0, 0.0, -100.0]) > ESCORT_PICKUP);
            sim.escort_sight = escort_sight;
            sim.escort_known = true;
            team_of(&mut sim, escort, vec![0]);
            run(&mut sim, 0.5);
            assert_eq!(care(&sim) == Care::Following(0), joins, "sight {escort_sight} escort {escort}");
        }
    }

    /// CL03's two hostages kneel where the team that comes for them waits beside them, on its Escort rule: they see the man, a
    /// kneeling man's rooms being those of his own feet and not of a point a standing man's height below his eyes. A
    /// recording from before the rule keeps them blind to him.
    #[test]
    fn a_kneeling_hostage_sees_the_man_who_comes_for_it() {
        let setup = crate::net::proto::Setup { map: "data/map/cl03/cl03.map".to_string(), ..crate::net::lab::demo_setup() };
        for rule in [true, false] {
            for at in [[36864.0, 35697.0, 29125.0], [36864.0, 35697.0, 29304.0]] {
                let Ok(mut sim) = crate::net::setup::build_sim(&setup) else { return };
                sim.npcs.clear();
                sim.npcs.push(npc("Hostage1", at));
                sim.npcs[0].stance = Some(Stance::Kneel);
                let slot = sim.add_player([36859.0, 35697.0, 29176.0]).expect("a place for him");
                sim.set_eye_heights(true);
                sim.wall_strips = rule;
                // Down on his knee, his eyes have sunk with him
                let params = *sim.world.params();
                sim.npcs[0].eye_drop = params.eye_height - params.crouch_eye_height;
                assert!((sim.npc_eye(&sim.npcs[0])[1] - at[1] - params.crouch_eye_height).abs() < 1.0);
                face(&mut sim, 0, [36859.0, 35697.0, 29176.0]);
                assert_eq!(sim.hostage_sees(0, crate::eventlog::Actor::Player(slot)), rule, "rule {rule}, the hostage at {at:?}");
            }
        }
    }

    /// Down on its knees or on the floor a hostage sees as much further than standing as anyone else does. A recording from
    /// before the rule has it see as far as standing.
    #[test]
    fn a_hostage_low_on_the_floor_sees_further_than_a_standing_one() {
        for rule in [true, false] {
            for (stance, low) in [(Stance::Stand, false), (Stance::Kneel, true)] {
                let mut sim = room(HRC, Kind::HostageRescue);
                sim.wall_strips = rule;
                // A short sight, that the room holds
                sim.sight = 600.0;
                let (_, range) = super::super::terrorist::view_of(crate::mission::Alertness::Bored, sim.sight);
                let at = sim.players[0].player.pos;
                sim.npcs[1].stance = Some(stance);
                sim.npcs[1].floor = at[1];
                // Between how far a standing man and a low one sees
                sim.npcs[1].pos = [at[0], at[1], at[2] + range * 1.1];
                face(&mut sim, 1, at);
                assert_eq!(sim.hostage_sees(1, crate::eventlog::Actor::Player(0)), rule && low, "rule {rule} {stance:?}");
            }
        }
    }

    #[test]
    fn a_hostage_joins_by_its_contacts_not_by_a_ray_from_the_operative() {
        // Beyond the close distance, a hostage facing away has the man out of its cone: no contact, whatever the line
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.escort_sight = true;
        sim.escort_known = true;
        sim.npcs[1].pos = [400.0, 0.0, -100.0];
        team_of(&mut sim, true, vec![0]);
        let at = sim.players[0].player.pos;
        sim.npcs[1].yaw = (sim.npcs[1].pos[0] - at[0]).atan2(sim.npcs[1].pos[2] - at[2]).to_degrees();
        run(&mut sim, 0.5);
        assert_eq!(care(&sim), Care::Waiting, "facing away from him");
        face(&mut sim, 1, at);
        run(&mut sim, 0.5);
        assert_eq!(care(&sim), Care::Following(0), "facing him");
    }

    #[test]
    fn the_hostages_voice_choices_leave_the_games_random_numbers_alone() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.escort_sight = true;
        let mut rules = sim.rules.take().unwrap();
        let before = sim.rng;
        sim.hostage_joins_lines(&mut rules, 0, 0);
        sim.hostage_left_lines(&mut rules, 0, 0);
        assert_eq!(sim.rng, before);
    }

    #[test]
    fn a_hostage_line_stirs_those_who_hear_it_whether_or_not_the_game_has_its_file() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.original_hearing = true;
        let before = sim.heard.len();
        let mut ev = Vec::new();
        // A game with none of the files
        sim.hostage_voice(1, 0, &|_| false, &mut ev);
        assert!(ev.is_empty());
        assert_eq!(sim.heard.len(), before + 1);
    }

    #[test]
    fn a_new_owner_starts_a_hostage_afresh() {
        let mut sim = room(HRC, Kind::HostageRescue);
        let mut rules = sim.rules.take().unwrap();
        let h = &mut rules.hostages[0];
        (h.stopped, h.goal, h.repath_at, h.blocked_since, h.path) = (true, [5.0; 3], 9.0, Some(1.0), vec![([1.0; 3], None)]);
        h.set_care(Care::Waiting);
        assert!(!h.stopped && h.goal == [0.0; 3] && h.repath_at == 0.0 && h.blocked_since.is_none() && h.path.is_empty());
    }

    /// Operatives 0 to `n` (0 is the first, in front) in a line, 60 apart, hostage seeing the man at `see`
    fn file_of(n: usize, apart: f32, see: usize) -> Sim {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.escort_sight = true;
        sim.escort_known = true;
        for m in 1..n {
            sim.add_player([0.0, 0.0, -350.0 - apart * m as f32]);
        }
        sim.npcs[1].pos = [300.0, 0.0, -350.0 - apart * see as f32];
        let at = sim.players[see].player.pos;
        face(&mut sim, 1, at);
        team_of(&mut sim, true, (0..n).collect());
        sim
    }

    /// `file_of`, with a hostage nobody is left to lead going back to his own team (`Sim::hostage_returns`)
    fn returning_file(n: usize) -> Sim {
        let mut sim = file_of(n, 60.0, 0);
        (sim.hostage_returns, sim.hostage_fright) = (true, true);
        // Another team's man, far off: the mission goes on with the escort down
        sim.add_player([4000.0, 0.0, 4000.0]);
        sim.escort_teams.push(EscortTeam { number: 2, escort: false, members: vec![n] });
        sim
    }

    fn covering(sim: &Sim) -> bool {
        sim.rules.as_ref().unwrap().hostages[0].takes_cover.is_some()
    }

    #[test]
    fn when_the_last_operative_of_his_team_falls_a_hostage_takes_cover_and_2_seconds_on_may_be_shot() {
        let mut sim = returning_file(2);
        run(&mut sim, 0.2);
        assert!(matches!(care(&sim), Care::Following(_)));
        sim.players[0].respawn_at = Some(1.0e9);
        sim.players[1].respawn_at = Some(1.0e9);
        run(&mut sim, TICK * 1.1);
        assert_eq!((care(&sim), covering(&sim), sim.npcs[1].fair_game), (Care::Waiting, true, false));
        run(&mut sim, 1.8);
        assert!(!sim.npcs[1].fair_game);
        run(&mut sim, 0.4);
        assert!(sim.npcs[1].fair_game);
        // The one cover step ends, and no other follows it
        run(&mut sim, 8.0);
        assert!(!covering(&sim) && !sim.npcs[1].walking);
    }

    #[test]
    fn while_an_operative_of_his_team_is_up_the_hostage_takes_no_cover() {
        let mut sim = returning_file(2);
        run(&mut sim, 0.2);
        sim.players[0].respawn_at = Some(1.0e9);
        run(&mut sim, TICK * 1.1);
        assert!(!covering(&sim));
    }

    #[test]
    fn without_the_rule_a_hostage_whose_team_is_down_only_waits() {
        let mut sim = returning_file(1);
        sim.hostage_returns = false;
        run(&mut sim, 0.2);
        sim.players[0].respawn_at = Some(1.0e9);
        run(&mut sim, 0.2);
        assert_eq!((care(&sim), covering(&sim), sim.npcs[1].fair_game), (Care::Waiting, false, false));
    }

    /// Two terrorists of one team on its Escort rule (characters 0 and 2), who have the hostage; the operative is far off and
    /// his team off the rule
    fn captors() -> Sim {
        let mut sim = room(HRC, Kind::HostageRescue);
        (sim.escort_sight, sim.escort_known, sim.hostage_returns, sim.hostage_fright) = (true, true, true, true);
        sim.stock_ai_rest = true;
        // The mission goes on with its terrorists down
        sim.play_on = true;
        team_of(&mut sim, false, vec![0]);
        sim.npcs[1].pos = [400.0, 0.0, 300.0];
        sim.npcs.push(npc("Tango2", [300.0, 0.0, 200.0]));
        for i in [0, 2] {
            let mut mind = crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
            mind.roe.0 = 7;
            sim.npcs[i].mind = Some(mind);
        }
        let at = sim.npcs[0].pos;
        face(&mut sim, 1, at);
        run(&mut sim, 0.2);
        assert!(matches!(care(&sim), Care::Taken(_)), "{:?}", care(&sim));
        sim
    }

    // A terrorist escort with a hostage in the team fights the man he sees, and when the man is gone the fight is over in
    // that think: no step of going after him, also within the first 3 s
    #[test]
    fn an_escort_with_a_hostage_does_not_go_after_a_lost_man() {
        use super::super::terrorist::HeardStep;
        for (on, held, chases) in [(true, true, false), (false, true, true), (true, false, true)] {
            let mut sim = captors();
            (sim.original_brain, sim.heard_reaction, sim.original_hearing, sim.lost_target, sim.fight_on_the_move) = (true, true, true, true, true);
            (sim.shared_targets, sim.spread_by_gait, sim.held_auto, sim.advance_retarget, sim.god) = (true, true, true, true, true);
            sim.lost_enemy_zones = on;
            // One captor alone, the other far gone
            sim.npcs.truncate(2);
            if !held {
                sim.tell_hostage(1, Care::Waiting);
                sim.npcs[1].inactive = true;
            }
            let man = sim.npcs[0].pos;
            sim.players[0].player.pos = [man[0], 0.0, man[2] - 450.0];
            sim.npcs[0].yaw = 180.0;
            run(&mut sim, 1.0);
            assert!(sim.npcs[0].mind.as_ref().unwrap().engaged, "rule {on}, held {held}: he never fought");
            sim.players[0].player.pos = [0.0, 0.0, -100_000.0];
            let mut chased = false;
            for _ in 0..30 {
                sim.tick(&[Input::default()], TICK);
                chased |= sim.npcs[0].mind.as_ref().unwrap().heard_steps.iter().any(|s| matches!(s, HeardStep::EngageEnemy { .. }));
            }
            assert_eq!(chased, chases, "rule {on}, held {held}");
        }
    }

    // The man behind the captive is waited for at the spot his own walk goes to: beside the captive, on the side the
    // man before the captive gives
    #[test]
    fn a_leader_counts_the_man_at_his_spot_beside_the_captive_as_gathered() {
        let mut sim = captors();
        (sim.team_follow, sim.team_pace) = (true, true);
        let team = sim.npcs[0].mind.as_ref().unwrap().team;
        for pos in [[0.0, 0.0, 300.0], [0.0, 0.0, 300.0]] {
            let mut man = sim.npcs[2].clone();
            man.pos = pos;
            sim.npcs.push(man);
        }
        sim.npcs[0].pos = [400.0, 0.0, 300.0];
        sim.npcs[2].pos = [300.0, 0.0, 300.0];
        sim.npcs[1].pos = [200.0, 0.0, 300.0];
        sim.npcs[1].yaw = 90.0;
        for (k, i) in [0, 2, 3, 4].into_iter().enumerate() {
            let mind = sim.npcs[i].mind.as_mut().unwrap();
            mind.member = k;
            mind.following = (k > 0).then_some(0);
        }
        sim.npcs[2].mind.as_mut().unwrap().fol.side = 3;
        let at = [200.0, 0.0, 300.0];
        let (spot, side) = crate::sim::squad::follow::formation_spot(&sim, at, 90.0, 2, 1, 2, false, true);
        assert_eq!(side, 2, "a side to stand on");
        // 60 past the spot: within reach of it, not of the captive
        let past = [spot[0] + (spot[0] - at[0]) * 0.5, 0.0, spot[2] + (spot[2] - at[2]) * 0.5];
        sim.npcs[3].pos = past;
        sim.npcs[4].pos = past;
        assert!(sim.terrorists_gathered(team, &[0, 2, 3, 4], true), "{spot:?} {past:?}");
    }

    /// Terrorist `i` is busy the way `how` says: 0 gone to look at a point, 1 in panic, 2 looking at a grenade
    fn busy(sim: &mut Sim, i: usize, how: usize) {
        use crate::sim::original_ai::SlotType;
        use crate::sim::terrorist::{HeardStep, Panic};
        let now = sim.time;
        let mind = sim.npcs[i].mind.as_mut().unwrap();
        match how {
            0 => mind.heard_steps.push(HeardStep::Investigate { at: [0.0; 3], who: None, last_test: 0.0, asked: false, slot: (SlotType::Heard, 1, 0.0) }),
            1 => mind.panic = Some(Panic { level: 1, since: now, sub: None, spot: None }),
            _ => mind.grenade_look = Some(([0.0; 3], now + 60.0)),
        }
    }

    #[test]
    fn a_hostage_leaves_captors_who_are_all_gone_to_look_in_panic_or_facing_a_grenade() {
        for how in 0..3 {
            let mut sim = captors();
            busy(&mut sim, 0, how);
            run(&mut sim, TICK * 1.1);
            assert!(matches!(care(&sim), Care::Taken(_)) && !covering(&sim), "one captor stays, way {how}");
            busy(&mut sim, 2, how);
            run(&mut sim, TICK * 1.1);
            assert_eq!((care(&sim), covering(&sim)), (Care::Waiting, true), "way {how}");
            // They do not take him back while they are all busy, and the one cover step runs on
            run(&mut sim, 0.5);
            assert_eq!((care(&sim), covering(&sim)), (Care::Waiting, true), "way {how}");
        }
    }

    #[test]
    fn a_captive_walks_after_the_man_in_front_of_it_in_its_captors_file() {
        for paced in [false, true] {
            let mut sim = captors();
            (sim.team_follow, sim.team_pace) = (true, paced);
            sim.npcs[2].mind.as_mut().unwrap().member = 1;
            sim.tell_hostage(1, Care::Taken(2));
            // Its captor stands to one side of it, the leader of the captors' file to the other
            let at = sim.npcs[1].pos;
            sim.npcs[2].pos = [at[0] - 300.0, 0.0, at[2]];
            sim.npcs[0].pos = [at[0] + 300.0, 0.0, at[2]];
            run(&mut sim, 0.5);
            assert_eq!(sim.npcs[1].pos[0] > at[0], paced, "{:?} {:?}", at, sim.npcs[1].pos);
        }
    }

    // With `Sim::stock_ai_rest` the terrorist behind a captive in the file walks after the captive, not after the
    // terrorist before it
    #[test]
    fn the_man_behind_a_captive_walks_after_the_captive() {
        for rule in [true, false] {
            let mut sim = captors();
            (sim.team_follow, sim.team_pace, sim.stock_ai_rest) = (true, true, rule);
            sim.npcs[2].mind.as_mut().unwrap().member = 1;
            sim.tell_hostage(1, Care::Taken(2));
            // The captive to one side of the second man, the leader to the other
            // Nobody to fight. The captive to one side of the second man, the leader to the other, on open floor
            sim.players[0].active = false;
            sim.sht = None;
            sim.npcs[1].pos = [-200.0, 0.0, 300.0];
            sim.npcs[2].pos = [100.0, 0.0, 300.0];
            sim.npcs[0].pos = [400.0, 0.0, 300.0];
            run(&mut sim, 0.5);
            let x = sim.npcs[2].pos[0];
            assert_eq!((x < 99.0, x > 101.0), (rule, !rule), "{rule}: {:?}", sim.npcs[2].pos);
        }
    }

    #[test]
    fn a_captive_that_is_a_threat_holds_its_hands_up() {
        for threat in [true, false] {
            let mut sim = captors();
            sim.npcs[1].terrorist_threat = threat;
            run(&mut sim, TICK * 2.0);
            // Taken by a terrorist: up for one that is a threat; one that is none raises them for operatives only
            assert_eq!(sim.npcs[1].hands_up, threat);
        }
        // Without the rule it is posed as before
        let mut sim = captors();
        sim.stock_ai_rest = false;
        sim.npcs[1].terrorist_threat = true;
        run(&mut sim, TICK * 2.0);
        assert!(!sim.npcs[1].hands_up && !sim.npcs[1].stock_pose);
    }

    // With `Sim::stock_ai_rest` the man behind a captive stands near the captive, not near his leader: a cautious leader
    // counts him gathered by the man in front of him in the file, and goes on
    #[test]
    fn a_cautious_leader_does_not_wait_for_ever_for_the_man_behind_the_captive() {
        let mut sim = captors();
        (sim.team_follow, sim.team_pace, sim.stock_ai_rest) = (true, true, true);
        sim.npcs[2].mind.as_mut().unwrap().member = 1;
        sim.tell_hostage(1, Care::Taken(0));
        sim.players[0].active = false;
        sim.sht = None;
        sim.npcs[0].pos = [400.0, 0.0, 300.0];
        sim.npcs[1].pos = [290.0, 0.0, 300.0];
        sim.npcs[2].pos = [180.0, 0.0, 300.0];
        // His spot beside the leader is then across the file, out of the rear man's reach
        sim.npcs[0].yaw = 90.0;
        let mind = sim.npcs[0].mind.as_mut().unwrap();
        (mind.roe.1, mind.walked) = (crate::sim::original_ai::Pace::Cautious, -1.0);
        run(&mut sim, 8.0);
        let walked = sim.npcs[0].mind.as_ref().unwrap().walked;
        assert!(walked >= 0.0, "still waiting, {:?} {:?}", sim.npcs[1].pos, sim.npcs[2].pos);
    }

    #[test]
    fn a_captor_who_falls_leaves_the_hostage_to_the_rest_of_his_team_and_the_last_to_cover() {
        let mut sim = captors();
        let Care::Taken(first) = care(&sim) else { unreachable!() };
        let other = 2 - first;
        kill(&mut sim, first);
        run(&mut sim, TICK * 1.1);
        assert_eq!((care(&sim), covering(&sim)), (Care::Taken(other), false));
        kill(&mut sim, other);
        run(&mut sim, TICK * 1.1);
        assert_eq!((care(&sim), covering(&sim)), (Care::Waiting, true));
    }

    #[test]
    fn an_escort_operative_picks_a_hostage_up_out_of_his_cover() {
        let mut sim = captors();
        kill(&mut sim, 0);
        kill(&mut sim, 2);
        run(&mut sim, TICK * 1.1);
        assert!(covering(&sim));
        put(&mut sim, [400.0, 0.0, 200.0]);
        let at = sim.players[0].player.pos;
        face(&mut sim, 1, at);
        team_of(&mut sim, true, vec![0]);
        run(&mut sim, 0.2);
        assert_eq!((care(&sim), covering(&sim)), (Care::Following(0), false));
    }

    #[test]
    fn a_hostage_joins_the_middle_of_a_gathered_file_and_follows_the_man_ahead_of_it() {
        // Four men within the close distance of one another: it goes in at the middle (after two), behind the second
        let mut sim = file_of(4, 60.0, 0);
        run(&mut sim, 0.2);
        assert_eq!(care(&sim), Care::Following(1));
        // The man in front falls: the one before him is in front now
        sim.players[1].respawn_at = Some(1.0e9);
        run(&mut sim, 0.2);
        assert_eq!(care(&sim), Care::Following(0));
        // No man in front of it: it is handed back with no word, and the team being on Escort and it seeing the next man, it joins
        // him as any waiting hostage does, behind him
        sim.players[0].respawn_at = Some(1.0e9);
        sim.take_rescue_lines();
        run(&mut sim, TICK * 1.1);
        assert_eq!(care(&sim), Care::Waiting);
        assert!(sim.take_rescue_lines().is_empty());
        run(&mut sim, 0.2);
        assert_eq!(care(&sim), Care::Following(2));
    }

    /// The place kept while the man ahead climbs is that man's: with him fallen it is not the next one's
    #[test]
    fn a_hostage_behind_a_new_man_on_a_ladder_does_not_go_back_for_the_fallen_ones_place() {
        let mut sim = file_of(4, 60.0, 0);
        sim.follow_floor = true;
        run(&mut sim, 0.2);
        assert_eq!(care(&sim), Care::Following(1));
        assert!(sim.rules.as_ref().unwrap().hostages[0].trail.is_some());
        sim.players[1].respawn_at = Some(1.0e9);
        sim.players[0].ladder = Some(crate::ladder::OnLadder { index: 0, phase: crate::ladder::Phase::On { y: 250.0 }, lateral: 0.0, going_up: true });
        let mut rules = sim.rules.take().unwrap();
        sim.hostage_in_file(&mut rules, 0, &[0, 2, 3], &mut Vec::new());
        let h = &rules.hostages[0];
        assert_eq!((h.care, h.lead_climbs, h.trail), (Care::Following(0), true, None));
        // The man himself keeps it from tick to tick
        rules.hostages[0].trail = Some([1.0; 3]);
        sim.hostage_in_file(&mut rules, 0, &[0, 2, 3], &mut Vec::new());
        assert_eq!(rules.hostages[0].trail, Some([1.0; 3]));
    }

    #[test]
    fn a_hostage_joins_behind_the_man_it_saw_in_a_file_that_is_strung_out() {
        // Men far apart: right behind the one it saw (the last)
        let mut sim = file_of(4, 400.0, 3);
        run(&mut sim, 0.2);
        assert_eq!(care(&sim), Care::Following(3));
    }

    #[test]
    fn a_hostage_whose_rescuer_falls_never_goes_to_a_team_off_the_escort_rule() {
        let mut sim = file_of(2, 60.0, 0);
        sim.add_player([0.0, 0.0, -300.0]);
        sim.escort_teams.push(EscortTeam { number: 2, escort: false, members: vec![2] });
        run(&mut sim, 0.2);
        assert_eq!(care(&sim), Care::Following(0));
        // Man 1 is behind it; man 0 falls: it has no one in front, and the man of the other team, nearer, is not taken in his place
        sim.players[0].respawn_at = Some(1.0e9);
        run(&mut sim, TICK * 1.1);
        assert_eq!(care(&sim), Care::Waiting);
        run(&mut sim, 0.2);
        assert_eq!(care(&sim), Care::Following(1));
    }

    #[test]
    fn a_terrorist_team_on_its_escort_rule_takes_a_hostage_it_sees_and_lets_it_go_off_the_rule() {
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.escort_sight = true;
        sim.escort_known = true;
        sim.npcs[1].pos = [400.0, 0.0, 300.0];
        let at = sim.npcs[0].pos;
        face(&mut sim, 1, at);
        sim.npcs[0].mind = Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3));
        sim.npcs[0].mind.as_mut().unwrap().roe.0 = 7;
        run(&mut sim, 0.2);
        assert_eq!(care(&sim), Care::Taken(0));
        sim.npcs[0].mind.as_mut().unwrap().roe.0 = 6;
        run(&mut sim, 0.2);
        assert_eq!(care(&sim), Care::Waiting);
    }

    fn hunt_level() -> crate::sht::Sht {
        // Room 0: one area of four points, 0-1-2 joined, 3 alone; its link ends at 2. Room 1: an
        // area with no link. Room 2: no areas.
        let bytes = crate::sht::tests::file(&[
            ("101", vec![vec![([0.0, 0.0, 0.0], vec![1]), ([100.0, 0.0, 0.0], vec![0, 2]), ([200.0, 0.0, 0.0], vec![1]), ([300.0, 0.0, 0.0], vec![])]]),
            ("102", vec![vec![([0.0, 0.0, 900.0], vec![])]]),
            ("103", vec![]),
        ], &[((0, 0, 2), (0, 0, 2))], 0);
        crate::sht::parse(&bytes, 0).unwrap()
    }

    #[test]
    fn a_hunt_start_is_a_point_that_leads_to_its_areas_first_link_and_is_not_on_a_link() {
        // Only points 0 and 1 of room 101 pass: 2 is where the link ends, 3 leads nowhere, room
        // 102's area has no link, room 103 has no area
        for seed in 1..40u64 {
            let mut rng = seed | 1;
            let starts = hunt_starts(&hunt_level(), 5, &mut rng);
            assert_eq!(starts.len(), 2, "seed {seed}");
            let mut xs: Vec<f32> = starts.iter().map(|(p, _)| p[0]).collect();
            xs.sort_by(f32::total_cmp);
            assert_eq!(xs, vec![0.0, 100.0], "each point once");
            assert!(starts.iter().all(|&(_, h)| (0.0..=255.0).contains(&h) && h.fract() == 0.0));
        }
    }

    #[test]
    fn hunt_starts_follow_the_seed() {
        let bytes = crate::sht::tests::file(&[("101", vec![(0..40).map(|i| ([i as f32 * 10.0, 0.0, 0.0], vec![0])).collect()])], &[((0, 0, 0), (0, 0, 0))], 0);
        let level = crate::sht::parse(&bytes, 0).unwrap();
        let (mut a, mut b, mut c) = (7u64, 7u64, 9u64);
        let first = hunt_starts(&level, 20, &mut a);
        assert_eq!(first.len(), 20);
        assert_eq!(hunt_starts(&level, 20, &mut b), first, "the same seed, the same starts");
        assert_ne!(hunt_starts(&level, 20, &mut c), first);
        let mut d = 7u64;
        assert_eq!(hunt_starts(&level, 200, &mut d).len(), 39, "every point but the link's, and never 100 or more");
        let mut e = 7u64;
        assert!(hunt_starts(&crate::sht::Sht::default(), 5, &mut e).is_empty());
    }

    #[test]
    fn a_hunt_never_has_more_than_99_starts() {
        // 150 points that all lead to the link's end at point 0: 149 could start, 99 do
        let bytes = crate::sht::tests::file(&[("101", vec![(0..150).map(|i| ([i as f32 * 10.0, 0.0, 0.0], vec![0])).collect()])], &[((0, 0, 0), (0, 0, 0))], 0);
        let level = crate::sht::parse(&bytes, 0).unwrap();
        let mut rng = 5u64;
        let starts = hunt_starts(&level, 200, &mut rng);
        assert_eq!(starts.len(), 99);
        assert!(starts.iter().all(|(p, _)| p[0] != 0.0), "never the link's end");
    }

    /// 40 points 10 apart along x, all leading to the link's end at point 0
    fn hunt_line() -> crate::sht::Sht {
        let bytes = crate::sht::tests::file(&[("101", vec![(0..40).map(|i| ([i as f32 * 10.0, 0.0, 0.0], vec![0])).collect()])], &[((0, 0, 0), (0, 0, 0))], 0);
        crate::sht::parse(&bytes, 0).unwrap()
    }

    // Ours (hunt_safe_distance): no start nearer the team's start than the distance, and when too
    // few points are that far, as many as there are
    #[test]
    fn a_safe_distance_keeps_every_start_that_far_from_the_team() {
        let level = hunt_line();
        let rules = StartRules { away_from: vec![[0.0; 3], [5.0, 0.0, 0.0]], clear: 200.0, ..StartRules::original() };
        assert_eq!(hunt_points(&level, &StartRules::original()), 39);
        // x 210 and on: 19 points (200 is only 195 from the second point)
        assert_eq!(hunt_points(&level, &rules), 19);
        for seed in 1..20u64 {
            let mut rng = seed | 1;
            let starts = hunt_starts_with(&level, 10, &mut rng, &rules);
            assert_eq!(starts.len(), 10, "seed {seed}");
            assert!(starts.iter().all(|(p, _)| p[0] >= 205.0), "seed {seed}: {starts:?}");
        }
        let mut rng = 3u64;
        let starts = hunt_starts_with(&level, 30, &mut rng, &rules);
        assert_eq!(starts.len(), 19, "every point far enough, and no more");
        assert!(starts.iter().all(|(p, _)| p[0] >= 205.0));
    }

    // With the settings off, or a distance no point is inside, the draws and the starts are the game's
    #[test]
    fn our_hunt_rules_left_off_start_the_same_terrorists() {
        let level = hunt_line();
        let off = [
            StartRules { away_from: vec![[0.0; 3]], clear: 0.0, ..StartRules::original() },
            StartRules { away_from: vec![[-5000.0, 0.0, 0.0]], clear: 100.0, ..StartRules::original() },
            StartRules { most: 120, ..StartRules::original() },
        ];
        for seed in 1..20u64 {
            let mut a = seed;
            let theirs = hunt_starts(&level, 25, &mut a);
            for rules in &off {
                let mut b = seed;
                assert_eq!(hunt_starts_with(&level, 25, &mut b, rules), theirs, "seed {seed}, {rules:?}");
                assert_eq!(a, b, "the same draws");
            }
        }
    }

    // Ours (hunt_uncapped): past the game's 99 starts, up to the rules' most
    #[test]
    fn uncapped_rules_start_more_than_99() {
        let bytes = crate::sht::tests::file(&[("101", vec![(0..150).map(|i| ([i as f32 * 10.0, 0.0, 0.0], vec![0])).collect()])], &[((0, 0, 0), (0, 0, 0))], 0);
        let level = crate::sht::parse(&bytes, 0).unwrap();
        let mut rng = 5u64;
        assert_eq!(hunt_starts_with(&level, 200, &mut rng, &StartRules { most: 120, ..StartRules::original() }).len(), 120);
        let mut rng = 5u64;
        assert_eq!(hunt_starts_with(&level, 200, &mut rng, &StartRules::original()).len(), 99);
    }

    #[test]
    fn a_link_with_both_ends_in_one_area_stops_only_its_first_end() {
        // As the game asks a link for its end in an area: the first end that is in it
        let bytes = crate::sht::tests::file(&[("101", vec![vec![([0.0; 3], vec![1, 2]), ([10.0, 0.0, 0.0], vec![0]), ([20.0, 0.0, 0.0], vec![0])]])], &[((0, 0, 0), (0, 0, 1))], 0);
        let level = crate::sht::parse(&bytes, 0).unwrap();
        let mut rng = 3u64;
        let mut xs: Vec<f32> = hunt_starts(&level, 5, &mut rng).iter().map(|(p, _)| p[0]).collect();
        xs.sort_by(f32::total_cmp);
        assert_eq!(xs, vec![10.0, 20.0]);
    }

    // One room, one area: four starting points round (0, 0) and a hub at (0, 50) where the link
    // ends, so the four pass and the hub does not
    fn facing_level() -> crate::sht::Sht {
        let spoke = |p: V3| (p, vec![4]);
        let bytes = crate::sht::tests::file(&[
            ("101", vec![vec![spoke([100.0, 0.0, 0.0]), spoke([-100.0, 0.0, 0.0]), spoke([0.0, 0.0, 200.0]), spoke([0.0, 0.0, -200.0]), ([0.0, 0.0, 50.0], vec![0, 1, 2, 3])]]),
        ], &[((0, 0, 4), (0, 0, 4))], 0);
        crate::sht::parse(&bytes, 0).unwrap()
    }

    // The draws of `hunt_starts_with` on `facing_level`, written out: a room, an area and a point
    // until one is free and is not the hub, then (unless the zone gave it) a heading
    fn facing_replay(count: usize, rng: &mut u64, heading_draw: bool) -> Vec<(u32, Option<u32>)> {
        let mut used = Vec::new();
        let mut out = Vec::new();
        for _ in 0..count {
            let n = loop {
                draw(rng, 0, 0);
                draw(rng, 0, 0);
                let n = draw(rng, 0, 4);
                if n != 4 && !used.contains(&n) {
                    break n;
                }
            };
            used.push(n);
            out.push((n, heading_draw.then(|| draw(rng, 0, 255))));
        }
        out
    }

    #[test]
    fn a_start_faces_away_from_the_nearest_insertion_zones_centre() {
        let level = facing_level();
        // Two zones: a box round (0, 0), and a far one the starts are not near
        let rules = StartRules { zones: vec![[0.0, 0.0], [9000.0, 9000.0]], ..StartRules::original() };
        let mut rng = 5u64;
        let starts = hunt_starts_with(&level, 4, &mut rng, &rules);
        assert_eq!(starts.len(), 4);
        // The formula, by hand: a quarter turn is 64, a half 128, three quarters 192
        let face = |p: V3| starts.iter().find(|s| s.0 == p).map(|s| s.1).unwrap();
        let near = |a: f32, b: f32| (a - b).abs() <= 1.0;
        assert!(near(face([100.0, 0.0, 0.0]), 64.0), "x > 0 faces a quarter turn");
        assert!(near(face([-100.0, 0.0, 0.0]), 192.0), "x < 0 faces three quarters");
        assert_eq!(face([0.0, 0.0, 200.0]), 0.0, "straight down +z faces 0");
        assert!(near(face([0.0, 0.0, -200.0]), 128.0));
        // And exactly the stated arithmetic
        for &(p, h) in &starts {
            let len = (p[0] * p[0] + p[2] * p[2]).sqrt();
            let mut theta = (p[2] / len).clamp(-1.0, 1.0).acos();
            if p[0] / len < 0.0 {
                theta = 6.2831855_f32 - theta;
            }
            assert_eq!(h, (theta * 256.0 / 6.2831855_f32) as i32 as f32);
        }
        // The nearest zone decides, not the first
        let rules = StartRules { zones: vec![[9000.0, 9000.0], [0.0, 200.0]], ..StartRules::original() };
        let mut rng = 5u64;
        let starts = hunt_starts_with(&level, 4, &mut rng, &rules);
        let (x, z) = (100.0f32, -200.0f32);
        let len = (x * x + z * z).sqrt();
        let theta = (z / len).acos();
        let want = (theta * 256.0 / 6.2831855_f32) as i32 as f32;
        assert_eq!(starts.iter().find(|s| s.0 == [100.0, 0.0, 0.0]).unwrap().1, want);
    }

    #[test]
    fn with_no_zone_the_headings_are_drawn_and_with_one_the_rng_makes_no_heading_draw() {
        let level = facing_level();
        let (mut a, mut b) = (11u64, 11u64);
        let plain = hunt_starts_with(&level, 4, &mut a, &StartRules::original());
        let replay = facing_replay(4, &mut b, true);
        assert_eq!(a, b, "no zones: the draws are today's");
        let nodes = [[100.0, 0.0, 0.0], [-100.0, 0.0, 0.0], [0.0, 0.0, 200.0], [0.0, 0.0, -200.0]];
        for (s, (n, h)) in plain.iter().zip(&replay) {
            assert_eq!((s.0, s.1), (nodes[*n as usize], h.unwrap() as f32));
        }
        let (mut c, mut d) = (11u64, 11u64);
        let faced = hunt_starts_with(&level, 4, &mut c, &StartRules { zones: vec![[0.0, 0.0]], ..StartRules::original() });
        let replay = facing_replay(4, &mut d, false);
        assert_eq!(c, d, "a zone: only the room, area and point draws");
        assert_ne!(a, c);
        assert_eq!(faced.iter().map(|s| s.0).collect::<Vec<_>>(), replay.iter().map(|(n, _)| nodes[*n as usize]).collect::<Vec<_>>());
    }

    // Room "101" is facing_level's; room "102" has one point that passes, far off at (-5000, 0, 0)
    fn two_room_level() -> crate::sht::Sht {
        let spoke = |p: V3| (p, vec![4]);
        let bytes = crate::sht::tests::file(&[
            ("101", vec![vec![spoke([100.0, 0.0, 0.0]), spoke([-100.0, 0.0, 0.0]), spoke([0.0, 0.0, 200.0]), spoke([0.0, 0.0, -200.0]), ([0.0, 0.0, 50.0], vec![0, 1, 2, 3])]]),
            ("102", vec![vec![([-5000.0, 0.0, 0.0], vec![1]), ([-5000.0, 0.0, 60.0], vec![0])]]),
        ], &[((0, 0, 4), (0, 0, 4)), ((1, 0, 1), (1, 0, 1))], 0);
        crate::sht::parse(&bytes, 0).unwrap()
    }

    // A zone at (1050, 0, 0) grown by 1000 holds x from 50 to 2050: only the point (100, 0, 0) of room 101
    fn box_at(room: Option<usize>) -> ZoneBox {
        ZoneBox::grown([1050.0, 0.0, 0.0], [1050.0, 0.0, 0.0], room)
    }

    #[test]
    fn a_zone_box_grows_by_1000_on_every_side() {
        let b = ZoneBox::grown([10.0, 20.0, 30.0], [40.0, 50.0, 60.0], None);
        assert_eq!((b.min, b.max), ([-990.0, -980.0, -970.0], [1040.0, 1050.0, 1060.0]));
        assert!(b.holds([1040.0, -980.0, 0.0]) && !b.holds([1041.0, 0.0, 0.0]) && !b.holds([0.0, 0.0, -971.0]));
    }

    #[test]
    fn a_start_in_the_zones_room_and_inside_its_grown_box_is_refused_and_one_outside_is_kept() {
        let level = facing_level();
        let rules = StartRules { boxes: vec![box_at(Some(0))], flagged: vec![false], ..StartRules::original() };
        let mut rng = 7u64;
        let starts = hunt_starts_with(&level, 4, &mut rng, &rules);
        assert_eq!(starts.len(), 3, "the point in the box is never started");
        assert!(starts.iter().all(|s| s.0 != [100.0, 0.0, 0.0]));
        for p in [[-100.0, 0.0, 0.0], [0.0, 0.0, 200.0], [0.0, 0.0, -200.0]] {
            assert!(starts.iter().any(|s| s.0 == p), "{p:?} is outside the box and is kept");
        }
        assert_eq!(hunt_points(&level, &rules), 3);
    }

    #[test]
    fn a_start_in_a_flagged_room_inside_a_zones_box_is_refused_in_another_room_too() {
        let level = two_room_level();
        let reached = |rules: &StartRules| {
            let mut rng = 3u64;
            hunt_starts_with(&level, 5, &mut rng, rules)
        };
        // The zone is in room 1 (index 1); the box holds a point of room 0 only
        let unflagged = StartRules { boxes: vec![box_at(Some(1))], flagged: vec![false, false], ..StartRules::original() };
        let all = reached(&unflagged);
        assert_eq!(all.len(), 5, "room 0 is not the zone's room and has no flag: the point stays");
        assert!(all.iter().any(|s| s.0 == [100.0, 0.0, 0.0]));
        let flagged = StartRules { flagged: vec![true, false], ..unflagged.clone() };
        let some = reached(&flagged);
        assert_eq!(some.len(), 4);
        assert!(some.iter().all(|s| s.0 != [100.0, 0.0, 0.0]), "the flagged room's point in the box is refused");
        // A flagged room's point outside every box is kept, and the zone's own room outside it too
        assert!(some.iter().any(|s| s.0 == [-5000.0, 0.0, 0.0]) && some.iter().any(|s| s.0 == [-100.0, 0.0, 0.0]));
        // The zone's room refuses whatever its own flag
        let own = StartRules { boxes: vec![box_at(Some(0))], flagged: vec![false, false], ..StartRules::original() };
        assert_eq!(reached(&own).len(), 4);
    }

    #[test]
    fn with_no_box_or_none_reached_the_draws_are_todays() {
        let level = two_room_level();
        let (mut a, mut b, mut c) = (5u64, 5u64, 5u64);
        let plain = hunt_starts_with(&level, 5, &mut a, &StartRules::original());
        // A box far from every point refuses nothing, flags or not
        let far = ZoneBox::grown([90000.0, 0.0, 0.0], [90000.0, 0.0, 0.0], Some(0));
        let boxed = hunt_starts_with(&level, 5, &mut b, &StartRules { boxes: vec![far], flagged: vec![true, true], ..StartRules::original() });
        assert_eq!((plain.clone(), a), (boxed, b));
        assert_eq!(hunt_starts_with(&level, 5, &mut c, &StartRules { boxes: Vec::new(), flagged: vec![true, true], ..StartRules::original() }), plain);
        assert_eq!(a, c);
    }

    #[test]
    fn draw_stays_in_its_range() {
        let mut rng = 3u64;
        let mut seen = [false; 5];
        for _ in 0..500 {
            let v = draw(&mut rng, 1, 5);
            assert!((1..=5).contains(&v));
            seen[v as usize - 1] = true;
        }
        assert!(seen.iter().all(|&s| s));
        assert_eq!(draw(&mut rng, 4, 4), 4);
    }

    /// A mission of the game as played alone: its terrorists made inert so that nothing shoots
    /// anyone, the operative on the floor where the plan puts the team
    fn campaign(name: &str) -> Option<(Sim, std::path::PathBuf)> {
        use crate::collision::{CollisionWorld, Params};
        // Without the game's data there is nothing to play
        if !std::path::Path::new("data/mission").is_dir() {
            return None;
        }
        let file = crate::mission::named(name, Difficulty::Medium).unwrap_or_else(|| panic!("no mission {name}"));
        let map_path = crate::mission::map_of(&file).expect("its level");
        let teams = crate::mission::read(&file).expect("its teams");
        let mut chars = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")?;
        let level = Rc::new(crate::map::read(&map_path).expect("its map"));
        let world = CollisionWorld::from_map(&level, Params::default());
        let npcs = crate::sim::characters::place_terrorists(&teams, 7, &crate::mission::setting(&file), &world, &mut chars);
        let roles = roles_of(&teams);
        assert_eq!(roles.len(), npcs.len());
        let layout = crate::mission::layout(&file);
        let conditions = VicCond::read(&crate::mission::viccond(&file).expect("its conditions")).unwrap();
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, Some(chars), npcs);
        sim.god = true;
        sim.respawn = false;
        let start = crate::mission::insertion_of(&file, crate::plan::StartRule::Before).expect("its plan's start");
        let at = start.spots(|_| None)[start.place];
        let y = sim.world.ground_at(at[0], at[2], at[1] + 100.0).expect("a floor at the start");
        sim.add_player([at[0], y, at[2]]);
        sim.start_rules(MissionRules::new(crate::mission::kind_of(&file), conditions, roles, layout.extraction));
        for n in &mut sim.npcs {
            n.mind = None;
        }
        Some((sim, file))
    }

    #[test]
    fn cl01s_hostages_are_taken_one_by_one_to_its_extraction_zone_and_the_mission_is_won() {
        let Some((mut sim, file)) = campaign("cl01_hrc") else { return };
        let zone = sim.rules.as_ref().unwrap().extraction.expect("an extraction zone");
        let hostages: Vec<usize> = sim.rules.as_ref().unwrap().hostages.iter().map(|h| h.npc).collect();
        assert!(!hostages.is_empty(), "{} has hostages", file.display());
        let door = zone.center();
        let floor = sim.world.ground_at(door[0], door[2], door[1] + 100.0).unwrap();
        for (k, &i) in hostages.iter().enumerate() {
            // The operative goes to the hostage, who follows them to the zone
            let n = &sim.npcs[i];
            let feet = [n.pos[0] + 60.0, n.floor, n.pos[2]];
            put(&mut sim, feet);
            run(&mut sim, 0.2);
            assert!(matches!(sim.rules.as_ref().unwrap().hostages[k].care, Care::Following(0)), "hostage {k} follows");
            put(&mut sim, [door[0], floor, door[2]]);
            let mut out = false;
            for _ in 0..(120.0 / TICK) as usize {
                sim.tick(&[Input::default()], TICK);
                if sim.rules.as_ref().unwrap().hostages[k].care == Care::Out {
                    out = true;
                    break;
                }
            }
            let n = &sim.npcs[i];
            assert!(out, "hostage {k} ({}) did not get to the zone: at {:?}, zone {:?}", n.name, n.pos, zone);
        }
        let s = sim.mission_status().unwrap();
        assert_eq!((s.hostages_out, s.hostages_total), (hostages.len() as u32, hostages.len() as u32));
        assert_eq!(s.outcome, Outcome::Complete, "{:?}", s.goals);
    }

    #[test]
    fn cl01s_mission_is_lost_when_a_hostage_dies() {
        let Some((mut sim, _)) = campaign("cl01_hrc") else { return };
        let i = sim.rules.as_ref().unwrap().hostages[0].npc;
        kill(&mut sim, i);
        run(&mut sim, 0.1);
        let s = sim.mission_status().unwrap();
        assert!(matches!(s.outcome, Outcome::Failed(Some(_))), "{:?}", s);
        assert!(s.goals.iter().any(|(_, st)| *st == State::Failed));
    }

    #[test]
    fn the_trainings_hostage_killed_after_the_last_terrorist_changes_nothing() {
        for name in ["m00_hr_twostory_1", "m00_hr_twostory_2", "m00_hr_twostory_3", "m00_hr_office_1", "m00_hr_office_2", "m00_hr_office_3"] {
            let Some((mut sim, _)) = campaign(name) else { return };
            let hostages: Vec<usize> = sim.rules.as_ref().unwrap().hostages.iter().map(|h| h.npc).collect();
            assert!(!hostages.is_empty(), "{name}");
            let terrorists: Vec<usize> = (0..sim.npcs.len()).filter(|&i| sim.rules.as_ref().unwrap().roles[i] == Role::Terrorist).collect();
            assert!(!terrorists.is_empty(), "{name}");
            for &t in &terrorists {
                kill(&mut sim, t);
            }
            run(&mut sim, 0.1);
            assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Complete, "{name}");
            kill(&mut sim, hostages[0]);
            run(&mut sim, 0.1);
            assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Complete, "{name}: play ended at the win");
        }
    }

    #[test]
    fn cl01s_mission_is_lost_whichever_hostage_dies() {
        let Some((sim0, _)) = campaign("cl01_hrc") else { return };
        let hostages: Vec<usize> = sim0.rules.as_ref().unwrap().hostages.iter().map(|h| h.npc).collect();
        assert_eq!(hostages.len(), 2);
        for i in hostages {
            let (mut sim, _) = campaign("cl01_hrc").unwrap();
            let name = sim.npcs[i].name.clone();
            kill(&mut sim, i);
            run(&mut sim, 0.1);
            let s = sim.mission_status().unwrap();
            assert!(matches!(s.outcome, Outcome::Failed(Some(_))), "{name} dead: {:?}", s);
            assert_eq!(s.hostages_dead, 1, "{name}");
        }
    }

    #[test]
    fn cl01s_executed_hostages_lie_dead_from_the_start_and_are_neither_terrorists_nor_hostages() {
        let Some((mut sim, _)) = campaign("cl01_hrc") else { return };
        let corpses: Vec<usize> = (0..sim.npcs.len()).filter(|&i| sim.npcs[i].name.starts_with("Dead #")).collect();
        assert_eq!(corpses.len(), 3);
        for &i in &corpses {
            assert!(sim.npcs[i].health.is_dead(), "{} lies dead", sim.npcs[i].name);
            assert_eq!(sim.rules.as_ref().unwrap().roles[i], Role::Corpse);
        }
        run(&mut sim, 0.1);
        let s = sim.mission_status().unwrap();
        // The 9 armed terrorists and the 2 hostages are the mission's; nobody is lost yet
        assert_eq!((s.terrorists_total, s.terrorists_left, s.hostages_total, s.hostages_dead), (9, 9, 2, 0));
        assert_eq!(s.outcome, Outcome::Going);
    }

    #[test]
    fn a_plan_with_kill_self_makes_its_member_a_corpse() {
        let team = |plan: &[&str]| crate::mission::Team {
            name: "t".into(), terrorists: true, location_known: false, icon_shown: false, active: true, first_member_terrorist: true,
            members: vec![crate::mission::Member { name: "m".into(), actor: String::new(), kit: String::new(), alertness: Default::default(), stance: Stance::Stand, radio: false, phone: false, primary: false }],
            starts: vec![([0.0; 3], 0.0)],
            plan: crate::mission::Plan { steps: plan.iter().map(|l| l.to_string()).collect(), ..Default::default() }, reactions: Vec::new(), at_node: false, fire_team: None, start_sight: None,
        };
        assert_eq!(roles_of(&[team(&["KillSelf BulletToChestFront"])]), [Role::Corpse]);
        assert_eq!(roles_of(&[team(&["GuardSpot plus 10 0"])]), [Role::Terrorist]);
    }

    #[test]
    fn a_terrorist_hunt_on_cl01_places_as_many_terrorists_as_asked() {
        use crate::collision::{CollisionWorld, Params};
        if !std::path::Path::new("data/mission").is_dir() {
            return;
        }
        let file = crate::mission::named("cl01_tht", Difficulty::Medium).expect("the hunt");
        let map_path = crate::mission::map_of(&file).expect("its level");
        let Some(mut chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let roster = crate::mission::read(&file).unwrap();
        assert_eq!(crate::mission::kind_of(&file), Kind::TerroristHunt);
        assert!(roster.len() >= 30, "a roster of {}", roster.len());
        let level = crate::map::read(&map_path).unwrap();
        let world = CollisionWorld::from_map(&level, Params::default());
        let graph = crate::sht::read(&map_path, level.portals.portals.len()).expect("the level's .sht");
        for count in [1, 12, 30] {
            let mut rng = 3u64;
            let teams = crate::mission::hunt(&roster, count, &mut rng);
            let starts = hunt_starts(&graph, teams.len(), &mut rng);
            assert_eq!(starts.len(), count, "{count} starts on cl01");
            // Each on a floor of the level, none on another
            for (k, (p, _)) in starts.iter().enumerate() {
                let floor = world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or_else(|| panic!("no floor under {p:?}"));
                assert!((p[1] - floor).abs() < 100.0, "{p:?} is {} above its floor", p[1] - floor);
                assert!(starts[..k].iter().all(|(q, _)| q != p));
            }
            let teams = crate::mission::start_hunt(teams, &starts);
            let npcs = crate::sim::characters::place_terrorists(&teams, 3, &crate::mission::setting(&file), &world, &mut chars);
            assert_eq!(npcs.len(), count);
            assert!(npcs.iter().all(|n| n.mind.is_some()), "armed");
            assert_eq!(roles_of(&teams).len(), count);
        }
    }

    // Each hunt terrorist runs the mode of its team's drawn rules: Defend 5, Investigate 4, both
    // drawn among 30 on cl01; with the rule off (`hunt_roe`, before version 96) all run Investigate
    #[test]
    fn a_hunts_terrorists_run_their_teams_drawn_rules() {
        use crate::collision::{CollisionWorld, Params};
        use crate::sim::original_ai::Mode;
        if !std::path::Path::new("data/mission").is_dir() {
            return;
        }
        let file = crate::mission::named("cl01_tht", Difficulty::Medium).expect("the hunt");
        let map_path = crate::mission::map_of(&file).expect("its level");
        let Some(mut chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { panic!("no characters") };
        let level = crate::map::read(&map_path).unwrap();
        let world = CollisionWorld::from_map(&level, Params::default());
        let mut teams = crate::mission::read(&file).unwrap();
        let placed = crate::mission::place_hunt(&mut teams, 30, &level, 4).unwrap();
        assert_eq!(placed, 30);
        teams.retain(|t| t.at_node);
        let drawn: Vec<Mode> = teams.iter().map(|t| if t.plan.roe == crate::mission::Roe::Investigate { Mode::Investigate } else { Mode::Defend }).collect();
        assert!(drawn.contains(&Mode::Investigate) && drawn.contains(&Mode::Defend), "{drawn:?}");
        for on in [true, false] {
            let setting = crate::mission::Setting { hunt_roe: on, ..crate::mission::setting(&file) };
            let npcs = crate::sim::characters::place_terrorists(&teams, 4, &setting, &world, &mut chars);
            let modes: Vec<Mode> = npcs.iter().map(|n| n.mind.as_ref().expect("armed").mode()).collect();
            if on {
                assert_eq!(modes, drawn);
            } else {
                assert!(modes.iter().all(|&m| m == Mode::Investigate), "{modes:?}");
            }
        }
    }

    // Every hunt and lone wolf of the data starts 30 terrorists on its level's own points
    #[test]
    fn every_hunt_of_the_data_can_start_thirty_terrorists() {
        if !std::path::Path::new("data/mission").is_dir() {
            return;
        }
        let files: Vec<std::path::PathBuf> = crate::gamedata::list("data/mission").into_iter()
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tht") || e.eq_ignore_ascii_case("lwf")))
            .collect();
        let mut hunts = 0;
        for file in &files {
            let Some(map_path) = crate::mission::map_of(file) else { continue };
            let Ok(level) = crate::map::read(&map_path) else { continue };
            let Ok(graph) = crate::sht::read(&map_path, level.portals.portals.len()) else { continue };
            let Ok(roster) = crate::mission::read(file) else { continue };
            let mut rng = 9u64;
            let teams = crate::mission::hunt(&roster, 30, &mut rng);
            if teams.is_empty() {
                continue;
            }
            let starts = hunt_starts(&graph, teams.len(), &mut rng);
            assert_eq!(starts.len(), teams.len(), "{}", file.display());
            hunts += 1;
        }
        assert!(hunts > 100, "only {hunts} hunts started");
    }

    #[test]
    fn the_use_action_takes_a_hostage_along_and_then_has_them_stay() {
        use crate::hud_modern::{Reach, UseAction};
        let mut sim = room(HRC, Kind::HostageRescue);
        sim.rules.as_mut().unwrap().auto_follow = false;
        run(&mut sim, 0.5);
        assert_eq!(sim.use_action(0, [0.0, 0.0, 1.0], false), Some((UseAction::TakeAlong, Reach::Own)));
        assert!(sim.use_hostage(0, [0.0, 0.0, 1.0]));
        assert_eq!(sim.use_action(0, [0.0, 0.0, 1.0], false), Some((UseAction::Stay, Reach::Own)));
        // Out of reach: no action
        put(&mut sim, [0.0, 0.0, 200.0]);
        assert_eq!(sim.use_action(0, [0.0, 0.0, 1.0], false), None);
    }

    /// Biodome's plate 025_adtplate09 and its two sliding leaves, with a hostage walking up to them
    /// to follow an operative far past: the hostage stood where its body met the half-open leaves,
    /// pushed off the plate and back every other tick, so the leaves never finished opening
    fn biodome_doorway(wait: bool) -> Option<(Sim, usize)> {
        let setup = crate::net::proto::Setup { map: "data/map/cl16/cl16.map".to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).ok()?;
        sim.gunfire = None;
        sim.room_starts = false;
        sim.npcs.clear();
        sim.npcs.push(npc("Hostage1", [19300.0, 33017.0, 33266.0]));
        let slot = sim.add_player([16253.0, 33017.0, 33173.0])?;
        sim.predict(slot, &Input::default(), TICK);
        sim.set_original_slopes(true);
        sim.load_ladder_walls();
        sim.set_stair_floor_fix(true);
        sim.set_floor_bound(true);
        sim.hostage_leaf_wait = wait;
        sim.god = true;
        sim.respawn = false;
        sim.start_rules(MissionRules::new(Kind::HostageRescue, VicCond::parse(HRC), vec![Role::Hostage], None));
        sim.tell_hostage(0, Care::Following(slot));
        let plate = sim.touchplates.iter().position(|p| p.name.eq_ignore_ascii_case("025_adtplate09"))?;
        Some((sim, plate))
    }

    /// The plate's presses and releases over `seconds`, and the hostage's last x
    fn plate_flips(sim: &mut Sim, seconds: f32) -> (usize, f32) {
        let mut flips = 0;
        for _ in 0..(seconds / TICK) as usize {
            let ev = sim.tick(&[Input::default()], TICK);
            flips += ev.iter().filter(|e| matches!(e, Event::Log(l) if l.contains("025_adtplate09 -> door 025_adoor03"))).count();
        }
        (flips, sim.npcs[0].pos[0])
    }

    #[test]
    fn a_hostage_walking_up_to_an_opening_automatic_door_waits_and_the_plate_does_not_chatter() {
        let Some((mut sim, plate)) = biodome_doorway(true) else { return };
        let (flips, x) = plate_flips(&mut sim, 12.0);
        assert!(flips <= 2, "the plate flipped {flips} times in 12 s");
        assert!(x < 18500.0, "the hostage came through the doorway to x {x}");
        assert!(sim.touchplate_pressed.len() > plate);
    }

    #[test]
    fn before_version_78_the_hostage_walks_into_the_leaves_and_the_plate_chatters() {
        let Some((mut sim, _)) = biodome_doorway(false) else { return };
        // A file of version 77 has no walls of its own rooms for the hostage either (`Sim::body_rooms`), nor the motion clock
        (sim.body_rooms, sim.motion_clock, sim.escort_follow) = (false, false, false);
        let (flips, _) = plate_flips(&mut sim, 12.0);
        assert!(flips > 20, "the plate flipped {flips} times in 12 s");
    }

    #[test]
    fn a_hostage_following_an_operative_stops_at_the_wall_of_its_own_room() {
        // Room 2 stands over z -100 to 150 with its wall at z = 100; the operative waits beyond it, in room 1 only
        let mut sim = crate::sim::two_rooms_fixture::wall_of_a_room_nobody_is_in();
        sim.hostage_follow = crate::recording::live_hostage_follow();
        sim.npcs.push(npc("Hostage1", [0.0, 0.0, -50.0]));
        sim.players[0].player.pos = [0.0, 0.0, 300.0];
        sim.god = true;
        sim.start_rules(MissionRules::new(Kind::HostageRescue, VicCond::parse(HRC), vec![Role::Hostage], None));
        sim.tell_hostage(0, Care::Following(0));
        sim.tick(&[Input::default()], TICK);
        crate::sim::two_rooms_fixture::put_up_the_wall(&mut sim);
        let mut furthest = f32::NEG_INFINITY;
        for _ in 0..(8.0 / TICK) as usize {
            sim.tick(&[Input::default()], TICK);
            furthest = furthest.max(sim.npcs[0].pos[2]);
        }
        assert!(furthest > 0.0, "the hostage did not follow: z {furthest}");
        assert!(furthest < 100.0, "the hostage walked through the wall of its room: z {furthest}");
    }

    #[test]
    fn a_plate_held_by_two_stays_held_when_one_leaves() {
        let Some((mut sim, plate)) = biodome_doorway(true) else { return };
        let p = &sim.touchplates[plate];
        let at = |u: f32, w: f32| -> V3 {
            let l = [(p.min[0] + p.max[0]) / 2.0 + u, (p.min[1] + p.max[1]) / 2.0, (p.min[2] + p.max[2]) / 2.0 + w];
            [0, 1, 2].map(|c| p.origin[c] + (0..3).map(|k| p.axes[k][c] * l[k]).sum::<f32>())
        };
        let (a, b) = (at(0.0, 0.0), at(10.0, 20.0));
        sim.npcs.clear();
        sim.npcs.push(npc("A", a));
        sim.npcs.push(npc("B", b));
        sim.npcs[0].floor = a[1];
        sim.npcs[1].floor = b[1];
        sim.rules = None;
        sim.tick(&[Input::default()], TICK);
        assert!(sim.touchplate_pressed[plate]);
        // One steps off: the other still holds the plate, and the leaves are not toggled again
        sim.npcs[0].pos = [a[0] + 4000.0, a[1], a[2]];
        let ev = sim.tick(&[Input::default()], TICK);
        assert!(sim.touchplate_pressed[plate], "released with a man still on it");
        assert!(!ev.iter().any(|e| matches!(e, Event::Log(l) if l.contains("025_adtplate09"))));
    }

    /// `run`, keeping the hostages' lines of the event log
    fn run_log(sim: &mut Sim, seconds: f32, lines: &mut Vec<String>) {
        for _ in 0..(seconds / TICK) as usize {
            sim.tick(&[Input::default()], TICK);
            lines.extend(sim.people_events.iter().map(|e| e.to_json()).filter(|l| l.contains("\"hostage_")));
        }
    }

    /// A hostage with a man to follow who has not moved for 3 s is told of once in the event log, and once more when she
    /// goes on; one who is beside him, or waits by order, is not
    #[test]
    fn a_hostage_that_stands_still_with_a_man_to_follow_is_logged_once_and_again_when_she_goes_on() {
        for rule in [false, true] {
            let mut sim = room(HRC, Kind::HostageRescue);
            sim.area_floors = rule;
            let mut lines = Vec::new();
            run_log(&mut sim, 6.0, &mut lines);
            assert_eq!(care(&sim), Care::Following(0));
            assert_eq!(lines, Vec::<String>::new(), "beside him");
            put(&mut sim, [300.0, 0.0, -250.0]);
            run_log(&mut sim, 4.0, &mut lines);
            put(&mut sim, [700.0, 0.0, -250.0]);
            run_log(&mut sim, 12.0, &mut lines);
            assert_eq!(lines.len(), 1, "{lines:?}");
            let at = sim.npcs[1].pos;
            for part in ["\"event\":\"hostage_stop\"".to_string(), "\"hostage\":\"n1\"".to_string(), format!("\"at\":[{:.0},{:.0},{:.0}]", at[0], at[1], at[2]),
                "\"area\":null".to_string(), format!("\"stuck_rule\":{rule}"), "\"stuck\":".to_string(), "\"way\":".to_string(), "\"first\":".to_string(), "\"man\":[700,".to_string()] {
                assert!(lines[0].contains(&part), "{part} in {}", lines[0]);
            }
            put(&mut sim, [-300.0, 0.0, -250.0]);
            run_log(&mut sim, 8.0, &mut lines);
            assert_eq!(lines.len(), 2, "{lines:?}");
            assert!(lines[1].contains("\"event\":\"hostage_moves\""), "{}", lines[1]);
            // Told to stay, far from him: waiting by order
            sim.rules.as_mut().unwrap().hostages[0].set_care(Care::Staying);
            put(&mut sim, [300.0, 0.0, -350.0]);
            run_log(&mut sim, 6.0, &mut lines);
            assert_eq!(lines.len(), 2, "{lines:?}");
        }
    }
}
