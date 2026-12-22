//! The spots a team takes inside a room, the arcs they sweep and the arcs they cover when halted.
//! Pure: a doorway frame and the room's three traces come in, points and yaws come out.

use super::entry::{EntryPlan, EntryRole};
use crate::sim::tactical::doorway::{Doorway, Side};
use crate::sim::tactical::rooms::{Feed, Traces};

type V3 = [f32; 3];

/// A friend closer than this counts for sweep arcs, and the player this near the door counts as the
/// second man. Ours: about 6 metres, where a friend is in the way of a sweep and a partner in reach.
pub const FRIEND_NEAR: f32 = 600.0;

/// A sweep stops this many degrees short of a friend. Ours: a body's width at arm's length.
pub const FRIEND_ARC: f32 = 10.0;

/// Where a point across the doorway and `depth` into the room is
fn at(frame: &Doorway, across: f32, depth: f32) -> V3 {
    let p = frame.inside(depth);
    [p[0] + frame.along[0] * across, p[1], p[2] + frame.along[2] * across]
}

/// The yaw of a bearing, as a shot's look takes it: 0 along +z, turning toward -x
fn yaw(from: V3, to: V3) -> f32 {
    (-(to[0] - from[0])).atan2(to[2] - from[2]).to_degrees().rem_euclid(360.0)
}

/// An angle wrapped to -180..180
fn wrap(d: f32) -> f32 {
    (d + 540.0).rem_euclid(360.0) - 180.0
}

fn sign(s: Side) -> f32 {
    match s {
        Side::Minus => -1.0,
        Side::Plus => 1.0,
    }
}

/// How far the wall is on a side (`s` is +1 for plus, -1 for minus)
fn trace_on(t: &Traces, s: f32) -> f32 {
    if s > 0.0 { t.plus } else { t.minus }
}

/// Whether a body of `radius` at `p` stands in the funnel through the doorway: no wider than the
/// doorway and a body's width, from 60 units out on the team's side to 90 units into the room.
/// Ours: the strip a man crossing at a run is exposed along.
pub fn in_funnel(frame: &Doorway, p: V3, radius: f32) -> bool {
    frame.across(p).abs() <= frame.width * 0.5 + radius && (-60.0..=90.0).contains(&frame.depth(p))
}

/// The spots the men of `plan` take inside the room, as (feet, the point they face), first man
/// first, for as many men as the plan has entering roles. The first man's spot is on his side,
/// 200 units past the doorway's edge; the second's on the other side, the same; the third and
/// fourth 100 beyond the edge, each side. A room fed by a corner puts the second man 60 past the
/// edge. A spot never goes nearer a side wall than a body and 10 units, and never into the funnel: where
/// the wall leaves no room past the funnel, that man stands at the doorway's edge, at depth 0. Other
/// spots are 80 units into the room. The first two face the far corner on the other side from them; the others the
/// far wall's middle. All ours.
pub fn domination_spots(frame: &Doorway, t: &Traces, plan: &EntryPlan, radius: f32) -> Vec<(V3, V3)> {
    let s = sign(plan.first_side);
    let half = frame.width * 0.5;
    let corner = matches!(crate::sim::tactical::rooms::feed(t), Feed::CornerFed { .. });
    let n = plan.roles.iter().take_while(|r| !matches!(r, EntryRole::Hallway | EntryRole::Hold)).count().min(4);
    let wall = |side: f32| trace_on(t, side) - radius - 10.0;
    let middle = at(frame, (t.plus - t.minus) * 0.5, t.deep);
    (0..n)
        .map(|i| {
            let (side, out, cap) = match i {
                0 => (s, 200.0, true),
                1 => (-s, if corner { 60.0 } else { 200.0 }, true),
                2 => (s, 100.0, false),
                _ => (-s, 100.0, false),
            };
            let floor = half + radius + 1.0;
            let mut a = half + out;
            if cap {
                a = a.min(wall(side));
            }
            // A spot never lies in the funnel. Where the wall beside the door leaves no room
            // for a body past it, that man holds at the doorway's edge instead of going in.
            let depth = if a < floor { 0.0 } else { 80.0 };
            let a = a.max(floor);
            let feet = at(frame, side * a, depth);
            let face = if i < 2 { at(frame, -side * trace_on(t, -side), t.deep) } else { middle };
            (feet, face)
        })
        .collect()
}

