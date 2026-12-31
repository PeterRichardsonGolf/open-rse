//! When an elite operative fires and how: fire when a shot can hit (not when the spread is
//! tight at any range), fast single shots in a drill of two to the chest and one to the head, and a
//! burst or full auto only where the moment calls for it.

use crate::weapon::{Mode, Modes};

/// Ours: inside this range (units) he fires on sight whatever the spread: at this distance a
/// spread that is wide still lands on a man's width, and waiting for it to close costs more than
/// the shot misses.
pub const AT_ONCE: f32 = 700.0;

/// Ours: the least chance a shot has to hit for him to take it, for a man of no nerve; each point
/// of nerve (0 to 1) takes 0.3 off, so a steady man takes a poorer shot than a rattled one.
/// 0.6 at no nerve and 0.3 at full nerve: a shot is worth its round at one in three for a
/// shooter who will have more tries, and a rattled one wants better.
pub const MIN_CHANCE_BASE: f32 = 0.6;
pub const MIN_CHANCE_NERVE: f32 = 0.3;

/// Ours: the time between the two chest shots of the drill, seconds: about as fast as a trained
/// hand pulls a single-shot trigger twice and keeps the sights on, eight shots a second.
pub const CHEST_GAP: f32 = 0.12;
/// Ours: the time from the second chest shot to the head shot, seconds: the beat it takes to lift
/// the sights to the head and let them settle.
pub const HEAD_GAP: f32 = 0.20;
/// Ours: the pause before a fresh drill on a target still up after the head shot, seconds: he
/// reads what the target does before he starts again.
pub const DRILL_PAUSE: f32 = 0.45;
/// Ours: how long (seconds) after his last shot a drill under way is given up, and the next shot
/// begins a fresh one: a target lost behind cover for longer than this is a new fight.
pub const DRILL_STALE: f32 = 1.5;
/// Ours: the furthest a head is aimed at (units): past it the head is too small a mark for the
/// spread the chance rule lets through, so the drill stays on the chest.
pub const HEAD_RANGE: f32 = 1500.0;
/// Ours: how much each wait in the drill varies with the draw, so no two operatives fire in step:
/// from 0.75 to 1.25 times the wait.
const JITTER_LOW: f32 = 0.75;
const JITTER_SPAN: f32 = 0.5;

/// Ours: a threat nearer than this (units) that he did not have in view a moment before is a
/// close surprise, as a man coming out of a doorway or round a corner: there is no time to place
/// shots, so he fires a burst. 6 m, the width of a room.
pub const SURPRISE_CLOSE: f32 = 600.0;
/// Ours: how long (seconds) a threat counts as in view after he was last seen: the moment before
/// that a surprise is measured against.
pub const SURPRISE_WINDOW: f32 = 1.0;
/// Ours: two threats within this many degrees of each other, both within `PAIR_RANGE`, are close
/// together in one arc: one burst can cover both.
pub const PAIR_ARC: f32 = 25.0;
pub const PAIR_RANGE: f32 = 1200.0;

/// What a member knows of the shot he may take
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireSituation {
    /// How far the target is
    pub dist: f32,
    /// How wide his shots now spread at the target (the gun's spread now times the distance)
    pub across: f32,
    /// How wide they would spread were he standing still and settled
    pub still_across: f32,
    /// Half the width of the mark: how far off the aim a shot still hits
    pub half_width: f32,
    /// Whether a bullet reaches the target
    pub clear: bool,
    /// A friend stands near the shot's line (a hostage counts as a friend does)
    pub friend_in_line: bool,
    pub hostage_in_line: bool,
    /// He has the target in his own sight (hearsay never fires)
    pub firsthand: bool,
    /// The rules of engagement tell him to hold fire
    pub roe_holds: bool,
    /// He was hit, or a terrorist aims at him: this overrides the rules of engagement
    pub self_defence: bool,
    /// His legs would carry him this tick
    pub moving: bool,
}

/// What he does with the shot
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FireChoice {
    Fire,
    Hold,
    /// Stop where he is: standing still the shot would be a good one
    StopAndFire,
}

