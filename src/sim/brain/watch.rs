//! What an elite operative watches while his team moves: the places ahead that could hold a
//! threat (a contact's last place, a doorway into a room no one has seen, a corner, the head of
//! stairs), and who of the file watches which. The last man watches behind. Plain numbers in,
//! answers out; the squad's glue reads the game.

use crate::plan::RoeSpeed;

type V3 = [f32; 3];

/// Ours: how far along the route ahead a point is watched, units. About the length of a long
/// hall: further than that the route is likely to bend or to be asked again first.
pub const WATCH_AHEAD: f32 = 1500.0;

/// Ours: a point the team had in view this many seconds ago is watched last: someone just saw
/// it clear
pub const SEEN_FRESH: f32 = 2.0;

/// Ours: the file pauses when it is this near a doorway into a room no one has looked into
/// (units): a man's length and a half from the door, close enough to see in, too far to be in
/// the funnel
pub const PAUSE_AT: f32 = 200.0;

/// Ours: how long the file pauses at a doorway, seconds: long enough to look into the room and
/// for the last man to close up
pub const PAUSE_FOR: f32 = 1.0;

/// What kind of place a danger point is, in the order they are watched: where a threat was last
/// known, a doorway, a corner, the head of stairs
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DangerKind {
    LastKnown,
    Doorway,
    Corner,
    StairHead,
}

/// A place to watch
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DangerPoint {
    pub at: V3,
    pub kind: DangerKind,
    /// When the team last had it in view (negative infinity when it never has)
    pub seen_at: f32,
}

/// A member of the file for the watches
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Watcher {
    pub slot: usize,
    pub feet: V3,
    /// His place in the file, the point man 0
    pub rank: usize,
    /// Whether he fights a terrorist now
    pub engaged: bool,
    /// A point handed on to him: a neighbour who is reloading there needs it covered
    pub covering: Option<V3>,
    /// Which way the room is wider, as a bearing off the front: 90 or -90
    pub side: f32,
}

/// What a member watches
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Watch {
    Point(V3),
    Yaw(f32),
}

fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Put the points the team just saw clear (`seen_at` within `SEEN_FRESH` of `now`) after the
/// others, each group keeping its order
pub fn settle(points: &mut Vec<DangerPoint>, now: f32) {
    let (fresh, rest): (Vec<DangerPoint>, Vec<DangerPoint>) = points.iter().partition(|p| now - p.seen_at < SEEN_FRESH);
    *points = rest.into_iter().chain(fresh).collect();
}

