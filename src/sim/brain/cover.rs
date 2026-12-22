//! Cover: when an elite operative goes to cover from the terrorists he knows of, and which place
//! he takes. Each rule takes a plain situation; the squad's elite glue fills it from the game.
//!
//! A threat counts as known while the operative's own memory keeps it: the original operative
//! remembers a threat this long after he last had word of it, and ours starts from that. Every
//! score and distance here is ours.

use super::fire::AT_ONCE;
use crate::sim::original_ai::MEMORY_OPERATIVE;

/// What a member's wish for cover is made from
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CoverSituation {
    /// Whether he fights a terrorist now
    pub engaged: bool,
    /// How far the one he fights is, units
    pub target_dist: f32,
    /// How many known threats see him as he stands or crouches now
    pub exposed_to: u8,
    /// From how many directions (eighths of the compass) known threats see him standing
    pub sectors: u8,
    /// Whether he is at the place of cover he went to
    pub in_cover: bool,
    /// Whether his gun is empty and he must reload where no one can shoot him
    pub must_reload: bool,
    /// Whether he knows of a threat (`threat_known`)
    pub threat_known: bool,
    /// Whether he is in a doorway's flow at the team's quickest speed, where no one stops
    pub blitz_flow: bool,
}

/// Ours: the score of going to cover when fighting a terrorist beyond `AT_ONCE` in his view. At
/// that range a fight is won from cover; nearer, a move costs more than it saves.
pub const ENGAGED_AT_RANGE: f32 = 0.8;

/// Ours: the score of going to cover when seen from two or more directions: no stance and no
/// facing answers both
pub const SEEN_ALL_ROUND: f32 = 0.85;

/// Ours: the score of going to cover to reload with a threat known
pub const COVER_TO_RELOAD: f32 = 0.7;

/// Ours: the score of staying at a place of cover while a threat is known, so that a member
/// hidden there does not walk out as soon as the threat no longer sees him
pub const STAY: f32 = 0.6;

/// Ours: how much a member with no nerve at all raises a wish for cover, so that the less nerve he
/// has, the sooner he goes
pub const NERVE_TERM: f32 = 0.1;

/// Ours: a wish for cover above this asks for a place
pub const WANTS: f32 = 0.5;

/// Ours: the farthest walk to a place of cover, units: about two seconds at a run, and the scan's
/// reach for cover near a member
pub const COVER_WALK: f32 = 600.0;

/// Ours: a place more than this above or below the member's feet is on another floor, units
pub const OTHER_FLOOR: f32 = 150.0;

/// Ours: a place no straight walk reaches counts its walk as this many times its distance
pub const DETOUR: f32 = 1.6;

/// Whether a threat last heard of `age` seconds ago is known: within the operative's memory
pub fn threat_known(age: f32) -> bool {
    age <= MEMORY_OPERATIVE
}

/// How much a member wants to be in cover, from 0 (not at all) to 1, for a member of `nerve`
/// (0 to 1):
/// - nothing in a Blitz doorway flow;
/// - nothing while fighting inside `AT_ONCE` with a loaded gun: he fights on;
/// - `SEEN_ALL_ROUND` when seen from two directions or more;
/// - `ENGAGED_AT_RANGE` when fighting at range and seen (or already in cover);
/// - `COVER_TO_RELOAD` when he must reload with a threat known;
/// - `STAY` when in cover with a threat known.
///
/// Each score other than nothing is raised by `NERVE_TERM` times the nerve he lacks.
pub fn cover_score(s: &CoverSituation, nerve: f32) -> f32 {
    if s.blitz_flow {
        return 0.0;
    }
    let base = if s.engaged && s.target_dist < AT_ONCE && !s.must_reload {
        0.0
    } else if s.sectors >= 2 {
        SEEN_ALL_ROUND
    } else if s.engaged && (s.exposed_to >= 1 || s.in_cover) {
        ENGAGED_AT_RANGE
    } else if s.must_reload && s.threat_known {
        COVER_TO_RELOAD
    } else if s.in_cover && s.threat_known {
        STAY
    } else {
        0.0
    };
    if base > 0.0 { base + NERVE_TERM * (1.0 - nerve.clamp(0.0, 1.0)) } else { 0.0 }
}

/// A place of cover the member could go to
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CoverCandidate {
    /// The cover map's point
    pub point: u32,
    /// How far he walks to it: the distance across the floor, times `DETOUR` when no straight
    /// walk reaches it
    pub walk: f32,
    /// How far above (or below) his feet it is
    pub dy: f32,
    /// Whether no threat sees his eye there crouched, and standing
    pub hidden_crouched: bool,
    pub hidden_standing: bool,
    /// Whether it is a place beside a doorway, where a team stacks
    pub doorway_place: bool,
    /// Whether it is in a doorway's funnel
    pub in_funnel: bool,
    /// Whether the walk to it crosses a teammate's line of fire
    pub crosses_lane: bool,
}

/// How good a place is for a member who fights (`peek`) or not: 0 the best. Fighting, a place he
/// hides at crouched and fires from standing is best, then one that hides him all ways; not
/// fighting, the one that hides him all ways first. A place that hides him only standing, or not
/// at all, comes last.
fn rank(c: &CoverCandidate, peek: bool) -> u8 {
    let peek_cover = c.hidden_crouched && !c.hidden_standing;
    let full = c.hidden_crouched && c.hidden_standing;
    match (peek, peek_cover, full) {
        (true, true, _) => 0,
        (true, _, true) => 1,
        (false, _, true) => 0,
        (false, true, _) => 1,
        _ => 2,
    }
}

