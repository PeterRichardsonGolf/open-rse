//! The reverb environments a mission names for its rooms.
//!
//! Each mission file has an `EAXRooms` block of lines `room PRESET`, ended by `End`: the room's
//! environment, one of the 26 names of the EAX 2 environment list (GENERIC first, PSYCHOTIC last).
//! A name that is not on the list is the first, GENERIC. What each environment sounds like is a
//! table of reverb parameters that is not in the game's files: it is read at run time from
//! `addons/sound/eax_presets.toml` (the OpenAL Soft / EFX preset table), and without that file
//! there is no reverb.

use std::collections::HashMap;
use std::path::Path;

/// The EAX 2 environments, in the order of their numbers
pub const PRESET_NAMES: [&str; 26] = [
    "GENERIC", "PADDEDCELL", "ROOM", "BATHROOM", "LIVINGROOM", "STONEROOM", "AUDITORIUM", "CONCERTHALL", "CAVE", "ARENA",
    "HANGAR", "CARPETEDHALLWAY", "HALLWAY", "STONECORRIDOR", "ALLEY", "FOREST", "CITY", "MOUNTAINS", "QUARRY", "PLAIN",
    "PARKINGLOT", "SEWERPIPE", "UNDERWATER", "DRUGGED", "DIZZY", "PSYCHOTIC",
];

/// Where the preset table is looked for
pub const PRESETS_FILE: &str = "addons/sound/eax_presets.toml";

/// The number of the environment a name stands for; a name that is not on the list is 0
pub fn preset_number(name: &str) -> usize {
    PRESET_NAMES.iter().position(|n| *n == name).unwrap_or(0)
}

/// The environment of each room a mission names, by the room's number, from the mission's text
pub fn rooms_in(text: &str) -> HashMap<u32, usize> {
    let mut out = HashMap::new();
    let mut lines = text.lines().map(str::trim).skip_while(|l| *l != "EAXRooms").skip(1);
    for line in lines.by_ref().take_while(|l| *l != "End") {
        let mut it = line.split_whitespace();
        if let (Some(room), Some(name)) = (it.next().and_then(|n| n.parse::<u32>().ok()), it.next()) {
            out.insert(room, preset_number(name));
        }
    }
    out
}

/// A reverb environment as the renderer takes it: levels are linear gains, times are seconds
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// The reverb's overall level
    pub room: f32,
    /// The part of it above `hf_reference`
    pub room_hf: f32,
    pub reflections: f32,
    pub reflections_delay: f32,
    pub reverb: f32,
    pub reverb_delay: f32,
    pub decay_time: f32,
    pub decay_hf_ratio: f32,
    /// How fast a sound's send to the reverb falls with its distance (0: it does not)
    pub room_rolloff: f32,
    pub hf_reference: f32,
}

impl Room {
    /// No reverb at all
    pub const OFF: Room = Room {
        room: 0.0, room_hf: 1.0, reflections: 0.0, reflections_delay: 0.0, reverb: 0.0, reverb_delay: 0.0,
        decay_time: 1.0, decay_hf_ratio: 1.0, room_rolloff: 0.0, hf_reference: 5000.0,
    };
}

/// The preset table: the 26 environments, those the file has
#[derive(Clone, Debug, Default)]
pub struct Presets {
    rooms: Vec<Option<Room>>,
}

impl Presets {
    /// The table in the text of the preset file: `[NAME]` and `key = number` lines
    pub fn parse(text: &str) -> Presets {
        let mut rooms: Vec<Option<Room>> = vec![None; PRESET_NAMES.len()];
        let mut current: Option<(usize, HashMap<String, f32>)> = None;
        let finish = |c: Option<(usize, HashMap<String, f32>)>, rooms: &mut Vec<Option<Room>>| {
            if let Some((i, v)) = c {
                let get = |k: &str| v.get(k).copied();
                if let (Some(room), Some(room_hf), Some(decay_time)) = (get("gain"), get("gain_hf"), get("decay_time")) {
                    rooms[i] = Some(Room {
                        room,
                        room_hf,
                        reflections: get("reflections_gain").unwrap_or(0.0),
                        reflections_delay: get("reflections_delay").unwrap_or(0.0),
                        reverb: get("late_gain").unwrap_or(0.0),
                        reverb_delay: get("late_delay").unwrap_or(0.0),
                        decay_time,
                        decay_hf_ratio: get("decay_hf_ratio").unwrap_or(1.0),
                        room_rolloff: get("room_rolloff").unwrap_or(0.0),
                        hf_reference: get("hf_reference").unwrap_or(5000.0),
                    });
                }
            }
        };
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                finish(current.take(), &mut rooms);
                current = PRESET_NAMES.iter().position(|n| *n == name).map(|i| (i, HashMap::new()));
            } else if let (Some((_, v)), Some((k, val))) = (current.as_mut(), line.split_once('=')) {
                if let Ok(x) = val.trim().parse::<f32>() {
                    v.insert(k.trim().to_string(), x);
                }
            }
        }
        finish(current, &mut rooms);
        Presets { rooms }
    }

    /// The table in the preset file, empty when there is none
    pub fn load(path: &Path) -> Presets {
        std::fs::read_to_string(path).map(|t| Presets::parse(&t)).unwrap_or_default()
    }

    /// The environment of preset `number`; none when the table lacks it
    pub fn room(&self, number: usize) -> Option<Room> {
        self.rooms.get(number).copied().flatten()
    }

    /// How many environments the table has
    pub fn len(&self) -> usize {
        self.rooms.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_26_names_are_numbered_in_order_and_an_unknown_one_is_generic() {
        assert_eq!(preset_number("GENERIC"), 0);
        assert_eq!(preset_number("ROOM"), 2);
        assert_eq!(preset_number("PSYCHOTIC"), 25);
        assert_eq!(preset_number("NOT_A_PRESET"), 0);
        assert_eq!(PRESET_NAMES.iter().enumerate().filter(|(i, n)| preset_number(n) == *i).count(), 26);
    }

    #[test]
    fn a_mission_names_the_environment_of_its_rooms() {
        let text = "Foo\r\nEAXRooms\r\n\t2\tHALLWAY\r\n\t200\tALLEY\r\n\t7\tWHATEVER\r\nEnd\r\nZoneRooms\r\n\t9\tROOM\r\nEnd\r\n";
        let r = rooms_in(text);
        assert_eq!(r.len(), 3);
        assert_eq!((r[&2], r[&200], r[&7]), (12, 14, 0));
        assert!(!r.contains_key(&9), "the next block is not this one's");
        assert!(rooms_in("EAXRooms\nEnd\n").is_empty());
        assert!(rooms_in("no block").is_empty());
    }

    #[test]
    fn the_preset_file_is_read_by_name() {
        let t = Presets::parse("# c\n[ROOM]\ngain = 0.5\ngain_hf = 0.8\ndecay_time = 0.4\nreflections_gain = 0.25\nlate_gain = 1.2\nroom_rolloff = 0.5\n\n[BOGUS]\ngain = 1\n[CAVE]\ngain = 0.3\n");
        assert_eq!(t.len(), 1, "CAVE has no decay, BOGUS is no name");
        let r = t.room(2).unwrap();
        assert_eq!((r.room, r.room_hf, r.decay_time, r.reflections, r.reverb, r.room_rolloff), (0.5, 0.8, 0.4, 0.25, 1.2, 0.5));
        assert!(t.room(0).is_none() && t.room(99).is_none());
        assert!(Presets::load(Path::new("no/such/file.toml")).is_empty());
    }
}