/// The arc each spot sweeps, as (yaw from, yaw to). The first two men sweep from their near
/// corner, on their own side along the doorway wall, to the far corner opposite; the others from
/// the far wall's middle out to their own side's far corner. An arc stops `FRIEND_ARC` degrees
/// short of any other spot within `FRIEND_NEAR`, and a friend on its very edge leaves it empty.
pub fn sectors(spots: &[(V3, V3)], frame: &Doorway, t: &Traces) -> Vec<(f32, f32)> {
    let middle = at(frame, (t.plus - t.minus) * 0.5, t.deep);
    spots
        .iter()
        .enumerate()
        .map(|(i, &(feet, _))| {
            let side = if frame.across(feet) >= 0.0 { 1.0 } else { -1.0 };
            let (a, b) = if i < 2 {
                (at(frame, side * trace_on(t, side), 0.0), at(frame, -side * trace_on(t, -side), t.deep))
            } else {
                (middle, at(frame, side * trace_on(t, side), t.deep))
            };
            let from = yaw(feet, a);
            let mut delta = wrap(yaw(feet, b) - from);
            for (j, &(friend, _)) in spots.iter().enumerate() {
                let d = ((friend[0] - feet[0]).powi(2) + (friend[2] - feet[2]).powi(2)).sqrt();
                if j == i || d >= FRIEND_NEAR {
                    continue;
                }
                let rel = wrap(yaw(feet, friend) - from);
                if delta >= 0.0 && rel > -FRIEND_ARC && rel < delta + FRIEND_ARC {
                    delta = (rel - FRIEND_ARC).max(0.0);
                } else if delta < 0.0 && rel < FRIEND_ARC && rel > delta - FRIEND_ARC {
                    delta = (rel + FRIEND_ARC).min(0.0);
                }
            }
            (from, (from + delta).rem_euclid(360.0))
        })
        .collect()
}