/// The places to watch: every contact the team knows (the glue gives only those not forgotten),
/// as (place, age), and the route's doorways, corners and stair heads within `WATCH_AHEAD`
/// along it from `from`. Contacts first, then by kind, then nearest along the route; a point
/// seen clear a moment ago last.
pub fn danger_points(route: &[(V3, Option<DangerKind>)], known: &[(V3, f32)], from: V3, now: f32) -> Vec<DangerPoint> {
    let mut found: Vec<(DangerKind, f32, DangerPoint)> = known
        .iter()
        .map(|&(at, _)| (DangerKind::LastKnown, flat(from, at), DangerPoint { at, kind: DangerKind::LastKnown, seen_at: f32::NEG_INFINITY }))
        .collect();
    let (mut along, mut last) = (0.0, from);
    for &(at, kind) in route {
        along += flat(last, at);
        last = at;
        if along > WATCH_AHEAD {
            break;
        }
        if let Some(kind) = kind {
            found.push((kind, along, DangerPoint { at, kind, seen_at: f32::NEG_INFINITY }));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut points: Vec<DangerPoint> = found.into_iter().map(|f| f.2).collect();
    settle(&mut points, now);
    points
}

/// What each member watches, in the order of `w`: none for one who fights; the point handed to
/// him; the last man behind (the front turned about); the rest each one point, by kind and then
/// nearest, in file order; one with no point left looks to the wider side of the room. Alone a
/// member watches the front.
pub fn assign_watches(w: &[Watcher], points: &[DangerPoint], front: f32) -> Vec<Option<Watch>> {
    let mut out = vec![None; w.len()];
    let mut order: Vec<usize> = (0..w.len()).collect();
    order.sort_by_key(|&i| (w[i].rank, i));
    let last = order.last().copied();
    let alone = w.len() == 1;
    let mut taken = vec![false; points.len()];
    for &i in &order {
        let m = &w[i];
        if m.engaged {
            continue;
        }
        if let Some(p) = m.covering {
            out[i] = Some(Watch::Point(p));
            continue;
        }
        if !alone && Some(i) == last {
            out[i] = Some(Watch::Yaw((front + 180.0).rem_euclid(360.0)));
            continue;
        }
        let pick = (0..points.len())
            .filter(|&j| !taken[j])
            .min_by(|&a, &b| points[a].kind.cmp(&points[b].kind).then(flat(m.feet, points[a].at).total_cmp(&flat(m.feet, points[b].at))).then(a.cmp(&b)));
        out[i] = Some(match pick {
            Some(j) => {
                taken[j] = true;
                Watch::Point(points[j].at)
            }
            None if alone => Watch::Yaw(front.rem_euclid(360.0)),
            None => Watch::Yaw((front + m.side).rem_euclid(360.0)),
        });
    }
    out
}

/// Whether the file pauses: within `PAUSE_AT` of a doorway into a room not looked into, except
/// at Blitz
pub fn pause_at_doorway(dist: f32, looked_into: bool, speed: RoeSpeed) -> bool {
    dist <= PAUSE_AT && !looked_into && speed != RoeSpeed::Blitz
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watcher(slot: usize, rank: usize, feet: V3) -> Watcher {
        Watcher { slot, feet, rank, engaged: false, covering: None, side: 90.0 }
    }

    fn team(n: usize) -> Vec<Watcher> {
        (0..n).map(|k| watcher(k + 1, k, [0.0, 0.0, -100.0 * k as f32])).collect()
    }

    fn doorway(at: V3) -> DangerPoint {
        DangerPoint { at, kind: DangerKind::Doorway, seen_at: f32::NEG_INFINITY }
    }

    fn yaw_of(w: Option<Watch>) -> f32 {
        match w {
            Some(Watch::Yaw(y)) => y,
            other => panic!("expected a yaw, got {other:?}"),
        }
    }

    #[test]
    fn the_last_member_watches_the_rear_in_teams_of_two_three_and_four() {
        for n in 2..=4 {
            let w = assign_watches(&team(n), &[], 30.0);
            assert_eq!(w.len(), n);
            assert!((yaw_of(w[n - 1]) - 210.0).abs() < 1e-3, "team of {n}: {:?}", w[n - 1]);
            for (k, one) in w.iter().enumerate().take(n - 1) {
                assert!((yaw_of(*one) - 210.0).abs() > 1.0, "member {k} of {n} watches the rear too");
            }
        }
    }

    #[test]
    fn alone_a_member_watches_ahead() {
        let w = assign_watches(&team(1), &[], 30.0);
        assert!((yaw_of(w[0]) - 30.0).abs() < 1e-3, "{:?}", w[0]);
    }

    #[test]
    fn doorways_on_the_route_get_one_watcher_each_nearest_first() {
        let points = [doorway([0.0, 0.0, 400.0]), doorway([300.0, 0.0, 100.0])];
        let w = assign_watches(&team(4), &points, 0.0);
        // The point man takes the nearer, the second man the other; the third has none left, the last is the rear
        assert_eq!(w[0], Some(Watch::Point([300.0, 0.0, 100.0])));
        assert_eq!(w[1], Some(Watch::Point([0.0, 0.0, 400.0])));
        assert!(matches!(w[2], Some(Watch::Yaw(_))));
        assert!((yaw_of(w[3]) - 180.0).abs() < 1e-3);
    }

    #[test]
    fn a_last_known_threat_outranks_a_doorway() {
        let route = [([0.0, 0.0, 200.0], Some(DangerKind::Doorway))];
        let known = [([900.0, 0.0, 0.0], 3.0)];
        let points = danger_points(&route, &known, [0.0; 3], 10.0);
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].kind, DangerKind::LastKnown);
        let w = assign_watches(&team(3), &points, 0.0);
        assert_eq!(w[0], Some(Watch::Point([900.0, 0.0, 0.0])));
        assert_eq!(w[1], Some(Watch::Point([0.0, 0.0, 200.0])));
    }

    #[test]
    fn points_past_the_watch_distance_are_left_and_a_fresh_clear_one_goes_last() {
        let route = [
            ([0.0, 0.0, 500.0], Some(DangerKind::Doorway)),
            ([0.0, 0.0, 900.0], None),
            ([0.0, 0.0, 1000.0], Some(DangerKind::Corner)),
            ([0.0, 0.0, 1400.0], Some(DangerKind::Doorway)),
            ([0.0, 0.0, 1700.0], Some(DangerKind::Doorway)),
        ];
        let mut points = danger_points(&route, &[], [0.0; 3], 5.0);
        let kinds: Vec<DangerKind> = points.iter().map(|p| p.kind).collect();
        assert_eq!(kinds, [DangerKind::Doorway, DangerKind::Doorway, DangerKind::Corner], "{points:?}");
        // The nearer doorway was seen clear a moment ago
        points[0].seen_at = 4.5;
        settle(&mut points, 5.0);
        assert_eq!(points[0].at, [0.0, 0.0, 1400.0]);
        assert_eq!(points[2].at, [0.0, 0.0, 500.0]);
        // Seen long ago, a point keeps its place
        points[2].seen_at = 1.0;
        settle(&mut points, 5.0);
        assert_eq!(points[2].at, [0.0, 0.0, 500.0]);
    }

    #[test]
    fn an_engaged_member_gets_no_watch() {
        let mut t = team(3);
        t[1].engaged = true;
        let w = assign_watches(&t, &[doorway([0.0, 0.0, 300.0])], 0.0);
        assert_eq!(w[1], None);
        assert!(w[0].is_some() && w[2].is_some());
    }

    #[test]
    fn a_member_handed_a_covering_point_watches_it_first() {
        let mut t = team(3);
        t[1].covering = Some([50.0, 0.0, 50.0]);
        let w = assign_watches(&t, &[doorway([0.0, 0.0, 300.0]), doorway([0.0, 0.0, 600.0])], 0.0);
        assert_eq!(w[1], Some(Watch::Point([50.0, 0.0, 50.0])));
        // He does not use up a doorway: the point man has the nearer
        assert_eq!(w[0], Some(Watch::Point([0.0, 0.0, 300.0])));
    }

    #[test]
    fn a_member_with_no_point_left_looks_to_the_wider_side() {
        let mut t = team(3);
        t[1].side = -90.0;
        let w = assign_watches(&t, &[], 100.0);
        assert!((yaw_of(w[1]) - 10.0).abs() < 1e-3);
        assert!((yaw_of(w[0]) - 190.0).abs() < 1e-3);
    }

    #[test]
    fn no_pause_at_blitz() {
        assert!(pause_at_doorway(150.0, false, RoeSpeed::Normal));
        assert!(pause_at_doorway(150.0, false, RoeSpeed::Cautious));
        assert!(!pause_at_doorway(150.0, false, RoeSpeed::Blitz));
        assert!(!pause_at_doorway(150.0, true, RoeSpeed::Normal));
        assert!(!pause_at_doorway(250.0, false, RoeSpeed::Normal));
    }
}
