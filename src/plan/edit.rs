//! The planning map's edits of a team's chain of points: add a waypoint (after the selected one),
//! delete the selected one or all of them. A placed point is a waypoint; the route points between
//! two waypoints are the walk the path finder gives (`Router`). Each edit works on the chain
//! `write::points_of` reads from a team's plan lines, and `store` writes it back as the planner
//! writes its plan.

use super::steps::{parse_step, RoeMode, RoeSpeed};
use super::write::{plan_lines, points_of_steps, Action, Point};
use super::Team;

type V3 = [f32; 3];

/// The way between two points: the route points between them (not the ends), or none when no way
/// leads from one to the other
pub trait Router {
    fn route(&mut self, from: V3, to: V3) -> Option<Vec<V3>>;

    /// Move a clicked point out of nearby walls to a free spot before placing or routing to it
    fn free_spot(&self, p: V3) -> V3 {
        p
    }
}

/// What a team's first waypoint has for its mode and speed: ASSAULT (Engage) and NORMAL
pub const FIRST_MODE: RoeMode = RoeMode::Engage;
pub const FIRST_SPEED: RoeSpeed = RoeSpeed::Normal;

/// The team's chain, as its typed steps give it
pub fn chain(team: &Team) -> Vec<Point> {
    points_of_steps(&team.orders).0
}

/// Write a chain back as the team's plan: its lines, their typed steps and its one start, the first
/// point (an empty chain leaves the start places as they were)
pub fn store(team: &mut Team, pts: &[Point]) {
    team.steps = plan_lines(pts);
    team.orders = team.steps.iter().map(|l| parse_step(l)).collect();
    team.has_plan = true;
    if let Some(first) = pts.first() {
        team.starts = vec![(first.at, 0)];
    }
}

/// The places in the chain of its waypoints (the placed points), in order
pub fn waypoints(pts: &[Point]) -> Vec<usize> {
    pts.iter().enumerate().filter(|(_, p)| !p.route).map(|(i, _)| i).collect()
}

/// Route points from a router's way, in the mode and speed of the waypoint they follow
fn routes(way: Vec<V3>, mode: RoeMode, speed: RoeSpeed) -> impl Iterator<Item = Point> {
    way.into_iter().map(move |at| Point { at, route: true, mode, speed, action: Action::Go, aim: at, code: -1 })
}

/// Add a waypoint at `at` after the waypoint `selected` (by place among the waypoints; none is the
/// last), copying its mode and speed; a team with none gets the first mode and speed. The way from
/// the selected one to it, and from it to the one that followed, replaces the old route between
/// them. The new waypoint's place among the waypoints; none, and the chain as it was, when a way
/// fails.
pub fn add(pts: &mut Vec<Point>, selected: Option<usize>, at: V3, router: &mut dyn Router) -> Option<usize> {
    let at = router.free_spot(at);
    let wps = waypoints(pts);
    let Some(last) = wps.len().checked_sub(1) else {
        pts.clear();
        pts.push(Point::go(at, FIRST_MODE, FIRST_SPEED));
        return Some(0);
    };
    let s = selected.unwrap_or(last).min(last);
    let si = wps[s];
    let (mode, speed) = (pts[si].mode, pts[si].speed);
    let next = wps.get(s + 1).copied();
    let to_new = router.route(pts[si].at, at)?;
    let from_new = match next {
        Some(n) => Some(router.route(at, pts[n].at)?),
        None => None,
    };
    let mut mid: Vec<Point> = routes(to_new, mode, speed).collect();
    mid.push(Point::go(at, mode, speed));
    mid.extend(from_new.into_iter().flat_map(|w| routes(w, mode, speed)));
    let end = next.unwrap_or(pts.len());
    pts.splice(si + 1..end, mid);
    Some(s + 1)
}

/// What a delete came to
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deleted {
    /// Nothing changed: the first waypoint with another after it, or no way joins its neighbours
    Refused,
    /// The waypoint went; the place among the waypoints of the one selected now
    Gone(Option<usize>),
}