/// The centre yaws of the arcs `n` men cover while halted: one man faces the first danger bearing,
/// or front when there is none; two stand back to back; three 120 degrees apart; four 90. Each
/// centre is pulled to a danger bearing within 45 degrees, the nearest pair first, each bearing
/// used once. Ours.
pub fn halted_arcs(n: usize, front: f32, danger: &[f32]) -> Vec<f32> {
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![danger.first().copied().unwrap_or(front).rem_euclid(360.0)];
    }
    let mut centres: Vec<f32> = (0..n).map(|i| (front + 360.0 * i as f32 / n as f32).rem_euclid(360.0)).collect();
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (i, c) in centres.iter().enumerate() {
        for (j, d) in danger.iter().enumerate() {
            let gap = wrap(d - c).abs();
            if gap <= 45.0 {
                pairs.push((gap, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let (mut taken_c, mut taken_d) = (vec![false; n], vec![false; danger.len()]);
    for (_, i, j) in pairs {
        if !taken_c[i] && !taken_d[j] {
            taken_c[i] = true;
            taken_d[j] = true;
            centres[i] = danger[j].rem_euclid(360.0);
        }
    }
    centres
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::brain::entry::{Bang, Family};

    fn frame() -> Doorway {
        // Along +x, width 100; its normal is out toward the team, so the room is on -normal
        Doorway::new([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0).unwrap()
    }

    fn plan_of(first_side: Side, n: usize) -> EntryPlan {
        let roles = [EntryRole::First, EntryRole::Second, EntryRole::Third, EntryRole::Fourth];
        EntryPlan { family: Family::Dynamic, bang: Bang::None, crack: false, first_side, roles: roles[..n].to_vec(), call_for_help: false }
    }

    fn across(f: &Doorway, p: V3) -> f32 {
        f.across(p)
    }

    #[test]
    fn in_funnel_is_the_frame_and_its_depth() {
        let f = frame();
        // This frame's room lies along +z, and across runs along +x
        let p = |a: f32, d: f32| [a, 0.0, d];
        assert!(in_funnel(&f, p(0.0, 0.0), 30.0));
        assert!(in_funnel(&f, p(80.0, 90.0), 30.0));
        assert!(in_funnel(&f, p(-80.0, -60.0), 30.0));
        assert!(!in_funnel(&f, p(81.0, 0.0), 30.0));
        assert!(!in_funnel(&f, p(0.0, 91.0), 30.0));
        assert!(!in_funnel(&f, p(0.0, -61.0), 30.0));
    }

    #[test]
    fn the_spots_sit_along_the_walls_off_the_frame() {
        let f = frame();
        let t = Traces { minus: 500.0, plus: 500.0, deep: 800.0 };
        let spots = domination_spots(&f, &t, &plan_of(Side::Plus, 4), 30.0);
        let xs: Vec<f32> = spots.iter().map(|s| across(&f, s.0)).collect();
        assert_eq!(xs, vec![250.0, -250.0, 150.0, -150.0]);
        for s in &spots {
            assert!((f.depth(s.0) - 80.0).abs() < 1e-3);
        }
        // First on the minus side: the sides swap
        let spots = domination_spots(&f, &t, &plan_of(Side::Minus, 4), 30.0);
        let xs: Vec<f32> = spots.iter().map(|s| across(&f, s.0)).collect();
        assert_eq!(xs, vec![-250.0, 250.0, -150.0, 150.0]);
        // #1 and #2 face the far corner on the other side, #3 and #4 the far wall's middle
        let spots = domination_spots(&f, &t, &plan_of(Side::Plus, 4), 30.0);
        assert_eq!((across(&f, spots[0].1), f.depth(spots[0].1)), (-500.0, 800.0));
        assert_eq!((across(&f, spots[1].1), f.depth(spots[1].1)), (500.0, 800.0));
        assert_eq!((across(&f, spots[2].1), f.depth(spots[2].1)), (0.0, 800.0));
        assert_eq!(across(&f, spots[3].1), 0.0);
    }

    #[test]
    fn a_two_man_plan_gets_two_spots() {
        let t = Traces { minus: 500.0, plus: 500.0, deep: 800.0 };
        assert_eq!(domination_spots(&frame(), &t, &plan_of(Side::Plus, 2), 30.0).len(), 2);
    }

    #[test]
    fn a_short_side_wall_pulls_the_spot_in() {
        let f = frame();
        let t = Traces { minus: 150.0, plus: 500.0, deep: 800.0 };
        let spots = domination_spots(&f, &t, &plan_of(Side::Plus, 4), 30.0);
        assert_eq!(across(&f, spots[1].0), -110.0);
        assert_eq!(across(&f, spots[0].0), 250.0);
    }

    #[test]
    fn a_corner_fed_second_man_stands_closer_to_the_frame() {
        let f = frame();
        // A centre-fed room lets him stand at 250; a wall just beside the door on his side makes it corner-fed
        let wide = Traces { minus: 500.0, plus: 500.0, deep: 800.0 };
        assert_eq!(across(&f, domination_spots(&f, &wide, &plan_of(Side::Plus, 2), 5.0)[1].0), -250.0);
        let corner = Traces { minus: 145.0, plus: 500.0, deep: 800.0 };
        assert_eq!(across(&f, domination_spots(&f, &corner, &plan_of(Side::Plus, 2), 5.0)[1].0), -110.0);
    }

    #[test]
    fn no_spot_is_in_the_funnel() {
        let f = frame();
        for t in [Traces { minus: 500.0, plus: 500.0, deep: 800.0 }, Traces { minus: 200.0, plus: 190.0, deep: 300.0 }, Traces { minus: 60.0, plus: 100.0, deep: 800.0 }, Traces { minus: 130.0, plus: 60.0, deep: 800.0 }, Traces { minus: 100.0, plus: 130.0, deep: 300.0 }] {
            for side in [Side::Minus, Side::Plus] {
                for spot in domination_spots(&f, &t, &plan_of(side, 4), 30.0) {
                    assert!(!in_funnel(&f, spot.0, 30.0), "{:?} {side:?}", spot.0);
                }
            }
        }
    }

    #[test]
    fn no_sector_sweeps_across_a_friend() {
        let f = frame();
        let t = Traces { minus: 500.0, plus: 500.0, deep: 800.0 };
        let spots = domination_spots(&f, &t, &plan_of(Side::Plus, 4), 30.0);
        let arcs = sectors(&spots, &f, &t);
        assert_eq!(arcs.len(), 4);
        let yaw = |a: V3, b: V3| (-(b[0] - a[0])).atan2(b[2] - a[2]).to_degrees().rem_euclid(360.0);
        let wrap = |d: f32| (d + 540.0).rem_euclid(360.0) - 180.0;
        let mut swept = 0;
        for (i, &(from, to)) in arcs.iter().enumerate() {
            let delta = wrap(to - from);
            if delta.abs() < 1e-3 {
                continue;
            }
            swept += 1;
            for (j, friend) in spots.iter().enumerate() {
                let d = ((friend.0[0] - spots[i].0[0]).powi(2) + (friend.0[2] - spots[i].0[2]).powi(2)).sqrt();
                if i == j || d >= FRIEND_NEAR {
                    continue;
                }
                let rel = wrap(yaw(spots[i].0, friend.0) - from);
                let (lo, hi) = if delta >= 0.0 { (0.0, delta) } else { (delta, 0.0) };
                assert!(rel < lo - FRIEND_ARC + 1e-3 || rel > hi + FRIEND_ARC - 1e-3, "spot {i} sweeps over friend {j}: {rel} in {lo}..{hi}");
            }
        }
        assert!(swept >= 2);
    }

    #[test]
    fn a_lone_sector_runs_from_its_near_corner_to_the_far_corner_opposite() {
        let f = frame();
        let t = Traces { minus: 500.0, plus: 500.0, deep: 800.0 };
        let spots = domination_spots(&f, &t, &plan_of(Side::Plus, 1), 30.0);
        let arcs = sectors(&spots, &f, &t);
        assert_eq!(arcs.len(), 1);
        let yaw = |a: V3, b: V3| (-(b[0] - a[0])).atan2(b[2] - a[2]).to_degrees().rem_euclid(360.0);
        // The room lies along +z here: the near corner on the first man's side, the far one opposite
        let (from, to) = arcs[0];
        assert!((from - yaw(spots[0].0, [500.0, 0.0, 0.0])).abs() < 1e-3);
        assert!((to - yaw(spots[0].0, [-500.0, 0.0, 800.0])).abs() < 1e-3);
    }

    #[test]
    fn halted_arcs_cover_all_round_and_take_the_danger_first() {
        let wrap = |d: f32| (d + 540.0).rem_euclid(360.0) - 180.0;
        assert_eq!(halted_arcs(0, 10.0, &[]), Vec::<f32>::new());
        assert_eq!(halted_arcs(1, 10.0, &[]), vec![10.0]);
        assert_eq!(halted_arcs(1, 10.0, &[200.0, 20.0]), vec![200.0]);
        let two = halted_arcs(2, 0.0, &[]);
        assert!((wrap(two[1] - two[0]).abs() - 180.0).abs() < 1e-3);
        let three = halted_arcs(3, 0.0, &[]);
        assert_eq!(three.len(), 3);
        assert!((wrap(three[1] - three[0]) - 120.0).abs() < 1e-3);
        let four = halted_arcs(4, 90.0, &[]);
        assert_eq!(four, vec![90.0, 180.0, 270.0, 0.0]);
        // A danger within 45 of a centre pulls it, the nearest pair first and each danger once
        let four = halted_arcs(4, 0.0, &[100.0]);
        assert_eq!(four, vec![0.0, 100.0, 180.0, 270.0]);
        // Out of reach of every centre: not taken
        assert_eq!(halted_arcs(3, 0.0, &[60.0]), vec![0.0, 120.0, 240.0]);
    }
}
