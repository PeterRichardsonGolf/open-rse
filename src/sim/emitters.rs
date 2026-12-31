//! The mission file's placed sounds (its "Sound Emitter Data"): played once, again and again at random or round and round,
//! from the start or when a plate sets them off, and heard by people as the kind of noise the file says.

use super::*;
use crate::mission::SoundEmitter;

/// `SoundEmitter::playback`: again and again at random, and round and round (any other once)
const AT_RANDOM: u32 = 1;
const LOOP: u32 = 2;
/// The range of a placed sound whose file `soundvol.txt` has no line for
const RANGE: (f32, f32) = (100.0, 1500.0);

/// A placed sound in play
#[derive(Clone, Debug)]
pub struct Emitter {
    pub def: SoundEmitter,
    /// Seconds its file plays, none where it cannot be read
    length: Option<f32>,
    /// The game time it plays until
    until: Option<f32>,
    /// Game seconds to the next start of one that comes at random
    countdown: f32,
    begun: bool,
}

impl Sim {
    /// The mission's placed sounds, as its file lists them
    pub fn set_mission_sounds(&mut self, sounds: Vec<SoundEmitter>) {
        self.emitters = sounds
            .into_iter()
            .map(|def| {
                let length = crate::gamedata::resolve(&std::path::Path::new("data/sound").join(&def.file)).and_then(|p| std::fs::read(p).ok()).and_then(|b| crate::sound::wav_seconds(&b));
                Emitter { def, length, until: None, countdown: 0.0, begun: false }
            })
            .collect();
    }

    /// Starts the sounds that play from the start, and those that come at random when their time is up
    pub(super) fn step_mission_sounds(&mut self, dt: f32, ev: &mut Vec<Event>) {
        if !self.mission_sounds {
            return;
        }
        for i in 0..self.emitters.len() {
            let e = &mut self.emitters[i];
            let mut due = !std::mem::replace(&mut e.begun, true) && e.def.starts;
            if e.def.playback == AT_RANDOM {
                e.countdown -= dt;
                if e.countdown <= 0.0 {
                    let [least, most] = e.def.interval;
                    let u = (next_rng(&mut self.rng) >> 40) as f32 / (1u32 << 24) as f32;
                    self.emitters[i].countdown = least + u * (most - least);
                    due = true;
                }
            }
            if due {
                self.start_sound(i, hearing::Side::World, ev);
            }
        }
    }

    /// The range sound `i` is heard over: its file's line in `soundvol.txt`, else `RANGE`
    fn sound_range(&self, i: usize) -> (f32, f32) {
        self.ranges.get(&self.emitters[i].def.file.to_ascii_lowercase()).copied().unwrap_or(RANGE)
    }

    fn playing(&self, i: usize) -> bool {
        self.emitters[i].until.is_some_and(|until| self.time < until)
    }

    /// Sound `i` starts, or starts over, as `side`'s doing: people hear it as its kind, the lowest of its bits deciding
    fn start_sound(&mut self, i: usize, side: hearing::Side, ev: &mut Vec<Event>) {
        let range = self.sound_range(i);
        let e = &mut self.emitters[i];
        e.until = Some(if e.def.playback == LOOP { f32::INFINITY } else { self.time + e.length.unwrap_or(0.0) });
        // The file's bits are those of `hearing::Kind` up to speech; any above them name nothing
        let (at, kinds) = (e.def.at, e.def.kinds as u16 & (hearing::Kind::Speech.bit() * 2 - 1));
        if e.def.playback != LOOP {
            ev.push(Event::PlacedSound { key: i, name: e.def.file.clone(), at, range, on: true });
        }
        if kinds != 0 {
            self.emit(at, kinds, side, range, None);
        }
    }