/// Delete the waypoint `selected` (by place among the waypoints) and its route points. The first
/// one cannot go while another follows it. The ones before and after are joined by a new route; a
/// delete with no way between them is refused. The selection goes to the next waypoint with
/// `forward` (the previous when none), else to the previous (the next when none).
pub fn delete(pts: &mut Vec<Point>, selected: usize, forward: bool, router: &mut dyn Router) -> Deleted {
    let wps = waypoints(pts);
    if selected >= wps.len() {
        return Deleted::Refused;
    }
    let prev = selected.checked_sub(1).map(|k| wps[k]);
    let next = wps.get(selected + 1).copied();
    if prev.is_none() && next.is_some() {
        return Deleted::Refused;
    }
    // The first record stays while any record follows it, a route record too
    if wps[selected] == 0 && pts.len() > 1 {
        return Deleted::Refused;
    }
    let lo = prev.map_or(0, |p| p + 1);
    let hi = next.unwrap_or(pts.len());
    let join: Vec<Point> = match (prev, next) {
        (Some(p), Some(n)) => match router.route(pts[p].at, pts[n].at) {
            Some(way) => routes(way, pts[p].mode, pts[p].speed).collect(),
            None => return Deleted::Refused,
        },
        _ => Vec::new(),
    };
    pts.splice(lo..hi, join);
    let (before, after) = (selected.checked_sub(1), next.map(|_| selected));
    Deleted::Gone(if forward { after.or(before) } else { before.or(after) })
}

