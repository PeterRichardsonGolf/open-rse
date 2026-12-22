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
use crate::objectives::{Facts, Outcome, State, Tracker, VicCond};

use super::terrorist::{RUN_SPEED, TURN_RATE, WALK_SPEED, turn_toward};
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
const HURRY_BEYOND: f32 = 500.0;
/// How far the nearest operative can be for a hostage to look for another when theirs falls
const LOSE_HEART: f32 = 900.0;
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
    /// It pressed on with a step this tick (`walk_hostage`), moved or not: what its stuck anchors count
    pressed: bool,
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
}

impl Hostage {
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
        self.pressed = false;
        self.lead = None;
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
    facts: Facts,
}

impl MissionRules {
    pub fn new(kind: Kind, conditions: VicCond, roles: Vec<Role>, extraction: Option<Zone>) -> MissionRules {
        let hostages = roles.iter().enumerate().filter(|(_, r)| **r == Role::Hostage)
            .map(|(npc, _)| Hostage { npc, care: Care::Waiting, path: Vec::new(), goal: [0.0; 3], repath_at: 0.0, blocked_since: None, stopped: false, anchors: [([0.0; 3], 0.0); 2], stuck: false, stuck_ask: 0.0, stuck_way: None, pressed: false, voice_due: None, team: None, ahead: Vec::new(), order: 0, rescuer: None, lead: None })
            .collect();
        MissionRules { kind, tracker: Tracker::new(conditions), roles, hostages, extraction, pickup: PICKUP, auto_follow: true, last_come: Vec::new(), joined: 0, ended: None, facts: Facts::default() }
    }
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

