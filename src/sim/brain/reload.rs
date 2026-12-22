//! Reloading: when an elite operative reloads, takes out his other gun, or waits. It starts from
//! the original operative's rule: out of a fight he reloads a magazine below 15% of full (a
//! shotgun's below full) when he has a spare; in a fight only an empty gun is reloaded, from
//! cover; and with the primary empty and no spare he takes out his secondary.
//!
//! Ours, on top:
//! - empty in a fight with the other gun loaded, he takes it out rather than reload under fire;
//! - once the fight has cooled, he tops up each gun under half full (a shotgun by its shells
//!   against its tube), the one in the hand first, then goes back to the primary;
//! - no two of a team reload at once: one reloads while the others cover him.

use crate::sim::original_ai::wants_reload;

/// One gun a member carries, as it stands
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GunState {
    /// Rounds in its magazine, and a full magazine's (from the weapon's file)
    pub rounds: u32,
    pub magazine: u32,
    /// Whether rounds are left to reload it from
    pub spare: bool,
    /// Whether it loads as a shotgun does, a shell at a time
    pub shotgun: bool,
}

impl GunState {
    /// Under half full: what a cooled fight tops up (a shotgun counts its shells against its tube
    /// the same)
    fn low(&self) -> bool {
        self.rounds * 2 < self.magazine
    }

    fn loaded(&self) -> bool {
        self.rounds > 0
    }
}

/// What a member's reload is decided from
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReloadSituation {
    /// The gun in his hand
    pub hand: GunState,
    /// The other gun he carries, if any
    pub other: Option<GunState>,
    /// Whether the gun in the hand is his primary
    pub hand_is_primary: bool,
    /// Whether he fights a terrorist now
    pub engaged: bool,
    /// Whether the fight is still on: a teammate fights, or a threat is known
    pub fight_on: bool,
    /// Whether a known threat sees him where he stands
    pub exposed: bool,
    /// Whether he is at a place of cover
    pub in_cover: bool,
    /// Whether a teammate reloads now
    pub mate_reloading: bool,
}

/// What a member does about his gun's rounds
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReloadChoice {
    /// Press reload
    Now,
    /// Go to cover, then reload
    CoverFirst,
    /// Take out the secondary
    Sidearm,
    /// Take out the primary again
    Primary,
    /// Nothing yet
    NotYet,
}

/// The key that takes out the other gun: the secondary when the primary is in the hand
fn other_gun(s: &ReloadSituation) -> ReloadChoice {
    if s.hand_is_primary { ReloadChoice::Sidearm } else { ReloadChoice::Primary }
}

/// A reload now, unless a teammate is reloading (ours: then he waits his turn)
fn turn(s: &ReloadSituation) -> ReloadChoice {
    if s.mate_reloading { ReloadChoice::NotYet } else { ReloadChoice::Now }
}

