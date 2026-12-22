//! Ambient sound for a level, from the `.ass` file next to the MAP.
//!
//! ```text
//! AMBIENT_LOOPS
//!   l_iair.wav          a looping sound...
//!     2 55              ...at 55% volume while the player is in room "2"
//! AMBIENT_SPOT_SOUNDS
//!   1 5 15              in room "1", every 5 to 15 seconds play one of:
//!     a_crikt.wav 10 20   a sound at a volume of 10 to 20%
//! end
//! ```
//!
//! Rooms are named in the MAP (`Room::section_name`). Loops fade in and out as
//! the player moves between rooms.

use crate::sound::{Listener, Sound};
use rodio::Player;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, PartialEq)]
pub struct Loop {
    pub file: String,
    /// (room name, volume 0..=1)
    pub rooms: Vec<(String, f32)>,
}

#[derive(Debug, PartialEq)]
pub struct Spot {
    pub room: String,
    /// Seconds between sounds
    pub interval: (f32, f32),
    /// (file, minimum volume, maximum volume), volumes 0..=1
    pub sounds: Vec<(String, f32, f32)>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Definition {
    pub loops: Vec<Loop>,
    pub spots: Vec<Spot>,
}

impl Definition {
    /// Every sound it plays, each once, with whether it loops (for `Sound::prepare`)
    pub fn sounds(&self) -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = Vec::new();
        let all = self.loops.iter().map(|l| (l.file.clone(), true)).chain(self.spots.iter().flat_map(|s| s.sounds.iter().map(|(f, ..)| (f.clone(), false))));
        for (file, looped) in all {
            if !out.iter().any(|(f, l)| f.eq_ignore_ascii_case(&file) && *l == looped) {
                out.push((file, looped));
            }
        }
        out
    }
}

/// Read a level's `.ass` file; `None` if it does not exist
pub fn read(path: &Path) -> Option<Definition> {
    Some(parse(&crate::gamedata::read_to_string(path).ok()?))
}

pub fn parse(text: &str) -> Definition {
    #[derive(PartialEq)]
    enum Section {
        None,
        Loops,
        Spots,
    }
    let mut section = Section::None;
    let mut def = Definition::default();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let Some(&first) = tokens.first() else { continue };
        match first.to_ascii_uppercase().as_str() {
            "AMBIENT_LOOPS" => { section = Section::Loops; continue; }
            "AMBIENT_SPOT_SOUNDS" => { section = Section::Spots; continue; }
            "END" => break,
            _ => {}
        }
        let is_sound = first.to_ascii_lowercase().ends_with(".wav");
        let num = |i: usize| tokens.get(i).and_then(|t| t.parse::<f32>().ok());
        match section {
            Section::Loops if is_sound => def.loops.push(Loop { file: first.to_string(), rooms: Vec::new() }),
            Section::Loops => {
                if let (Some(l), Some(v)) = (def.loops.last_mut(), num(1)) {
                    l.rooms.push((first.to_string(), v / 100.0));
                }
            }
            Section::Spots if is_sound => {
                if let (Some(s), Some(lo), Some(hi)) = (def.spots.last_mut(), num(1), num(2)) {
                    s.sounds.push((first.to_string(), lo / 100.0, hi / 100.0));
                }
            }
            Section::Spots => {
                if let (Some(lo), Some(hi)) = (num(1), num(2)) {
                    def.spots.push(Spot { room: first.to_string(), interval: (lo, hi), sounds: Vec::new() });
                }
            }
            Section::None => {}
        }
    }
    def
}

/// A level's ambience playing: tracks fading loops and spot sound timers
pub struct Ambience {
    def: Definition,
    /// Loop index -> (player, current gain)
    playing: HashMap<usize, (Player, f32)>,
    /// Spot index -> time of its next sound
    next_spot: HashMap<usize, f32>,
    rng: u64,
}

/// Seconds for a loop to fade from silent to full
const FADE_SECONDS: f32 = 1.5;
/// The farthest a spot sound's random pan goes, in hundredths of a decibel
const SPOT_PAN: i32 = 3000;