    /// Tells a hostage (by character) to follow an operative, or to stay. A hostage already out is left.
    pub fn tell_hostage(&mut self, npc: usize, care: Care) {
        if let Some(h) = self.rules.as_mut().and_then(|r| r.hostages.iter_mut().find(|h| h.npc == npc)) {
            if h.care != Care::Out {
                h.set_care(care);
            }
        }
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
        let pick = r.hostages.iter().filter(|h| h.care != Care::Out && !self.npcs[h.npc].health.is_dead() && (!self.hostage_follow || self.npcs[h.npc].escortable)).filter_map(|h| {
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
        if rules.ended.is_none() {
            self.hostages_tick(&mut rules, dt, ev);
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
                    if !dead && n.mind.as_ref().is_some_and(|m| m.target.is_some() || m.known.iter().any(|k| k.sign == super::terrorist::Sign::Seen && k.who.is_some())) {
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
        for h in &rules.hostages {
            if h.care == Care::Out {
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
        // Seen is something that stays so: the tracker latches it as it comes about
        let now = self.time;
        let before: Vec<State> = rules.tracker.listed().into_iter().map(|(_, _, st)| st).collect();
        rules.tracker.update(&f, now);
        if f.team_total > 0 && f.team_alive == 0 {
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

    fn hostages_tick(&mut self, rules: &mut MissionRules, dt: f32, ev: &mut Vec<Event>) {
        let ops = self.operatives();
        let now = self.time;
        let feet_of = |s: &Sim, slot: usize| s.players[slot].player.pos;
        let mut seeds_done = false;
        for k in 0..rules.hostages.len() {
            let i = rules.hostages[k].npc;
            if self.npcs[i].health.is_dead() || rules.hostages[k].care == Care::Out {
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
            let feet = [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]];
            // Out at the extraction zone
            if rules.extraction.is_some_and(|z| z.contains(feet)) && rules.hostages[k].care != Care::Staying {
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
            // With a terrorist's team (`EscortHostage`), the hostage goes after him as after an operative; his fall frees them,
            // and so does his team leaving the Escort rule (`escort_sight`)
            if let Care::Taken(t) = rules.hostages[k].care && (self.npcs.get(t).is_none_or(|n| n.health.is_dead()) || (self.escort_sight && !self.terrorist_escorts(t))) {
                rules.hostages[k].set_care(Care::Waiting);
            }
            let to = match rules.hostages[k].care {
                Care::Following(s) => rules.hostages[k].lead.unwrap_or_else(|| feet_of(self, s)),
                Care::Taken(t) => [self.npcs[t].pos[0], self.npcs[t].floor, self.npcs[t].pos[2]],
                _ => {
                    self.npcs[i].walking = false;
                    continue;
                }
            };
            // From version 85 a hostage in a posture gets up from it with its motion first, and
            // does not walk till it stands
            if self.hostage_follow && self.hostage_gets_up(i) {
                self.npcs[i].walking = false;
                continue;
            }
            let d = flat(feet, to);
            // With the operative in the zone they come all the way in, where they are out
            let in_zone = rules.extraction.is_some_and(|z| z.contains(to));
            let gap = if in_zone { ZONE_GAP } else { FOLLOW_GAP };
            let close = if self.hostage_follow && !in_zone {
                // 120 along the floor and under 180 of height between them
                d < FOLLOW_CLOSE && (feet[1] - to[1]).abs() < FOLLOW_HEIGHT
            } else {
                d < gap
            };
            // Until in the zone themselves, unless right beside them
            if close && (!in_zone || d < ARRIVE / 2.0 || rules.extraction.is_some_and(|z| z.contains(feet))) {
                self.npcs[i].walking = false;
                rules.hostages[k].path.clear();
                continue;
            }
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
                if h.stuck {
                    let asks = now >= h.stuck_ask;
                    let found = if asks { self.hostage_way(feet, to, &mut seeds_done) } else { None };
                    let h = &mut rules.hostages[k];
                    if asks {
                        h.stuck_ask = now + REPATH;
                    }
                    match found {
                        Some(way) if h.stuck_way.as_ref() != Some(&way) => {
                            h.stuck_way = Some(way.clone());
                            (h.path, h.goal, h.repath_at, h.stuck) = (way, to, now + REPATH, false);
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
            let moved_on = flat(rules.hostages[k].goal, to) > MOVED;
            let h = &rules.hostages[k];
            if (h.path.is_empty() && !h.stopped) || (now >= h.repath_at && moved_on) {
                // With no way found, straight at them
                let path = self.hostage_way(feet, to, &mut seeds_done).unwrap_or_else(|| vec![(to, None)]);
                let h = &mut rules.hostages[k];
                h.repath_at = now + REPATH;
                h.stopped = false;
                h.blocked_since = None;
                h.goal = to;
                h.path = path;
            }
            let h = &mut rules.hostages[k];
            let before = h.path.first().map(|p| (p.0, flat(p.0, feet)));
            h.pressed = self.walk_hostage(&mut h.path, i, d > HURRY_BEYOND, dt, ev);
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
                (Some((_, b)), Some(a)) if n.walking && b - a < 0.25 * WALK_SPEED * dt => {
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
        floor.and_then(|f| self.nav.as_ref()?.path(&self.world, feet, &rooms, f, &there, &self.blocked_portals))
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
        let base = if self.npcs[rules.hostages[k].npc].hostage_self_control < SELF_CONTROL_LOW { 2 } else { 0 };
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
        let base = if self.npcs[rules.hostages[k].npc].hostage_self_control < SELF_CONTROL_LOW { 6 } else { 4 };
        rules.hostages[k].voice_due = Some((now + 1.0, base + coin));
    }

    /// Hostage `i` says the line of cue `cue` (`original_ai::HOSTAGE_CUES`) in its own voice, the man's or the woman's by its
    /// file's Sex; a file the game lacks plays nothing
    fn hostage_says(&mut self, i: usize, cue: usize, ev: &mut Vec<Event>) {
        self.hostage_voice(i, cue, &|name| crate::gamedata::resolve(&std::path::Path::new("data/sound").join(name)).is_some(), ev);
    }

    /// `hostage_says`, with `has` telling whether the game holds a file
    fn hostage_voice(&mut self, i: usize, cue: usize, has: &dyn Fn(&str) -> bool, ev: &mut Vec<Event>) {
        let Some(template) = super::original_ai::HOSTAGE_CUES.get(cue) else { return };
        let name = format!("English/h{}{}.wav", super::hostage::voice_letter(self.npcs[i].female), &template[2..]);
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

    /// Whether character `t` is a terrorist whose team is on the Escort rule (mode 7) and who is up
    fn terrorist_escorts(&self, t: usize) -> bool {
        self.npcs.get(t).is_some_and(|n| !n.health.is_dead() && n.mind.as_ref().is_some_and(|m| !m.surrendered() && m.mode() == super::original_ai::Mode::TerroristEscort))
    }

    /// Whether hostage `i` has `who` in its contacts: the sight test every character shares (the view of a character at its
    /// alertness, the cone and the close range, how visible the man is) and a clear line from its eyes to his chest. A
    /// glimpse, out past the sight, is no contact and never joins it.
    fn hostage_sees(&self, i: usize, who: crate::eventlog::Actor) -> bool {
        let Some((chest, _)) = self.chest_of(who) else { return false };
        let (crouched, moving) = match who {
            crate::eventlog::Actor::Player(s) => (self.players[s].player.crouched, self.players[s].aim.pace != super::aim::Pace::Stopped),
            crate::eventlog::Actor::Npc(t) => (super::terrorist::kneels(self.npcs[t].stance), self.npcs[t].walking),
        };
        let n = &self.npcs[i];
        let (half, range) = super::terrorist::view_of(crate::mission::Alertness::Bored, self.sight);
        let eye = [n.pos[0], n.floor + self.world.params().eye_height, n.pos[2]];
        super::terrorist::sees(half, range, eye, n.yaw, chest, super::terrorist::visibility(crouched, moving)) && self.sees_clear(eye, chest)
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
        let terrorist = (0..self.npcs.len()).filter(|&t| self.terrorist_escorts(t)).filter(|&t| self.hostage_sees(i, crate::eventlog::Actor::Npc(t))).map(|t| (flat([self.npcs[t].pos[0], self.npcs[t].floor, self.npcs[t].pos[2]], feet), t)).min_by(|a, b| a.0.total_cmp(&b.0));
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
        if self.nav.is_some() {
            return;
        }
        let feet = self.npcs.iter().map(|n| [n.pos[0], n.floor, n.pos[2]])
            .chain(self.spawns.iter().copied())
            .chain(self.players.iter().filter(|p| p.active).map(|p| p.player.pos));
        let seeds: Vec<(V3, Vec<u32>)> = feet.map(|f| (f, self.rooms_at(f, None))).collect();
        self.nav = Some(super::nav::Grid::new(&self.world, &self.level, &self.visibility, &seeds));
    }

    /// A step along a way, opening the doors on it
    fn walk_hostage(&mut self, path: &mut Vec<(V3, Option<u32>)>, i: usize, hurry: bool, dt: f32, ev: &mut Vec<Event>) -> bool {
        // A hostage stepping aside (`Sim::human_collision`) runs only that: his way waits, its doors unopened
        if self.human_collision && self.npcs[i].people.stepped {
            return false;
        }
        let Some(&(next, doorway)) = path.first() else {
            self.npcs[i].walking = false;
            return false;
        };
        let now = self.time;
        let rule = self.door_sounds;
        let npc = &mut self.npcs[i];
        let (dx, dz) = (next[0] - npc.pos[0], next[2] - npc.pos[2]);
        let left = (dx * dx + dz * dz).sqrt();
        // Every leaf of the doorway (a pair of leaves shares one)
        let leaves: Vec<usize> = doorway.map_or(Vec::new(), |p| (0..self.doors.len()).filter(|&k| self.doors[k].portal == Some(p as usize)).collect());
        if leaves.iter().any(|&k| {
            let auto = self.auto_doors && self.doors[k].auto;
            self.door_states[k].open < 1.0 && (!auto || self.door_states[k].opening)
        }) {
            for &k in &leaves {
                if self.auto_doors && self.doors[k].auto {
                    continue;
                }
                if self.door_states[k].wants_opening() {
                    self.door_states[k].head(true);
                    let sound = super::door_sound_name(&self.doors, rule, self.auto_doors, k, true);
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
                    ev.push(Event::Log(format!("t={now:.2} hostage {} opens door {}", npc.name, d.name)));
                }
            }
            npc.yaw = turn_toward(npc.yaw, dx.atan2(dz).to_degrees(), TURN_RATE * dt);
            npc.walking = false;
            return false;
        }
        if left < ARRIVE {
            path.remove(0);
            return false;
        }
        npc.yaw = turn_toward(npc.yaw, dx.atan2(dz).to_degrees(), TURN_RATE * dt);
        let speed = if hurry { RUN_SPEED } else { WALK_SPEED };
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
        let (to, own_floor) = if self.body_rooms {
            let (to, floor) = Sim::walk_in_own_rooms(&mut self.world, &mut self.applied_rooms, &self.visibility, &self.level, self.sht.as_ref(), self.culling, self.area_floors, npc, d, dt);
            (to, Some(floor))
        } else {
            (super::characters::walk_body(&self.world, npc, d, dt), None)
        };
        npc.pos[0] = to[0];
        npc.pos[2] = to[2];
        let floor = own_floor.unwrap_or_else(|| self.world.ground_at(npc.pos[0], npc.pos[2], npc.floor + STEP)).unwrap_or(npc.floor);
        npc.pos[1] += floor - npc.floor;
        npc.floor = floor;
        if self.body_rooms {
            Sim::advance_body(&self.visibility, &self.level, self.sht.as_ref(), &mut npc.walk_rooms, from, [to[0], floor, to[2]]);
        }
        npc.stance = Some(Stance::Stand);
        // Under `Sim::area_floors` it is walking only when the step took it somewhere: a step refused leaves it standing
        npc.walking = !self.area_floors || (to[0] - from[0]).hypot(to[2] - from[2]) > 0.0;
        npc.gait = if hurry { super::characters::Gait::Run } else { super::characters::Gait::Walk };
        true
    }
}

/// Seconds a hostage tries to get nearer where it is going before it stops (ours: as long as a
/// terrorist tries before it gives up a point of its way)
const HOSTAGE_BLOCKED: f32 = 1.0;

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
    use crate::sim::characters::Npc;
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
            name: "t".into(), terrorists: true, location_known: false, icon_shown: false, first_member_terrorist: true,
            members: vec![crate::mission::Member { name: "m".into(), actor: String::new(), kit: String::new(), alertness: Default::default(), stance: Stance::Stand, radio: false, primary: false }],
            starts: vec![([0.0; 3], 0.0)],
            plan: crate::mission::Plan { steps: plan.iter().map(|l| l.to_string()).collect(), ..Default::default() }, reactions: Vec::new(), at_node: false,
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
        let placed = crate::mission::place_hunt(&mut teams, 30, &map_path, level.portals.portals.len(), 4).unwrap();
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
        sim.load_ladder_walls(std::path::Path::new("data/map/cl16/cl16.map"));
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
        // A file of version 77 has no walls of its own rooms for the hostage either (`Sim::body_rooms`)
        sim.body_rooms = false;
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
}