/// The chance a shot that spreads `across` wide at the target hits a mark `half_width` each side
/// of the aim: `min(1, 2 * half_width / across)`
pub fn hit_chance(across: f32, half_width: f32) -> f32 {
    (2.0 * half_width / across).min(1.0)
}

/// The least chance he takes a shot at, by his nerve (0 to 1): 0.6 - 0.3 nerve
pub fn min_chance(nerve: f32) -> f32 {
    MIN_CHANCE_BASE - MIN_CHANCE_NERVE * nerve
}

/// Whether he fires: not when the target is out of reach, a friend or hostage is in the line, or
/// he has not seen it himself; not under the rules of engagement unless in self-defence; inside
/// `AT_ONCE` at once; else when the shot has the chance he asks, or would have it standing still
/// (then he stops first).
pub fn fire(s: &FireSituation, nerve: f32) -> FireChoice {
    if !s.clear || s.friend_in_line || s.hostage_in_line || !s.firsthand {
        return FireChoice::Hold;
    }
    if s.roe_holds && !s.self_defence {
        return FireChoice::Hold;
    }
    let need = min_chance(nerve);
    if s.dist < AT_ONCE || hit_chance(s.across, s.half_width) >= need {
        return FireChoice::Fire;
    }
    if s.moving && hit_chance(s.still_across, s.half_width) >= need {
        return FireChoice::StopAndFire;
    }
    FireChoice::Hold
}

/// Whether a man who fires on the move slows from his run to a walk for this shot: standing he would take it, and with the
/// spread across at the target a run leaves him (`run_across`) he would not
pub fn slows_for_shot(s: &FireSituation, run_across: f32, nerve: f32) -> bool {
    fire(&FireSituation { across: run_across, moving: true, ..*s }, nerve) == FireChoice::StopAndFire
}

/// Where a shot of the drill goes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AimAt {
    Chest,
    Head,
}

/// What the drill's next shot is
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternShot {
    pub aim: AimAt,
    /// Seconds to wait after the shot before this one
    pub wait: f32,
}

/// What the drill needs to know
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternSituation {
    /// Shots he has fired in this drill: 0 to 3, where 3 means the drill is done
    pub shots_so_far: u8,
    /// The target is still standing
    pub target_up: bool,
    pub dist: f32,
    /// A bullet reaches the target's head
    pub clear: bool,
}

/// The next shot of the drill: two to the chest, then one to the head if the target is still up
/// (and the head is in reach), then a pause and the drill again. `rng` in [0, 1) varies each wait.
/// It applies only to a shot `fire` lets go: a target behind cover or beyond the chance to hit is
/// held by that rule first.
pub fn fire_pattern(s: &PatternSituation, rng: f32) -> PatternShot {
    let jitter = JITTER_LOW + JITTER_SPAN * rng.clamp(0.0, 1.0);
    match s.shots_so_far {
        0 => PatternShot { aim: AimAt::Chest, wait: 0.0 },
        1 => PatternShot { aim: AimAt::Chest, wait: CHEST_GAP * jitter },
        2 if s.target_up && s.clear && s.dist <= HEAD_RANGE => PatternShot { aim: AimAt::Head, wait: HEAD_GAP * jitter },
        2 => PatternShot { aim: AimAt::Chest, wait: CHEST_GAP * jitter },
        _ => PatternShot { aim: AimAt::Chest, wait: DRILL_PAUSE * jitter },
    }
}

/// What the choice of fire mode needs to know
#[derive(Clone, Debug, PartialEq)]
pub struct ModeSituation {
    pub threat_dist: f32,
    /// The threat was in his view within `SURPRISE_WINDOW`
    pub seen_before: bool,
    pub threats_close_in_one_arc: bool,
    /// His role is to suppress
    pub suppressing: bool,
    /// A teammate is crossing an opening the threat covers
    pub mate_crossing: bool,
    pub firsthand: bool,
    pub friend_or_hostage_near_line: bool,
    /// The room may hold hostages
    pub hostages_possible: bool,
    /// The gun's own modes
    pub modes: Modes,
}

