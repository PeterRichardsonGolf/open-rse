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
/// How near a following hostage stops to an operative
pub const FOLLOW_GAP: f32 = 130.0;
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
}

/// The rules in force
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
    /// When the mission ended, in sim time
    pub ended: Option<f32>,
    /// Facts as of the last tick, for the status
    facts: Facts,
}

impl MissionRules {
    pub fn new(kind: Kind, conditions: VicCond, roles: Vec<Role>, extraction: Option<Zone>) -> MissionRules {
        let hostages = roles.iter().enumerate().filter(|(_, r)| **r == Role::Hostage)
            .map(|(npc, _)| Hostage { npc, care: Care::Waiting, path: Vec::new(), goal: [0.0; 3], repath_at: 0.0 })
            .collect();
        MissionRules { kind, tracker: Tracker::new(conditions), roles, hostages, extraction, pickup: PICKUP, auto_follow: true, ended: None, facts: Facts::default() }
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

    /// Tells a hostage (by character) to follow an operative, or to stay. A hostage already out is left.
    pub fn tell_hostage(&mut self, npc: usize, care: Care) {
        if let Some(h) = self.rules.as_mut().and_then(|r| r.hostages.iter_mut().find(|h| h.npc == npc)) {
            if h.care != Care::Out {
                h.care = care;
                h.path.clear();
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
        if r.ended.is_some() {
            return None;
        }
        let me = self.players[slot].player.pos;
        let ahead = [look[0], look[2]];
        let norm = (ahead[0] * ahead[0] + ahead[1] * ahead[1]).sqrt().max(1e-3);
        let pick = r.hostages.iter().filter(|h| h.care != Care::Out && !self.npcs[h.npc].health.is_dead()).filter_map(|h| {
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
            self.conditions_tick(&mut rules);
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
                    f.terrorists_down += dead as u32;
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
        rules.tracker.update(&f, now);
        if f.team_total > 0 && f.team_alive == 0 {
            rules.tracker.team_lost();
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
            match rules.hostages[k].care {
                Care::Waiting if rules.auto_follow => {
                    if let Some(s) = nearest(feet, rules.pickup).filter(|&s| (feet_of(self, s)[1] - feet[1]).abs() < 150.0) {
                        rules.hostages[k].care = Care::Following(s);
                        ev.push(Event::Log(format!("t={now:.2} hostage {} follows operative {s}", self.npcs[i].name)));
                    }
                }
                Care::Following(s) if !ops.contains(&s) => {
                    // Theirs has fallen: another near takes them on, or they wait
                    rules.hostages[k].care = nearest(feet, LOSE_HEART).map_or(Care::Waiting, Care::Following);
                    rules.hostages[k].path.clear();
                }
                _ => {}
            }
            let Care::Following(s) = rules.hostages[k].care else {
                self.npcs[i].walking = false;
                continue;
            };
            let to = feet_of(self, s);
            let d = flat(feet, to);
            // With the operative in the zone they come all the way in, where they are out
            let in_zone = rules.extraction.is_some_and(|z| z.contains(to));
            let gap = if in_zone { ZONE_GAP } else { FOLLOW_GAP };
            // Until in the zone themselves, unless right beside them
            if d < gap && (!in_zone || d < ARRIVE / 2.0 || rules.extraction.is_some_and(|z| z.contains(feet))) {
                self.npcs[i].walking = false;
                rules.hostages[k].path.clear();
                continue;
            }
            // A way to the operative, looked for again as they move on
            let h = &mut rules.hostages[k];
            if h.path.is_empty() || (now >= h.repath_at && flat(h.goal, to) > MOVED) {
                h.repath_at = now + REPATH;
                h.goal = to;
                if !seeds_done {
                    self.ensure_nav();
                    seeds_done = true;
                }
                let there = self.visibility.player_rooms(&self.level, to, None);
                let floor = super::nav::Grid::floor(&self.world, to, &there);
                let there = floor.map(|f| self.world.floor_rooms(f)).unwrap_or(there);
                let rooms = self.rooms_at(feet, None);
                let way = floor.and_then(|f| self.nav.as_ref()?.path(&self.world, feet, &rooms, f, &there, &self.blocked_portals));
                // With no way found, straight at them
                h.path = way.unwrap_or_else(|| vec![(to, None)]);
            }
            self.walk_hostage(&mut h.path, i, d > HURRY_BEYOND, dt, ev);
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
    fn walk_hostage(&mut self, path: &mut Vec<(V3, Option<u32>)>, i: usize, hurry: bool, dt: f32, ev: &mut Vec<Event>) {
        let Some(&(next, doorway)) = path.first() else {
            self.npcs[i].walking = false;
            return;
        };
        let now = self.time;
        let npc = &mut self.npcs[i];
        let (dx, dz) = (next[0] - npc.pos[0], next[2] - npc.pos[2]);
        let left = (dx * dx + dz * dz).sqrt();
        let door = doorway.and_then(|p| self.doors.iter().position(|d| d.portal == Some(p as usize)));
        if let Some(k) = door.filter(|&k| self.door_states[k].open < 1.0) {
            if !self.door_states[k].opening {
                self.door_states[k].opening = true;
                let d = &self.doors[k];
                if !d.open_sound.eq_ignore_ascii_case("none") {
                    ev.push(Event::Sound { name: d.open_sound.clone(), at: Some(d.center(self.door_states[k].open)), gain: 1.0 });
                }
                ev.push(Event::Log(format!("t={now:.2} hostage {} opens door {}", npc.name, d.name)));
            }
            npc.yaw = turn_toward(npc.yaw, dx.atan2(dz).to_degrees(), TURN_RATE * dt);
            npc.walking = false;
            return;
        }
        if left < ARRIVE {
            path.remove(0);
            return;
        }
        npc.yaw = turn_toward(npc.yaw, dx.atan2(dz).to_degrees(), TURN_RATE * dt);
        let speed = if hurry { RUN_SPEED } else { WALK_SPEED };
        let step = (speed * dt).min(left);
        npc.pos[0] += dx / left * step;
        npc.pos[2] += dz / left * step;
        let floor = self.world.ground_at(npc.pos[0], npc.pos[2], npc.floor + STEP).unwrap_or(npc.floor);
        npc.pos[1] += floor - npc.floor;
        npc.floor = floor;
        npc.stance = Some(Stance::Stand);
        npc.walking = true;
        npc.gait = if hurry { super::characters::Gait::Run } else { super::characters::Gait::Walk };
    }
}

/// Whether a hunt's terrorist may start at `spot`: not within `clear` of any team's insertion
/// point, and not in sight (`sees`) of one within `sight` (a terrorist seen from where a team
/// starts shot it before it moved)
pub fn hunt_spot_safe(spot: V3, starts: &[V3], clear: f32, sight: f32, sees: impl Fn(V3, V3) -> bool) -> bool {
    starts.iter().all(|&s| {
        let d = flat(spot, s);
        d >= clear && (d >= sight || !sees(spot, s))
    })
}

/// Where a Terrorist Hunt's terrorists start: `count` of the `candidates`, taken in an order
/// that `seed` sets, none within `apart` of another or within `clear` of `avoid` (where the team
/// starts). When there are not enough that far apart, the gap is eased to half, then none; with
/// fewer candidates than `count`, fewer places come back. Each faces somewhere else.
pub fn hunt_places(candidates: &[V3], count: usize, avoid: V3, clear: f32, apart: f32, seed: u64) -> Vec<(V3, f32)> {
    let mut rng = seed | 1;
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    // A shuffle
    for k in (1..order.len()).rev() {
        let j = (crate::util::next_rng(&mut rng) >> 33) as usize % (k + 1);
        order.swap(k, j);
    }
    let mut taken: Vec<V3> = Vec::new();
    for gap in [apart, apart / 2.0, 0.0] {
        for &c in &order {
            if taken.len() >= count {
                break;
            }
            let p = candidates[c];
            if flat(p, avoid) >= clear && taken.iter().all(|t| flat(*t, p) >= gap && *t != p) {
                taken.push(p);
            }
        }
    }
    taken.into_iter().map(|p| (p, (crate::util::next_rng(&mut rng) >> 33) as f32 % 256.0)).collect()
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
    fn a_hunt_terrorist_never_starts_near_or_in_sight_of_a_teams_insertion() {
        let starts = [[0.0, 0.0, 0.0], [10000.0, 0.0, 0.0]];
        let open = |_: V3, _: V3| true;
        let walled = |_: V3, _: V3| false;
        // Too near either team, seen or not
        assert!(!hunt_spot_safe([1000.0, 0.0, 0.0], &starts, 2000.0, 4000.0, walled));
        assert!(!hunt_spot_safe([9000.0, 0.0, 500.0], &starts, 2000.0, 4000.0, walled));
        // Out of the near zone but in sight of the second team
        assert!(!hunt_spot_safe([7000.0, 0.0, 0.0], &starts, 2000.0, 4000.0, open));
        // The same spot behind walls is fine, and far from both it is fine in sight
        assert!(hunt_spot_safe([7000.0, 0.0, 0.0], &starts, 2000.0, 4000.0, walled));
        assert!(hunt_spot_safe([5000.0, 0.0, 9000.0], &starts, 2000.0, 4000.0, open));
    }

    #[test]
    fn a_hunt_has_as_many_places_as_asked_apart_from_each_other_and_from_the_team() {
        let candidates: Vec<V3> = (0..10).flat_map(|i| (0..10).map(move |j| [i as f32 * 400.0, 0.0, j as f32 * 400.0])).collect();
        let places = hunt_places(&candidates, 30, [0.0, 0.0, 0.0], 1500.0, 700.0, 5);
        assert_eq!(places.len(), 30);
        for (k, (p, _)) in places.iter().enumerate() {
            assert!(flat(*p, [0.0; 3]) >= 1500.0);
            for (q, _) in &places[..k] {
                assert!(flat(*p, *q) >= 350.0, "{p:?} {q:?}");
            }
        }
        // Another seed, another lot
        assert_ne!(hunt_places(&candidates, 30, [0.0; 3], 1500.0, 700.0, 6), places);
        // Too few apart: the gap is eased, and with too few candidates there are fewer places
        assert_eq!(hunt_places(&candidates, 60, [0.0; 3], 1500.0, 700.0, 5).len(), 60);
        assert_eq!(hunt_places(&candidates[..5], 30, [9000.0; 3], 0.0, 700.0, 5).len(), 5);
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
        let start = crate::mission::insertion_of(&file).expect("its plan's start");
        let at = start.spots()[start.place];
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
            name: "t".into(), terrorists: true,
            members: vec![crate::mission::Member { name: "m".into(), actor: String::new(), kit: String::new(), alertness: Default::default(), stance: Stance::Stand, radio: false }],
            starts: vec![([0.0; 3], 0.0)],
            plan: crate::mission::Plan { steps: plan.iter().map(|l| l.to_string()).collect(), ..Default::default() }, reactions: Vec::new(),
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
        let vis = crate::visibility::Visibility::new(&level);
        let spots: Vec<V3> = (0..level.rooms.rooms.len()).filter_map(|k| vis.center(vis.number_of(k)?))
            .filter_map(|p| Some([p[0], world.ground_at(p[0], p[2], p[1] + 100.0)? + 5.0, p[2]])).collect();
        for count in [1, 12, 30] {
            let places = hunt_places(&spots, count, [24000.0, 32700.0, 30000.0], 1500.0, 500.0, 3);
            assert_eq!(places.len(), count, "{} places on cl01", spots.len());
            let teams = crate::mission::hunt(&roster, count, &places, &crate::mission::setting(&file));
            let npcs = crate::sim::characters::place_terrorists(&teams, 3, &crate::mission::setting(&file), &world, &mut chars);
            assert_eq!(npcs.len(), count);
            assert!(npcs.iter().all(|n| n.mind.is_some()), "armed");
            assert_eq!(roles_of(&teams).len(), count);
        }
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
}
