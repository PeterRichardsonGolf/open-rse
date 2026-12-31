//! The idle life of the original's men: what a still man does with himself.
//!
//! Operatives fidget now and then, standing or crouched. The wait is counted in world frames while
//! the man rests, and anything else he does starts the count again. These move his body, so they
//! move where he is hit.

/// What a standing operative rests in between fidgets, his arms left in their carry
pub const REST: &str = "up_cyc_euro_bobb";

/// What a fidget wants of the gun in the man's hands
#[derive(Clone, Copy, PartialEq)]
enum Needs {
    Nothing,
    LongGun,
    Pistol,
}

use Needs::{LongGun, Nothing, Pistol};

// The original's standing turns: a motion, the gun it wants and its share. A fidget that wants a
// gun moves the arms with it; the others leave them in their carry.
const STANDING: [(&str, Needs, f32); 19] = [
    ("tmib_1", Nothing, 0.025), ("tmib_2", Nothing, 0.025), ("tmib_3", Nothing, 0.05), ("tmib_4", Nothing, 0.05),
    ("tmib_5", Nothing, 0.05), ("tmib_6", LongGun, 0.05), ("tmib_7", Nothing, 0.05), ("tmib_8", LongGun, 0.05),
    ("tmia_1", LongGun, 0.05), ("tmia_2", LongGun, 0.05), ("tmia_3", Nothing, 0.05), ("tmia_4", LongGun, 0.05),
    ("tmia_6", Pistol, 0.10), ("tmia_8", LongGun, 0.10), ("tmia_9", LongGun, 0.05), ("tmih_1", Nothing, 0.05),
    ("tmih_2", Nothing, 0.05), ("tmih_3", Nothing, 0.05), ("tmih_4", Nothing, 0.05),
];
const CROUCHED: [(&str, Needs, f32); 2] = [("tmic_1", Nothing, 0.5), ("tmic_2", LongGun, 0.5)];

// Frames of rest before a turn: the fewest drawn and the most, and as many as the fewest more
const STANDING_WAIT: (f32, f32) = (160.0, 400.0);
const CROUCHED_WAIT: (f32, f32) = (120.0, 400.0);

/// How many frames a motion blends in over from the one before it
const BLEND: f32 = 8.0;

/// The number the original gives the way a gun is held, by the word its file says it with: none,
/// pistol and compact are short guns, the rest long ones
pub fn hold_of(word: &str) -> u8 {
    match word {
        "none" => 0,
        "pistol" => 1,
        "compact" => 2,
        "long arm" => 4,
        "sniper" => 5,
        _ => 3,
    }
}

/// Every motion an operative's idle plays, to load
pub fn motions<'a>() -> impl Iterator<Item = &'a str> {
    std::iter::once(REST).chain(STANDING.iter().chain(&CROUCHED).map(|f| f.0))
}

/// What a still man is posed with
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub motion: &'static str,
    pub frame: f32,
    pub looping: bool,
    /// His arms stay as his carry has them
    pub carry_arms: bool,
    /// What he is blending from, its frame, and how much of it is left (1 at the start)
    pub from: Option<(&'static str, f32, bool, f32)>,
}

