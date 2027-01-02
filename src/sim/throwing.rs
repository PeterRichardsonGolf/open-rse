//! A throw by its motion (`Sim::throw_motion`): the motion by the man's stance, how hard the throw is, his lean and the
//! motions he wears, the frame the grenade leaves the hand at, and the wind-up before it. A motion lasts by its file,
//! stretched as every motion of the arms is (`reload::stretch`), tick by tick.

use super::reload;
use super::*;

/// The wind-up while the trigger is held: the arm drawn back, and then held there
const WIND: [&str; 2] = ["gr_un_charge", "gr_un_charge_ref"];
/// The wind-up's first motion gives way to the second this many frames before its end
const WIND_CUT: u32 = 3;

/// Each throw motion, and the frame of it the grenade leaves the hand at
pub const MOTIONS: [(&str, u32); 11] = [
    ("gr_ov_up", 19), ("gr_un_up", 19), ("gr_un_cr", 20), ("rwgc_ov", 46), ("rwgc_ud", 43), ("twgu_p1", 20), ("twgu_pr", 20),
    ("twgc_pl", 20), ("twgc_pr", 22), ("rwgc_pl", 25), ("rwgc_pr", 28),
];

/// Every motion a throwing body plays
pub fn all_motions() -> impl Iterator<Item = &'static str> {
    MOTIONS.iter().map(|m| m.0).chain(WIND)
}

/// A throw with more than this power is a hard one
const HARD: f32 = 0.6;

/// The motion of a throw (`Throw::motion`): by its power, whether the man is crouched or lower, which side he leans to
/// (`Some(true)`: the right) and whether he wears a terrorist's motions
pub fn motion_of(power: f32, low: bool, lean: Option<bool>, terrorist: bool) -> u8 {
    let low_terrorist = low && terrorist;
    let name = match (lean, low) {
        (Some(false), false) => "twgu_p1",
        (Some(true), false) => "twgu_pr",
        (Some(false), true) if low_terrorist => "rwgc_pl",
        (Some(true), true) if low_terrorist => "rwgc_pr",
        (Some(false), true) => "twgc_pl",
        (Some(true), true) => "twgc_pr",
        (None, true) if low_terrorist && power > HARD => "rwgc_ov",
        (None, true) if low_terrorist => "rwgc_ud",
        (None, true) => "gr_un_cr",
        (None, false) if power > HARD => "gr_ov_up",
        (None, false) => "gr_un_up",
    };
    MOTIONS.iter().position(|m| m.0 == name).map_or(0, |i| i as u8 + 1)
}

fn row(motion: u8) -> Option<(&'static str, u32)> {
    usize::from(motion).checked_sub(1).and_then(|i| MOTIONS.get(i)).copied()
}

/// The name of a throw's motion, none for a throw timed by the two constants
pub fn name(motion: u8) -> Option<&'static str> {
    row(motion).map(|r| r.0)
}

/// What a body shows of a throw
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// The motion and how far into it in frames, none for a throw timed by the two constants
    pub motion: Option<&'static str>,
    pub frame: Option<f32>,
    /// How much of it is done, 0 to 1
    pub share: f32,
}

impl Throw {
    /// A throw timed by the two constants `THROW_SECONDS` and `THROW_RELEASE`, without a motion
    pub fn new(start: f32, charge: f32) -> Throw {
        Throw { start, charge, thrown: false, motion: 0, length: THROW_SECONDS }
    }

    /// A throw by its motion (`motion_of`), timed by the two constants where the motion's file is missing
    pub fn by_motion(start: f32, charge: f32, motion: u8, stretch: f32) -> Throw {
        match name(motion).and_then(reload::frames) {
            Some(frames) => Throw { motion, length: frames as f32 / crate::motion::MOTION_FPS * stretch, ..Throw::new(start, charge) },
            None => Throw::new(start, charge),
        }
    }

