//! What doors are told to do, for the session log: which door, who told it, and how it stood.
//! Notes only: nothing here changes the game, and nothing is kept unless `on` is set.

use crate::door::DoorState;
use crate::sim::{Sim, SoundBy};
use crate::tally::{Note, quote};

/// Notes kept when nobody takes them (a tick or a frame's worth is far less)
pub const DOOR_NOTES_HELD: usize = 512;

/// Who told a door
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DoorBy {
    Slot(usize),
    Npc(usize),
    /// A touchplate, by its number, and who stands on it
    Plate(usize, Option<SoundBy>),
    /// A plate of the mission file, by its number, and who stepped on it
    MissionPlate(usize, Option<SoundBy>),
    /// A charge or a breaching shot, the man's when it is known
    Blast(Option<usize>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoorNote {
    pub t: f32,
    pub door: usize,
    pub by: DoorBy,
    /// `open`, `close`, `stop`, `unlock`, `aim` or `locked` (a use that a locked door refused)
    pub action: &'static str,
    /// How the door stood before: `shut`, `open`, `opening` or `closing`
    pub before: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct DoorNotes {
    /// Set by whoever reads them: the game with its session log, the lab
    pub on: bool,
    pub list: Vec<DoorNote>,
}

impl DoorNotes {
    /// Notes that `by` tells door `door`, standing as `state` says, to `action`
    pub fn push(&mut self, t: f32, door: usize, state: &DoorState, by: DoorBy, action: &'static str) {
        if !self.on {
            return;
        }
        if self.list.len() >= DOOR_NOTES_HELD {
            self.list.remove(0);
        }
        let before = match (state.opening, state.open) {
            (false, o) if o <= 0.0 => "shut",
            (true, o) if o >= 1.0 => "open",
            (true, _) => "opening",
            (false, _) => "closing",
        };
        self.list.push(DoorNote { t, door, by, action, before });
    }
}

fn man(sim: &Sim, me: usize, who: SoundBy) -> String {
    match who {
        SoundBy::Player(s) if s == me && sim.players.get(s).is_some_and(|p| !p.ai_played) => format!("player p{s}"),
        SoundBy::Player(s) => format!("operative p{s}"),
        SoundBy::Npc(i) if sim.npcs.get(i).is_some_and(|n| n.mind.is_some()) => format!("terrorist n{i}"),
        SoundBy::Npc(i) => format!("hostage n{i}"),
    }
}

/// `n` as the tally takes it; `me` is the slot of the player's own man
pub fn tally_note(sim: &Sim, me: usize, n: &DoorNote) -> Note {
    let mut fields = format!("\"action\":\"{}\",\"before\":\"{}\"", n.action, n.before);
    let by = match n.by {
        DoorBy::Slot(s) => man(sim, me, SoundBy::Player(s)),
        DoorBy::Npc(i) => man(sim, me, SoundBy::Npc(i)),
        DoorBy::MissionPlate(plate, on) => {
            if let Some(on) = on {
                fields.push_str(&format!(",\"on\":{}", quote(&man(sim, me, on))));
            }
            format!("plate {}", sim.plates.get(plate).map_or("?", |p| p.def.name.as_str()))
        }
        DoorBy::Plate(plate, on) => {
            if let Some(on) = on {
                fields.push_str(&format!(",\"on\":{}", quote(&man(sim, me, on))));
            }
            format!("plate {}", sim.touchplates.get(plate).map_or("?", |p| p.name.as_str()))
        }
        DoorBy::Blast(None) => "blast".to_string(),
        DoorBy::Blast(Some(s)) => format!("blast p{s}"),
    };
    let name = sim.doors.get(n.door).map_or_else(|| format!("door {}", n.door), |d| d.name.clone());
    Note { event: "door", name, by, what: n.action.to_string(), fields, periodic: false, counts: true }
}