/// Delete every waypoint of the team
pub fn delete_all(pts: &mut Vec<Point>) {
    pts.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ways by a table: the points between two ends, none for an end the table does not join
    struct Table(Vec<(V3, V3, Vec<V3>)>);

    impl Router for Table {
        fn route(&mut self, from: V3, to: V3) -> Option<Vec<V3>> {
            self.0.iter().find(|(a, b, _)| *a == from && *b == to).map(|(_, _, w)| w.clone())
        }
    }

    /// Every way is straight: no route points
    struct Straight;

    impl Router for Straight {
        fn route(&mut self, _: V3, _: V3) -> Option<Vec<V3>> {
            Some(Vec::new())
        }
    }

    /// No way leads anywhere
    struct Walled;

    impl Router for Walled {
        fn route(&mut self, _: V3, _: V3) -> Option<Vec<V3>> {
            None
        }
    }

    fn at(x: f32) -> V3 {
        [x, 0.0, 0.0]
    }

    fn xs(pts: &[Point]) -> Vec<(f32, bool)> {
        pts.iter().map(|p| (p.at[0], p.route)).collect()
    }

    #[test]
    fn the_first_waypoint_has_the_first_mode_and_speed() {
        let mut pts = Vec::new();
        assert_eq!(add(&mut pts, None, at(1.0), &mut Walled), Some(0));
        assert_eq!((pts[0].mode, pts[0].speed), (RoeMode::Engage, RoeSpeed::Normal));
    }

    #[test]
    fn a_waypoint_goes_after_the_selected_one_with_its_mode_and_speed() {
        let mut pts = Vec::new();
        add(&mut pts, None, at(1.0), &mut Straight);
        add(&mut pts, Some(0), at(3.0), &mut Straight);
        pts[0].mode = RoeMode::Recon;
        pts[0].speed = RoeSpeed::Cautious;
        // Selected is the first of two: the new one goes between them
        assert_eq!(add(&mut pts, Some(0), at(2.0), &mut Straight), Some(1));
        assert_eq!(xs(&pts), [(1.0, false), (2.0, false), (3.0, false)]);
        assert_eq!((pts[1].mode, pts[1].speed), (RoeMode::Recon, RoeSpeed::Cautious));
        // Nothing selected: after the last
        assert_eq!(add(&mut pts, None, at(4.0), &mut Straight), Some(3));
        assert_eq!(pts[3].at, at(4.0));
    }

    #[test]
    fn the_new_waypoint_is_joined_to_the_selected_and_to_the_old_next_by_routes() {
        let mut pts = Vec::new();
        add(&mut pts, None, at(1.0), &mut Straight);
        add(&mut pts, None, at(9.0), &mut Table(vec![(at(1.0), at(9.0), vec![at(5.0)])]));
        assert_eq!(xs(&pts), [(1.0, false), (5.0, true), (9.0, false)]);
        let mut table = Table(vec![(at(1.0), at(7.0), vec![at(3.0)]), (at(7.0), at(9.0), vec![at(8.0)])]);
        assert_eq!(add(&mut pts, Some(0), at(7.0), &mut table), Some(1));
        // The old route between the two is gone, the two new ones in its place
        assert_eq!(xs(&pts), [(1.0, false), (3.0, true), (7.0, false), (8.0, true), (9.0, false)]);
    }

    #[test]
    fn a_way_that_fails_drops_the_new_waypoint_and_changes_nothing() {
        let mut pts = Vec::new();
        add(&mut pts, None, at(1.0), &mut Straight);
        add(&mut pts, None, at(9.0), &mut Straight);
        let before = pts.clone();
        // The way to it fails
        assert_eq!(add(&mut pts, Some(0), at(5.0), &mut Walled), None);
        assert_eq!(pts, before);
        // The way on from it fails
        let mut half = Table(vec![(at(1.0), at(5.0), vec![])]);
        assert_eq!(add(&mut pts, Some(0), at(5.0), &mut half), None);
        assert_eq!(pts, before);
    }

    #[test]
    fn delete_joins_the_neighbours_by_a_new_route_and_selects_the_next_or_the_previous() {
        let mut pts = Vec::new();
        for x in [1.0, 2.0, 3.0] {
            add(&mut pts, None, at(x), &mut Straight);
        }
        let mut table = Table(vec![(at(1.0), at(3.0), vec![at(2.5)])]);
        assert_eq!(delete(&mut pts, 1, true, &mut table), Deleted::Gone(Some(1)));
        assert_eq!(xs(&pts), [(1.0, false), (2.5, true), (3.0, false)]);
        // The last: no next, so the previous; its leg goes too
        assert_eq!(delete(&mut pts, 1, true, &mut Straight), Deleted::Gone(Some(0)));
        assert_eq!(xs(&pts), [(1.0, false)]);
        // The only waypoint: it can go
        assert_eq!(delete(&mut pts, 0, true, &mut Straight), Deleted::Gone(None));
        assert!(pts.is_empty());
    }

    #[test]
    fn delete_with_param_0_selects_the_previous_first() {
        let mut pts = Vec::new();
        for x in [1.0, 2.0, 3.0] {
            add(&mut pts, None, at(x), &mut Straight);
        }
        assert_eq!(delete(&mut pts, 1, false, &mut Straight), Deleted::Gone(Some(0)));
    }

    #[test]
    fn the_first_waypoint_stays_while_another_follows() {
        let mut pts = Vec::new();
        for x in [1.0, 2.0] {
            add(&mut pts, None, at(x), &mut Straight);
        }
        let before = pts.clone();
        assert_eq!(delete(&mut pts, 0, true, &mut Straight), Deleted::Refused);
        assert_eq!(pts, before);
    }

    #[test]
    fn a_delete_whose_neighbours_cannot_be_joined_is_refused() {
        let mut pts = Vec::new();
        for x in [1.0, 2.0, 3.0] {
            add(&mut pts, None, at(x), &mut Straight);
        }
        let before = pts.clone();
        assert_eq!(delete(&mut pts, 1, true, &mut Walled), Deleted::Refused);
        assert_eq!(pts, before);
    }

    #[test]
    fn delete_all_leaves_none() {
        let mut pts = Vec::new();
        for x in [1.0, 2.0] {
            add(&mut pts, None, at(x), &mut Straight);
        }
        delete_all(&mut pts);
        assert!(waypoints(&pts).is_empty());
    }

    #[test]
    fn a_stored_chain_is_the_teams_plan_with_its_first_point_as_its_start() {
        let mut team = Team { number: 2, starts: vec![(at(50.0), 0)], steps: Vec::new(), orders: Vec::new(), has_plan: false };
        let mut pts = chain(&team);
        add(&mut pts, None, at(1.0), &mut Straight);
        add(&mut pts, None, at(4.0), &mut Table(vec![(at(1.0), at(4.0), vec![at(2.0)])]));
        store(&mut team, &pts);
        assert!(team.has_plan);
        assert_eq!(team.starts, vec![(at(1.0), 0)]);
        assert_eq!(team.steps, ["ROE Engage", "ROE Normal", "MoveTo 1 0 0 0", "MoveTo 2 0 0 1", "MoveTo 4 0 0 0"]);
        assert_eq!(team.orders.len(), team.steps.len());
        // Read back, it is the same chain
        assert_eq!(chain(&team), pts);
    }

    #[test]
    fn add_moves_clicked_point_to_free_spot_before_routing() {
        struct Nudged;
        impl Router for Nudged {
            fn free_spot(&self, p: V3) -> V3 {
                [p[0] + 40.0, p[1], p[2]]
            }
            fn route(&mut self, from: V3, to: V3) -> Option<Vec<V3>> {
                Some(vec![[(from[0] + to[0]) / 2.0, from[1], (from[2] + to[2]) / 2.0]])
            }
        }
        let mut pts = Vec::new();
        assert_eq!(add(&mut pts, None, at(10.0), &mut Nudged), Some(0));
        assert_eq!(pts[0].at, at(50.0));
        assert_eq!(add(&mut pts, Some(0), at(110.0), &mut Nudged), Some(1));
        assert_eq!(pts[1].at, at(100.0), "route uses the nudged spots");
        assert_eq!(pts[2].at, at(150.0));
    }
}
