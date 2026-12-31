//! The planning map's edits of a team's chain of points: add a waypoint (after the selected one),
//! move, draw, delete the selected one or all of them,
//! set a stretch's mode and speed, copy a route. A placed point is a waypoint; the route points between
//! two waypoints are the walk the path finder gives (`Router`). Each edit works on the chain
//! `write::points_of` reads from a team's plan lines, and `store` writes it back as the planner
//! writes its plan.

use super::orders::PlanPoint;
use super::steps::{parse_step, RoeMode, RoeSpeed};
use super::write::{plan_lines, points_of_steps, Action, Point};
use super::Team;

type V3 = [f32; 3];

/// The way between two points: the route points between them (not the ends), or none when no way
/// leads from one to the other
pub trait Router {
    fn route(&mut self, from: V3, to: V3) -> Option<Vec<V3>>;

    /// The floor a point may be placed on there, none where there is none
    fn floor(&self, p: V3) -> Option<V3> {
        Some(self.free_spot(p))
    }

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
    // The start keeps its heading while the first point has not moved (the original loses it on any edit: its own
    // bug, fixed by default)
    let heading = pts.first().zip(chain(team).first()).zip(team.starts.first())
        .filter(|((new, old), _)| new.at == old.at)
        .map_or(0, |(_, start)| start.1);
    team.steps = plan_lines(pts);
    team.orders = team.steps.iter().map(|l| parse_step(l)).collect();
    team.has_plan = true;
    if let Some(first) = pts.first() {
        team.starts = vec![(first.at, heading)];
    }
}

/// The places in the chain of its waypoints (the placed points), in order
pub fn waypoints<P: Waypoint>(pts: &[P]) -> Vec<usize> {
    pts.iter().enumerate().filter(|(_, p)| !p.is_route()).map(|(i, _)| i).collect()
}

/// What the edits need of a chain's point, so the game's planning and the launcher's share them
pub trait Waypoint: Clone {
    fn at(&self) -> V3;
    fn set_at(&mut self, at: V3);
    fn is_route(&self) -> bool;
    fn roe(&self) -> (RoeMode, RoeSpeed);
    fn set_roe(&mut self, mode: RoeMode, speed: RoeSpeed);
    /// A point with no order
    fn bare(at: V3, route: bool, mode: RoeMode, speed: RoeSpeed) -> Self;
}

impl Waypoint for Point {
    fn at(&self) -> V3 {
        self.at
    }
    fn set_at(&mut self, at: V3) {
        // A point with no aim of its own looks where it stands
        if self.aim == self.at {
            self.aim = at;
        }
        self.at = at;
    }
    fn is_route(&self) -> bool {
        self.route
    }
    fn roe(&self) -> (RoeMode, RoeSpeed) {
        (self.mode, self.speed)
    }
    fn set_roe(&mut self, mode: RoeMode, speed: RoeSpeed) {
        (self.mode, self.speed) = (mode, speed);
    }
    fn bare(at: V3, route: bool, mode: RoeMode, speed: RoeSpeed) -> Point {
        Point { route, ..Point::go(at, mode, speed) }
    }
}

impl Waypoint for PlanPoint {
    fn at(&self) -> V3 {
        self.at
    }
    fn set_at(&mut self, at: V3) {
        self.at = at;
    }
    fn is_route(&self) -> bool {
        self.route
    }
    fn roe(&self) -> (RoeMode, RoeSpeed) {
        (self.mode, self.speed)
    }
    fn set_roe(&mut self, mode: RoeMode, speed: RoeSpeed) {
        (self.mode, self.speed) = (mode, speed);
    }
    fn bare(at: V3, route: bool, mode: RoeMode, speed: RoeSpeed) -> PlanPoint {
        PlanPoint { id: 0, at, route, mode, speed, orders: Vec::new() }
    }
}

/// Route points from a router's way, in the mode and speed of the waypoint they follow
fn routes<P: Waypoint>(way: Vec<V3>, mode: RoeMode, speed: RoeSpeed) -> impl Iterator<Item = P> {
    way.into_iter().map(move |at| P::bare(at, true, mode, speed))
}