/// What member `s` does about his rounds:
/// - in a fight, nothing until the gun is empty; empty, the other gun if it is loaded (ours),
///   else the original's reload from cover: to cover first when he is seen and not in cover;
/// - out of a fight while it is still on, the original's: a magazine below 15% (a shotgun's below
///   full) is reloaded, and an empty one with no spare gives way to the other gun if it is loaded;
/// - once the fight has cooled (ours): the gun in the hand topped up if it is under half full,
///   then the other the same, then the primary taken out again.
///
/// A reload waits while a teammate reloads (ours), and so does a change of guns made only to top
/// one up; a change to a loaded gun in a fight never waits.
pub fn reload(s: &ReloadSituation) -> ReloadChoice {
    let other = s.other;
    let other_loaded = other.is_some_and(|o| o.loaded());
    if s.engaged {
        if s.hand.loaded() {
            return ReloadChoice::NotYet;
        }
        if other_loaded {
            return other_gun(s);
        }
        if !s.hand.spare {
            // Nothing to load this one from: the other, empty too, is reloaded once it is out
            return if other.is_some_and(|o| o.spare) { other_gun(s) } else { ReloadChoice::NotYet };
        }
        if s.exposed && !s.in_cover {
            return ReloadChoice::CoverFirst;
        }
        return turn(s);
    }
    if s.fight_on {
        if !s.hand.loaded() && !s.hand.spare && other_loaded {
            return other_gun(s);
        }
        if s.hand.spare && wants_reload(s.hand.rounds, s.hand.magazine, s.hand.shotgun) {
            return turn(s);
        }
        return ReloadChoice::NotYet;
    }
    if s.hand.low() && s.hand.spare {
        return turn(s);
    }
    if other.is_some_and(|o| o.low() && o.spare) {
        return if s.mate_reloading { ReloadChoice::NotYet } else { other_gun(s) };
    }
    if !s.hand_is_primary && other_loaded {
        return ReloadChoice::Primary;
    }
    ReloadChoice::NotYet
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gun(rounds: u32, magazine: u32, spare: bool) -> GunState {
        GunState { rounds, magazine, spare, shotgun: false }
    }

    /// A rifle of 30 in the hand with `rounds`, a pistol of 12 full beside it
    fn armed(rounds: u32) -> ReloadSituation {
        ReloadSituation { hand: gun(rounds, 30, true), other: Some(gun(12, 12, true)), hand_is_primary: true, ..ReloadSituation::default() }
    }

    #[test]
    fn the_reload_rules_each() {
        use ReloadChoice::*;
        // 1. Out of a fight while it is on: below 15% of the magazine with a spare, reload; not above
        let lull = |rounds| ReloadSituation { fight_on: true, ..armed(rounds) };
        assert_eq!(reload(&lull(4)), Now, "4 of 30 is below 15%");
        assert_eq!(reload(&lull(5)), NotYet, "5 of 30 is not");
        assert_eq!(reload(&ReloadSituation { hand: gun(0, 30, false), other: None, ..lull(0) }), NotYet, "no spare");
        // A shotgun below full
        let shotgun = GunState { rounds: 7, magazine: 8, spare: true, shotgun: true };
        assert_eq!(reload(&ReloadSituation { hand: shotgun, ..lull(0) }), Now);

        // 2. In a fight only an empty gun is reloaded, from cover: to cover first when seen
        let fight = |rounds| ReloadSituation { engaged: true, fight_on: true, other: None, ..armed(rounds) };
        assert_eq!(reload(&fight(1)), NotYet, "one round left fights on");
        assert_eq!(reload(&ReloadSituation { exposed: true, ..fight(0) }), CoverFirst);
        assert_eq!(reload(&ReloadSituation { exposed: true, in_cover: true, ..fight(0) }), Now);
        assert_eq!(reload(&fight(0)), Now, "unseen, he reloads where he is");

        // 3. The primary empty with no spare: the secondary
        let dry = ReloadSituation { hand: gun(0, 30, false), ..lull(0) };
        assert_eq!(reload(&dry), Sidearm);
        assert_eq!(reload(&ReloadSituation { engaged: true, ..dry }), Sidearm);

        // 4. Ours: empty in a fight with the sidearm loaded, the sidearm, never a reload under fire
        let empty = ReloadSituation { engaged: true, fight_on: true, exposed: true, ..armed(0) };
        assert_eq!(reload(&empty), Sidearm);
        assert_eq!(reload(&ReloadSituation { in_cover: true, exposed: false, ..empty }), Sidearm, "even in cover");
        //    and the sidearm empty in turn with the primary empty too: the original's reload from cover
        let both = ReloadSituation { hand: gun(0, 12, true), other: Some(gun(0, 30, true)), hand_is_primary: false, ..empty };
        assert_eq!(reload(&both), CoverFirst);

        // 5. Ours: once the fight has cooled, both guns under half full are topped up, the one in
        //    the hand first, and the primary goes back in the hand
        let cool = |hand: GunState, other: GunState, primary: bool| ReloadSituation { hand, other: Some(other), hand_is_primary: primary, ..ReloadSituation::default() };
        assert_eq!(reload(&cool(gun(14, 30, true), gun(3, 12, true), true)), Now, "the primary first");
        assert_eq!(reload(&cool(gun(30, 30, true), gun(3, 12, true), true)), Sidearm, "then out with the sidearm");
        assert_eq!(reload(&cool(gun(3, 12, true), gun(30, 30, true), false)), Now, "and it is reloaded");
        assert_eq!(reload(&cool(gun(12, 12, true), gun(30, 30, true), false)), Primary, "then the primary again");
        assert_eq!(reload(&cool(gun(30, 30, true), gun(12, 12, true), true)), NotYet, "all full");
        assert_eq!(reload(&cool(gun(20, 30, false), gun(12, 12, false), true)), NotYet, "nothing to load from");

        // 6. Ours: no two reload at once; the other waits his turn, but a change to a loaded gun
        //    in a fight never waits
        let mate = |s: ReloadSituation| ReloadSituation { mate_reloading: true, ..s };
        assert_eq!(reload(&mate(lull(2))), NotYet);
        assert_eq!(reload(&mate(fight(0))), NotYet);
        assert_eq!(reload(&mate(cool(gun(14, 30, true), gun(12, 12, true), true))), NotYet);
        assert_eq!(reload(&mate(cool(gun(30, 30, true), gun(3, 12, true), true))), NotYet, "nor a change made to top up");
        assert_eq!(reload(&mate(empty)), Sidearm);
    }

    #[test]
    fn once_cooled_only_a_gun_under_half_full_is_topped_up() {
        use ReloadChoice::*;
        let cool = |hand: GunState, other: GunState, primary: bool| ReloadSituation { hand, other: Some(other), hand_is_primary: primary, ..ReloadSituation::default() };
        let full_pistol = gun(12, 12, true);
        // The gun in the hand: half full or more is left; under half is topped up
        assert_eq!(reload(&cool(gun(29, 30, true), full_pistol, true)), NotYet, "one round fired");
        assert_eq!(reload(&cool(gun(15, 30, true), full_pistol, true)), NotYet, "half full");
        assert_eq!(reload(&cool(gun(14, 30, true), full_pistol, true)), Now, "under half");
        // The other gun the same
        let full_rifle = gun(30, 30, true);
        assert_eq!(reload(&cool(full_rifle, gun(6, 12, true), true)), NotYet, "the pistol half full");
        assert_eq!(reload(&cool(full_rifle, gun(5, 12, true), true)), Sidearm, "the pistol under half");
        // A shotgun by its shells against its tube
        let shotgun = |shells| GunState { rounds: shells, magazine: 8, spare: true, shotgun: true };
        assert_eq!(reload(&cool(shotgun(7), full_pistol, true)), NotYet, "one shell fired");
        assert_eq!(reload(&cool(shotgun(4), full_pistol, true)), NotYet, "half its tube");
        assert_eq!(reload(&cool(shotgun(3), full_pistol, true)), Now, "under half its tube");
        // With the pistol in the hand and both guns at least half full, the primary goes back
        assert_eq!(reload(&cool(gun(6, 12, true), gun(15, 30, true), false)), Primary);
    }
}