    /// How much of the throw is done at `now`, past 1 once it is over
    pub fn share(&self, now: f32) -> f32 {
        (now - self.start) / self.length
    }

    /// The share of the throw at which the grenade leaves the hand
    pub fn release(&self) -> f32 {
        match row(self.motion).and_then(|(name, release)| Some((release, reload::frames(name)?))) {
            Some((release, frames)) => release as f32 / frames as f32,
            None => THROW_RELEASE,
        }
    }

    /// Takes the stretch of now: what is done stays done, and the rest goes at it
    pub fn retime(&mut self, now: f32, stretch: f32) {
        let Some(frames) = name(self.motion).and_then(reload::frames) else { return };
        let length = frames as f32 / crate::motion::MOTION_FPS * stretch;
        if length != self.length {
            self.start = now - self.share(now) * length;
            self.length = length;
        }
    }

    /// How far the first-person hand is into its own swing at `now`, in the hand's seconds: its release falls where
    /// the grenade leaves
    pub fn hand_seconds(&self, now: f32) -> f32 {
        if self.motion == 0 {
            return now - self.start;
        }
        let (share, release) = (self.share(now).max(0.0), self.release());
        let hand = if share < release { share / release * THROW_RELEASE } else { THROW_RELEASE + (share - release) / (1.0 - release) * (1.0 - THROW_RELEASE) };
        hand * THROW_SECONDS
    }

    /// What a body shows of the throw at `now`
    pub fn shown(&self, now: f32) -> Shown {
        let share = self.share(now).clamp(0.0, 1.0);
        let frames = name(self.motion).and_then(reload::frames);
        Shown { motion: name(self.motion), frame: frames.map(|n| (share * n as f32).min(n.saturating_sub(1) as f32)), share }
    }
}

impl Sim {
    /// Whether `slot`'s throws go by their motions: with the modern handling, only those of a man the AI plays
    /// par+: modern_handling
    pub(crate) fn throws_by_motion(&self, slot: usize) -> bool {
        self.throw_motion && !(self.modern_handling && !self.players[slot].ai_played)
    }

    /// Whether `slot`'s hands stay empty after his last grenade, with no line, until he takes something out: a man
    /// of the player's own. With the modern handling he is given his gun; a man the AI plays takes his by its own code
    /// par+: modern_handling
    pub(crate) fn keeps_empty_hands(&self, slot: usize) -> bool {
        self.throw_motion && !self.modern_handling && !self.players[slot].ai_played
    }

    /// The throw `slot` starts now, let go with `charge`
    pub(crate) fn new_throw(&self, slot: usize, charge: f32) -> Throw {
        if !self.throws_by_motion(slot) {
            return Throw::new(self.time, charge);
        }
        let p = &self.players[slot];
        let motion = motion_of(charge, p.player.crouched, p.peek.map(|k| k.right), false);
        Throw::by_motion(self.time, charge, motion, self.player_stretch(slot))
    }

    /// What `slot`'s body shows of a throw at `now`: the throw under way, or by the motions the wind-up before it
    pub fn throw_shown(&self, slot: usize, now: f32) -> Option<Shown> {
        let p = &self.players[slot];
        if let Some(t) = p.throw {
            return Some(t.shown(now));
        }
        let from = p.charge_from.filter(|_| p.equipped_grenade && self.throws_by_motion(slot))?;
        let first = reload::frames(WIND[0])?;
        let second = reload::frames(WIND[1])?;
        let done = (now - from) * crate::motion::MOTION_FPS / self.player_stretch(slot);
        let cut = first.saturating_sub(WIND_CUT) as f32;
        let (motion, frame, frames) = if done < cut { (WIND[0], done, first) } else { (WIND[1], done - cut, second) };
        let last = frames.saturating_sub(1).max(1) as f32;
        let frame = frame.clamp(0.0, last);
        Some(Shown { motion: Some(motion), frame: Some(frame), share: frame / last })
    }
}
