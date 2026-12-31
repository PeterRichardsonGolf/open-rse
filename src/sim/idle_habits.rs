//! A terrorist's cigarette and flask, standing or leaning, as in the original.
//!
//! A bored terrorist's turn to fidget may go to a cigarette, which he then puffs on at his next
//! turns until he throws it away, or to a flask, before the stance's own fidgets. The gun is out of
//! sight while he has either. Once roused he throws what he holds away at once. These motions
//! pose him, so they move where he is hit.

use crate::mission::Stance;
use crate::sim::{idle, V3};

/// What a man holds besides his gun
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prop {
    Cigarette,
    Flask,
}

/// How hard it is thrown along his look, and upward: a cigarette and a flask
const THROW_AHEAD: f32 = 340.0;
const THROW_UP: (f32, f32) = (200.0, 100.0);
/// Seconds a thrown one is there
pub const THROWN_SECONDS: f32 = 1.2;

/// A cigarette or flask in the air
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thrown {
    pub prop: Prop,
    pub pos: V3,
    pub vel: V3,
    pub age: f32,
}

impl Thrown {
    pub fn new(prop: Prop, pos: V3, facing: V3) -> Thrown {
        let up = match prop {
            Prop::Cigarette => THROW_UP.0,
            Prop::Flask => THROW_UP.1,
        };
        Thrown { prop, pos, vel: [facing[0] * THROW_AHEAD, up, facing[2] * THROW_AHEAD], age: 0.0 }
    }
}

/// A room's talk
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Talk {
    pub room: usize,
    /// How many take part, and how many have spoken
    pub size: usize,
    pub turn: usize,
    /// The order of the four talk motions
    pub order: [u8; 4],
    /// Someone has the word
    pub lead: bool,
}

impl Talk {
    /// Which talk motion the next to speak plays
    pub fn line(&self) -> u8 {
        self.order[self.turn % self.order.len()]
    }
}

/// How near an operative in the room keeps a talk from starting
pub const OPERATIVE_NEAR: f32 = 1414.0;

/// How many of `men` take part in a talk, `r` a number from 0 to 1
pub fn talkers(men: usize, r: f32) -> usize {
    match men {
        3 if r < 0.4 => 3,
        4.. if r < 0.2 => 4,
        4.. if r < 0.4 => 3,
        _ => 2,
    }
}

/// The order a talk's motions come in, `r` a number from 0 to 1
pub fn order(r: f32) -> [u8; 4] {
    const ORDERS: [(f32, [u8; 4]); 5] = [(0.16, [0, 1, 2, 3]), (0.32, [1, 0, 3, 2]), (0.48, [3, 2, 1, 0]), (0.64, [2, 0, 3, 1]), (0.82, [2, 1, 3, 0])];
    ORDERS.iter().find(|o| r < o.0).map_or([1, 2, 0, 3], |o| o.1)
}

