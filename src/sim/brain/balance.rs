//! par+: elite_balance
//! How hard the terrorists are by difficulty, under the elite team: the one table, and the one place that asks which difficulty
//! is played. Each row is a set of numbers for the terrorists against every man alike; a game keeps the row it started with.

use crate::grenade::UNITS_PER_METER;
use crate::mission::Difficulty;

/// The terrorists' numbers on one difficulty
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Balance {
    /// Seconds a newly seen man at the far end of a terrorist's sight takes to notice; nearer he takes that much less
    pub notice: f32,
    /// Seconds added to a terrorist's pause before he fires on a new target
    pub reaction: f32,
    /// How many times wider the first shot at a new target spreads
    pub spread: f32,
    /// A man no further off than this, map units, is noticed at once
    pub near: f32,
    /// Seconds from the first shot over which the wider spread falls back
    pub settle: f32,
}

/// The setting's values: none, the easiest difficulty's row only, every difficulty's row
pub const SETTINGS: [&str; 3] = ["off", "recruit", "all"];

/// The row a game at `difficulty` has under the setting at `setting`
pub fn for_setting(setting: &str, difficulty: Difficulty) -> Option<Balance> {
    // par+: elite_balance, the owner's choice: the table on the easiest difficulty alone unless he asks for all
    (setting == "all" || (setting == "recruit" && difficulty == Difficulty::Easy)).then(|| row(difficulty))
}

/// The difficulty's row
pub fn row(difficulty: Difficulty) -> Balance {
    // par+: elite_balance, the owner's table: time to notice, extra reaction, first-shot spread
    let (notice, reaction, spread) = match difficulty {
        Difficulty::Easy => (0.6, 0.3, 1.5),
        Difficulty::Medium => (0.3, 0.0, 1.25),
        Difficulty::Hard => (0.0, 0.0, 1.0),
    };
    // par+: elite_balance, the owner's table: no notice time within 10 m, the spread back over 1 s
    Balance { notice, reaction, spread, near: 10.0 * UNITS_PER_METER, settle: 1.0 }
}

impl Balance {
    /// Seconds before a man `dist` off, seen by one who sees him out to `reach`, is noticed
    pub fn notice_after(&self, dist: f32, reach: f32) -> f32 {
        if dist <= self.near { 0.0 } else { self.notice * dist / reach.max(dist) }
    }

    /// How many times wider a shot spreads, `since` seconds after the first one at this target
    pub fn spread_at(&self, since: f32) -> f32 {
        let left = 1.0 - (since / self.settle).clamp(0.0, 1.0);
        1.0 + (self.spread - 1.0) * left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_difficulty_has_its_row_of_the_table() {
        let numbers = |d| {
            let r = row(d);
            (r.notice, r.reaction, r.spread, r.near, r.settle)
        };
        assert_eq!(numbers(Difficulty::Easy), (0.6, 0.3, 1.5, 1000.0, 1.0));
        assert_eq!(numbers(Difficulty::Medium), (0.3, 0.0, 1.25, 1000.0, 1.0));
        assert_eq!(numbers(Difficulty::Hard), (0.0, 0.0, 1.0, 1000.0, 1.0));
    }

    #[test]
    fn the_notice_time_grows_with_the_distance_over_the_reach_and_is_none_within_ten_metres() {
        let r = row(Difficulty::Easy);
        assert_eq!(r.notice_after(1000.0, 4000.0), 0.0);
        assert_eq!(r.notice_after(2000.0, 4000.0), 0.3);
        assert_eq!(r.notice_after(4000.0, 4000.0), 0.6);
    }

    #[test]
    fn the_wider_spread_falls_back_over_a_second() {
        let r = row(Difficulty::Easy);
        assert_eq!((r.spread_at(0.0), r.spread_at(0.5), r.spread_at(1.0), r.spread_at(7.0)), (1.5, 1.25, 1.0, 1.0));
        assert_eq!(row(Difficulty::Hard).spread_at(0.0), 1.0);
    }
}