/// The mode he fires in: auto to suppress or to cover a teammate's crossing, and only on what he
/// sees himself with no friend or hostage near the line and no hostages possible; a burst for a
/// close surprise or two threats close together in one arc; single (with the drill) otherwise.
/// Limited by the gun's own modes: the nearest it has when it lacks the pick.
pub fn fire_mode_for(s: &ModeSituation) -> Mode {
    let want = if (s.suppressing || s.mate_crossing) && s.firsthand && !s.friend_or_hostage_near_line && !s.hostages_possible {
        Mode::Auto
    } else if (s.threat_dist < SURPRISE_CLOSE && !s.seen_before) || s.threats_close_in_one_arc {
        Mode::Burst
    } else {
        Mode::Single
    };
    let has = |m: Mode| match m {
        Mode::Single => s.modes.single,
        Mode::Burst => s.modes.burst,
        Mode::Auto => s.modes.auto,
        Mode::Safety => false,
    };
    let order: [Mode; 3] = match want {
        Mode::Single | Mode::Safety => [Mode::Single, Mode::Burst, Mode::Auto],
        Mode::Burst => [Mode::Burst, Mode::Single, Mode::Auto],
        Mode::Auto => [Mode::Auto, Mode::Burst, Mode::Single],
    };
    order.into_iter().find(|&m| has(m)).unwrap_or(want)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot() -> FireSituation {
        FireSituation {
            dist: 1000.0, across: 10.0, still_across: 10.0, half_width: 25.0, clear: true, friend_in_line: false, hostage_in_line: false, firsthand: true,
            roe_holds: false, self_defence: false, moving: false,
        }
    }

    fn pattern(shots: u8, up: bool) -> PatternSituation {
        PatternSituation { shots_so_far: shots, target_up: up, dist: 800.0, clear: true }
    }

    fn all() -> Modes {
        Modes { safety: false, single: true, burst: true, auto: true }
    }

    fn calm() -> ModeSituation {
        ModeSituation {
            threat_dist: 1500.0, seen_before: true, threats_close_in_one_arc: false, suppressing: false, mate_crossing: false, firsthand: true,
            friend_or_hostage_near_line: false, hostages_possible: false, modes: all(),
        }
    }

    #[test]
    fn a_man_at_a_run_slows_only_for_a_shot_that_a_still_man_would_take_and_his_run_cannot() {
        let far = FireSituation { dist: 1000.0, across: 150.0, still_across: 12.0, ..shot() };
        assert!(slows_for_shot(&far, 150.0, 0.75));
        assert!(!slows_for_shot(&far, 20.0, 0.75), "the run's spread will do");
        assert!(!slows_for_shot(&FireSituation { dist: 600.0, ..far }, 150.0, 0.75), "near men are fired at on the run");
        assert!(!slows_for_shot(&FireSituation { still_across: 150.0, ..far }, 150.0, 0.75), "no shot either way");
        assert!(!slows_for_shot(&FireSituation { friend_in_line: true, ..far }, 150.0, 0.75));
    }

    #[test]
    fn fire_pattern_is_two_chest_then_a_head_if_the_target_is_up() {
        let aims: Vec<AimAt> = (0..3).map(|n| fire_pattern(&pattern(n, true), 0.5).aim).collect();
        assert_eq!(aims, [AimAt::Chest, AimAt::Chest, AimAt::Head]);
        // The first has no wait; the others are quick, the head a beat longer, then a pause
        let waits: Vec<f32> = (0..4).map(|n| fire_pattern(&pattern(n, true), 0.5).wait).collect();
        assert_eq!(waits[0], 0.0);
        assert!(waits[1] > 0.0 && waits[1] < 0.2, "{waits:?}");
        assert!(waits[2] > waits[1] && waits[3] > waits[2], "{waits:?}");
        // The drill starts again on the chest
        assert_eq!(fire_pattern(&pattern(3, true), 0.5).aim, AimAt::Chest);
        // The draw moves the waits, within a quarter either side
        let (quick, slow) = (fire_pattern(&pattern(1, true), 0.0).wait, fire_pattern(&pattern(1, true), 0.999).wait);
        assert!(quick < slow && (quick - 0.75 * CHEST_GAP).abs() < 1e-5 && (slow - 1.25 * CHEST_GAP).abs() < 0.001, "{quick} {slow}");
    }

    #[test]
    fn no_head_shot_when_the_target_is_down() {
        assert_eq!(fire_pattern(&pattern(2, false), 0.5).aim, AimAt::Chest);
        // Nor when the head is not in reach, or too far
        assert_eq!(fire_pattern(&PatternSituation { clear: false, ..pattern(2, true) }, 0.5).aim, AimAt::Chest);
        assert_eq!(fire_pattern(&PatternSituation { dist: HEAD_RANGE + 1.0, ..pattern(2, true) }, 0.5).aim, AimAt::Chest);
    }

    #[test]
    fn fire_mode_is_single_by_default() {
        assert_eq!(fire_mode_for(&calm()), Mode::Single);
    }

    #[test]
    fn a_close_surprise_gets_a_burst() {
        let s = ModeSituation { threat_dist: SURPRISE_CLOSE - 1.0, seen_before: false, ..calm() };
        assert_eq!(fire_mode_for(&s), Mode::Burst);
        // Close, but not new: single. New, but far: single
        assert_eq!(fire_mode_for(&ModeSituation { seen_before: true, ..s.clone() }), Mode::Single);
        assert_eq!(fire_mode_for(&ModeSituation { threat_dist: SURPRISE_CLOSE + 1.0, ..s }), Mode::Single);
    }

    #[test]
    fn two_threats_close_in_one_arc_get_a_burst() {
        assert_eq!(fire_mode_for(&ModeSituation { threats_close_in_one_arc: true, ..calm() }), Mode::Burst);
    }

    #[test]
    fn a_threat_seen_a_moment_before_is_no_surprise() {
        let s = ModeSituation { threat_dist: 200.0, seen_before: true, ..calm() };
        assert_eq!(fire_mode_for(&s), Mode::Single);
    }

    #[test]
    fn auto_to_suppress_or_cover_a_crossing_only_when_firsthand() {
        for s in [ModeSituation { suppressing: true, ..calm() }, ModeSituation { mate_crossing: true, ..calm() }] {
            assert_eq!(fire_mode_for(&s), Mode::Auto);
            assert_eq!(fire_mode_for(&ModeSituation { firsthand: false, ..s.clone() }), Mode::Single);
            // Auto beats a close surprise
            assert_eq!(fire_mode_for(&ModeSituation { threat_dist: 100.0, seen_before: false, ..s }), Mode::Auto);
        }
    }

    #[test]
    fn a_hostage_or_friend_near_the_line_vetoes_auto() {
        let s = ModeSituation { suppressing: true, friend_or_hostage_near_line: true, ..calm() };
        assert_eq!(fire_mode_for(&s), Mode::Single);
        // A close surprise still bursts
        assert_eq!(fire_mode_for(&ModeSituation { threat_dist: 100.0, seen_before: false, ..s }), Mode::Burst);
    }

    #[test]
    fn a_hostage_room_vetoes_auto() {
        let s = ModeSituation { mate_crossing: true, hostages_possible: true, ..calm() };
        assert_eq!(fire_mode_for(&s), Mode::Single);
    }

    #[test]
    fn the_guns_own_modes_limit_the_choice() {
        let auto_only = Modes { safety: false, single: false, burst: false, auto: true };
        let single_only = Modes { safety: false, single: true, burst: false, auto: false };
        let single_auto = Modes { safety: false, single: true, burst: false, auto: true };
        let burst_auto = Modes { safety: false, single: false, burst: true, auto: true };
        let surprise = ModeSituation { threat_dist: 100.0, seen_before: false, ..calm() };
        let suppress = ModeSituation { suppressing: true, ..calm() };
        // A gun with no single shot gives its nearest
        assert_eq!(fire_mode_for(&ModeSituation { modes: auto_only, ..calm() }), Mode::Auto);
        assert_eq!(fire_mode_for(&ModeSituation { modes: burst_auto, ..calm() }), Mode::Burst);
        // A burst wanted with none: single before auto
        assert_eq!(fire_mode_for(&ModeSituation { modes: single_auto, ..surprise.clone() }), Mode::Single);
        assert_eq!(fire_mode_for(&ModeSituation { modes: auto_only, ..surprise }), Mode::Auto);
        // Auto wanted of a single-shot gun
        assert_eq!(fire_mode_for(&ModeSituation { modes: single_only, ..suppress.clone() }), Mode::Single);
        assert_eq!(fire_mode_for(&ModeSituation { modes: burst_auto, ..suppress }), Mode::Auto);
    }

    #[test]
    fn a_settled_shot_at_3000_fires() {
        let s = FireSituation { dist: 3000.0, across: 10.0, still_across: 10.0, ..shot() };
        assert_eq!(fire(&s, 0.75), FireChoice::Fire);
    }

    #[test]
    fn just_after_a_stance_change_at_1000_it_holds_and_a_walker_stops_to_fire() {
        let s = FireSituation { dist: 1000.0, across: 150.0, still_across: 12.0, ..shot() };
        assert_eq!(fire(&s, 0.75), FireChoice::Hold);
        assert_eq!(fire(&FireSituation { moving: true, ..s }, 0.75), FireChoice::StopAndFire);
        // A walker whose still spread would not pass holds too
        assert_eq!(fire(&FireSituation { moving: true, still_across: 150.0, ..s }, 0.75), FireChoice::Hold);
    }

    #[test]
    fn inside_700_it_fires_at_once() {
        let s = FireSituation { dist: 699.0, across: 400.0, still_across: 400.0, ..shot() };
        assert_eq!(fire(&s, 1.0), FireChoice::Fire);
        assert_eq!(fire(&FireSituation { dist: 701.0, ..s }, 1.0), FireChoice::Hold);
        // The chance rule: a steady man takes a poorer shot than a rattled one
        let edge = FireSituation { dist: 2000.0, across: 150.0, still_across: 150.0, ..shot() };
        assert!((hit_chance(150.0, 25.0) - 1.0 / 3.0).abs() < 1e-6);
        assert_eq!((fire(&edge, 1.0), fire(&edge, 0.0)), (FireChoice::Fire, FireChoice::Hold));
        let wide = FireSituation { across: 200.0, still_across: 200.0, ..edge };
        assert_eq!((fire(&wide, 1.0), fire(&wide, 0.0)), (FireChoice::Hold, FireChoice::Hold));
        assert!((min_chance(0.75) - 0.375).abs() < 1e-6);
    }

    #[test]
    fn a_friend_or_hostage_in_line_holds() {
        assert_eq!(fire(&FireSituation { friend_in_line: true, ..shot() }, 0.75), FireChoice::Hold);
        assert_eq!(fire(&FireSituation { hostage_in_line: true, ..shot() }, 0.75), FireChoice::Hold);
        // Even close, even in self-defence
        assert_eq!(fire(&FireSituation { dist: 100.0, friend_in_line: true, self_defence: true, ..shot() }, 0.75), FireChoice::Hold);
        assert_eq!(fire(&FireSituation { clear: false, ..shot() }, 0.75), FireChoice::Hold);
    }

    #[test]
    fn hearsay_never_fires() {
        assert_eq!(fire(&FireSituation { firsthand: false, dist: 100.0, self_defence: true, ..shot() }, 0.75), FireChoice::Hold);
    }

    #[test]
    fn recon_holds_unless_in_self_defence() {
        let s = FireSituation { roe_holds: true, ..shot() };
        assert_eq!(fire(&s, 0.75), FireChoice::Hold);
        assert_eq!(fire(&FireSituation { self_defence: true, ..s }, 0.75), FireChoice::Fire);
    }
}
