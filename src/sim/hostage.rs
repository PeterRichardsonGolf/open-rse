//! The motions a hostage plays: its legs when it walks, the way it gets up from its posture, and
//! the rules of its voice. A hostage's uniform has it play the terrorists' legs and its own rests
//! (see `idle`); it holds no gun, so it plays no carry pose over a walk, whose own arms go with
//! its legs.

use crate::mission::Stance;
use crate::sim::characters::Gait;

/// Every motion the hostage's walk, its arms and its getting up play, to load
pub const MOTIONS: [&str; 12] = [
    "rmu_wk3", "rmu_wk2", "rmu_wk1", "rmu_wrn", "rmu_wwk2", "rmu_wwk1",
    "rmr_up", "rmr_cr", "rmr_s1",
    "hmt_knup", "cr_up", "tmt_snup",
];

/// The motion a standing hostage's legs play walking at `gait`: the terrorists' column, the
/// wounded set once a leg has been hit (`leg_wounds`)
pub fn legs(gait: Gait, leg_wounds: u8) -> &'static str {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hostage_walks_the_terrorist_column_or_the_wounded_set() {
        assert_eq!([Gait::Run, Gait::Walk, Gait::Creep].map(|g| legs(g, 0)), ["rmu_wk3", "rmu_wk2", "rmu_wk1"]);
        assert_eq!([Gait::Run, Gait::Walk, Gait::Creep].map(|g| legs(g, 1)), ["rmu_wrn", "rmu_wwk2", "rmu_wwk1"]);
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
