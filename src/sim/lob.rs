//! Working out a throw: how hard, and at what angle, a grenade must leave a terrorist's hand to
//! go off near a place. The flight is `grenade::Grenade`'s, so the walls and the bounces are
//! the real ones; the choice of throw is ours (the original's executable gives no throw).

use crate::collision::CollisionWorld;
use crate::grenade::{self, Grenade};

type V3 = [f32; 3];

/// Pitches tried, degrees above level
const PITCHES: [f32; 15] = [5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 35.0, 40.0, 45.0, 50.0, 55.0, 60.0, 65.0, 70.0, 75.0];
/// The shares of the flight's own charge that are tried
const SOFTER: [f32; 5] = [1.0, 0.85, 0.7, 0.55, 0.4];
/// How far from where the hand is a throw starts, in front of it (a player's lob does the same)
const HAND_FORWARD: f32 = 28.0;

/// A throw: the unit direction the grenade leaves in, how hard (0..1, as a held throw), where
/// it starts and where it is when it goes off
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lob {
    pub from: V3,
    pub dir: V3,
    pub charge: f32,
    pub lands: V3,
    /// How far from the target it goes off
    pub miss: f32,
    /// The highest it flies
    pub apex: f32,
}

/// How far above its target a throw may go off: not on a ledge or a roof over it
pub const MAX_ABOVE: f32 = 150.0;

/// Where a grenade is when its fuse runs out, thrown as `lob` says, and the highest it flew
pub fn flight(world: &CollisionWorld, from: V3, dir: V3, charge: f32, fuse: f32) -> (V3, f32) {
    let mut g = Grenade::thrown(from, dir, charge, [0.0; 3]).with_fuse(fuse);
    let (mut steps, mut apex) = (0, from[1]);
    while !g.goes_off() && steps < 400 {
        g.update(1.0 / 60.0, world);
        apex = apex.max(g.pos[1]);
        steps += 1;
    }
    (g.pos, apex)
}

/// The throw from a hand at `hand` that goes off nearest `target`, among the pitches tried
/// each as hard as it takes to reach it flying clear. None when the target is straight above or
/// below the hand.
pub fn solve(world: &CollisionWorld, hand: V3, target: V3, fuse: f32) -> Option<Lob> {
    let (dx, dz) = (target[0] - hand[0], target[2] - hand[2]);
    let across = (dx * dx + dz * dz).sqrt();
    if across < 1.0 {
        return None;
    }
    let flat = [dx / across, dz / across];
    let mut best: Option<Lob> = None;
    // Under a ceiling a hand does not throw up through it (a gap there is not a way out)
    let ceiling = world.grenade_hit(hand, [0.0, 1.0, 0.0], 3000.0).map_or(f32::INFINITY, |h| hand[1] + h.dist);
    for pitch in PITCHES {
        let t = pitch.to_radians();
        let (sin, cos) = t.sin_cos();
        // The speed that lands it at `target`, flying clear: a parabola through both points
        let rise = target[1] + grenade::RADIUS - hand[1];
        let denom = 2.0 * cos * cos * (across * sin / cos - rise);
        let charge = if denom > 1e-3 {
            let v = (grenade::GRAVITY * across * across / denom).sqrt();
            ((v - grenade::throw_speed(0.0)) / (grenade::throw_speed(1.0) - grenade::throw_speed(0.0))).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let dir = [cos * flat[0], sin, cos * flat[1]];
        // Not through a wall right in front of it
        let want = [hand[0] + dir[0] * HAND_FORWARD, hand[1] + dir[1] * HAND_FORWARD, hand[2] + dir[2] * HAND_FORWARD];
        let from = match world.grenade_hit(hand, dir, HAND_FORWARD + grenade::RADIUS).map(|h| h.dist) {
            Some(d) => {
                let d = (d - grenade::RADIUS - 1.0).max(0.0);
                [hand[0] + dir[0] * d, hand[1] + dir[1] * d, hand[2] + dir[2] * d]
            }
            None => want,
        };
        // As hard as the flight alone needs, and softer: a grenade bounces and rolls on after it lands
        // (down a long corridor it overshoots by metres), so a softer throw can go off nearer
        for softer in SOFTER {
            let charge = charge * softer;
            let (lands, apex) = flight(world, from, dir, charge, fuse);
            if apex >= ceiling || lands[1] > target[1] + MAX_ABOVE {
                continue;
            }
            let miss = crate::util::dist3(lands, target);
            if best.is_none_or(|b| miss < b.miss) {
                best = Some(Lob { from, dir, charge, lands, miss, apex });
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::Params;

    fn demo() -> CollisionWorld {
        CollisionWorld::from_map(&crate::demo::map(), Params::default())
    }

    // The demo room is about 1000 units across: a throw from one wall to a point on the floor
    // across it goes off near the point, as hard as it needs and no harder
    #[test]
    fn a_throw_across_a_room_goes_off_near_its_target() {
        let world = demo();
        let (hand, target) = ([0.0, 150.0, -300.0], [0.0, 0.0, 350.0]);
        let lob = solve(&world, hand, target, crate::grenade::FRAG_FUSE).expect("a throw");
        assert!(lob.miss < 150.0, "goes off {:.0} from the target, at {:?}", lob.miss, lob.lands);
        assert!(lob.dir[2] > 0.0 && lob.dir[0].abs() < 1e-3, "{:?}", lob.dir);
        // A nearer target takes a softer throw
        let near = solve(&world, hand, [0.0, 0.0, -50.0], crate::grenade::FRAG_FUSE).unwrap();
        assert!(near.charge < lob.charge, "{} {}", near.charge, lob.charge);
    }

    #[test]
    fn straight_above_the_hand_there_is_no_throw() {
        assert_eq!(solve(&demo(), [0.0, 150.0, 0.0], [0.0, 0.0, 0.0], crate::grenade::FRAG_FUSE), None);
    }

    // QA found a terrorist on cr02 throw a frag at 60 degrees that rose 3 m through the gap above his
    // post and went off on a ledge 3 m above the player. A throw must stay under the ceiling over
    // the hand and go off no higher than where it is aimed
    #[test]
    fn a_throw_stays_under_the_ceiling_over_the_hand_and_goes_off_near_the_floor_it_is_aimed_at() {
        let Ok(level) = crate::map::read(std::path::Path::new("data/map/cr02/cr02.map")) else {
            eprintln!("SKIPPED: no game data for cr02");
            return;
        };
        let world = CollisionWorld::from_map(&level, Params::default());
        let (hand, target) = ([23590.0, 33107.0, 29166.0], [23684.0, 32977.0, 30341.0]);
        let ceiling = world.grenade_hit(hand, [0.0, 1.0, 0.0], 1500.0).map_or(f32::INFINITY, |h| hand[1] + h.dist);
        if let Some(lob) = solve(&world, hand, target, crate::grenade::FRAG_FUSE) {
            assert!(lob.apex < ceiling, "rises to {:.0}, the ceiling is at {ceiling:.0}", lob.apex);
            assert!(lob.lands[1] < target[1] + MAX_ABOVE, "goes off at {:.0}, aimed at {:.0}", lob.lands[1], target[1]);
        }
    }
}
