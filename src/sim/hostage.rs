//! The motions a hostage plays: its legs when it walks, the way it gets up from its posture, and
//! the rules of its voice. A hostage's uniform has it play the terrorists' legs and its own rests
//! (see `idle`); it holds no gun, so it plays no carry pose over a walk, whose own arms go with
//! its legs.

use crate::mission::{Difficulty, Stance};
use crate::sim::characters::Gait;
use crate::sim::original_ai::CoverId;
use crate::sim::rules::Care;
use crate::sim::terrorist::CoverRun;

/// Every motion the hostage's walk, its arms, its getting up and its startles play, to load
pub const MOTIONS: [&str; 27] = [
    "rmu_wk3", "rmu_wk2", "rmu_wk1", "rmu_wrn", "rmu_wwk2", "rmu_wwk1", "rmc_rn", "rmc_fd", "rmc_wrn",
    "rmr_up", "rmr_cr", "rmr_s1", "rmr_st", "hmr_up",
    "hmt_knup", "cr_up", "tmt_snup",
    "hrk_3", "hrk_4", "hrk_5", "hrc_3", "hrc_4", "hrc_5", "hru_2", "hru_1", "hru_4", "rr_6",
];

/// The motion a hostage's legs play walking at `gait`: standing, the terrorists' column, the
/// wounded set once a leg has been hit (`leg_wounds`); `crouched`, the crouched walks
pub fn legs(gait: Gait, leg_wounds: u8, crouched: bool) -> &'static str {
    if crouched {
        return match (gait, leg_wounds > 0) {
            (Gait::Run, true) => "rmc_wrn",
            (Gait::Run, false) => "rmc_rn",
            _ => "rmc_fd",
        };
    }
    match (gait, leg_wounds > 0) {
        (Gait::Run, true) => "rmu_wrn",
        (Gait::Walk, true) => "rmu_wwk2",
        (Gait::Creep, true) => "rmu_wwk1",
        (Gait::Run, false) => "rmu_wk3",
        (Gait::Walk, false) => "rmu_wk2",
        (Gait::Creep, false) => "rmu_wk1",
    }
}

/// The motion a hostage gets up from `stance` with, before it walks: none where the notes name
/// none (it stands at once)
pub fn stand_up(stance: Stance) -> Option<&'static str> {
    match stance {
        Stance::Kneel => Some("hmt_knup"),
        Stance::Squat => Some("cr_up"),
        Stance::Sit => Some("tmt_snup"),
        _ => None,
    }
}

/// The second letter of a hostage's voice files: `f` when its file's Sex is FEMALE, else `m`.
/// A hostage never has the alternate voice.
pub fn voice_letter(female: bool) -> char {
    if female { 'f' } else { 'm' }
}

/// The speed of a hostage's crouched walk: the travel of `rmc_fd`
pub const CROUCH_WALK: f32 = 68.0;

/// How long after a line a hostage's next may start: the line's length and this many seconds
pub const LINE_GAP: f32 = 2.0;

/// A hostage's voice guard: after it speaks, it counts down from the line's length plus
/// `LINE_GAP`, and a new line gets through only when the count is at or below zero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineGuard {
    countdown: f32,
}

impl LineGuard {
    /// Whether a new line may be said now
    pub fn free(&self) -> bool {
        self.countdown <= 0.0
    }

    /// A line of `length` seconds is said
    pub fn said(&mut self, length: f32) {
        self.countdown = length + LINE_GAP;
    }

    /// `dt` seconds pass
    pub fn tick(&mut self, dt: f32) {
        self.countdown = (self.countdown - dt).max(0.0);
    }
}

/// A hostage's panic: when it began (a near miss a while into it starts it over) and the run to cover it is on
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panic {
    pub since: f32,
    pub run: Option<CoverRun>,
}

/// What a hostage's fright at shots keeps of it (`Sim::hostage_fright`)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fright {
    pub fear: f32,
    /// Its health and wounds at the last look
    pub seen: Option<(f32, u8)>,
    /// Whether it has seen a man go down, and whether its one fear check has run
    pub seen_a_fall: bool,
    pub checked: bool,
    pub panic: Option<Panic>,
    /// Seconds since its first panic began, counted from then on whatever it does
    pub panicked: Option<f32>,
    /// Stopped by a startle until then
    pub startled_until: f32,
    /// The guard its scream and panic lines wait for
    pub guard: LineGuard,
    /// The last three cover points its runs took, the newest first
    pub cover_history: [Option<CoverId>; 3],
}

/// Fear level from which the one fear check panics a hostage; below it, it screams and startles
pub const PANIC_LEVEL: i32 = 25;
/// The chance a near miss panics a hostage
pub const NEAR_MISS_PANICS: f32 = 0.75;
/// Seconds into a panic after which terrorists may fire on the hostage
pub const FAIR_GAME_AFTER: f32 = 2.0;