/// What happened in a step
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Did {
    /// He threw it away
    Thrown(Prop),
    /// He breathed smoke out
    BreathOut,
    /// The cigarette's tip smoked
    Tip,
    /// He began a fidget of his stance's own
    Began(&'static str),
    /// His turn went to a talk: the room's men are to be asked
    Talk,
    /// His turn went to the second talk draw, and to nothing
    Nothing,
    /// He took the word in his room's talk
    Claimed,
    /// He has said his part
    Said,
}

/// What the man is about and around him
#[derive(Clone, Copy, Debug)]
pub struct Around {
    /// He stands or leans where he is with nothing else to do
    pub still: bool,
    pub bored: bool,
    /// His room's breath shows: no cigarette is lit in it
    pub cold: bool,
    /// He has a gun in his hands, of a kind that is held
    pub gun: bool,
    pub lean: bool,
    /// The talk on in his room
    pub talk: Option<Talking>,
}

/// A talk as one of the room's men finds it
#[derive(Clone, Copy, Debug)]
pub struct Talking {
    /// No one has the word
    pub lead_free: bool,
    /// Which of the four talk motions the next to speak plays
    pub line: u8,
}

/// What a man is posed with
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub motion: &'static str,
    pub frame: f32,
    pub looping: bool,
    /// What he is blending from, its frame, and how much of it is left (1 at the start)
    pub from: Option<(&'static str, f32, bool, f32)>,
}

// The chance of a cigarette and of the flask at a turn: with a gun in his hands, and with none
const CIGARETTE: (f32, f32) = (0.3, 0.05);
const FLASK: (f32, f32) = (0.17, 0.05);
const LEAN_CIGARETTE: f32 = 0.4;
const LEAN_FLASK: f32 = 0.5;
// How many puffs a cigarette holds
const PUFFS: (u32, u32) = (5, 10);
const LEAN_PUFFS: (u32, u32) = (5, 8);
// Frames of rest after a cigarette's or the flask's motion, standing: these and as many more drawn
const HABIT_WAIT: (u32, u32) = (100 + 120, 100 + 400);
// Frames of a motion after which the cigarette is in his hand, the smoke leaves him, the
// cigarette leaves his hand and the flask is put away
const IN_HAND: f32 = 50.0;
const LEAN_IN_HAND: f32 = 50.0;
const THROWN: f32 = 85.0;
const LEAN_THROWN: f32 = 140.0;
const DRUNK: f32 = 310.0;
const LEAN_DRUNK: f32 = 270.0;
const SMOKE: [(&str, f32); 5] = [("tib_cig1", 290.0), ("tib_cig2", 90.0), ("til_cig1", 320.0), ("til_cig2", 180.0), ("til_cig3", 175.0)];

/// How many frames a motion blends in over from the one before it
const BLEND: f32 = 8.0;

/// Frames between the smokes of a held cigarette's tip: 2.5 s
const TIP_FRAMES: f32 = 2.5 * 30.0;

// The chance that a turn goes to a talk, with a gun and without, and then that the second draw takes it
const TALK: (f32, f32) = (0.15, 0.9);
const SECOND_TALK: f32 = 0.1;

/// The four talk motions, and the rest each ends in
const TALKS: [(&str, &str); 4] = [("tib_t1", "tib_t1r"), ("tib_t2", "tib_t2r"), ("tib_t3", "tib_t3r"), ("tib_t4", "tib_t4r")];

/// The motions of the cigarette and the flask, and the rest each ends in
const OWN: [(&str, &str); 8] = [
    ("tib_cig1", "tib_cig1r"), ("tib_cig2", "tib_cig2r"), ("tib_cig3", "tib_cig3r"), ("tib_11", "tib_11r"),
    ("til_cig1", "til_cig1r"), ("til_cig2", "til_cig2r"), ("til_cig3", "til_cig3r"), ("til_4", "til_4r"),
];

/// Every motion of these to load
pub fn motions<'a>() -> impl Iterator<Item = &'a str> {
    OWN.iter().chain(&TALKS).flat_map(|m| [m.0, m.1])
}

/// A whole number from `from` to `to`
fn whole((from, to): (u32, u32), r: f32) -> u32 {
    (from + (r * (to - from + 1) as f32) as u32).min(to)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Habits {
    /// Frames rested since the last turn, and the frames to the next
    counter: f32,
    wait: Option<f32>,
    /// The motion under way, the frames of it played and the rest it ends in
    playing: Option<(&'static str, f32, &'static str)>,
    rest: Option<&'static str>,
    before: Option<(&'static str, f32, bool)>,
    shown: Option<Shown>,
    /// The puffs left of a cigarette, none if he has none
    puffs: Option<u32>,
    lighting: bool,
    throwing: bool,
    drinking: bool,
    prop: Option<Prop>,
    gun_away: bool,
    roused: bool,
    /// Frames to the next smoke of the cigarette's tip
    tip: f32,
    /// The room of the talk he takes part in, and whether he has the word
    talk: Option<usize>,
    speaking: bool,
}

impl Habits {
    pub fn shown(&self) -> Option<Shown> {
        self.shown
    }

    pub fn prop(&self) -> Option<Prop> {
        self.prop
    }

    pub fn gun_away(&self) -> bool {
        self.gun_away
    }

    /// The room of the talk he takes part in and has yet to speak in
    pub fn talk_room(&self) -> Option<usize> {
        self.talk
    }

    pub fn speaking(&self) -> bool {
        self.speaking
    }

    /// He takes part in the talk of `room`
    pub fn join(&mut self, room: usize) {
        (self.talk, self.speaking) = (Some(room), false);
    }

    /// He has the word
    pub fn speak(&mut self) {
        self.speaking = true;
    }

    /// The talk of his room is over for him
    pub fn leave(&mut self) {
        (self.talk, self.speaking) = (None, false);
    }

    fn begin(&mut self, motion: &'static str, rest: &'static str) {
        self.before = self.rest.map(|r| (r, self.counter, true));
        self.playing = Some((motion, 0.0, rest));
        self.counter = 0.0;
        if motion == "tib_11" || motion == "til_4" {
            (self.drinking, self.gun_away, self.prop) = (true, true, Some(Prop::Flask));
        }
    }

    fn begin_own(&mut self, motion: &'static str) {
        let rest = OWN.iter().find(|m| m.0 == motion).map_or(motion, |m| m.1);
        self.begin(motion, rest);
    }

    // Whether he takes up again a motion something else broke off
    fn resume(&mut self, lean: bool) -> bool {
        let motion = if self.lighting {
            if lean { "til_cig1" } else { "tib_cig1" }
        } else if self.throwing {
            if lean { "til_cig3" } else { "tib_cig3" }
        } else if self.drinking {
            if lean { "til_4" } else { "tib_11" }
        } else {
            return false;
        };
        self.begin_own(motion);
        true
    }

    fn take_turn(&mut self, now: &Around, roll: &mut dyn FnMut() -> f32, did: &mut Vec<Did>) {
        let stance = if now.lean { Stance::Lean } else { Stance::Stand };
        let air = if !now.bored { idle::Air::Roused } else if now.cold { idle::Air::Cold } else { idle::Air::Plain };
        let table_wait = idle::start_of(stance).1;
        let mut wait = if now.lean { table_wait } else { HABIT_WAIT };
        let lights = now.bored && self.puffs.is_none() && !now.cold && !self.throwing && {
            let chance = if now.lean { LEAN_CIGARETTE } else if now.gun { CIGARETTE.0 } else { CIGARETTE.1 };
            roll() < chance
        };
        if now.lean && !now.bored {
            // Roused, a leaning man does nothing at his turn
        } else if lights {
            self.puffs = Some(whole(if now.lean { LEAN_PUFFS } else { PUFFS }, roll()));
            (self.lighting, self.gun_away) = (true, true);
            self.begin_own(if now.lean { "til_cig1" } else { "tib_cig1" });
        } else if now.bored && self.puffs == Some(0) {
            (self.puffs, self.throwing) = (None, true);
            self.begin_own(if now.lean { "til_cig3" } else { "tib_cig3" });
        } else if let (true, Some(n)) = (now.bored, self.puffs) {
            self.puffs = Some(n - 1);
            self.begin_own(if now.lean { "til_cig2" } else { "tib_cig2" });
        } else if now.bored && !self.drinking && roll() < if now.lean { LEAN_FLASK } else if now.gun { FLASK.0 } else { FLASK.1 } {
            self.begin_own(if now.lean { "til_4" } else { "tib_11" });
        } else if self.talk_turn(now, roll, did) {
            wait = table_wait;
        } else {
            wait = table_wait;
            let (motion, rest) = idle::turn(stance, air, roll());
            self.begin(motion, rest);
            did.push(Did::Began(motion));
        }
        self.wait = Some(whole(wait, roll()) as f32);
    }

    // Whether the turn goes to a talk, which only a standing bored man's does
    fn talk_turn(&mut self, now: &Around, roll: &mut dyn FnMut() -> f32, did: &mut Vec<Did>) -> bool {
        if !now.bored || now.lean {
            return false;
        }
        if now.talk.is_some() {
            // With a talk on there are no draws, and his part in it comes by `step`
            return false;
        }
        if roll() < if now.gun { TALK.0 } else { TALK.1 } {
            did.push(Did::Talk);
        } else if roll() < SECOND_TALK {
            did.push(Did::Nothing);
        } else {
            return false;
        }
        true
    }

    /// `frames` world frames on. `roll`: a number from 0 to 1; `length`: a motion's frames
    pub fn step(&mut self, frames: f32, now: &Around, roll: &mut dyn FnMut() -> f32, length: &dyn Fn(&str) -> f32) -> Vec<Did> {
        let mut did = Vec::new();
        if !now.bored && !self.roused {
            // At once, whatever he was at
            if let Some(prop) = self.prop.take() {
                did.push(Did::Thrown(prop));
            }
            *self = Habits { wait: self.wait, ..Habits::default() };
        }
        self.roused = !now.bored;
        if !now.still {
            (self.playing, self.before, self.shown, self.counter) = (None, None, None, 0.0);
            self.smoke_tip(frames, &mut did);
            return did;
        }
        let stance = if now.lean { Stance::Lean } else { Stance::Stand };
        let (first, table_wait) = idle::start_of(stance);
        self.rest.get_or_insert(first);
        match now.talk {
            None => self.leave(),
            Some(t) if self.talk.is_some() && !now.lean => {
                if !self.speaking && t.lead_free {
                    self.speaking = true;
                    did.push(Did::Claimed);
                }
                // He speaks once what he holds is dealt with
                if self.speaking && !self.playing.is_some_and(|p| TALKS.iter().chain(&OWN).any(|m| m.0 == p.0)) {
                    let (motion, rest) = TALKS[usize::from(t.line) % TALKS.len()];
                    self.begin(motion, rest);
                }
            }
            Some(_) => {}
        }
        if self.playing.is_none() && !self.resume(now.lean) {
            let wait = *self.wait.get_or_insert_with(|| whole(table_wait, roll()) as f32);
            self.counter += frames;
            if self.counter > wait {
                self.take_turn(now, roll, &mut did);
            }
        } else if let Some((motion, played, rest)) = self.playing {
            let on = played + frames;
            let passed = |mark: f32| played <= mark && on > mark;
            if SMOKE.iter().any(|s| s.0 == motion && passed(s.1)) {
                did.push(Did::BreathOut);
            }
            match motion {
                "tib_cig1" if passed(IN_HAND) => (self.lighting, self.prop) = (false, Some(Prop::Cigarette)),
                "til_cig1" if passed(LEAN_IN_HAND) => (self.lighting, self.prop) = (false, Some(Prop::Cigarette)),
                "tib_cig3" if passed(THROWN) => did.extend(self.prop.take().map(Did::Thrown)),
                "til_cig3" if passed(LEAN_THROWN) => did.extend(self.prop.take().map(Did::Thrown)),
                "tib_11" if passed(DRUNK) => self.prop = None,
                "til_4" if passed(LEAN_DRUNK) => self.prop = None,
                _ => {}
            }
            if on < length(motion) {
                self.playing = Some((motion, on, rest));
            } else {
                match motion {
                    "tib_cig3" | "til_cig3" => (self.throwing, self.gun_away) = (false, false),
                    "tib_11" | "til_4" => (self.drinking, self.gun_away, self.prop) = (false, false, None),
                    m if TALKS.iter().any(|t| t.0 == m) && self.speaking => {
                        self.leave();
                        did.push(Did::Said);
                    }
                    _ => {}
                }
                self.playing = None;
                self.before = Some((motion, length(motion) - 1.0, false));
                self.rest = Some(rest);
                self.counter = 0.0;
            }
        }
        let now_shown = match self.playing {
            Some((motion, played, _)) => (motion, played, false),
            None => (self.rest.unwrap_or(first), self.counter, true),
        };
        let (motion, frame, looping) = now_shown;
        let from = self.before.filter(|_| frame < BLEND).map(|(m, f, l)| (m, f, l, 1.0 - frame / BLEND));
        self.shown = Some(Shown { motion, frame, looping, from });
        self.smoke_tip(frames, &mut did);
        did
    }

    fn smoke_tip(&mut self, frames: f32, did: &mut Vec<Did>) {
        if self.prop != Some(Prop::Cigarette) {
            self.tip = 0.0;
            return;
        }
        if self.tip <= 0.0 {
            did.push(Did::Tip);
            self.tip += TIP_FRAMES;
        }
        self.tip -= frames;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BORED: Around = Around { still: true, bored: true, cold: false, gun: true, lean: false, talk: None };

    fn length(m: &str) -> f32 {
        match m {
            "tib_cig1" => 381.0,
            "tib_cig2" => 151.0,
            "tib_cig3" => 163.0,
            "tib_11" => 376.0,
            "til_cig1" => 351.0,
            "til_cig2" => 246.0,
            "til_cig3" => 241.0,
            "til_4" => 371.0,
            _ => 90.0,
        }
    }

    /// Each motion as it starts, with the frame and what happened while it and its rest ran
    struct Told {
        started: Vec<(u32, &'static str)>,
        did: Vec<(&'static str, u32, Did, u32)>,
        props: Vec<(&'static str, u32, Option<Prop>, bool)>,
    }

    fn run(around: Around, seed: u64, frames: u32) -> Told {
        let mut rng = seed | 1;
        let mut roll = move || (crate::util::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
        let (mut man, mut told) = (Habits::default(), Told { started: Vec::new(), did: Vec::new(), props: Vec::new() });
        let (mut was, mut since) = ("", 0);
        for f in 0..frames {
            let did = man.step(1.0, &around, &mut roll, &length);
            let now = man.shown().filter(|s| !s.looping).map(|s| s.motion);
            if now.is_some_and(|m| m != was) {
                told.started.push((f, now.unwrap()));
                (was, since) = (now.unwrap(), f);
            }
            if now.is_none() && man.shown().is_some_and(|s| s.looping) {
                was = "";
            }
            let motion = told.started.last().map_or("", |s| s.1);
            told.did.extend(did.into_iter().map(|d| (motion, f - since, d, f)));
            let state = (man.prop(), man.gun_away());
            if told.props.last().is_none_or(|p| (p.2, p.3) != state) {
                told.props.push((motion, f - since, state.0, state.1));
            }
        }
        told
    }

    #[test]
    fn a_bored_man_lights_up_puffs_and_throws_the_cigarette_away() {
        let got = run(BORED, 5, 400_000);
        let names: Vec<_> = got.started.iter().map(|s| s.1).collect();
        let first = names.iter().position(|&m| m == "tib_cig1").expect("he lights up");
        // U(5,10) puffs, one each turn, then the throw
        let throw = first + names[first..].iter().position(|&m| m == "tib_cig3").unwrap();
        assert!((5..=10).contains(&(throw - first - 1)), "{:?}", &names[first..=throw]);
        assert!(names[first + 1..throw].iter().all(|&m| m == "tib_cig2"), "{:?}", &names[first..=throw]);
        // The next turn comes 100 + U(120,400) frames after each
        for w in got.started[first..=throw].windows(2) {
            let rest = w[1].0 - w[0].0 - length(w[0].1) as u32;
            assert!((220..=503).contains(&rest), "{rest}");
        }
        // In the hand after frame 50 with the gun away, thrown after frame 85 of the last, the gun back at its end
        let cig = |m: &str| got.props.iter().find(|p| p.0 == m && p.2 == Some(Prop::Cigarette)).map(|p| (p.1, p.3));
        assert_eq!(cig("tib_cig1"), Some((51, true)));
        assert!(got.did.iter().any(|d| (d.0, d.1, d.2) == ("tib_cig3", 86, Did::Thrown(Prop::Cigarette))), "{:?}", &got.did[..20]);
        assert!(got.props.iter().any(|p| p.0 == "tib_cig3" && p.2.is_none() && !p.3 && p.1 >= 162));
        // Smoke comes out of him after frame 290 of the first and 90 of a puff, and after none of the last
        for (motion, frame) in [("tib_cig1", 291), ("tib_cig2", 91)] {
            assert!(got.did.iter().any(|d| (d.0, d.1, d.2) == (motion, frame, Did::BreathOut)), "{motion}");
        }
        assert!(got.did.iter().all(|d| d.2 != Did::BreathOut || d.0 != "tib_cig3"));
    }

    #[test]
    fn he_drinks_from_the_flask_with_his_gun_away() {
        let got = run(BORED, 5, 400_000);
        assert!(got.props.iter().any(|p| (p.0, p.1, p.2, p.3) == ("tib_11", 0, Some(Prop::Flask), true)), "{:?}", &got.props[..10.min(got.props.len())]);
        assert!(got.props.iter().any(|p| (p.0, p.1, p.2, p.3) == ("tib_11", 311, None, true)));
        assert!(got.props.iter().any(|p| p.0 == "tib_11" && p.1 >= 375 && p.2.is_none() && !p.3));
    }

    #[test]
    fn the_draws_come_as_often_as_the_originals() {
        let share = |around: Around| {
            let mut counts = std::collections::HashMap::new();
            for seed in 0..4000 {
                let got = run(around, seed * 977 + 1, 600);
                // A turn that goes to a talk plays nothing of its own
                let talk = got.did.iter().find(|d| d.2 == Did::Talk).map(|d| d.3);
                if let Some(&(f, m)) = got.started.first().filter(|s| talk.is_none_or(|t| s.0 < t)) {
                    *counts.entry(m).or_insert(0.0) += 1.0 / 4000.0;
                }
            }
            move |m: &str| counts.get(m).copied().unwrap_or(0.0f32)
        };
        let armed = share(BORED);
        assert!((armed("tib_cig1") - 0.3).abs() < 0.03 && (armed("tib_11") - 0.7 * 0.17).abs() < 0.02, "{} {}", armed("tib_cig1"), armed("tib_11"));
        let unarmed = share(Around { gun: false, ..BORED });
        assert!((unarmed("tib_cig1") - 0.05).abs() < 0.015 && (unarmed("tib_11") - 0.95 * 0.05).abs() < 0.015, "{} {}", unarmed("tib_cig1"), unarmed("tib_11"));
        // No cigarette in a room whose breath shows
        assert_eq!(share(Around { cold: true, ..BORED })("tib_cig1"), 0.0);
        let lean = share(Around { lean: true, ..BORED });
        assert!((lean("til_cig1") - 0.4).abs() < 0.03 && (lean("til_4") - 0.6 * 0.5).abs() < 0.03 && (lean("til_1") - 0.6 * 0.5 * 0.3).abs() < 0.02, "{} {} {}", lean("til_cig1"), lean("til_4"), lean("til_1"));
    }

    #[test]
    fn leaning_he_has_his_own_motions_and_frames() {
        let got = run(Around { lean: true, ..BORED }, 5, 600_000);
        let names: Vec<_> = got.started.iter().map(|s| s.1).collect();
        let first = names.iter().position(|&m| m == "til_cig1").unwrap();
        let throw = first + names[first..].iter().position(|&m| m == "til_cig3").unwrap();
        assert!((5..=8).contains(&(throw - first - 1)), "{:?}", &names[first..=throw]);
        for (motion, frame, did) in [("til_cig1", 321, Did::BreathOut), ("til_cig2", 181, Did::BreathOut), ("til_cig3", 141, Did::Thrown(Prop::Cigarette)), ("til_cig3", 176, Did::BreathOut)] {
            assert!(got.did.iter().any(|d| (d.0, d.1, d.2) == (motion, frame, did)), "{motion} {frame}");
        }
        assert!(got.props.iter().any(|p| (p.0, p.1, p.2) == ("til_4", 271, None)));
    }

    #[test]
    fn roused_he_throws_what_he_holds_at_once_and_stops() {
        for (prop, seed) in [(Prop::Cigarette, 5), (Prop::Flask, 5)] {
            let mut rng = seed | 1;
            let mut roll = move || (crate::util::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
            let mut man = Habits::default();
            while man.prop() != Some(prop) {
                man.step(1.0, &BORED, &mut roll, &length);
            }
            let did = man.step(1.0, &Around { bored: false, ..BORED }, &mut roll, &length);
            assert_eq!(did, vec![Did::Thrown(prop)]);
            assert_eq!((man.prop(), man.gun_away()), (None, false), "{prop:?}");
            assert!(man.shown().is_none_or(|s| s.looping), "{:?}", man.shown());
        }
    }

    #[test]
    fn called_away_he_keeps_the_cigarette_and_takes_up_what_he_was_at() {
        let mut roll = || 0.0;
        let mut man = Habits::default();
        while man.shown().is_none_or(|s| s.motion != "tib_cig1") {
            man.step(1.0, &BORED, &mut roll, &length);
        }
        man.step(1.0, &Around { still: false, ..BORED }, &mut roll, &length);
        assert_eq!(man.shown(), None);
        man.step(1.0, &BORED, &mut roll, &length);
        assert_eq!(man.shown().unwrap().motion, "tib_cig1");
    }

    #[test]
    fn the_cigarettes_tip_smokes_every_two_and_a_half_seconds_while_it_is_in_his_hand() {
        let got = run(BORED, 5, 400_000);
        let mut rng = 5u64 | 1;
        let mut roll = move || (crate::util::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
        let (mut man, mut tips, mut held) = (Habits::default(), Vec::new(), Vec::new());
        for f in 0..4000 {
            if man.step(1.0, &BORED, &mut roll, &length).contains(&Did::Tip) {
                tips.push(f);
            }
            if man.prop() == Some(Prop::Cigarette) {
                held.push(f);
            }
        }
        // The first as it comes into his hand, then one each 75 frames
        assert_eq!(tips.first(), held.first());
        assert!(tips.len() > 3 && tips.windows(2).all(|w| w[1] - w[0] == 75 || w[1] - w[0] > 200), "{tips:?}");
        assert!(got.did.iter().any(|d| d.2 == Did::Tip));
    }

    #[test]
    fn a_turn_may_go_to_a_talk_and_then_to_nothing_of_the_stances_own() {
        let count = |around: Around| {
            let (mut talks, mut tables) = (0.0, 0.0);
            for seed in 0..4000u64 {
                let mut rng = seed * 977 + 1;
                let mut roll = move || (crate::util::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
                let mut man = Habits::default();
                for _ in 0..400 {
                    let did = man.step(1.0, &around, &mut roll, &length);
                    let talk = did.contains(&Did::Talk);
                    let table = did.iter().any(|d| matches!(d, Did::Began(_)));
                    if talk || table || man.shown().is_some_and(|s| !s.looping) {
                        talks += f32::from(u8::from(talk)) / 4000.0;
                        tables += f32::from(u8::from(table)) / 4000.0;
                        break;
                    }
                    // A turn that forms no group and plays nothing is the second draw's
                    if did.contains(&Did::Nothing) {
                        break;
                    }
                }
            }
            (talks, tables)
        };
        // With a gun: 0.7 x 0.83 of the turns reach the talk's draw, 0.15 of those take it; the second draw 0.1 of the rest
        let (talks, tables) = count(BORED);
        assert!((talks - 0.7 * 0.83 * 0.15).abs() < 0.015 && (tables - 0.7 * 0.83 * 0.85 * 0.9).abs() < 0.03, "{talks} {tables}");
        let (talks, _) = count(Around { gun: false, ..BORED });
        assert!((talks - 0.95 * 0.95 * 0.9).abs() < 0.02, "{talks}");
        // A leaning man talks with no one
        assert_eq!(count(Around { lean: true, ..BORED }).0, 0.0);
    }

    #[test]
    fn each_speaks_in_his_turn_and_has_spoken() {
        let mut roll = || 0.99;
        let talking = |lead_free, line| Around { talk: Some(Talking { lead_free, line }), ..BORED };
        let mut man = Habits::default();
        man.join(3);
        // Another speaks: he waits
        for _ in 0..50 {
            assert_eq!(man.step(1.0, &talking(false, 2), &mut roll, &length), []);
        }
        assert_eq!(man.step(1.0, &talking(true, 2), &mut roll, &length), [Did::Claimed]);
        man.step(1.0, &talking(false, 2), &mut roll, &length);
        assert_eq!(man.shown().unwrap().motion, "tib_t3");
        let mut said = 0;
        for _ in 0..200 {
            said += man.step(1.0, &talking(false, 2), &mut roll, &length).iter().filter(|d| **d == Did::Said).count();
        }
        assert_eq!((said, man.shown().unwrap().motion, man.talk_room()), (1, "tib_t3r", None));
        // Roused, a member leaves the talk
        man.join(3);
        man.step(1.0, &Around { bored: false, ..talking(true, 0) }, &mut roll, &length);
        assert_eq!(man.talk_room(), None);
    }

    #[test]
    fn a_talk_takes_two_or_more_and_one_of_six_orders() {
        // Four or more: two tenths of the talks have four and two tenths three
        assert_eq!([(2, 0.1), (3, 0.3), (3, 0.5), (5, 0.1), (5, 0.3), (5, 0.5)].map(|(m, r)| talkers(m, r)), [2, 3, 2, 4, 3, 2]);
        assert_eq!([0.0, 0.2, 0.4, 0.5, 0.7, 0.9].map(order), [[0, 1, 2, 3], [1, 0, 3, 2], [3, 2, 1, 0], [2, 0, 3, 1], [2, 1, 3, 0], [1, 2, 0, 3]]);
    }
}