/// The most waypoints a team holds (the largest team of the install has fewer)
pub const MOST_POINTS: usize = 512;

/// How far off the straight line a drawn stroke goes before it bends
const BEND: f32 = 0.5 * crate::grenade::UNITS_PER_METER;

/// How near two points of a stroke may be placed
pub const POINT_SPACING: f32 = 2.0 * crate::grenade::UNITS_PER_METER;

/// Why an edit was not made; the chain is as it was
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    NoFloor(V3),
    NoWay { from: V3, to: V3 },
    NotInStartZone,
    FirstPoint,
    NoPoint,
    TooMany,
}

/// A leg's way, or why there is none
fn leg(router: &mut dyn Router, from: V3, to: V3) -> Result<Vec<V3>, Refusal> {
    router.route(from, to).ok_or(Refusal::NoWay { from, to })
}

/// The record the waypoint `selected` (by place among the waypoints; none is the last) is at; none without waypoints
fn record_of<P: Waypoint>(pts: &[P], selected: Option<usize>) -> Option<usize> {
    let wps = waypoints(pts);
    let last = wps.len().checked_sub(1)?;
    Some(wps[selected.unwrap_or(last).min(last)])
}

/// Put waypoints at `spots` (not empty) after the record `after`, with its mode and speed; with no record the chain
/// is made anew, in the first mode and speed. New ways replace the records from it up to the next waypoint. The
/// last new one's record.
fn lay<P: Waypoint>(pts: &mut Vec<P>, after: Option<usize>, spots: &[V3], router: &mut dyn Router) -> Result<usize, Refusal> {
    let (mode, speed) = after.map_or((FIRST_MODE, FIRST_SPEED), |r| pts[r].roe());
    let mut prev = after.map(|r| pts[r].at());
    let next = after.and_then(|r| (r + 1..pts.len()).find(|&i| !pts[i].is_route()));
    let mut mid: Vec<P> = Vec::new();
    let mut last = 0;
    for &at in spots {
        if let Some(from) = prev {
            mid.extend(routes::<P>(leg(router, from, at)?, mode, speed));
        }
        last = mid.len();
        mid.push(P::bare(at, false, mode, speed));
        prev = Some(at);
    }
    if let (Some(n), Some(from)) = (next, prev) {
        mid.extend(routes::<P>(leg(router, from, pts[n].at())?, mode, speed));
    }
    match after {
        Some(r) => {
            let end = next.unwrap_or(pts.len());
            pts.splice(r + 1..end, mid);
            Ok(r + 1 + last)
        }
        None => {
            *pts = mid;
            Ok(last)
        }
    }
}

/// `lay` after the waypoint `selected`, giving the last new one's place among the waypoints
fn lay_after_waypoint<P: Waypoint>(pts: &mut Vec<P>, selected: Option<usize>, spots: &[V3], router: &mut dyn Router) -> Result<usize, Refusal> {
    let record = lay(pts, record_of(pts, selected), spots, router)?;
    Ok(waypoints(&pts[..record]).len())
}

/// Add a waypoint at `at` after the record `record`, a route point too (none: after the last waypoint), as the
/// original's planning map does: the way is laid from that record and on to the next waypoint. The new one's record;
/// none, and the chain as it was, when a way fails.
pub fn add_after_record<P: Waypoint>(pts: &mut Vec<P>, record: Option<usize>, at: V3, router: &mut dyn Router) -> Option<usize> {
    let at = router.free_spot(at);
    let after = record.filter(|&r| r < pts.len()).or_else(|| record_of(pts, None)).or_else(|| pts.len().checked_sub(1));
    lay(pts, after, &[at], router).ok()
}