    /// Sound `i` set off by a plate the man `by` stepped on: stopped if it is playing, else started
    pub(super) fn toggle_sound(&mut self, i: usize, by: Option<SoundBy>, ev: &mut Vec<Event>) {
        if !self.mission_sounds {
            return;
        }
        if self.playing(i) {
            let range = self.sound_range(i);
            let e = &mut self.emitters[i];
            e.until = None;
            if e.def.playback != LOOP {
                ev.push(Event::PlacedSound { key: i, name: e.def.file.clone(), at: e.def.at, range, on: false });
            }
            return;
        }
        let side = by.map_or(hearing::Side::World, |by| self.side_of(by));
        self.start_sound(i, side, ev);
    }

    /// The sounds that go round and round: for each its number, file, place, the range it is heard over, and whether it plays
    pub fn placed_loops(&self) -> Vec<(usize, &str, V3, (f32, f32), bool)> {
        if !self.mission_sounds {
            return Vec::new();
        }
        (0..self.emitters.len())
            .filter(|&i| self.emitters[i].def.playback == LOOP)
            .map(|i| (i, self.emitters[i].def.file.as_str(), self.emitters[i].def.at, self.sound_range(i), self.playing(i)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::hearing::{Kind, Side};
    use super::*;
    use crate::collision::Params;
    use crate::mission::MissionPlate;

    const ON: V3 = [0.0, 0.0, 0.0];
    const OFF: V3 = [0.0, 0.0, -300.0];

    fn sound(playback: u32) -> SoundEmitter {
        SoundEmitter { name: "s".into(), at: [10.0, 50.0, 20.0], playback, file: "none_such.wav".into(), ..Default::default() }
    }

    fn with(sounds: Vec<SoundEmitter>) -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player(OFF);
        (sim.mission_plates, sim.plate_sets_off, sim.mission_sounds) = (true, true, true);
        sim.set_mission_sounds(sounds);
        sim
    }

    fn plate(sim: &mut Sim, pressure: bool) {
        sim.set_mission_plates(vec![MissionPlate { name: "p".into(), pressure, text: "None".into(), at: ON, half: [50.0, 40.0, 50.0], objects: vec!["s".into()], ..Default::default() }]);
    }

    /// The starts (true) and stops of one-shots a tick asks for, the man standing at `at`
    fn step(sim: &mut Sim, at: V3) -> Vec<bool> {
        sim.players[0].player.pos = at;
        sim.tick(&[Input::default()], TICK).into_iter().filter_map(|e| match e { Event::PlacedSound { on, .. } => Some(on), _ => None }).collect()
    }

    fn loops(sim: &Sim) -> Vec<bool> {
        sim.placed_loops().iter().map(|l| l.4).collect()
    }

    #[test]
    fn a_loop_that_starts_playing_is_up_from_the_start_and_the_rule_off_has_none() {
        let mut sim = with(vec![SoundEmitter { starts: true, ..sound(2) }, sound(2)]);
        step(&mut sim, OFF);
        assert_eq!(loops(&sim), [true, false]);
        sim.mission_sounds = false;
        assert!(sim.placed_loops().is_empty());
    }

    #[test]
    fn a_pressure_plate_switches_a_loop_on_and_off_and_a_plain_one_only_starts_it() {
        let mut sim = with(vec![sound(2)]);
        plate(&mut sim, true);
        step(&mut sim, ON);
        assert_eq!(loops(&sim), [true]);
        step(&mut sim, OFF);
        step(&mut sim, ON);
        assert_eq!(loops(&sim), [false]);
        let mut sim = with(vec![sound(2)]);
        plate(&mut sim, false);
        for at in [ON, OFF, ON] {
            step(&mut sim, at);
        }
        assert_eq!(loops(&sim), [true]);
    }

    #[test]
    fn a_sound_played_once_is_stopped_while_it_plays_and_started_after() {
        let mut sim = with(vec![sound(0)]);
        sim.emitters[0].length = Some(1.0);
        plate(&mut sim, true);
        assert_eq!(step(&mut sim, ON), [true]);
        step(&mut sim, OFF);
        assert_eq!(step(&mut sim, ON), [false], "still playing");
        step(&mut sim, OFF);
        assert_eq!(step(&mut sim, ON), [true]);
        step(&mut sim, OFF);
        for _ in 0..(1.5 / TICK) as usize {
            step(&mut sim, OFF);
        }
        assert_eq!(step(&mut sim, ON), [true], "over: it starts again");
    }

    #[test]
    fn a_random_sound_starts_at_once_and_again_after_its_interval() {
        let mut sim = with(vec![SoundEmitter { interval: [1.0, 2.0], ..sound(1) }]);
        let mut at = Vec::new();
        for k in 0..(9.0 / TICK) as usize {
            if step(&mut sim, OFF) == [true] {
                at.push(k as f32 * TICK);
            }
        }
        assert_eq!(at[0], 0.0, "though it is not marked as playing from the start");
        assert!(at.len() >= 5, "{at:?}");
        for w in at.windows(2) {
            assert!((1.0 - TICK..=2.0 + TICK).contains(&(w[1] - w[0])), "{at:?}");
        }
    }

    #[test]
    fn people_hear_it_as_the_files_kind_from_whoever_set_it_off() {
        let mut sim = with(vec![SoundEmitter { kinds: 16, ..sound(0) }, SoundEmitter { name: "t".into(), starts: true, kinds: 2, ..sound(2) }]);
        sim.original_hearing = true;
        plate(&mut sim, true);
        sim.players[0].player.pos = OFF;
        let mut ev = Vec::new();
        sim.step_mission_sounds(TICK, &mut ev);
        let own: Vec<(u16, Side, f32, f32)> = sim.heard.drain(..).map(|h| (h.kinds, h.side, h.min, h.max)).collect();
        assert_eq!(own, [(Kind::Alarm.bit(), Side::World, 100.0, 1500.0)], "no line in the volume list");
        sim.players[0].player.pos = ON;
        sim.step_mission_plates(&mut ev);
        let set: Vec<(u16, Side)> = sim.heard.drain(..).map(|h| (h.kinds, h.side)).collect();
        assert_eq!(set, [(Kind::Door.bit(), Side::Operative)]);
        sim.ranges.insert("none_such.wav".into(), (200.0, 900.0));
        sim.emitters[0].length = Some(1.0);
        // Started, then stopped while it plays: the stop is no noise
        sim.toggle_sound(0, None, &mut ev);
        sim.toggle_sound(0, None, &mut ev);
        assert_eq!(sim.heard.iter().map(|h| (h.min, h.max)).collect::<Vec<_>>(), [(200.0, 900.0)]);
    }

    #[test]
    fn bt03s_bar_alarm_rings_when_a_team_man_steps_on_its_plate() {
        let (map, mission) = ("data/map/bt03/bt03.map", "data/mission/BT03_HRCHard.mdf");
        if ![map, mission].iter().all(|p| std::path::Path::new(p).exists()) {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and BT03 is missing");
            return;
        }
        let model = "data/character/team_hrt/blue_M_a.CRP".to_string();
        let setup = crate::net::proto::Setup { map: map.to_string(), model, mission: Some(mission.to_string()), respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).expect("the level builds");
        sim.god = true;
        let bar = sim.emitters.iter().position(|e| e.def.name == "alarmbar").expect("the bar's alarm");
        let at = sim.plates.iter().find(|p| p.def.objects.iter().any(|o| o == "alarmbar")).expect("its plate").def.at;
        sim.add_player([at[0] + 3000.0, at[1], at[2]]);
        let up = |sim: &Sim| sim.placed_loops().iter().any(|l| l.0 == bar && l.4);
        sim.tick(&[Input::default()], TICK);
        assert!(!up(&sim));
        sim.players[0].player.pos = at;
        sim.tick(&[Input::default()], TICK);
        assert!(up(&sim));
    }
}