/// A hostage's fear, `dt` on: a hit this tick (its wounds now) by 5 to 20 a wound; each man it sees gone down this tick
/// (`downs`), by 5 to 70 the first it ever saw and 5 to 30 after, a captive by 5 to 40 and 2 to 20; and it wears off by
/// 0.5 to 1.5 a second, a captive's by 1 to 5, never below nothing. `u` draws from 0 to 1.
pub fn frighten(fear: &mut f32, hit_wounds: Option<u8>, downs: u32, seen_a_fall: &mut bool, captive: bool, dt: f32, u: &mut impl FnMut() -> f32) {
    let mut between = |lo: f32, hi: f32| lo + (hi - lo) * u();
    if let Some(wounds) = hit_wounds {
        *fear += between(5.0, 20.0) * f32::from(wounds);
    }
    for _ in 0..downs {
        let (lo, hi) = match (*seen_a_fall, captive) {
            (false, false) => (5.0, 70.0),
            (false, true) => (5.0, 40.0),
            (true, false) => (5.0, 30.0),
            (true, true) => (2.0, 20.0),
        };
        *fear += between(lo, hi);
        *seen_a_fall = true;
    }
    let (lo, hi) = if captive { (1.0, 5.0) } else { (0.5, 1.5) };
    *fear = (*fear - dt * between(lo, hi)).max(0.0);
}

/// A hostage's Self-control or Stamina as the difficulty leaves it: a fifth of the way to 100 more on Easy, four fifths
/// of it on Hard, held to 0 to 100
pub fn skill(value: i32, difficulty: Difficulty) -> i32 {
    match difficulty {
        Difficulty::Easy => value + (100 - value) * 2 / 10,
        Difficulty::Medium => value,
        Difficulty::Hard => value * 8 / 10,
    }
    .clamp(0, 100)
}

/// The motion a hostage startles with: by sixths standing, by thirds kneeling, one in any other posture
pub fn startle_motion(stance: Option<Stance>, u: f32) -> &'static str {
    match stance {
        Some(Stance::Kneel) => ["hrk_3", "hrk_4", "hrk_5"][usize::from(u >= 0.33) + usize::from(u >= 0.66)],
        None | Some(Stance::Stand) => {
            let sixth = [0.166, 0.333, 0.499, 0.666, 0.833].iter().filter(|&&t| u >= t).count();
            ["hrc_3", "hrc_4", "hrc_5", "hru_2", "hru_1", "hru_4"][sixth]
        }
        _ => "rr_6",
    }
}

/// The cues (of `original_ai::HOSTAGE_CUES`) of its scream and startle lines, by a coin, and of its panic lines
pub fn scream_cue(coin: bool) -> usize {
    10 + usize::from(coin)
}

pub fn startle_cue(coin: bool) -> usize {
    8 + usize::from(coin)
}

pub fn panic_cue(u: f32) -> usize {
    12 + usize::from(u >= 0.33) + usize::from(u >= 0.67)
}

/// Whether a hostage is a captive: one that is no terrorist threat while an operative's team has it; a threat, until it
/// has panicked long enough (`panicked_long`), while a terrorist's team has it or its own plan holds it captive
pub fn captive(threat: bool, held_by_plan: bool, care: Care, panicked_long: bool) -> bool {
    if !threat {
        return matches!(care, Care::Following(_));
    }
    !panicked_long
        && match care {
            Care::Taken(_) => true,
            Care::Waiting | Care::Staying => held_by_plan,
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hostage_walks_the_terrorist_column_or_the_wounded_set() {
        assert_eq!([Gait::Run, Gait::Walk, Gait::Creep].map(|g| legs(g, 0, false)), ["rmu_wk3", "rmu_wk2", "rmu_wk1"]);
        assert_eq!([Gait::Run, Gait::Walk, Gait::Creep].map(|g| legs(g, 1, false)), ["rmu_wrn", "rmu_wwk2", "rmu_wwk1"]);
        assert_eq!([Gait::Run, Gait::Walk].map(|g| legs(g, 0, true)), ["rmc_rn", "rmc_fd"]);
        assert_eq!([Gait::Run, Gait::Walk].map(|g| legs(g, 1, true)), ["rmc_wrn", "rmc_fd"]);
    }

    #[test]
    fn a_hostage_gets_up_from_its_posture_with_that_postures_motion() {
        assert_eq!([Stance::Kneel, Stance::Squat, Stance::Sit].map(stand_up), [Some("hmt_knup"), Some("cr_up"), Some("tmt_snup")]);
        // The cower's own is never asked for: a cowering start squats
        assert_eq!([Stance::Stand, Stance::Lean, Stance::SitInChair, Stance::Slouch].map(stand_up), [None; 4]);
    }

    #[test]
    fn a_hostages_voice_is_by_its_files_sex_and_never_the_alternate() {
        assert_eq!((voice_letter(true), voice_letter(false)), ('f', 'm'));
    }

    #[test]
    fn a_hostage_speaks_again_two_seconds_after_its_line_ends() {
        let mut guard = LineGuard::default();
        assert!(guard.free());
        guard.said(1.127);
        assert!(!guard.free());
        guard.tick(3.0);
        assert!(!guard.free(), "3.0 of 3.127");
        guard.tick(0.2);
        assert!(guard.free());
    }

    #[test]
    fn every_hostage_motion_is_in_the_game() {
        if !std::path::Path::new("data/motion").exists() {
            return;
        }
        assert!(!MOTIONS.is_empty());
        for m in MOTIONS {
            assert!(crate::util::find_file(std::path::Path::new("data/motion"), m, "dam").is_some(), "no motion {m}");
        }
    }
}