/// The place a member takes, as an index into `c`: never a doorway place, a funnel, a walk across
/// a line of fire, another floor or a walk beyond `COVER_WALK`; of the rest the best by `rank`,
/// then the shortest walk, then the first. None when none is left, or when none hides him at all.
pub fn pick_cover(c: &[CoverCandidate], peek: bool) -> Option<usize> {
    c.iter()
        .enumerate()
        .filter(|(_, c)| !c.doorway_place && !c.in_funnel && !c.crosses_lane && c.dy.abs() <= OTHER_FLOOR && c.walk <= COVER_WALK)
        .filter(|(_, c)| c.hidden_crouched || c.hidden_standing)
        .min_by(|(i, a), (j, b)| rank(a, peek).cmp(&rank(b, peek)).then(a.walk.total_cmp(&b.walk)).then(i.cmp(j)))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_at_range() -> CoverSituation {
        CoverSituation { engaged: true, target_dist: 1500.0, exposed_to: 1, sectors: 1, threat_known: true, ..CoverSituation::default() }
    }

    fn place(point: u32, walk: f32) -> CoverCandidate {
        CoverCandidate { point, walk, hidden_crouched: true, hidden_standing: true, ..CoverCandidate::default() }
    }

    #[test]
    fn engaged_at_range_in_the_open_wants_cover() {
        let s = open_at_range();
        assert!(cover_score(&s, 1.0) > WANTS);
        assert_eq!(cover_score(&s, 1.0), ENGAGED_AT_RANGE);
        // Less nerve wants it more
        assert!(cover_score(&s, 0.0) > cover_score(&s, 1.0));
        assert!((cover_score(&s, 0.0) - (ENGAGED_AT_RANGE + NERVE_TERM)).abs() < 1e-6);
        // Seen from two directions is worse still
        assert!(cover_score(&CoverSituation { sectors: 2, exposed_to: 2, ..s }, 1.0) > cover_score(&s, 1.0));
        // Never in a Blitz flow
        assert_eq!(cover_score(&CoverSituation { blitz_flow: true, ..s }, 0.0), 0.0);
        // Not fighting, not seen, nothing to reload: no wish for cover
        assert_eq!(cover_score(&CoverSituation::default(), 0.0), 0.0);
    }

    #[test]
    fn inside_700_it_fights_on() {
        let s = CoverSituation { target_dist: AT_ONCE - 1.0, ..open_at_range() };
        assert_eq!(cover_score(&s, 0.0), 0.0);
        // Even seen from all round
        assert_eq!(cover_score(&CoverSituation { sectors: 3, ..s }, 0.0), 0.0);
        // But an empty gun still goes to cover to reload
        assert!(cover_score(&CoverSituation { must_reload: true, ..s }, 1.0) > WANTS);
    }

    #[test]
    fn a_doorway_place_is_never_picked() {
        let c = [CoverCandidate { doorway_place: true, ..place(0, 50.0) }, place(1, 400.0)];
        assert_eq!(pick_cover(&c, false), Some(1));
        let funnel = [CoverCandidate { in_funnel: true, ..place(0, 50.0) }];
        assert_eq!(pick_cover(&funnel, true), None);
        let lane = [CoverCandidate { crosses_lane: true, ..place(0, 50.0) }, place(1, 60.0)];
        assert_eq!(pick_cover(&lane, false), Some(1));
    }

    #[test]
    fn cover_on_another_floor_is_never_picked() {
        let c = [CoverCandidate { dy: OTHER_FLOOR + 1.0, ..place(0, 50.0) }, CoverCandidate { dy: -(OTHER_FLOOR + 1.0), ..place(1, 50.0) }, CoverCandidate { dy: 40.0, ..place(2, 300.0) }];
        assert_eq!(pick_cover(&c, false), Some(2));
        // Nor one beyond the walk
        assert_eq!(pick_cover(&[place(0, COVER_WALK + 1.0)], false), None);
        // Nor one that hides nothing
        assert_eq!(pick_cover(&[CoverCandidate { hidden_crouched: false, hidden_standing: false, ..place(0, 50.0) }], true), None);
    }

    #[test]
    fn engaged_it_prefers_peek_cover() {
        let full = place(0, 100.0);
        let peek = CoverCandidate { hidden_standing: false, ..place(1, 300.0) };
        let c = [full, peek];
        assert_eq!(pick_cover(&c, true), Some(1), "fighting, the place he can fire from standing");
        assert_eq!(pick_cover(&c, false), Some(0), "not fighting, the place that hides him all ways");
        // Of two alike, the shorter walk, then the first
        assert_eq!(pick_cover(&[place(0, 200.0), place(1, 100.0)], false), Some(1));
        assert_eq!(pick_cover(&[place(0, 100.0), place(1, 100.0)], false), Some(0));
    }

    #[test]
    fn a_threat_older_than_the_operatives_memory_is_not_known() {
        assert!(threat_known(0.0));
        assert!(threat_known(MEMORY_OPERATIVE));
        assert!(!threat_known(MEMORY_OPERATIVE + 0.01));
        // A known threat keeps a member in his cover; a forgotten one lets him go
        let s = CoverSituation { in_cover: true, threat_known: threat_known(10.0), ..CoverSituation::default() };
        assert_eq!(cover_score(&s, 1.0), STAY);
        assert_eq!(cover_score(&CoverSituation { threat_known: threat_known(16.0), ..s }, 1.0), 0.0);
    }
}