/// Add a waypoint at `at` after the waypoint `selected` (by place among the waypoints; none is the
/// last), copying its mode and speed; a team with none gets the first mode and speed. The way from
/// the selected one to it, and from it to the one that followed, replaces the old route between
/// them. The new waypoint's place among the waypoints; none, and the chain as it was, when a way
/// fails.
pub fn add<P: Waypoint>(pts: &mut Vec<P>, selected: Option<usize>, at: V3, router: &mut dyn Router) -> Option<usize> {
    let at = router.free_spot(at);
    lay_after_waypoint(pts, selected, &[at], router).ok()
}

/// `add` for the launcher's page: the spot must have a floor, a first point must be in a start
/// zone (`zone`, true everywhere when the mission has none), and a refusal says why. With
/// `selected` a waypoint that another follows, this inserts on that leg.
pub fn try_add<P: Waypoint>(pts: &mut Vec<P>, selected: Option<usize>, at: V3, router: &mut dyn Router, zone: &dyn Fn(V3) -> bool) -> Result<usize, Refusal> {
    let at = router.floor(at).ok_or(Refusal::NoFloor(at))?;
    let count = waypoints(pts).len();
    if count == 0 && !zone(at) {
        return Err(Refusal::NotInStartZone);
    }
    if count >= MOST_POINTS {
        return Err(Refusal::TooMany);
    }
    lay_after_waypoint(pts, selected, &[at], router)
}

/// Move the waypoint `selected` to `at`: both its legs are found anew, or nothing changes. What it
/// has stays with it.
pub fn move_to<P: Waypoint>(pts: &mut Vec<P>, selected: usize, at: V3, router: &mut dyn Router, zone: &dyn Fn(V3) -> bool) -> Result<(), Refusal> {
    let wps = waypoints(pts);
    let &i = wps.get(selected).ok_or(Refusal::NoPoint)?;
    let at = router.floor(at).ok_or(Refusal::NoFloor(at))?;
    if selected == 0 && !zone(at) {
        return Err(Refusal::NotInStartZone);
    }
    let prev = selected.checked_sub(1).map(|k| wps[k]);
    let next = wps.get(selected + 1).copied();
    let before: Vec<P> = match prev {
        Some(p) => {
            let (mode, speed) = pts[p].roe();
            routes(leg(router, pts[p].at(), at)?, mode, speed).collect()
        }
        None => Vec::new(),
    };
    let after: Vec<P> = match next {
        Some(n) => {
            let (mode, speed) = pts[i].roe();
            routes(leg(router, at, pts[n].at())?, mode, speed).collect()
        }
        None => Vec::new(),
    };
    let mut point = pts[i].clone();
    point.set_at(at);
    let lo = prev.map_or(0, |p| p + 1);
    let hi = next.unwrap_or(pts.len());
    pts.splice(lo..hi, before.into_iter().chain(std::iter::once(point)).chain(after));
    Ok(())
}