/// An operative's idle from tick to tick
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fidgeter {
    /// Frames rested since the last turn
    counter: f32,
    /// The wait before the next turn
    wait: Option<f32>,
    /// The fidget under way: motion, frames played, whether the arms stay in their carry
    playing: Option<(&'static str, f32, bool)>,
    /// The motion before this one, the frame it ended on and whether it looped
    before: Option<(&'static str, f32, bool)>,
    shown: Option<Shown>,
}

impl Fidgeter {
    pub fn shown(&self) -> Option<Shown> {
        self.shown
    }

    /// `frames` world frames on. `still`: he stands or crouches where he is with nothing else to
    /// do; `hold`: see `hold_of`; `roll`: a number from 0 to 1; `length`: a motion's frames
    pub fn step(&mut self, frames: f32, still: bool, crouched: bool, hold: u8, roll: &mut dyn FnMut() -> f32, length: &dyn Fn(&str) -> f32) {
        if !still {
            *self = Fidgeter { wait: self.wait, ..Fidgeter::default() };
            return;
        }
        let (turns, (fewest, most)): (&[_], _) = if crouched { (&CROUCHED, CROUCHED_WAIT) } else { (&STANDING, STANDING_WAIT) };
        // Standing up or crouching down ends a fidget of the other stance
        if self.playing.is_some_and(|p| !turns.iter().any(|t| t.0 == p.0)) {
            self.playing = None;
        }
        match self.playing {
            Some((motion, played, arms)) if played + frames < length(motion) => self.playing = Some((motion, played + frames, arms)),
            Some((motion, ..)) => {
                self.playing = None;
                self.before = Some((motion, length(motion) - 1.0, false));
                self.counter = 0.0;
            }
            None => {
                let wait = *self.wait.get_or_insert_with(|| fewest + (roll() * (most - fewest + 1.0)).floor() + fewest);
                self.counter += frames;
                if self.counter > wait {
                    self.wait = Some(fewest + (roll() * (most - fewest + 1.0)).floor() + fewest);
                    let r = roll();
                    let mut below = 0.0;
                    let &(motion, needs, _) = turns.iter().find(|t| {
                        below += t.2;
                        r < below
                    }).unwrap_or(&turns[turns.len() - 1]);
                    let has = match needs {
                        Nothing => true,
                        LongGun => hold >= 3,
                        Pistol => hold == 1,
                    };
                    if has {
                        self.before = (!crouched).then_some((REST, self.counter, true));
                        // A gun's motion moves the arms; the second crouched one too
                        self.playing = Some((motion, 0.0, needs == Nothing));
                    }
                    self.counter = 0.0;
                }
            }
        }
        let now = match self.playing {
            Some((motion, played, arms)) => Some((motion, played, false, arms)),
            // Crouched, he rests as the body poses him
            None => (!crouched).then_some((REST, self.counter, true, true)),
        };
        self.shown = now.map(|(motion, frame, looping, carry_arms)| {
            let from = self.before.filter(|_| frame < BLEND).map(|(m, f, l)| (m, f, l, 1.0 - frame / BLEND));
            Shown { motion, frame, looping, carry_arms, from }
        });
    }
}

/// The fidgets of a man a human plays. They show on him to whoever sees him from outside, on the
/// drawing's own clock and dice, and no game or recording is changed by them
#[derive(Clone, Copy, Debug)]
pub struct Outside {
    man: Fidgeter,
    rng: u64,
    last: f32,
}

impl Outside {
    pub fn new(seed: u64) -> Outside {
        Outside { man: Fidgeter::default(), rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, last: f32::NEG_INFINITY }
    }

    /// What he is posed with as he is drawn at `time` seconds (see `Fidgeter::step`). After longer than a moment undrawn
    /// he starts from rest
    pub fn shown(&mut self, time: f32, still: bool, crouched: bool, hold: u8, length: &dyn Fn(&str) -> f32) -> Option<Shown> {
        let gap = time - self.last;
        self.last = time;
        if !(0.0..=UNSEEN).contains(&gap) {
            self.man = Fidgeter::default();
        }
        let rng = &mut self.rng;
        let mut roll = || (crate::util::next_rng(rng) >> 40) as f32 / (1u64 << 24) as f32;
        let frames = if (0.0..=UNSEEN).contains(&gap) { gap * 30.0 } else { 0.0 };
        self.man.step(frames, still, crouched, hold, &mut roll, length);
        self.man.shown()
    }
}

/// Seconds a man can go undrawn and still be where he was in his idle
const UNSEEN: f32 = 0.5;

#[cfg(test)]
mod tests {
    use super::*;

    /// A man left still `frames` frames with a gun of `hold`, every motion 90 frames long: what he fidgeted with
    fn fidgets(hold: u8, crouched: bool, seed: u64, frames: u32) -> Vec<(&'static str, bool, u32)> {
        let mut rng = seed | 1;
        let mut roll = move || (crate::util::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
        let mut man = Fidgeter::default();
        let (mut out, mut was) = (Vec::new(), None);
        for f in 0..frames {
            man.step(1.0, true, crouched, hold, &mut roll, &|_| 90.0);
            let now = man.shown().filter(|s| !s.looping).map(|s| (s.motion, s.carry_arms));
            if let (Some((motion, arms)), true) = (now, now != was) {
                out.push((motion, arms, f));
            }
            was = now;
        }
        out
    }

    #[test]
    fn a_still_operative_rests_and_now_and_then_fidgets_at_the_originals_waits_and_shares() {
        let got = fidgets(3, false, 5, 3_000_000);
        // 160 + U(160, 400) frames of rest, and the fidget's 90
        let waits: Vec<u32> = got.windows(2).map(|w| w[1].2 - w[0].2 - 90).collect();
        // (a turn that plays nothing, one time in ten here, makes it two waits)
        assert!(waits.iter().all(|&w| w >= 319) && *waits.iter().max().unwrap() > 640, "{:?}", waits.iter().min());
        let once = waits.iter().filter(|&&w| w <= 562).count() as f32 / waits.len() as f32;
        assert!((once - 0.9).abs() < 0.02, "{once}");
        let share = |m: &str| got.iter().filter(|g| g.0 == m).count() as f32 / got.len() as f32;
        // A turn whose gun motion he has not the gun for plays nothing: tmia_6's tenth, for a subgun
        assert_eq!(share("tmia_6"), 0.0);
        assert!((share("tmia_8") - 0.1 / 0.9).abs() < 0.015 && (share("tmib_1") - 0.025 / 0.9).abs() < 0.008, "{}", share("tmia_8"));
        // Only the gun motions move the arms
        assert!(got.iter().all(|g| g.1 == !["tmib_6", "tmib_8", "tmia_1", "tmia_2", "tmia_4", "tmia_8", "tmia_9"].contains(&g.0)));
        // A pistol has no long gun's motions and alone has tmia_6
        let pistol = fidgets(1, false, 5, 1_000_000);
        assert!(pistol.iter().any(|g| g.0 == "tmia_6" && !g.1));
        assert!(pistol.iter().all(|g| !["tmib_6", "tmib_8", "tmia_1", "tmia_2", "tmia_4", "tmia_8", "tmia_9"].contains(&g.0)));
    }

    #[test]
    fn crouched_he_has_two_and_the_second_wants_a_long_gun() {
        let long = fidgets(4, true, 9, 500_000);
        assert!(long.iter().all(|g| g.0 == "tmic_1" && g.1 || g.0 == "tmic_2" && !g.1));
        let waits: Vec<u32> = long.windows(2).map(|w| w[1].2 - w[0].2 - 90).collect();
        assert!(waits.iter().all(|&w| (239..=522).contains(&w)), "{:?}", waits.iter().max());
        assert!(fidgets(0, true, 9, 500_000).iter().all(|g| g.0 == "tmic_1"));
    }

    #[test]
    fn anything_but_standing_still_ends_it_at_once_and_starts_the_count_again() {
        let mut man = Fidgeter::default();
        let mut roll = || 0.0;
        // The first turn comes after 160 + 160 frames
        for _ in 0..321 {
            man.step(1.0, true, false, 3, &mut roll, &|_| 90.0);
        }
        assert_eq!(man.shown().unwrap().motion, "tmib_1");
        man.step(1.0, false, false, 3, &mut roll, &|_| 90.0);
        assert_eq!(man.shown(), None);
        for _ in 0..300 {
            man.step(1.0, true, false, 3, &mut roll, &|_| 90.0);
        }
        let rest = man.shown().unwrap();
        assert_eq!((rest.motion, rest.looping, rest.carry_arms), (REST, true, true));
        // Crouched and at rest he is left as the body poses him
        man.step(1.0, true, true, 3, &mut roll, &|_| 90.0);
        assert_eq!(man.shown(), None);
    }

    #[test]
    fn a_man_seen_from_outside_fidgets_by_the_drawings_own_clock_and_dice() {
        let mut man = Outside::new(3);
        let (mut time, mut played) = (0.0, false);
        for _ in 0..3000 {
            time += 1.0 / 30.0;
            played |= man.shown(time, true, false, 3, &|_| 90.0).is_some_and(|s| !s.looping);
        }
        assert!(played);
        // Drawn again after a gap (hidden, or out of sight) he starts from rest
        let back = man.shown(time + 5.0, true, false, 3, &|_| 90.0).unwrap();
        assert_eq!((back.motion, back.looping), (REST, true));
        assert_eq!(man.shown(time + 5.1, false, false, 3, &|_| 90.0), None);
    }
}
