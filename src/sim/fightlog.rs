//! The fight log: what happened in a fight, kept in memory for the scorer (`crate::score`) to
//! judge how the operatives died. The sim fills it only when one is attached (`Sim::fight_log`),
//! so a game without one pays nothing.
//!
//! Its shots, hits and deaths come from the same places as the game's record (`eventlog`): the
//! same line a bullet was fired along, with the terrorist's own sight test that tick, what the
//! bullet passed and where it stopped. Its sightings are the AI's own results: a terrorist's
//! sight test of each player, and a teammate's scan for terrorists. The scorer adds its own line
//! of sight (`Los`) and the rooms the operatives stand in (`Room`), which no AI state decides.

use std::collections::BTreeMap;

use crate::eventlog::{Actor, Line, Passed, Trace};

type V3 = [f32; 3];

/// What killed an operative
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeathCause {
    /// A terrorist's bullet (`killer` is the terrorist's number in the level)
    Terrorist,
    /// A grenade or a blast no player threw
    Grenade,
    /// Another operative's bullet or grenade (`killer` is that operative's slot)
    FriendlyFire,
    /// Their own doing
    Own,
}

impl DeathCause {
    pub fn name(self) -> &'static str {
        match self {
            DeathCause::Terrorist => "terrorist",
            DeathCause::Grenade => "grenade",
            DeathCause::FriendlyFire => "friendly_fire",
            DeathCause::Own => "own",
        }
    }
}

