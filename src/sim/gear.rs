//! The noise of an operative's own gear as the terrorists hear it (`Sim::stock_ai_rest`): the player's man and the AI's men
//! alike roll as they change their gait and every few footsteps, and only a loud roll is heard. A quiet roll, and a rustle
//! through grass or brush, mute his later loud ones until a sound of his hands or of his bullet's impact ends. The rolls'
//! terms are `gear_noise`'s; the sounds the player hears are that module's own.

use super::hearing::{self, Kind};
use super::{terrorist, Event, Sim, SoundBy, V3};
use crate::body_fall::Who;
use crate::eventlog::Actor;
use crate::footsteps::Stride;
use crate::gear_noise::{self, Way};

/// The total from which the gear's noise is loud, and heard by a terrorist
const LOUD: i32 = 25;

/// What is remembered of an operative's gear from tick to tick
#[derive(Clone, Debug, Default)]
pub struct Gear {
    stride: Stride,
    last: Option<V3>,
    way: Way,
    /// Whether he has been seen to go anywhere, so that `way` is his
    gone: bool,
    /// Moving, running, the way; and whether he crouched
    pace: Option<(bool, bool, Way, bool)>,
    /// The footsteps left to the next gear roll and to the next rustle
    steps: Option<i32>,
    rustle_steps: i32,
    /// The material of the grass or brush he is in
    brush: Option<u32>,
    /// Until when the rustle's sound plays
    rustle_until: f32,
    /// Until when the last gear sound plays: no roll before
    until: f32,
    /// Whether a quiet noise mutes him
    pub(crate) muted: bool,
    /// When the sounds end that end the mute
    clears: Vec<f32>,
    /// How many loud noises of his the terrorists have been given, for the record
    pub(crate) raised: u32,
    reloading: bool,
    night: Option<bool>,
    gun: Option<String>,
}

impl Sim {
    /// How long the sound `name` plays; 0 when the game's data has no such file
    fn sound_seconds(&mut self, name: &str) -> f32 {
        if let Some(&s) = self.sound_lengths.get(name) {
            return s;
        }
        let file = crate::gamedata::resolve(&std::path::Path::new("data/sound").join(name));
        let s = file.and_then(|p| std::fs::read(p).ok()).and_then(|b| crate::sound::wav_seconds(&b)).unwrap_or(0.0);
        self.sound_lengths.insert(name.to_string(), s);
        s
    }

    /// The sound `name` of operative `slot` that ends his mute when it ends
    pub(crate) fn gear_handling(&mut self, slot: usize, name: &str) {
        if !self.stock_ai_rest {
            return;
        }
        let end = self.time + self.sound_seconds(name);
        if let Some(p) = self.players.get_mut(slot) {
            p.gear_noise.clears.push(end);
        }
    }

    /// Whether the gear and rustle of the operatives are rolled here: what is heard of them is then this roll
    pub fn rolls_gear(&self) -> bool {
        self.stock_ai_rest && self.fear_and_stealth
    }