/// The pan of a spot sound from a random number in 0..1: a whole number from -3000 to 3000
/// hundredths of a decibel, as DirectSound's SetPan takes it (the sound is turned down on one
/// side by up to 30 dB; there is no change of pitch)
pub fn spot_pan(roll: f32) -> i32 {
    ((roll.clamp(0.0, 1.0) * (2 * SPOT_PAN + 1) as f32).floor() as i32 - SPOT_PAN).clamp(-SPOT_PAN, SPOT_PAN)
}

impl Ambience {
    pub fn new(def: Definition) -> Self {
        Self { def, playing: HashMap::new(), next_spot: HashMap::new(), rng: 0x9e3779b97f4a7c15 }
    }

    fn random(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Every sound it plays, with whether it loops (`Definition::sounds`)
    pub fn sounds(&self) -> Vec<(String, bool)> {
        self.def.sounds()
    }

    // Dropping an audio player stops its sound
    pub fn silence(&mut self) {
        self.playing.clear();
        self.next_spot.clear();
    }

    /// How loud loop `i` should be with the player in `rooms`: the loudest of its rooms
    pub fn loop_target(&self, i: usize, rooms: &[&str]) -> f32 {
        self.def.loops[i].rooms.iter()
            .filter(|(r, _)| rooms.contains(&r.as_str()))
            .map(|&(_, v)| v)
            .fold(0.0f32, f32::max)
    }

    /// Advance by `dt` seconds with the player in the rooms named `rooms`
    pub fn update(&mut self, snd: &mut Sound, rooms: &[&str], _listener: Listener, now: f32, dt: f32) {
        for i in 0..self.def.loops.len() {
            let target = self.loop_target(i, rooms);
            let current = self.playing.get(&i).map_or(0.0, |p| p.1);
            let step = dt / FADE_SECONDS;
            let gain = if target > current { (current + step).min(target) } else { (current - step).max(target) };
            if gain <= 0.0 {
                self.playing.remove(&i);
                continue;
            }
            let file = &self.def.loops[i].file;
            if !self.playing.contains_key(&i) {
                if let Some(player) = snd.play_loop_as(crate::sound::Class::Ambient, file, gain) {
                    self.playing.insert(i, (player, gain));
                }
            }
            if let Some((player, g)) = self.playing.get_mut(&i) {
                *g = gain;
                player.set_volume(snd.output_volume_as(crate::sound::Class::Ambient, file, gain));
            }
        }

        for i in 0..self.def.spots.len() {
            if !rooms.contains(&self.def.spots[i].room.as_str()) || self.def.spots[i].sounds.is_empty() {
                // Wait the full interval again after coming back into the room
                self.next_spot.remove(&i);
                continue;
            }
            let (lo, hi) = self.def.spots[i].interval;
            let due = match self.next_spot.get(&i) {
                Some(&t) => t,
                None => {
                    let t = now + lo + self.random() * (hi - lo);
                    self.next_spot.insert(i, t);
                    t
                }
            };
            if now < due {
                continue;
            }
            let (pick, vol_roll, angle, again) = (self.random(), self.random(), self.random(), self.random());
            let sounds = &self.def.spots[i].sounds;
            let (file, vmin, vmax) = &sounds[(pick * sounds.len() as f32) as usize % sounds.len()];
            let gain = vmin + vol_roll * (vmax - vmin);
            snd.play_panned(crate::sound::Class::Ambient, file, gain, spot_pan(angle));
            self.next_spot.insert(i, now + lo + again * (hi - lo));
        }
    }
}

/// The rooms whose sounds play. Rooms overlap (the exterior's volume holds the inside of
/// buildings), so every room around the feet would let the outdoor loop through indoors. The
/// rooms whose floor is under the feet (where drawing starts) say it best, as a roof or a ladder
/// is outdoors whatever volume holds the feet; failing those, the room the player is in; failing
/// that, the rooms around the feet.
pub fn listener_rooms<'a>(floor: Vec<&'a str>, current: Option<&'a str>, around_feet: Vec<&'a str>) -> Vec<&'a str> {
    if !floor.is_empty() {
        return floor;
    }
    match current {
        Some(room) => vec![room],
        None => around_feet,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spot_sounds_pan_is_a_whole_number_in_hundredths_of_a_decibel_up_to_3000_either_way() {
        assert_eq!(spot_pan(0.0), -3000);
        assert_eq!(spot_pan(1.0), 3000);
        assert_eq!(spot_pan(0.5), 0);
        let mut seen = std::collections::HashSet::new();
        for i in 0..=1000 {
            let p = spot_pan(i as f32 / 1000.0);
            assert!((-3000..=3000).contains(&p), "{p}");
            seen.insert(p);
        }
        assert!(seen.len() > 900, "spread across the whole range, as a pan and not a few places");
        assert!(spot_pan(0.2) < 0 && spot_pan(0.8) > 0);
    }

    #[test]
    fn only_the_players_room_plays_when_volumes_overlap() {
        let def = parse("AMBIENT_LOOPS\r\n  l_out.wav\r\n    1 80\r\n  l_in.wav\r\n    109 60\r\nend\r\n");
        let amb = Ambience::new(def);
        let rooms = listener_rooms(Vec::new(), Some("109"), vec!["1", "109"]);
        assert_eq!(listener_rooms(vec!["1"], Some("109"), vec!["1", "109"]), vec!["1"], "the floor under the feet wins");
        assert_eq!(rooms, vec!["109"]);
        assert_eq!(amb.loop_target(0, &rooms), 0.0, "the outdoor loop stays off indoors");
        assert!((amb.loop_target(1, &rooms) - 0.6).abs() < 1e-6);
        let unresolved = listener_rooms(Vec::new(), None, vec!["1", "109"]);
        assert!(amb.loop_target(0, &unresolved) > 0.0);
    }

    // On cl01 at a spot (feet 25414, 32767, 32423), rooms 1 and 109 both hold the
    // feet; the player is in 109, so loops of room 1 alone stay off.
    #[test]
    fn cl01_indoors_spot_plays_room_109_not_the_exterior() {
        let (map, ass) = (std::path::Path::new("data/map/cl01/cl01.map"), std::path::Path::new("data/map/cl01/cl01.ass"));
        if !map.exists() || !ass.exists() {
            eprintln!("skipping: cl01 data not found");
            return;
        }
        let level = crate::map::read(map).expect("cl01 loads");
        let feet = [25414.1, 32767.0, 32423.5];
        let around: Vec<&str> = level.rooms.rooms.iter().filter(|r| r.contains(feet, 50.0)).map(|r| r.section_name.as_str()).collect();
        assert!(around.contains(&"1") && around.contains(&"109"), "{around:?}");
        let i = level.rooms.locate([feet[0], feet[1] + 10.0, feet[2]], None).expect("a room");
        let current = level.rooms.rooms[i].section_name.as_str();
        assert_eq!(current, "109");
        let amb = Ambience::new(read(ass).expect("cl01 ambience"));
        let rooms = listener_rooms(Vec::new(), Some(current), around);
        for l in 0..amb.def.loops.len() {
            let has = |r: &str| amb.def.loops[l].rooms.iter().any(|(n, _)| n == r);
            if has("1") && !has("109") {
                assert_eq!(amb.loop_target(l, &rooms), 0.0, "loop {}", amb.def.loops[l].file);
            }
        }
    }

    #[test]
    fn silence_clears_spot_timers() {
        let mut amb = Ambience::new(Definition::default());
        amb.next_spot.insert(0, 12.0);
        amb.silence();
        assert!(amb.next_spot.is_empty() && amb.playing.is_empty());
    }

    #[test]
    fn parses_loops_and_spots() {
        let def = parse("AMBIENT_LOOPS\r\n  l_iair.wav\r\n    2 55\r\n    400 30\r\n  a_traf1.wav\r\n    200 90\r\nAMBIENT_SPOT_SOUNDS\r\n  1 5 15\r\n    a_crikt.wav 10 20\r\nend\r\n");
        assert_eq!(def.loops.len(), 2);
        assert_eq!(def.loops[0].file, "l_iair.wav");
        assert_eq!(def.loops[0].rooms, vec![("2".to_string(), 0.55), ("400".to_string(), 0.3)]);
        assert_eq!(def.spots, vec![Spot {
            room: "1".into(),
            interval: (5.0, 15.0),
            sounds: vec![("a_crikt.wav".into(), 0.1, 0.2)],
        }]);
    }
}