fn apart(a: V3, b: V3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// How far `p` is from the segment `a` to `b`
fn off_line(p: V3, a: V3, b: V3) -> f32 {
    let ab: V3 = std::array::from_fn(|k| b[k] - a[k]);
    let len: f32 = ab.iter().map(|v| v * v).sum();
    let t = if len > 0.0 { ((0..3).map(|k| (p[k] - a[k]) * ab[k]).sum::<f32>() / len).clamp(0.0, 1.0) } else { 0.0 };
    apart(p, std::array::from_fn(|k| a[k] + ab[k] * t))
}

/// The points of a drawn stroke: its ends and where it bends, none within `POINT_SPACING` of the
/// one before it
pub fn bends(stroke: &[V3]) -> Vec<V3> {
    let Some(&first) = stroke.first() else { return Vec::new() };
    // Douglas and Peucker: keep the sample farthest from the straight line while it is off it
    let mut keep = vec![false; stroke.len()];
    let mut spans = vec![(0, stroke.len() - 1)];
    while let Some((a, b)) = spans.pop() {
        (keep[a], keep[b]) = (true, true);
        let off = |i: usize| off_line(stroke[i], stroke[a], stroke[b]);
        if let Some(i) = (a + 1..b).max_by(|&i, &j| off(i).total_cmp(&off(j))) {
            if off(i) > BEND {
                spans.extend([(a, i), (i, b)]);
            }
        }
    }
    let mut out = vec![first];
    for (i, &p) in stroke.iter().enumerate().skip(1).filter(|&(i, _)| keep[i]) {
        // The stroke's end takes the place of a bend too near it
        if i + 1 == stroke.len() {
            while out.len() > 1 && apart(p, out[out.len() - 1]) < POINT_SPACING {
                out.pop();
            }
        }
        if apart(p, out[out.len() - 1]) >= POINT_SPACING {
            out.push(p);
        }
    }
    out
}

/// A freehand stroke after the waypoint `selected` (none is the last): waypoints where it bends,
/// all of them or none. The last new one's place among the waypoints, or the selected one's when
/// the stroke goes nowhere.
pub fn draw<P: Waypoint>(pts: &mut Vec<P>, selected: Option<usize>, stroke: &[V3], router: &mut dyn Router, zone: &dyn Fn(V3) -> bool) -> Result<usize, Refusal> {
    let mut spots = bends(stroke);
    let wps = waypoints(pts);
    let from = wps.len().checked_sub(1).map(|last| selected.unwrap_or(last).min(last));
    if let Some(s) = from {
        // A stroke begun at the point it follows does not place a second one there
        let at = pts[wps[s]].at();
        let near = spots.iter().take_while(|&&p| apart(p, at) < POINT_SPACING).count();
        spots.drain(..near);
    }
    if spots.is_empty() {
        return from.ok_or(Refusal::NoPoint);
    }
    if wps.len() + spots.len() > MOST_POINTS {
        return Err(Refusal::TooMany);
    }
    let spots = spots.into_iter().map(|p| router.floor(p).ok_or(Refusal::NoFloor(p))).collect::<Result<Vec<_>, _>>()?;
    if from.is_none() && !zone(spots[0]) {
        return Err(Refusal::NotInStartZone);
    }
    lay_after_waypoint(pts, selected, &spots, router)
}

/// Set the mode, the speed or both on the waypoints `from` to `to` (past the end: to the last)
pub fn set_roe<P: Waypoint>(pts: &mut [P], from: usize, to: usize, mode: Option<RoeMode>, speed: Option<RoeSpeed>) -> Result<(), Refusal> {
    let wps = waypoints(pts);
    if from >= wps.len() || to < from {
        return Err(Refusal::NoPoint);
    }
    // The route points after a waypoint are in its mode and speed
    let lo = wps[from];
    let hi = to.checked_add(1).and_then(|k| wps.get(k).copied()).unwrap_or(pts.len());
    for p in &mut pts[lo..hi] {
        let (m, s) = p.roe();
        p.set_roe(mode.unwrap_or(m), speed.unwrap_or(s));
    }
    Ok(())
}

/// Give a team another's way, with its mode and speed and none of its orders; its own goes
pub fn copy_route<P: Waypoint>(from: &[P], to: &mut Vec<P>, zone: &dyn Fn(V3) -> bool) -> Result<(), Refusal> {
    let first = from.first().ok_or(Refusal::NoPoint)?;
    if !zone(first.at()) {
        return Err(Refusal::NotInStartZone);
    }
    *to = from.iter().map(|p| {
        let (mode, speed) = p.roe();
        P::bare(p.at(), p.is_route(), mode, speed)
    }).collect();
    Ok(())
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
pub fn delete<P: Waypoint>(pts: &mut Vec<P>, selected: usize, forward: bool, router: &mut dyn Router) -> Deleted {
    try_delete(pts, selected, forward, router).map_or(Deleted::Refused, Deleted::Gone)
}

/// `delete` that says why it did not
pub fn try_delete<P: Waypoint>(pts: &mut Vec<P>, selected: usize, forward: bool, router: &mut dyn Router) -> Result<Option<usize>, Refusal> {
    let wps = waypoints(pts);
    if selected >= wps.len() {
        return Err(Refusal::NoPoint);
    }
    let prev = selected.checked_sub(1).map(|k| wps[k]);
    let next = wps.get(selected + 1).copied();
    // The first waypoint stays while another follows it, and the first record while any record
    // follows it, a route record too
    if (prev.is_none() && next.is_some()) || (wps[selected] == 0 && pts.len() > 1) {
        return Err(Refusal::FirstPoint);
    }
    let lo = prev.map_or(0, |p| p + 1);
    let hi = next.unwrap_or(pts.len());
    let join: Vec<P> = match (prev, next) {
        (Some(p), Some(n)) => {
            let (mode, speed) = pts[p].roe();
            routes(leg(router, pts[p].at(), pts[n].at())?, mode, speed).collect()
        }
        _ => Vec::new(),
    };
    pts.splice(lo..hi, join);
    let (before, after) = (selected.checked_sub(1), next.map(|_| selected));
    Ok(if forward { after.or(before) } else { before.or(after) })
}

/// Delete every waypoint of the team
pub fn delete_all<P>(pts: &mut Vec<P>) {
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
        let mut pts: Vec<Point> = Vec::new();
        assert_eq!(add(&mut pts, None, at(1.0), &mut Walled), Some(0));
        assert_eq!((pts[0].mode, pts[0].speed), (RoeMode::Engage, RoeSpeed::Normal));
    }

    #[test]
    fn a_waypoint_goes_after_the_selected_one_with_its_mode_and_speed() {
        let mut pts: Vec<Point> = Vec::new();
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
        let mut pts: Vec<Point> = Vec::new();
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
        let mut pts: Vec<Point> = Vec::new();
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
        let mut pts: Vec<Point> = Vec::new();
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
        let mut pts: Vec<Point> = Vec::new();
        for x in [1.0, 2.0, 3.0] {
            add(&mut pts, None, at(x), &mut Straight);
        }
        assert_eq!(delete(&mut pts, 1, false, &mut Straight), Deleted::Gone(Some(0)));
    }

    #[test]
    fn the_first_waypoint_stays_while_another_follows() {
        let mut pts: Vec<Point> = Vec::new();
        for x in [1.0, 2.0] {
            add(&mut pts, None, at(x), &mut Straight);
        }
        let before = pts.clone();
        assert_eq!(delete(&mut pts, 0, true, &mut Straight), Deleted::Refused);
        assert_eq!(pts, before);
    }

    #[test]
    fn a_delete_whose_neighbours_cannot_be_joined_is_refused() {
        let mut pts: Vec<Point> = Vec::new();
        for x in [1.0, 2.0, 3.0] {
            add(&mut pts, None, at(x), &mut Straight);
        }
        let before = pts.clone();
        assert_eq!(delete(&mut pts, 1, true, &mut Walled), Deleted::Refused);
        assert_eq!(pts, before);
    }

    #[test]
    fn delete_all_leaves_none() {
        let mut pts: Vec<Point> = Vec::new();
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

    // The way is laid from the selected record itself, a route point too: the records between it and the next
    // waypoint go, and the new point is laid on to that waypoint, in the selected record's mode and speed
    #[test]
    fn a_waypoint_added_after_a_route_point_keeps_the_way_up_to_it() {
        let mut pts = vec![
            Point::bare(at(0.0), false, RoeMode::Engage, RoeSpeed::Normal),
            Point::bare(at(1.0), true, RoeMode::Recon, RoeSpeed::Blitz),
            Point::bare(at(2.0), true, RoeMode::Engage, RoeSpeed::Normal),
            Point::bare(at(9.0), false, RoeMode::Engage, RoeSpeed::Normal),
        ];
        let mut ways = Table(vec![(at(1.0), at(5.0), vec![at(3.0)]), (at(5.0), at(9.0), vec![at(7.0)])]);
        assert_eq!(add_after_record(&mut pts, Some(1), at(5.0), &mut ways), Some(3));
        assert_eq!(xs(&pts), [(0.0, false), (1.0, true), (3.0, true), (5.0, false), (7.0, true), (9.0, false)]);
        assert_eq!((pts[2].mode, pts[3].mode, pts[3].speed, pts[4].mode), (RoeMode::Recon, RoeMode::Recon, RoeSpeed::Blitz, RoeMode::Recon));
        // With none selected it goes after the last waypoint, and a team of route points alone keeps them
        let mut lone = vec![Point::bare(at(1.0), true, RoeMode::Engage, RoeSpeed::Normal)];
        assert_eq!(add_after_record(&mut lone, None, at(4.0), &mut Straight), Some(1));
        assert_eq!(xs(&lone), [(1.0, true), (4.0, false)]);
    }

    // The start's heading stays while the first point has not moved
    #[test]
    fn a_stored_chain_keeps_the_starts_heading_while_its_first_point_stays() {
        let mut team = Team { number: 0, starts: Vec::new(), steps: Vec::new(), orders: Vec::new(), has_plan: false };
        let mut pts = chain(&team);
        add(&mut pts, None, at(1.0), &mut Straight);
        store(&mut team, &pts);
        team.starts = vec![(at(1.0), 64)];
        add(&mut pts, None, at(4.0), &mut Straight);
        store(&mut team, &pts);
        assert_eq!(team.starts, vec![(at(1.0), 64)]);
        // Moved, it faces as a new point does
        pts[0].set_at(at(2.0));
        store(&mut team, &pts);
        assert_eq!(team.starts, vec![(at(2.0), 0)]);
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
        let mut pts: Vec<Point> = Vec::new();
        assert_eq!(add(&mut pts, None, at(10.0), &mut Nudged), Some(0));
        assert_eq!(pts[0].at, at(50.0));
        assert_eq!(add(&mut pts, Some(0), at(110.0), &mut Nudged), Some(1));
        assert_eq!(pts[1].at, at(100.0), "route uses the nudged spots");
        assert_eq!(pts[2].at, at(150.0));
    }

    /// Ways are straight; a spot with `x` past 100 has no floor, and no way crosses `x` 50 to 60
    struct Room;

    impl Router for Room {
        fn floor(&self, p: V3) -> Option<V3> {
            (p[0].abs() <= 10_000.0).then_some(p)
        }
        fn route(&mut self, from: V3, to: V3) -> Option<Vec<V3>> {
            (from[1] == to[1]).then(Vec::new)
        }
    }

    fn any(_: V3) -> bool {
        true
    }

    fn line(at_x: &[f32]) -> Vec<Point> {
        let mut pts: Vec<Point> = Vec::new();
        for &x in at_x {
            add(&mut pts, None, at(x), &mut Straight);
        }
        pts
    }

    #[test]
    fn a_refusal_says_why_and_changes_nothing() {
        let mut pts = line(&[1.0, 2.0]);
        let before = pts.clone();
        assert_eq!(try_add(&mut pts, None, [20_000.0, 0.0, 0.0], &mut Room, &any), Err(Refusal::NoFloor([20_000.0, 0.0, 0.0])));
        assert_eq!(try_add(&mut pts, None, [3.0, 7.0, 0.0], &mut Room, &any), Err(Refusal::NoWay { from: at(2.0), to: [3.0, 7.0, 0.0] }));
        assert_eq!(try_delete(&mut pts, 0, true, &mut Room), Err(Refusal::FirstPoint));
        assert_eq!(try_delete(&mut pts, 5, true, &mut Room), Err(Refusal::NoPoint));
        assert_eq!(pts, before);
        let mut pts = line(&[1.0, 2.0, 3.0]);
        assert_eq!(try_delete(&mut pts, 1, true, &mut Walled), Err(Refusal::NoWay { from: at(1.0), to: at(3.0) }));
    }

    #[test]
    fn the_first_point_must_be_in_a_start_zone() {
        let zone = |p: V3| p[0] < 10.0;
        let mut pts: Vec<Point> = Vec::new();
        assert_eq!(try_add(&mut pts, None, at(20.0), &mut Straight, &zone), Err(Refusal::NotInStartZone));
        assert!(pts.is_empty());
        assert_eq!(try_add(&mut pts, None, at(1.0), &mut Straight, &zone), Ok(0));
        // Later points may be anywhere
        assert_eq!(try_add(&mut pts, None, at(20.0), &mut Straight, &zone), Ok(1));
        assert_eq!(move_to(&mut pts, 0, at(30.0), &mut Straight, &zone), Err(Refusal::NotInStartZone));
        assert_eq!(move_to(&mut pts, 1, at(30.0), &mut Straight, &zone), Ok(()));
        assert_eq!(draw(&mut Vec::<Point>::new(), None, &[at(900.0), at(1500.0)], &mut Straight, &zone), Err(Refusal::NotInStartZone));
        let mut other: Vec<Point> = Vec::new();
        assert_eq!(copy_route(&pts, &mut other, &|p| p[0] > 10.0), Err(Refusal::NotInStartZone));
        assert!(other.is_empty());
    }

    #[test]
    fn a_moved_point_gets_two_new_legs_and_keeps_what_it_has() {
        let mut pts = line(&[1.0, 2.0, 3.0]);
        pts[1].code = 2;
        pts[1].action = Action::Snipe;
        pts[1].aim = at(99.0);
        pts[1].mode = RoeMode::Recon;
        let mut table = Table(vec![(at(1.0), at(7.0), vec![at(5.0)]), (at(7.0), at(3.0), vec![at(4.0)])]);
        assert_eq!(move_to(&mut pts, 1, at(7.0), &mut table, &any), Ok(()));
        assert_eq!(xs(&pts), [(1.0, false), (5.0, true), (7.0, false), (4.0, true), (3.0, false)]);
        assert_eq!((pts[2].code, pts[2].aim, pts[2].mode), (2, at(99.0), RoeMode::Recon));
        // One leg not found: nothing changes
        let before = pts.clone();
        let mut half = Table(vec![(at(1.0), at(8.0), vec![])]);
        assert_eq!(move_to(&mut pts, 1, at(8.0), &mut half, &any), Err(Refusal::NoWay { from: at(8.0), to: at(3.0) }));
        assert_eq!(pts, before);
        // A point with no aim of its own takes its look with it
        assert_eq!(move_to(&mut pts, 2, at(9.0), &mut Straight, &any), Ok(()));
        assert_eq!(pts.last().unwrap().aim, at(9.0));
    }

    #[test]
    fn a_stroke_places_points_where_the_way_bends_two_metres_apart_at_least() {
        // Along +x to 1000, then along +z to 1000, sampled every 10
        let mut stroke: Vec<V3> = (0..=100).map(|i| [i as f32 * 10.0, 0.0, 0.0]).collect();
        stroke.extend((1..=100).map(|i| [1000.0, 0.0, i as f32 * 10.0]));
        let mut pts: Vec<Point> = Vec::new();
        assert_eq!(draw(&mut pts, None, &stroke, &mut Straight, &any), Ok(2));
        assert_eq!(pts.iter().map(|p| p.at).collect::<Vec<_>>(), [at(0.0), at(1000.0), [1000.0, 0.0, 1000.0]]);
        // A zigzag of bends 50 apart gives points no nearer than 2 m
        let zigzag: Vec<V3> = (0..=40).map(|i| [i as f32 * 50.0, 0.0, if i % 2 == 0 { 0.0 } else { 120.0 }]).collect();
        let mut pts: Vec<Point> = Vec::new();
        draw(&mut pts, None, &zigzag, &mut Straight, &any).unwrap();
        for w in pts.windows(2) {
            let d = (0..3).map(|k| (w[1].at[k] - w[0].at[k]).powi(2)).sum::<f32>().sqrt();
            assert!(d >= POINT_SPACING, "{d}");
        }
        assert_eq!(pts.last().unwrap().at, *zigzag.last().unwrap(), "the stroke's end is kept");
    }

    #[test]
    fn a_stroke_goes_after_the_selected_point_with_its_roe_and_is_all_or_nothing() {
        let mut pts = line(&[0.0, 3000.0]);
        pts[0].speed = RoeSpeed::Blitz;
        let stroke = [at(10.0), at(1000.0), [1000.0, 0.0, 900.0]];
        assert_eq!(draw(&mut pts, Some(0), &stroke, &mut Straight, &any), Ok(2));
        assert_eq!(pts.iter().map(|p| p.at).collect::<Vec<_>>(), [at(0.0), at(1000.0), [1000.0, 0.0, 900.0], at(3000.0)]);
        assert_eq!(pts[1].speed, RoeSpeed::Blitz);
        let before = pts.clone();
        let stroke = [at(100.0), [500.0, 7.0, 0.0]];
        assert!(matches!(draw(&mut pts, None, &stroke, &mut Room, &any), Err(Refusal::NoWay { .. })));
        assert_eq!(pts, before);
        // A stroke that goes nowhere adds nothing
        assert_eq!(draw(&mut pts, Some(0), &[at(0.0), at(20.0)], &mut Straight, &any), Ok(0));
        assert_eq!(pts, before);
    }

    #[test]
    fn a_stretch_of_roe_is_set_in_one_go() {
        let mut pts = line(&[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(set_roe(&mut pts, 1, 2, Some(RoeMode::Recon), None), Ok(()));
        assert_eq!(pts.iter().map(|p| p.mode == RoeMode::Recon).collect::<Vec<_>>(), [false, true, true, false]);
        assert!(pts.iter().all(|p| p.speed == RoeSpeed::Normal));
        assert_eq!(set_roe(&mut pts, 2, usize::MAX, None, Some(RoeSpeed::Blitz)), Ok(()));
        assert_eq!(pts.iter().map(|p| p.speed == RoeSpeed::Blitz).collect::<Vec<_>>(), [false, false, true, true]);
        assert_eq!(set_roe(&mut pts, 7, 9, None, Some(RoeSpeed::Blitz)), Err(Refusal::NoPoint));
    }

    #[test]
    fn a_copied_route_has_the_way_and_the_roe_and_no_orders() {
        let mut pts = line(&[1.0]);
        add(&mut pts, None, at(9.0), &mut Table(vec![(at(1.0), at(9.0), vec![at(5.0)])]));
        pts[0].code = 1;
        pts[2].mode = RoeMode::Escort;
        let mut to = line(&[50.0]);
        assert_eq!(copy_route(&pts, &mut to, &any), Ok(()));
        assert_eq!(xs(&to), xs(&pts));
        assert_eq!((to[0].code, to[2].mode), (-1, RoeMode::Escort));
        assert_eq!(copy_route(&Vec::<Point>::new(), &mut to, &any), Err(Refusal::NoPoint));
    }

    #[test]
    fn orders_and_ids_stay_with_their_points() {
        use crate::plan::orders::{tests as o, Kept, PlanDoc, Target, Trigger, What};
        let mut doc = PlanDoc::from_plan(o::plan(&[(1, "MoveTo 1 0 0 0\nBreachDoor 500 0 0 -1\nMoveTo 900 0 0 0")]));
        let breach = Kept::Known(o::order(What::Breach, Target::None, Trigger::Now, None));
        // Insert on the first leg, move the breach, delete the insert
        doc.edit(1, |p| try_add(p, Some(0), at(300.0), &mut Straight, &any)).unwrap();
        assert_eq!(doc.route(1).unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), [1, 4, 2, 3]);
        doc.edit(1, |p| move_to(p, 2, at(600.0), &mut Straight, &any)).unwrap();
        doc.edit(1, |p| try_delete(p, 1, true, &mut Straight)).unwrap();
        let r = doc.route(1).unwrap();
        assert_eq!(r.iter().map(|p| p.id).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!((r[1].at, r[1].orders.clone()), (at(600.0), vec![breach]));
        // A copied route's points are new ones
        let from = doc.route(1).unwrap().to_vec();
        doc.edit(2, |p| copy_route(&from, p, &any)).unwrap();
        assert_eq!(doc.route(2).unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), [5, 6, 7]);
    }
}