/// Something that happened in a fight. `tick` is the sim's tick (its time over `TICK`).
#[derive(Clone, Debug, PartialEq)]
pub enum FightEvent {
    /// A bullet fired: from the eye along `dir`, and its line (whom it was meant for, the shooter's
    /// sight test, what it passed, where it stopped)
    Shot { tick: u32, shooter: Actor, eye: V3, dir: V3, line: Option<Box<Line>> },
    /// A bullet struck a person: the part, and what it did (`Injured`, `Killed`, ...)
    Hit { tick: u32, shooter: Actor, victim: Actor, part: String, result: String, line: Option<Box<Line>> },
    /// A bullet's hit under `Sim::bullet_stun` (see `Trace::Stun`)
    Stun { tick: u32, victim: Actor, stun: &'static str, level: u8, wound: bool },
    /// What an AI's own sight said of someone, when it changed. A terrorist's of a player: `seen`,
    /// `glimpsed`, `blocked` or `out of view`; a teammate's of a terrorist: `seen` or `lost`.
    Sighting { tick: u32, by: Actor, of: Actor, sight: &'static str },
    /// The scorer's own line of sight from `by`'s eye to `of`'s chest or head, within `by`'s own
    /// view (its cone and range, as its AI has them), when it changed (see `score`)
    Los { tick: u32, by: Actor, of: Actor, clear: bool },
    /// The scorer's bare line between operative `operative` and terrorist `terrorist`, whatever way
    /// either faces: clear from either's eye to the other's chest or head, within the terrorist's
    /// sight (its mission's distance), when it changed (see `score`)
    Open { tick: u32, operative: usize, terrorist: usize, clear: bool },
    /// An order to a team (`team`), or a step of its plan: what it was and what became of it
    /// (`given`, `done`, `refused`, or a plan step's `ordered`, `done`, `skipped`)
    Order { tick: u32, team: Option<u32>, order: String, what: String },
    /// The room an operative's feet are in, when it changed (the scorer's: the floor under them)
    Room { tick: u32, who: usize, room: Option<u32> },
    /// Where every standing terrorist's eye was when operative `victim` died (the scorer's), for
    /// the cover they could have had
    Eyes { tick: u32, victim: usize, eyes: Vec<(usize, V3)> },
    /// The operatives of `victim`'s team when it died, its lead among them (the scorer's), for
    /// what its own team could have seen
    Team { tick: u32, victim: usize, slots: Vec<usize> },
    /// An operative died. `killer` is a terrorist's number for `Terrorist`, an operative's slot
    /// for `FriendlyFire`, none otherwise. Where they were and what they were doing then, where
    /// the killer stood and the room under its feet, the doors the killing round went through on
    /// its way (as `Sim::doors` counts them), and its line (none for a blast).
    Death { tick: u32, victim: usize, killer: Option<usize>, cause: DeathCause, feet: V3, eye: V3, crouched: bool, reloading: bool, killer_feet: Option<V3>, killer_room: Option<u32>, pierced: Vec<usize>, line: Option<Box<Line>> },
}

impl FightEvent {
    pub fn tick(&self) -> u32 {
        match self {
            FightEvent::Shot { tick, .. } | FightEvent::Hit { tick, .. } | FightEvent::Stun { tick, .. } | FightEvent::Sighting { tick, .. } | FightEvent::Los { tick, .. } | FightEvent::Open { tick, .. }
            | FightEvent::Order { tick, .. } | FightEvent::Room { tick, .. } | FightEvent::Eyes { tick, .. } | FightEvent::Team { tick, .. } | FightEvent::Death { tick, .. } => *tick,
        }
    }

    /// One line of JSON, every number written exactly, so that two logs are the same bytes only
    /// when they are the same log
    pub fn to_json(&self) -> String {
        let v3 = |p: &V3| format!("[{},{},{}]", p[0], p[1], p[2]);
        let opt_v3 = |p: &Option<V3>| p.as_ref().map_or("null".to_string(), v3);
        let line = |l: &Option<Box<Line>>| l.as_deref().map_or("null".to_string(), |l| line_json(l));
        match self {
            FightEvent::Shot { tick, shooter, eye, dir, line: l } => format!(
                "{{\"tick\":{tick},\"event\":\"shot\",\"shooter\":\"{}\",\"eye\":{},\"dir\":{},\"line\":{}}}", shooter.id(), v3(eye), v3(dir), line(l)),
            FightEvent::Hit { tick, shooter, victim, part, result, line: l } => format!(
                "{{\"tick\":{tick},\"event\":\"hit\",\"shooter\":\"{}\",\"victim\":\"{}\",\"part\":{part:?},\"result\":{result:?},\"line\":{}}}", shooter.id(), victim.id(), line(l)),
            FightEvent::Stun { tick, victim, stun, level, wound } => format!(
                "{{\"tick\":{tick},\"event\":\"stun\",\"victim\":\"{}\",\"stun\":{stun:?},\"level\":{level},\"wound\":{wound}}}", victim.id()),
            FightEvent::Sighting { tick, by, of, sight } => format!(
                "{{\"tick\":{tick},\"event\":\"sighting\",\"by\":\"{}\",\"of\":\"{}\",\"sight\":{sight:?}}}", by.id(), of.id()),
            FightEvent::Los { tick, by, of, clear } => format!(
                "{{\"tick\":{tick},\"event\":\"los\",\"by\":\"{}\",\"of\":\"{}\",\"clear\":{clear}}}", by.id(), of.id()),
            FightEvent::Open { tick, operative, terrorist, clear } => format!(
                "{{\"tick\":{tick},\"event\":\"open\",\"operative\":\"p{operative}\",\"terrorist\":\"n{terrorist}\",\"clear\":{clear}}}"),
            FightEvent::Order { tick, team, order, what } => format!(
                "{{\"tick\":{tick},\"event\":\"order\",\"team\":{},\"order\":{order:?},\"what\":{what:?}}}", team.map_or("null".to_string(), |t| t.to_string())),
            FightEvent::Room { tick, who, room } => format!(
                "{{\"tick\":{tick},\"event\":\"room\",\"who\":\"p{who}\",\"room\":{}}}", room.map_or("null".to_string(), |r| r.to_string())),
            FightEvent::Eyes { tick, victim, eyes } => format!(
                "{{\"tick\":{tick},\"event\":\"eyes\",\"victim\":\"p{victim}\",\"eyes\":[{}]}}",
                eyes.iter().map(|(i, e)| format!("[\"n{i}\",{}]", v3(e))).collect::<Vec<_>>().join(",")),
            FightEvent::Team { tick, victim, slots } => format!(
                "{{\"tick\":{tick},\"event\":\"team\",\"victim\":\"p{victim}\",\"slots\":{slots:?}}}"),
            FightEvent::Death { tick, victim, killer, cause, feet, eye, crouched, reloading, killer_feet, killer_room, pierced, line: l } => format!(
                "{{\"tick\":{tick},\"event\":\"death\",\"victim\":\"p{victim}\",\"killer\":{},\"cause\":\"{}\",\"feet\":{},\"eye\":{},\"crouched\":{crouched},\"reloading\":{reloading},\"killer_feet\":{},\"killer_room\":{},\"pierced\":{pierced:?},\"line\":{}}}",
                killer.map_or("null".to_string(), |k| k.to_string()), cause.name(), v3(feet), v3(eye), opt_v3(killer_feet),
                killer_room.map_or("null".to_string(), |r| r.to_string()), line(l)),
        }
    }
}

/// A bullet's line as JSON, every number exact
pub fn line_json(l: &Line) -> String {
    let v3 = |p: &V3| format!("[{},{},{}]", p[0], p[1], p[2]);
    let opt = |s: Option<&str>| s.map_or("null".to_string(), |s| format!("{s:?}"));
    let passed: Vec<String> = l.passed.iter().map(|p| match p {
        Passed::Face { material, dist } => format!("{{\"kind\":\"face\",\"material\":{material:?},\"dist\":{dist}}}"),
        Passed::Door { name, open, dist } => format!("{{\"kind\":\"door\",\"name\":{name:?},\"open\":{open},\"dist\":{dist}}}"),
    }).collect();
    format!("{{\"eye\":{},\"aimed_at\":{},\"chest\":{},\"knows\":{},\"sight\":{},\"sight_test\":{},\"passed\":[{}],\"end\":{}}}",
        v3(&l.eye), opt(l.aimed_at.map(|a| a.id()).as_deref()), l.chest.as_ref().map_or("null".to_string(), v3), opt(l.knows), opt(l.sight), opt(l.sight_test),
        passed.join(","), l.end.as_ref().map_or("null".to_string(), v3))
}

/// The fight log of a game: its events in order, and the last of each kind of state it tells
/// only the changes of
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FightLog {
    pub events: Vec<FightEvent>,
    sights: BTreeMap<(Actor, Actor), &'static str>,
    lines: BTreeMap<(Actor, Actor), bool>,
    opens: BTreeMap<(usize, usize), bool>,
    rooms: BTreeMap<usize, Option<u32>>,
}

impl FightLog {
    pub fn new() -> FightLog {
        FightLog::default()
    }

    /// What `by`'s own sight said of `of` this tick: noted when it changed. Before anything is
    /// noted of a pair, it is taken as out of view.
    pub fn sight(&mut self, tick: u32, by: Actor, of: Actor, sight: &'static str) {
        let last = self.sights.get(&(by, of)).copied().unwrap_or("out of view");
        let quiet = |s: &str| matches!(s, "out of view" | "lost");
        if last != sight && !(quiet(last) && quiet(sight)) {
            self.sights.insert((by, of), sight);
            self.events.push(FightEvent::Sighting { tick, by, of, sight });
        }
    }

    /// The scorer's line of sight from `by` to `of` this tick: noted when it changed (none is clear
    /// before the first)
    pub fn line_of_sight(&mut self, tick: u32, by: Actor, of: Actor, clear: bool) {
        if self.lines.get(&(by, of)).copied().unwrap_or(false) != clear {
            self.lines.insert((by, of), clear);
            self.events.push(FightEvent::Los { tick, by, of, clear });
        }
    }

    /// The scorer's bare line between an operative and a terrorist this tick: noted when it changed
    /// (none is clear before the first)
    pub fn open(&mut self, tick: u32, operative: usize, terrorist: usize, clear: bool) {
        if self.opens.get(&(operative, terrorist)).copied().unwrap_or(false) != clear {
            self.opens.insert((operative, terrorist), clear);
            self.events.push(FightEvent::Open { tick, operative, terrorist, clear });
        }
    }

    /// Whether any of the scorer's lines of sight is clear now
    pub fn any_line_clear(&self) -> bool {
        self.lines.values().any(|&c| c)
    }

    /// The room operative `who` stands in this tick: noted when it changed
    pub fn room(&mut self, tick: u32, who: usize, room: Option<u32>) {
        if self.rooms.get(&who) != Some(&room) {
            self.rooms.insert(who, room);
            self.events.push(FightEvent::Room { tick, who, room });
        }
    }

    /// A shot or a hit the sim noted for its record, as the log keeps it. Kills are noted apart
    /// (`FightEvent::Death`), with what the victim was doing.
    pub fn trace(&mut self, tick: u32, what: &Trace) {
        match what {
            Trace::Shot { shooter, from, dir, line, .. } => self.events.push(FightEvent::Shot { tick, shooter: *shooter, eye: *from, dir: *dir, line: line.clone() }),
            Trace::Hit { shooter, victim, part, result, line, .. } => {
                self.events.push(FightEvent::Hit { tick, shooter: *shooter, victim: *victim, part: part.clone(), result: result.clone(), line: line.clone() })
            }
            Trace::Stun { victim, stun, level, wound, .. } => self.events.push(FightEvent::Stun { tick, victim: *victim, stun, level: *level, wound: *wound }),
            Trace::Kill { .. } | Trace::Round { .. } | Trace::Grenade { .. } | Trace::Blast { .. } | Trace::Noise { .. } => {}
        }
    }

    /// The whole log, a line of JSON for each event
    pub fn to_jsonl(&self) -> String {
        let mut out = String::new();
        for e in &self.events {
            out.push_str(&e.to_json());
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sight_or_a_line_or_a_room_is_noted_only_when_it_changes() {
        let mut log = FightLog::new();
        let (t, p) = (Actor::Npc(3), Actor::Player(1));
        log.sight(1, t, p, "out of view");
        log.sight(2, t, p, "seen");
        log.sight(3, t, p, "seen");
        log.sight(4, t, p, "blocked");
        log.line_of_sight(1, p, t, false);
        log.line_of_sight(2, p, t, true);
        log.line_of_sight(3, p, t, true);
        log.room(1, 1, Some(4));
        log.room(2, 1, Some(4));
        log.room(3, 1, None);
        let ticks: Vec<(u32, &str)> = log.events.iter().map(|e| (e.tick(), match e {
            FightEvent::Sighting { .. } => "sighting",
            FightEvent::Los { .. } => "los",
            FightEvent::Room { .. } => "room",
            _ => "other",
        })).collect();
        assert_eq!(ticks, [(2, "sighting"), (4, "sighting"), (2, "los"), (1, "room"), (3, "room")]);
    }
}