    /// The clip operative `slot` is heard in for `name`: a woman's own for a grunt or a landing
    fn own_clip<'a>(&self, slot: usize, name: &'a str) -> &'a str {
        match name {
            super::HIT_GRUNT if self.players.get(slot).is_some_and(|p| p.female) => super::HIT_GRUNT_FEMALE,
            super::LANDING_SOUND if self.players.get(slot).is_some_and(|p| p.female) => super::LANDING_SOUND_FEMALE,
            _ => name,
        }
    }

    /// The handling sounds of the tick: a wound's grunt, of the player's man and the AI's alike, and among the events a
    /// grunt, a landing, a bullet into a body or a pane
    pub(crate) fn gear_handling_events(&mut self, events: &[Event]) {
        if !self.stock_ai_rest {
            return;
        }
        for k in 0..self.hits_taken.len() {
            let slot = self.hits_taken[k].0;
            self.gear_handling(slot, self.own_clip(slot, super::HIT_GRUNT));
        }
        for e in events {
            let Event::Sound { name, by: Some(SoundBy::Player(slot)), .. } = e else { continue };
            let ends = [super::HIT_GRUNT, super::HIT_GRUNT_FEMALE, super::LANDING_SOUND, super::LANDING_SOUND_FEMALE, "C_BHTHT.WAV", "C_GBRKMD.WAV", "E_GBRKSM.WAV"];
            if ends.iter().any(|n| name.eq_ignore_ascii_case(n)) {
                self.gear_handling(*slot, self.own_clip(*slot, name));
            }
        }
    }

    /// The rolls of operative `i` for this tick
    pub(crate) fn gear_step(&mut self, i: usize, events: &mut Vec<Event>) {
        // The ground under him is looked for among what is solid to him
        self.use_rooms_of(i);
        // His reload, his night vision and another gun in his hands
        let reloading = self.players[i].reload_until.is_some();
        let night = self.gadgets.night(i);
        let gun = self.players[i].arms.weapon().map(|w| w.id.clone());
        if reloading && !self.players[i].gear_noise.reloading {
            let name = self.players[i].arms.weapon().and_then(|w| w.mag_sound.clone()).unwrap_or_else(|| crate::foley::NO_WEAPON_RELOAD.to_string());
            self.gear_handling(i, &name);
        }
        if self.players[i].gear_noise.night.is_some_and(|was| was != night) {
            self.gear_handling(i, if night { crate::foley::NIGHT_ON } else { crate::foley::NIGHT_OFF });
        }
        let stealth = self.players[i].operative.map_or(crate::actor::DEFAULT_SKILL, |o| o.stealth) as i32;
        let material = self.man_floor_surface(Actor::Player(i), self.players[i].player.pos);
        let man = gear_noise::player_man(self, i, stealth, material);
        let now = self.time;
        let mut rng = self.fear_rng;
        let mut whole = |lo: i32, hi: i32| lo + ((super::next_rng(&mut rng) >> 33) % (hi - lo + 1) as u64) as i32;
        let g = &mut self.players[i].gear_noise;
        // A gun changed ends the mute at once: it has no sound of its own to wait for
        if g.gun.is_some() && g.gun != gun {
            g.muted = false;
        }
        (g.reloading, g.night, g.gun) = (reloading, Some(night), gun);
        if g.clears.iter().any(|&t| t <= now) {
            g.muted = false;
            g.clears.retain(|&t| t > now);
        }
        let last = g.last.replace(man.at).unwrap_or(man.at);
        let (dx, dz) = (man.at[0] - last[0], man.at[2] - last[2]);
        if man.moving && dx.hypot(dz) > 0.0 {
            g.way = gear_noise::way(dx, dz, man.facing);
            g.gone = true;
        }
        let way = if man.moving { g.way } else { Way::default() };
        let brush = matches!(man.material, Some(gear_noise::GRASS | gear_noise::BRUSH));
        if brush && g.brush.is_none() {
            g.rustle_steps = whole(gear_noise::STEPS.0, gear_noise::STEPS.1);
        }
        if man.material.is_some() {
            g.brush = man.material.filter(|_| brush);
        }
        let mut steps = g.steps.unwrap_or_else(|| whole(gear_noise::STEPS.0, gear_noise::STEPS.1));
        if g.stride.advance(man.at, man.pace, man.on_ground) {
            steps -= 1;
            if g.brush.is_some() {
                g.rustle_steps -= 1;
            }
        }
        let mut changed = false;
        if g.gone || !man.moving {
            let pace = (man.moving, man.moving && man.running, way, man.crouched);
            changed = g.pace.replace(pace).is_some_and(|was| was != pace);
        }
        let mut name = None;
        let mut total = 0;
        if changed || steps <= 0 {
            steps = whole(gear_noise::STEPS.0, gear_noise::STEPS.1);
            // Drawn whether or not the last sound still plays: the draws do not hang on the sounds' lengths
            let (roll, digit) = (whole(1, 100), whole(1, 3));
            if g.until <= now {
                total = gear_noise::gear_total(roll, &man, way);
                name = gear_noise::gear_name(total, man.running, digit);
            }
        }
        g.steps = Some(steps);
        let rustled = g.brush.is_some() && g.rustle_steps <= 0;
        if rustled {
            g.rustle_steps = whole(gear_noise::STEPS.0, gear_noise::STEPS.1);
        }
        let rustled = rustled && gear_noise::rustle_total(whole(1, 100), &man, way) >= 0;
        let rustle = g.brush.filter(|_| rustled).map(|b| gear_noise::rustle_name(b, whole(1, 3)));
        self.fear_rng = rng;
        if let Some(name) = name {
            let length = self.sound_seconds(&name);
            self.players[i].gear_noise.until = now + length;
            events.push(Event::Gear(gear_noise::Cue { who: Who::Player(i), name: name.clone(), at: man.at, priority: Some(gear_noise::GEAR_PRIORITY) }));
            if total < LOUD {
                self.players[i].gear_noise.muted = true;
            } else if !self.players[i].gear_noise.muted {
                let (near, far) = self.range_or(&name, (0.0, 0.0));
                if far > 0.0 {
                    self.players[i].gear_noise.raised += 1;
                    self.noises.push((man.at, far, terrorist::Noise::Footstep));
                    self.emit(man.at, Kind::Footstep.bit(), hearing::Side::Operative, (near, far), None);
                }
            }
        }
        // A rustle is never heard by a terrorist, and mutes
        if let Some(name) = rustle {
            self.players[i].gear_noise.muted = true;
            if self.players[i].gear_noise.rustle_until <= now {
                self.players[i].gear_noise.rustle_until = now + self.sound_seconds(&name);
                events.push(Event::Gear(gear_noise::Cue { who: Who::Player(i), name, at: man.at, priority: None }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{Input, TICK};

    /// An operative of the demo room, his Stealth `stealth`, the gear's sounds heard over 300 to 1200
    fn operative(stealth: f32, rule: bool) -> Sim {
        let mut sim = crate::sim::tests::demo();
        (sim.fear_and_stealth, sim.original_hearing, sim.stock_ai_rest) = (true, true, rule);
        sim.footsteps_heard = false;
        sim.players[0].operative = Some(crate::sim::original_ai::Operative { stealth, self_control: 50.0, team: 0, alert: None, leadership: 50.0 });
        for gait in ['W', 'R'] {
            for kind in ["INT", "LEQ", "HEQ"] {
                for n in 1..=3 {
                    sim.ranges.insert(format!("f_t{gait}{kind}{n}.wav").to_ascii_lowercase(), (300.0, 1200.0));
                }
            }
        }
        sim
    }

    /// Walks him to and fro for `seconds`; how many gear noises were raised for the terrorists
    fn walk(sim: &mut Sim, seconds: f32) -> u32 {
        let before = sim.players[0].gear_noise.raised;
        for tick in 0..(seconds / TICK) as u32 {
            let mut i = Input { forward: true, ..Input::default() };
            i.set_look(if tick / 60 % 2 == 0 { 0.0 } else { 180.0 }, 0.0);
            sim.tick(&[i], TICK);
        }
        sim.players[0].gear_noise.raised - before
    }

    // With `Sim::stock_ai_rest` a loud gear roll is a footstep to the terrorists, with plain footsteps not heard, for the
    // player's man and a man the AI plays alike; without the rule there is none
    #[test]
    fn a_loud_gear_roll_is_heard_by_the_terrorists_from_any_operative() {
        for controlled in [true, false] {
            let mut sim = operative(-1000.0, true);
            sim.players[0].controlled = controlled;
            assert!(walk(&mut sim, 12.0) >= 2, "controlled {controlled}");
        }
        assert_eq!(walk(&mut operative(-1000.0, false), 12.0), 0);
        // A silent one raises nothing
        assert_eq!(walk(&mut operative(1000.0, true), 12.0), 0);
    }

    // With `Sim::stock_ai_rest` a muted man's loud rolls are not heard until a sound of his hands ends
    #[test]
    fn a_muted_man_is_heard_again_after_a_handling_sound() {
        let mut sim = operative(-1000.0, true);
        sim.players[0].gear_noise.muted = true;
        assert_eq!(walk(&mut sim, 8.0), 0);
        sim.gadgets.loadout(0).toggle_night();
        assert!(walk(&mut sim, 12.0) >= 1);
    }

    // The number of draws does not hang on how long the sounds are
    #[test]
    fn the_draws_do_not_hang_on_the_sounds_lengths() {
        let dice = |length: f32| {
            let mut sim = operative(-1000.0, true);
            for gait in ['W', 'R'] {
                for kind in ["INT", "LEQ", "HEQ"] {
                    for n in 1..=3 {
                        sim.sound_lengths.insert(format!("F_T{gait}{kind}{n}.WAV"), length);
                    }
                }
            }
            walk(&mut sim, 30.0);
            sim.fear_rng
        };
        assert_eq!(dice(0.0), dice(100.0));
    }

    // With `Sim::stock_ai_rest` the wound's grunt ends the mute, of the player's man and the AI's alike
    #[test]
    fn a_wounds_grunt_ends_the_mute_of_any_operative() {
        for ai_played in [false, true] {
            let mut sim = operative(-1000.0, true);
            sim.players[0].ai_played = ai_played;
            sim.players[0].gear_noise.muted = true;
            sim.hits_taken.push((0, crate::voice::HitState::Wounded));
            sim.gear_handling_events(&[]);
            assert_eq!(sim.players[0].gear_noise.clears.len(), 1, "ai {ai_played}");
        }
    }

    // With `Sim::stock_ai_rest` what is heard of an operative's gear is the sim's own roll: a loud noise for the
    // terrorists comes with a loud cue
    #[test]
    fn the_loud_cue_heard_is_the_loud_noise() {
        for rule in [true, false] {
            let mut sim = operative(-1000.0, rule);
            let (mut loud, mut cues) = (0, 0);
            for tick in 0..(12.0 / TICK) as u32 {
                let mut i = Input { forward: true, ..Input::default() };
                i.set_look(if tick / 60 % 2 == 0 { 0.0 } else { 180.0 }, 0.0);
                let before = sim.players[0].gear_noise.raised;
                let heard: Vec<String> = sim.tick(&[i], TICK).into_iter().filter_map(|e| match e {
                    Event::Gear(c) => Some(c.name),
                    _ => None,
                }).collect();
                cues += heard.len();
                if sim.players[0].gear_noise.raised > before {
                    loud += 1;
                    assert!(heard.iter().any(|n| n.contains("HEQ")), "{heard:?}");
                }
            }
            assert_eq!((loud > 0, cues > 0), (rule, rule));
        }
    }


    // A sound's length is the file's own, with no sound device; a missing file has none
    #[test]
    fn a_missing_sound_has_no_length() {
        assert_eq!(operative(0.0, true).sound_seconds("NO_SUCH_SOUND.WAV"), 0.0);
    }

    // The ground under a man is looked for among what is solid to him, not to whoever moved last
    #[test]
    fn a_mans_gear_is_rolled_in_his_own_rooms() {
        let mut sim = operative(-1000.0, true);
        sim.players[0].collision_rooms = Some(Vec::new());
        sim.applied_rooms = None;
        sim.gear_step(0, &mut Vec::new());
        assert!(sim.applied_rooms == sim.players[0].collision_rooms);
    }

    // A woman's grunt and landing end her mute when her own clips end
    #[test]
    fn a_womans_mute_ends_with_her_own_clip() {
        let mut sim = operative(-1000.0, true);
        sim.players[0].female = true;
        for (name, seconds) in [(crate::sim::HIT_GRUNT, 1.0), (crate::sim::HIT_GRUNT_FEMALE, 2.0), (crate::sim::LANDING_SOUND, 3.0), (crate::sim::LANDING_SOUND_FEMALE, 4.0)] {
            sim.sound_lengths.insert(name.to_string(), seconds);
        }
        sim.hits_taken.push((0, crate::voice::HitState::Wounded));
        let landing = Event::Sound { name: crate::sim::LANDING_SOUND.to_string(), at: None, gain: 1.0, by: Some(crate::sim::SoundBy::Player(0)) };
        sim.gear_handling_events(&[landing]);
        let ends: Vec<f32> = sim.players[0].gear_noise.clears.iter().map(|t| t - sim.time).collect();
        assert_eq!(ends, [2.0, 4.0]);
    }
}
