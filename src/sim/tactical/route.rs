//! Ways over the nav mesh: a search from polygon to polygon, the string pulled tight through
//! the crossings it found, and, when the goal cannot be reached, the way to the place nearest it.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::collision::CollisionWorld;
use crate::sim::nav::{leg_parts, Grid, CELL, SHUT_DOOR, STEP};

use super::mesh::{Link, LinkKind, NavMesh};

type V3 = [f32; 3];

/// ours: the most polygons one search may open (all its tries together, each polygon once
/// however many ways into it are opened): a guard against a search gone wrong, above the largest
/// part of any stock level (cl06, 7884 polygons), so a search there is never cut short
pub const MAX_EXPANDED: usize = 8192;

/// A place a way makes for in turn
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathPoint {
    pub at: V3,
    /// The doorway or ladder the leg into this point crosses
    pub via: Option<LinkKind>,
    /// The way bends here round a wall's corner
    pub corner: bool,
}

/// How far a way got
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reached {
    Goal,
    /// Nothing open joins the goal, or a leg on to it could not be made to fit: the way ends
    /// at the reachable place nearest it (or before that leg), `gap` short of it across the floor
    Closest { gap: f32 },
    /// The search opened `MAX_EXPANDED` polygons first: the way ends at the place nearest the
    /// goal of the polygons it reached
    Truncated { gap: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshPath {
    pub points: Vec<PathPoint>,
    pub reached: Reached,
    /// The polygons the search opened
    pub expanded: usize,
}

/// A crossing on the way, as the string is pulled through it
struct Gate<'a> {
    /// Its ends as walked through it, left then right, a walk's pulled in from the walls
    left: V3,
    right: V3,
    /// The ends before pulling in, where the walls are
    raw: [V3; 2],
    /// None for the way's start and end
    link: Option<&'a Link>,
    /// The polygon the way goes on in past it
    after: u32,
    /// The middle of the crossing, on the floor
    middle: V3,
    /// Its link's index in the mesh's links (none for the start and end)
    index: usize,
}

impl Gate<'_> {
    fn point(at: V3, after: u32) -> Gate<'static> {
        Gate { left: at, right: at, raw: [at, at], link: None, after, middle: at, index: usize::MAX }
    }
}

/// A way into a polygon the search reached: how it is seen, the least the whole way can cost
/// through it, and the way in before it
#[derive(Clone, Copy)]
struct Way {
    node: usize,
    cost: f32,
    seen: Seen,
    came: usize,
    hops: u32,
}

/// A point of the way, with the gate it is at
#[derive(Clone, Copy)]
struct Stop {
    point: PathPoint,
    gate: usize,
    /// The leg into it is half of one of the grid's own edges across a doorway, made sure of
    /// when the grid was built
    step: bool,
}

/// A leg that could not be made to fit, the gates it lies between, and its ends
struct Misfit {
    gates: (usize, usize),
    from: V3,
    to: V3,
}

/// A cost that orders as a float does, for the heap
#[derive(Clone, Copy, PartialEq)]
struct Cost(f32);

impl Eq for Cost {}

impl PartialOrd for Cost {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Cost {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

fn dist(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub(crate) fn lerp(a: V3, b: V3, t: f32) -> V3 {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

/// Across the floor, how far `b` is turned anticlockwise from `a`, seen from `o` (x then z)
fn cross(o: V3, a: V3, b: V3) -> f32 {
    (a[0] - o[0]) * (b[2] - o[2]) - (a[2] - o[2]) * (b[0] - o[0])
}

fn same(a: V3, b: V3) -> bool {
    flat(a, b) < 0.001
}

/// How far along `a` to `b` the line through `p` and `q` crosses it, within the two
fn crossing(p: V3, q: V3, a: V3, b: V3) -> f32 {
    let (sa, sb) = (cross(p, q, a), cross(p, q, b));
    if (sa - sb).abs() < 1e-6 { 0.5 } else { (sa / (sa - sb)).clamp(0.0, 1.0) }
}

/// How a polygon is entered: through the stretch `low` to `high` of a crossing, seen in a
/// straight line from `root`, the last place the way bends, which it costs `base` to reach
#[derive(Clone, Copy)]
struct Seen {
    root: V3,
    base: f32,
    low: V3,
    high: V3,
}

/// ours: how far across the floor a point may stray out of sight and still count as seen
const SIGHT_SLACK: f32 = 0.01;
/// ours: how much shorter a way into a polygon must be to open it again, well over what the
/// sight slack can make a way seem shorter by
const REOPEN: f32 = 0.5;
/// ours: how many times a way is found again with the crossings shut beside legs that could not
/// be made to fit; each search is small, and a level has few such crossings
const RETRIES: usize = 3;

/// The part of a to b where `f`, straight along it, is not below zero, as how far along it
fn not_below(a: V3, b: V3, f: impl Fn(V3) -> f32) -> (f32, f32) {
    let (fa, fb) = (f(a), f(b));
    if fa >= 0.0 && fb >= 0.0 {
        (0.0, 1.0)
    } else if fa < 0.0 && fb < 0.0 {
        (1.0, 0.0)
    } else if fa < 0.0 {
        (fa / (fa - fb), 1.0)
    } else {
        (0.0, fa / (fa - fb))
    }
}

impl Seen {
    /// Whether the root is on the stretch itself (the start, the foot of a climb, or a bend at
    /// one of its ends): all the polygon past it is then in sight, as it is convex
    fn on_stretch(&self) -> bool {
        let (root, low, high) = (self.root, self.low, self.high);
        let length = flat(low, high);
        if length < 0.001 {
            return same(root, low);
        }
        cross(low, high, root).abs() <= SIGHT_SLACK * length && flat(low, root) + flat(root, high) <= length + 0.01
    }

    /// The part of `a` to `b` in sight from the root through the stretch
    fn through(&self, a: V3, b: V3) -> Option<(V3, V3)> {
        self.ahead(a, b)[0].map(|s| (s.low, s.high))
    }

    /// The ways on into the polygon past the crossing opening `a` to `b`: through the part in
    /// sight from the root, and through the part out of sight before and after it, each
    /// bending first at the end of the stretch on its side. Only what lies
    /// past the stretch, away from the root, is on the way.
    fn ahead(&self, a: V3, b: V3) -> [Option<Seen>; 3] {
        let (root, low, high) = (self.root, self.low, self.high);
        // The part from t0 to t1 of the opening
        let part = |t0: f32, t1: f32, root: V3, base: f32| Seen {
            root,
            base,
            low: lerp(a, b, t0),
            high: lerp(a, b, t1),
        };
        if self.on_stretch() {
            return [Some(part(0.0, 1.0, root, self.base)), None, None];
        }
        // A way bending at the stretch's end `end` (0 low, 1 high)
        let bent = |end: usize, t0: f32, t1: f32| {
            let at = [low, high][end];
            Some(part(t0, t1, at, self.base + flat(root, at)))
        };
        let side = cross(root, low, high);
        if side.abs() <= 1e-4 * flat(root, low).max(1.0) * flat(root, high).max(1.0) {
            // The stretch end on to the root: in sight along its line only, where that crosses
            // past the stretch's nearer end
            let (near, far) = if flat(root, low) <= flat(root, high) { (0, 1) } else { (1, 0) };
            let (near_at, far_at) = ([low, high][near], [low, high][far]);
            let length = flat(root, far_at).max(0.001);
            let along = |x: V3| ((x[0] - root[0]) * (far_at[0] - root[0]) + (x[2] - root[2]) * (far_at[2] - root[2])) / length;
            let (ca, cb) = (cross(root, far_at, a), cross(root, far_at, b));
            let slack = SIGHT_SLACK * length;
            let t = crossing(root, far_at, a, b);
            let crosses = !((ca > slack && cb > slack) || (ca < -slack && cb < -slack));
            let in_sight = crosses && along(lerp(a, b, t)) >= flat(root, near_at) - 0.01;
            return [
                if in_sight { Some(part(t, t, root, self.base)) } else { None },
                if t > 0.0 { bent(far, 0.0, t) } else { None },
                if t < 1.0 { bent(far, t, 1.0) } else { None },
            ];
        }
        // Past the stretch's line, on the side away from the root
        let away = -cross(low, high, root).signum();
        let (f0, f1) = not_below(a, b, |x| away * cross(low, high, x) + SIGHT_SLACK * flat(low, high));
        if f0 > f1 {
            return [None, None, None];
        }
        // Within that, how far along the opening, and how far inside the line from the root
        // through each end of the stretch a point is
        let along = |t: f32| f0 + t * (f1 - f0);
        let (a1, b1) = (lerp(a, b, f0), lerp(a, b, f1));
        let s = side.signum();
        let inside = |end: V3, sign: f32, x: V3| sign * cross(root, end, x) + SIGHT_SLACK * flat(root, end);
        let (l0, l1) = not_below(a1, b1, |x| inside(low, s, x));
        let (h0, h1) = not_below(a1, b1, |x| inside(high, -s, x));
        let (v0, v1) = (l0.max(h0), l1.min(h1));
        let side_of = |t: f32| if inside(low, s, lerp(a1, b1, t)) < 0.0 { 0 } else { 1 };
        if v0 <= v1 {
            [
                Some(part(along(v0), along(v1), root, self.base)),
                if v0 > 1e-4 { bent(side_of(0.0), along(0.0), along(v0)) } else { None },
                if v1 < 1.0 - 1e-4 { bent(side_of(1.0), along(v1), along(1.0)) } else { None },
            ]
        } else {
            // None in sight: split between the two sides
            let (e0, e1) = (side_of(0.0), side_of(1.0));
            if e0 == e1 {
                [None, bent(e0, along(0.0), along(1.0)), None]
            } else {
                let middle = ((v0 + v1) / 2.0).clamp(0.0, 1.0);
                [None, bent(e0, along(0.0), along(middle)), bent(e1, along(middle), along(1.0))]
            }
        }
    }

    /// The shortest way from the root through the stretch on to `goal`: through the point of the
    /// stretch where the straight line to the goal (or to its mirror image, when the goal is on
    /// the root's side of the stretch's line) crosses it, or the nearer end
    fn toward(&self, goal: V3) -> f32 {
        let (root, low, high) = (self.root, self.low, self.high);
        let mut aim = goal;
        let (sr, sg) = (cross(low, high, root), cross(low, high, goal));
        let length = flat(low, high);
        if length > 0.001 && sr * sg > 0.0 {
            // The goal mirrored across the line through the stretch
            let (ux, uz) = ((high[0] - low[0]) / length, (high[2] - low[2]) / length);
            let along = (goal[0] - low[0]) * ux + (goal[2] - low[2]) * uz;
            let (fx, fz) = (low[0] + along * ux, low[2] + along * uz);
            aim = [2.0 * fx - goal[0], goal[1], 2.0 * fz - goal[2]];
        }
        let at = lerp(low, high, crossing(root, aim, low, high));
        flat(root, at) + flat(at, goal)
    }

    /// The way on from the root to `at` through the stretch: straight if it is in sight, else
    /// bending at the nearer end
    fn reach(&self, at: V3) -> f32 {
        if self.through(at, at).is_some() {
            flat(self.root, at)
        } else {
            (flat(self.root, self.low) + flat(self.low, at)).min(flat(self.root, self.high) + flat(self.high, at))
        }
    }
}

/// ours: how many times a leg that does not fit is split, at the crossings it skipped or
/// halfway across its polygon's floor, before it is kept as it is (a 16-cell polygon's
/// diagonal halves to under a cell in five)
const MAX_SPLITS: u32 = 8;

/// The string pulled tight from the first gate to the last through those between, each a pair
/// of ends left and right: the gates it bends at, and at which end (0 left, 1 right)
fn funnel(gates: &[(V3, V3)]) -> Vec<(usize, usize)> {
    let mut bends = Vec::new();
    let mut apex = gates[0].0;
    let (mut left, mut right, mut on_left, mut on_right) = (gates[0].0, gates[0].1, 0, 0);
    let mut i = 1;
    while i < gates.len() {
        let (l, r) = gates[i];
        // The right side closes in, unless it crosses the left: then the string bends there
        if cross(apex, right, r) >= 0.0 {
            if same(apex, right) || cross(apex, left, r) < 0.0 {
                (right, on_right) = (r, i);
            } else {
                bends.push((on_left, 0));
                apex = left;
                (right, on_right) = (left, on_left);
                i = on_left + 1;
                continue;
            }
        }
        if cross(apex, left, l) <= 0.0 {
            if same(apex, left) || cross(apex, right, l) > 0.0 {
                (left, on_left) = (l, i);
            } else {
                bends.push((on_right, 1));
                apex = right;
                (left, on_left) = (right, on_right);
                i = on_right + 1;
                continue;
            }
        }
        i += 1;
    }
    bends
}

/// Work counted out for a search, never timed (so a slice is the same on every machine): the
/// ways into polygons taken off a search's open set, and the body checks made along legs and
/// attaches. A body check is one point where a body is made sure to fit, or one line made sure
/// to be clear of glass: a straight leg takes one for its glass and one for each `FIT_EVERY`
/// along it (`nav::leg_parts`), and a grid attach of a way's end the same for each place it
/// tries. So a long leg costs in proportion to its length, and it is checked over as many
/// slices as its checks need: no slice does more than it is given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub expansions: u32,
    pub body_checks: u32,
}

impl Work {
    /// As much work as a search can use: the whole search at once
    pub const UNLIMITED: Work = Work { expansions: u32::MAX, body_checks: u32::MAX };

    /// The work done, from `before` to now
    pub fn spent_since(self, before: Work) -> Work {
        Work { expansions: before.expansions - self.expansions, body_checks: before.body_checks - self.body_checks }
    }

    pub fn is_empty(self) -> bool {
        self.expansions == 0 && self.body_checks == 0
    }
}

/// Whether a body fits along a straight leg, asked in parts: `parts(p, q)` is how many the leg
/// from `p` to `q` has (the body checks it takes), and `fits(p, q, k)` whether the parts in the
/// range `k` pass. The leg fits when all of them do, so its answer is the same however its
/// parts are asked.
pub trait LegCheck {
    fn parts(&self, p: V3, q: V3) -> u32;
    fn fits(&self, p: V3, q: V3, parts: std::ops::Range<u32>) -> bool;
}

/// A leg asked whole, by a function, as one part (what `NavMesh::route` asks with)
pub struct WholeLeg<F>(pub F);

impl<F: Fn(V3, V3) -> bool> LegCheck for WholeLeg<F> {
    fn parts(&self, _: V3, _: V3) -> u32 {
        1
    }

    fn fits(&self, p: V3, q: V3, _: std::ops::Range<u32>) -> bool {
        (self.0)(p, q)
    }
}

/// The leg `NavMesh::path` asks (`Grid::leg_fits` and clear of glass), a body check a part
/// (`Grid::leg_part_fits`)
pub struct GridLeg<'a> {
    pub grid: &'a Grid,
    pub world: &'a CollisionWorld,
}

impl LegCheck for GridLeg<'_> {
    fn parts(&self, p: V3, q: V3) -> u32 {
        leg_parts(p, q)
    }

    fn fits(&self, p: V3, q: V3, parts: std::ops::Range<u32>) -> bool {
        self.grid.leg_part_fits(self.world, p, q, parts)
    }
}

/// How a leg stands in a search's record of the legs asked: its answer, or how many of its
/// parts have passed so far
#[derive(Clone, Copy)]
enum LegAsked {
    Fits(bool),
    PassedUpTo(u32),
}

/// The links of glass that are open: those whose every pane is broken
pub(crate) fn glass_open(world: &CollisionWorld) -> impl Fn(&Link) -> bool + '_ {
    |l: &Link| l.panes.iter().all(|&p| world.pane_broken(p))
}

/// A way that reached the place its goal's feet attached to goes on to the feet themselves:
/// a body fits from there to that place
pub(crate) fn on_to_feet(path: &mut MeshPath, to: V3) {
    if path.reached == Reached::Goal && path.points.last().is_some_and(|p| p.at != to) {
        path.points.push(PathPoint { at: to, via: None, corner: false });
    }
}

/// One try's A* as it stands between slices: the ways into polygons reached, where each is
/// kept, and those still to be taken
struct Search {
    slot: Vec<u32>,
    ways: Vec<Way>,
    open_set: BinaryHeap<Reverse<(Cost, Reverse<u32>, usize, Cost)>>,
    found: Option<usize>,
    truncated: bool,
}

/// One try's way as it stands between slices: its crossings, the string's stops, and the legs
/// fitted so far
struct Fitting {
    chain: Vec<usize>,
    end: V3,
    reached: Reached,
    stops: Vec<Stop>,
    /// The next stop to fit the leg into
    next: usize,
    fitted: Vec<Stop>,
    misfits: Vec<Misfit>,
}

enum Stage {
    /// Nothing done yet: where the goal is made for is still to be found
    Aim,
    Search(Box<Search>),
    Fit(Box<Fitting>),
    Done(Option<MeshPath>),
}

/// `NavMesh::route` worked a slice at a time: each `step` does at most the `Work` it is given
/// and leaves the search where it stopped (the open set and the ways reached, the try, the legs
/// fitted), so the way it ends with is the one `route` gives for the same question, however the
/// work is sliced. A leg asked is kept by its ends, with its answer or the parts of it that have
/// passed so far: when a slice runs out of body checks part way through one stop's legs (or
/// part way along one leg), that stop starts again in the next slice, its legs already asked
/// answered as before and the leg cut short checked on from where it stopped.
pub struct RouteSearch {
    from: (u32, V3),
    to: (Option<u32>, V3),
    aim: (Option<u32>, V3),
    shut: Vec<bool>,
    cap: usize,
    opened: Vec<bool>,
    count: usize,
    shunned: Vec<usize>,
    best: Option<(MeshPath, Vec<(V3, V3)>)>,
    tries: usize,
    stage: Stage,
    /// Each leg asked, by its ends' bits, and whether a body fits along it (or how far its
    /// check has got)
    legs: std::cell::RefCell<std::collections::HashMap<[u32; 6], LegAsked>>,
}

impl RouteSearch {
    /// The search for a way from point `from.1` in polygon `from.0` to `to` (see `route`), with
    /// the doorways `shut` as they are now
    pub fn new(from: (u32, V3), to: (Option<u32>, V3), shut: &[bool]) -> RouteSearch {
        RouteSearch::with_cap(from, to, shut, MAX_EXPANDED)
    }

    fn with_cap(from: (u32, V3), to: (Option<u32>, V3), shut: &[bool], cap: usize) -> RouteSearch {
        RouteSearch {
            from, to, aim: to, shut: shut.to_vec(), cap, opened: Vec::new(), count: 0, shunned: Vec::new(), best: None,
            tries: 0, stage: Stage::Aim, legs: Default::default(),
        }
    }

    /// Whether the way is found
    pub fn done(&self) -> bool {
        matches!(self.stage, Stage::Done(_))
    }

    /// The way, once found (once only)
    pub fn take(&mut self) -> Option<MeshPath> {
        match &mut self.stage {
            Stage::Done(path) => path.take(),
            _ => None,
        }
    }

    /// Work on, taking what is done out of `work`, until the way is found (true) or the work
    /// runs out (false). `open` as for `route`; `leg` as `route`'s, asked a part at a time.
    pub fn step(&mut self, mesh: &NavMesh, open: &impl Fn(&Link) -> bool, leg: &impl LegCheck, work: &mut Work) -> bool {
        loop {
            match &mut self.stage {
                Stage::Done(_) => return true,
                Stage::Aim => {
                    self.aim = mesh.aim(self.from, self.to);
                    self.opened = vec![false; mesh.polys.len()];
                    self.stage = Stage::Search(Box::new(self.first_ways(mesh)));
                }
                Stage::Search(s) => {
                    let ended = mesh.search_slice(s, self.from, self.aim, &self.shut, open, self.cap,
                        (&mut self.opened, &mut self.count), &self.shunned, work);
                    if !ended {
                        return false;
                    }
                    self.stage = Stage::Fit(Box::new(mesh.way_found(s, self.from, self.aim)));
                }
                Stage::Fit(f) => {
                    // Each leg asked once: a leg asked before is answered as it was, a new one
                    // (or the rest of one cut short) only while the work lasts, a part at a
                    // time; past that, any answer, and the stop is fitted again
                    let (legs, starved, left) = (&self.legs, std::cell::Cell::new(false), std::cell::Cell::new(work.body_checks));
                    let kept = |p: V3, q: V3| {
                        let key = [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), q[0].to_bits(), q[1].to_bits(), q[2].to_bits()];
                        let passed = match legs.borrow().get(&key) {
                            Some(&LegAsked::Fits(fits)) => return fits,
                            Some(&LegAsked::PassedUpTo(k)) => k,
                            None => 0,
                        };
                        if starved.get() {
                            return true;
                        }
                        let total = leg.parts(p, q);
                        let take = (total - passed).min(left.get());
                        if take == 0 {
                            starved.set(true);
                            return true;
                        }
                        left.set(left.get() - take);
                        let asked = if !leg.fits(p, q, passed..passed + take) {
                            LegAsked::Fits(false)
                        } else if passed + take == total {
                            LegAsked::Fits(true)
                        } else {
                            starved.set(true);
                            LegAsked::PassedUpTo(passed + take)
                        };
                        legs.borrow_mut().insert(key, asked);
                        !matches!(asked, LegAsked::Fits(false))
                    };
                    let ended = mesh.fit_slice(f, self.from, &kept, &starved);
                    work.body_checks = left.get();
                    if !ended {
                        return false;
                    }
                    self.end_try(mesh);
                }
            }
        }
    }

    /// The start's way in, on the open set
    fn first_ways(&self, mesh: &NavMesh) -> Search {
        let start = 3 * mesh.links.len();
        let mut slot = vec![u32::MAX; start + 1];
        let first_seen = Seen { root: self.from.1, base: 0.0, low: self.from.1, high: self.from.1 };
        let ways = vec![Way { node: start, cost: flat(self.from.1, self.aim.1), seen: first_seen, came: usize::MAX, hops: 0 }];
        slot[start] = 0;
        let open_set = BinaryHeap::from([Reverse((Cost(ways[0].cost), Reverse(0u32), start, Cost(ways[0].cost)))]);
        Search { slot, ways, open_set, found: None, truncated: false }
    }

    /// A try's way fitted: kept if it is the first or fits all along; then, with the crossings
    /// beside the legs that do not fit shut, found again, a few times, or done
    fn end_try(&mut self, mesh: &NavMesh) {
        let Stage::Fit(f) = std::mem::replace(&mut self.stage, Stage::Aim) else { unreachable!() };
        let Fitting { chain, reached, fitted, misfits, .. } = *f;
        // The crossings at the gates beside each leg that does not fit
        let mut shun: Vec<usize> = misfits.iter().flat_map(|m| m.gates.0..=m.gates.1)
            .filter(|&k| k >= 1 && k <= chain.len()).map(|k| chain[k - 1]).collect();
        shun.sort_unstable();
        shun.dedup();
        let legs: Vec<(V3, V3)> = misfits.iter().map(|m| (m.from, m.to)).collect();
        let path = MeshPath { points: fitted.into_iter().map(|s| s.point).collect(), reached, expanded: self.count };
        let fits = path.reached == Reached::Goal && legs.is_empty();
        let done = path.reached != Reached::Goal || legs.is_empty();
        if self.best.is_none() || fits {
            self.best = Some((path, legs));
        }
        let before = self.shunned.len();
        self.shunned.extend(shun);
        self.shunned.sort_unstable();
        self.shunned.dedup();
        self.tries += 1;
        if done || self.shunned.len() == before || self.tries > RETRIES {
            self.stage = Stage::Done(Some(self.finish()));
        } else {
            self.stage = Stage::Search(Box::new(self.first_ways(mesh)));
        }
    }

    /// The way kept, cut before any leg that does not fit, with how far short of the goal it ends
    fn finish(&mut self) -> MeshPath {
        let (mut path, misfits) = self.best.take().expect("a first way");
        path.expanded = self.count;
        // Never a leg that does not fit: the way ends before the first
        let misfit = |i: usize| misfits.iter().any(|&(p, q)| p == path.points[i - 1].at && q == path.points[i].at);
        if let Some(cut) = (1..path.points.len()).find(|&i| misfit(i)) {
            path.points.truncate(cut);
            if path.reached == Reached::Goal {
                path.reached = Reached::Closest { gap: 0.0 };
            }
        }
        // Short of the goal itself: by how much
        if path.reached != Reached::Goal || self.aim != self.to {
            let gap = flat(self.to.1, path.points.last().unwrap().at);
            path.reached = match path.reached {
                Reached::Truncated { .. } => Reached::Truncated { gap },
                _ => Reached::Closest { gap },
            };
        }
        path
    }
}

impl NavMesh {
    /// A way from point `from.1` in polygon `from.0` to `to.1`, in polygon `to.0` if it is on
    /// the mesh. A doorway `shut` costs `SHUT_DOOR` more; a link with glass is taken only when
    /// `open` says so; a straight leg `leg` refuses goes through the crossings it skipped (see
    /// `fit`), and a crossing beside a leg that still does not fit is shut and the way found
    /// again; a way never keeps such a leg, but ends before it. A doorway is crossed over one
    /// of the grid's own edges across it (`doorway_steps`), whose halves are not checked with
    /// `leg`. Short of the goal, the way ends at the reachable place nearest it; a goal in
    /// another part of the mesh, or off it, is made for there at once. The whole search at
    /// once: `RouteSearch` is the same search worked a slice at a time.
    pub fn route(&self, from: (u32, V3), to: (Option<u32>, V3), shut: &[bool], open: impl Fn(&Link) -> bool,
                 leg: impl Fn(V3, V3) -> bool) -> MeshPath {
        self.route_capped(from, to, shut, open, leg, MAX_EXPANDED)
    }

    fn route_capped(&self, from: (u32, V3), to: (Option<u32>, V3), shut: &[bool], open: impl Fn(&Link) -> bool,
                    leg: impl Fn(V3, V3) -> bool, cap: usize) -> MeshPath {
        let mut search = RouteSearch::with_cap(from, to, shut, cap);
        let mut work = Work::UNLIMITED;
        while !search.step(self, &open, &WholeLeg(&leg), &mut work) {}
        search.take().expect("a finished search")
    }

    /// How far across the floor `at` is from polygon `poly`'s rectangle
    fn gap_to(&self, poly: u32, at: V3) -> f32 {
        let q = &self.polys[poly as usize];
        let dx = (q.min.0 as f32 * CELL - at[0]).max(at[0] - (q.max.0 + 1) as f32 * CELL).max(0.0);
        let dz = (q.min.1 as f32 * CELL - at[2]).max(at[2] - (q.max.1 + 1) as f32 * CELL).max(0.0);
        (dx * dx + dz * dz).sqrt()
    }

    /// Where a goal is made for: the goal itself when its polygon is joined to the start's;
    /// else, at once, the place of the start's part nearest it (its polygon nearest across
    /// the floor, ties by index)
    fn aim(&self, from: (u32, V3), to: (Option<u32>, V3)) -> (Option<u32>, V3) {
        let goal = to.1;
        match to.0 {
            Some(g) if self.joined(from.0, g) => to,
            _ => {
                let part = self.polys[from.0 as usize].group;
                let near = (0..self.polys.len() as u32).filter(|&p| self.polys[p as usize].group == part)
                    .min_by(|&p, &q| self.gap_to(p, goal).total_cmp(&self.gap_to(q, goal)).then(p.cmp(&q))).unwrap();
                (Some(near), self.nearest_place(near, goal))
            }
        }
    }

    /// One search's A*, from the start to `to`, until it ends (true) or `work` runs out
    /// (false): see `RouteSearch`. `opened` marks the polygons any try has opened, and counts
    /// them against `cap`.
    #[allow(clippy::too_many_arguments)]
    fn search_slice(&self, s: &mut Search, from: (u32, V3), to: (Option<u32>, V3), shut: &[bool], open: &impl Fn(&Link) -> bool,
                    cap: usize, opened: (&mut [bool], &mut usize), shunned: &[usize], work: &mut Work) -> bool {
        let (opened, count) = opened;
        let goal = to.1;
        // A* over the crossings, three ways into the polygon past each (and one more for the
        // start): a polygon is entered through a stretch of a crossing, seen in a straight line
        // from the last place the way had to bend (its root); through the part of the crossing in
        // sight, or the part out of sight on either side, bending first at that side's end. The
        // cost is the shortest the whole way can be through there. It never falls along a way, so
        // a way in is opened again only for a shorter one.
        // Ties go to the way in with more crossings behind it, then by index. Only the ways in
        // reached are kept, in the order reached.
        let start = 3 * self.links.len();
        let poly_of = |node: usize| if node == start { from.0 } else { self.links[node / 3].to };
        loop {
            if s.open_set.is_empty() {
                return true;
            }
            // Each way taken off the open set is one expansion of the work
            if work.expansions == 0 {
                return false;
            }
            work.expansions -= 1;
            let Some(Reverse((_, _, node, Cost(g)))) = s.open_set.pop() else { return true };
            let way = s.ways[s.slot[node] as usize];
            if g > way.cost {
                continue;
            }
            let p = poly_of(node);
            if Some(p) == to.0 {
                s.found = Some(node);
                return true;
            }
            // The cap counts polygons, however many ways into each are opened
            if !opened[p as usize] {
                if *count >= cap {
                    s.truncated = true;
                    return true;
                }
                opened[p as usize] = true;
                *count += 1;
            }
            let here = way.seen;
            let first = self.first_link(p);
            // (A shortest way never goes straight back into the polygon it left: they are convex)
            let back = (node != start).then(|| poly_of(way.came));
            for (k, l) in self.links_from(p).iter().enumerate() {
                if (!l.panes.is_empty() && !open(l)) || shunned.binary_search(&(first + k)).is_ok() || back == Some(l.to) {
                    continue;
                }
                // A shut doorway costs the same crossed by its grid edges or by a probe
                let opening = matches!(l.kind, LinkKind::Doorway(d) | LinkKind::Probe { door: Some(d), .. } if shut.get(d as usize).copied().unwrap_or(false));
                let extra = l.extra + if opening { SHUT_DOOR } else { 0.0 };
                let ways = match l.kind {
                    // Climbed (or a probe walked) from one of its places to the other, the way bending at its foot
                    LinkKind::Ladder { .. } | LinkKind::Probe { .. } => {
                        let base = here.base + here.reach(l.a) + dist(l.a, l.b);
                        [Some(Seen { root: l.b, base, low: l.b, high: l.b }), None, None]
                    }
                    _ => {
                        let (a, b) = self.opening(l);
                        here.ahead(a, b)
                    }
                };
                for (part, next) in ways.into_iter().enumerate() {
                    let Some(mut next) = next else { continue };
                    next.base += extra;
                    let next_node = 3 * (first + k) + part;
                    // Into the goal's polygon, the way to the goal itself; else to the goal
                    // through the stretch
                    let c = if Some(l.to) == to.0 { next.base + next.reach(goal) } else { next.base + next.toward(goal) };
                    let reached = Way { node: next_node, cost: c, seen: next, came: node, hops: way.hops + 1 };
                    match s.slot[next_node] {
                        u32::MAX => {
                            s.slot[next_node] = s.ways.len() as u32;
                            s.ways.push(reached);
                        }
                        k if c < s.ways[k as usize].cost - REOPEN => s.ways[k as usize] = reached,
                        _ => continue,
                    }
                    s.open_set.push(Reverse((Cost(c), Reverse(reached.hops), next_node, Cost(c))));
                }
            }
        }
    }

    /// The way a finished A* found (or to the polygon it reached nearest the goal), the string
    /// pulled through its crossings, its legs not yet fitted
    fn way_found(&self, s: &Search, from: (u32, V3), to: (Option<u32>, V3)) -> Fitting {
        let goal = to.1;
        let start = 3 * self.links.len();
        let poly_of = |node: usize| if node == start { from.0 } else { self.links[node / 3].to };
        let poly_of_way = |w: &Way| poly_of(w.node);
        // Else the polygon reached nearest the goal across the floor, and its place nearest it
        let (last, end, reached) = if let Some(node) = s.found {
            (node, goal, Reached::Goal)
        } else {
            // The way into it reached for least, ties by its polygon, then the way in
            let key = |w: &Way| (self.gap_to(poly_of_way(w), goal), poly_of_way(w), w.cost, w.node);
            let best = s.ways.iter().min_by(|a, b| {
                let (p, q) = (key(a), key(b));
                p.0.total_cmp(&q.0).then(p.1.cmp(&q.1)).then(p.2.total_cmp(&q.2)).then(p.3.cmp(&q.3))
            }).unwrap();
            let end = self.nearest_place(poly_of_way(best), goal);
            let gap = flat(goal, end);
            (best.node, end, if s.truncated { Reached::Truncated { gap } } else { Reached::Closest { gap } })
        };
        // (Never longer than there are ways in: the costs only grow along a way)
        let mut nodes: Vec<usize> = Vec::new();
        let mut node = last;
        while node != start && nodes.len() < s.ways.len() {
            nodes.push(node);
            node = s.ways[s.slot[node] as usize].came;
        }
        nodes.reverse();
        let chain: Vec<usize> = nodes.iter().map(|&k| k / 3).collect();
        let gates = self.gates((from.0, from.1), &chain, end);
        let stops = self.with_doorways(&gates, self.pull(&gates));
        let fitted = vec![stops[0]];
        Fitting { chain, end, reached, stops, next: 1, fitted, misfits: Vec::new() }
    }

    /// Fits the legs of `f` in turn, until all are (true) or `leg` says the work ran out
    /// (false): a leg is fitted whole or not at all, so the next slice starts it again.
    /// Then the crossings at the gates beside each leg that does not fit, and the way.
    fn fit_slice(&self, f: &mut Fitting, from: (u32, V3), leg: &impl Fn(V3, V3) -> bool, starved: &std::cell::Cell<bool>) -> bool {
        let gates = self.gates((from.0, from.1), &f.chain, f.end);
        while f.next < f.stops.len() {
            let stop = f.stops[f.next];
            let before = *f.fitted.last().unwrap();
            // A ladder's climb, a probe (made sure of when it was found), and the halves of a doorway's
            // grid edge, are not walked here
            if stop.point.via.is_some_and(|k| k.hop()) || stop.step {
                f.fitted.push(stop);
            } else {
                let (mut way, mut wrong) = (Vec::new(), Vec::new());
                self.fit(&gates, before, stop, leg, &mut way, &mut wrong, 0);
                if starved.get() {
                    return false;
                }
                f.fitted.extend(way);
                f.misfits.extend(wrong);
            }
            f.next += 1;
        }
        true
    }
    /// The way's gates: its start (and polygon), each crossing of `chain` with the ends of its
    /// opening as walked through, and its end
    fn gates(&self, start: (u32, V3), chain: &[usize], end: V3) -> Vec<Gate<'_>> {
        let centre = |p: u32| {
            let q = &self.polys[p as usize];
            [(q.min.0 + q.max.0 + 1) as f32 * CELL / 2.0, 0.0, (q.min.1 + q.max.1 + 1) as f32 * CELL / 2.0]
        };
        let mut gates = vec![Gate::point(start.1, start.0)];
        for &index in chain {
            let l = &self.links[index];
            // The left end is the one to the left going from the one polygon's middle to the other's
            let (from, to) = (centre(l.from), centre(l.to));
            let ahead = [to[0] - from[0], 0.0, to[2] - from[2]];
            let across = [l.b[0] - l.a[0], 0.0, l.b[2] - l.a[2]];
            let (a, b) = self.opening(l);
            let middle = self.on_floor(l, lerp(l.a, l.b, 0.5));
            let gate = if cross([0.0; 3], ahead, across) > 0.0 {
                Gate { left: b, right: a, raw: [l.b, l.a], link: Some(l), after: l.to, middle, index }
            } else {
                Gate { left: a, right: b, raw: [l.a, l.b], link: Some(l), after: l.to, middle, index }
            };
            gates.push(gate);
        }
        let last = chain.last().map_or(start.0, |&k| self.links[k].to);
        gates.push(Gate::point(end, last));
        gates
    }

    /// The point of link `l`'s crossing at x, z of `at`, at the floor there: halfway between
    /// the floors of the cells either side (a ladder's or a probe's places as they are)
    fn on_floor(&self, l: &Link, at: V3) -> V3 {
        match l.kind {
            LinkKind::Ladder { .. } | LinkKind::Probe { .. } => at,
            _ => [at[0], (self.height_at(l.from, at[0], at[2]) + self.height_at(l.to, at[0], at[2])) / 2.0, at[2]],
        }
    }

    /// The part of a crossing a body walks through, on the floor: a walk's border run pulled in
    /// half a cell from the walls at its ends (a run no longer than a cell, its middle); a
    /// doorway's outermost crossings; a ladder's places
    fn opening(&self, l: &Link) -> (V3, V3) {
        let width = flat(l.a, l.b);
        let (a, b) = match l.kind {
            LinkKind::Walk if width <= CELL + 0.001 => (lerp(l.a, l.b, 0.5), lerp(l.a, l.b, 0.5)),
            LinkKind::Walk => {
                let t = CELL / 2.0 / width;
                (lerp(l.a, l.b, t), lerp(l.b, l.a, t))
            }
            _ => (l.a, l.b),
        };
        (self.on_floor(l, a), self.on_floor(l, b))
    }

    /// The middle of the cell of polygon `poly` nearest `at`, on its floor
    fn nearest_place(&self, poly: u32, at: V3) -> V3 {
        let q = &self.polys[poly as usize];
        let cx = ((at[0] / CELL).floor() as i32).clamp(q.min.0, q.max.0);
        let cz = ((at[2] / CELL).floor() as i32).clamp(q.min.1, q.max.1);
        let (x, z) = ((cx as f32 + 0.5) * CELL, (cz as f32 + 0.5) * CELL);
        [x, self.height_at(poly, x, z), z]
    }

    /// The leg from `p` to `q` onto `out`, `q` last, and any part of it that does not fit onto
    /// `misfits`. If `leg` refuses it (and it is not split `MAX_SPLITS` deep already): across
    /// the crossings it skipped, through the points where it crosses them, on the floor there,
    /// each part made sure of the same way, or if that leaves one not fitting, through their
    /// middles; within one polygon, split halfway along on the floor or at the place there.
    #[allow(clippy::too_many_arguments)]
    fn fit(&self, gates: &[Gate], p: Stop, q: Stop, leg: &impl Fn(V3, V3) -> bool, out: &mut Vec<Stop>, misfits: &mut Vec<Misfit>, depth: u32) {
        if leg(p.point.at, q.point.at) {
            out.push(q);
            return;
        }
        let misfit = || Misfit { gates: (p.gate, q.gate), from: p.point.at, to: q.point.at };
        if depth >= MAX_SPLITS {
            misfits.push(misfit());
            out.push(q);
            return;
        }
        let stop = |at: V3, gate: usize| Stop { point: PathPoint { at, via: None, corner: false }, gate, step: false };
        let fits = |way: &[Stop]| {
            std::iter::once(p).chain(way.iter().copied()).zip(way.iter().copied().chain(std::iter::once(q)))
                .all(|(a, b)| leg(a.point.at, b.point.at))
        };
        if q.gate > p.gate + 1 {
            let skipped = p.gate + 1..q.gate;
            let draped: Vec<Stop> = skipped.clone().map(|k| {
                let g = &gates[k];
                let t = crossing(p.point.at, q.point.at, g.left, g.right);
                stop(self.on_floor(g.link.unwrap(), lerp(g.left, g.right, t)), k)
            }).collect();
            let middles: Vec<Stop> = skipped.map(|k| stop(gates[k].middle, k)).collect();
            if fits(&draped) {
                out.extend(draped);
                out.push(q);
                return;
            }
            // Each part made sure of in turn, unless that leaves one not fitting and the
            // middles all do
            let (mut way, mut wrong) = (Vec::new(), Vec::new());
            let mut before = p;
            for &s in draped.iter().chain(std::iter::once(&q)) {
                self.fit(gates, before, s, leg, &mut way, &mut wrong, depth + 1);
                before = s;
            }
            if !wrong.is_empty() && fits(&middles) {
                (way, wrong) = (middles, Vec::new());
                way.push(q);
            }
            out.extend(way);
            misfits.extend(wrong);
            return;
        }
        // Within one polygon: over a cell long, halfway along on the floor, which keeps the way
        // straight; failing that, or shorter, through the middle of its cell halfway along (a
        // place, where a body is known to fit), while that is nearer each end than they are to
        // each other. Each part is made sure of the same way.
        let after = gates[p.gate].after;
        let span = flat(p.point.at, q.point.at);
        let halfway = lerp(p.point.at, q.point.at, 0.5);
        let place = self.nearest_place(after, halfway);
        let split = |half: V3| {
            let half = stop(half, p.gate);
            let (mut way, mut wrong) = (Vec::new(), Vec::new());
            self.fit(gates, p, half, leg, &mut way, &mut wrong, depth + 1);
            self.fit(gates, half, q, leg, &mut way, &mut wrong, depth + 1);
            (way, wrong)
        };
        let straight = (span > CELL).then(|| split([halfway[0], self.height_at(after, halfway[0], halfway[2]), halfway[2]]));
        let on_place = || (flat(place, p.point.at) < span && flat(place, q.point.at) < span).then(|| split(place));
        let (way, wrong) = match straight {
            Some(s) if s.1.is_empty() || depth > 1 => s,
            Some(s) => match on_place() {
                Some(t) if t.1.len() < s.1.len() => t,
                _ => s,
            },
            None => on_place().unwrap_or_else(|| (vec![q], vec![misfit()])),
        };
        out.extend(way);
        misfits.extend(wrong);
    }

    /// The string pulled tight through the gates, a stretch at a time between hops (ladders and
    /// probes): from the start (or a hop's far place) to the end (or the next hop's near place)
    fn pull(&self, gates: &[Gate]) -> Vec<Stop> {
        let mut stops = vec![Stop { point: PathPoint { at: gates[0].left, via: None, corner: false }, gate: 0, step: false }];
        let ladder = |g: &Gate| g.link.is_some_and(|l| l.kind.hop());
        let mut first = 0;
        while first + 1 < gates.len() {
            let last = (first + 1..gates.len()).find(|&k| k + 1 == gates.len() || ladder(&gates[k])).unwrap();
            let at_end = last + 1 == gates.len();
            let from = stops.last().unwrap().point.at;
            let until = if at_end { gates[last].left } else { gates[last].link.unwrap().a };
            let mut ends: Vec<(V3, V3)> = vec![(from, from)];
            ends.extend(gates[first + 1..last].iter().map(|g| (g.left, g.right)));
            ends.push((until, until));
            let mut bends: Vec<Stop> = funnel(&ends).into_iter().map(|(k, side)| {
                let g = &gates[first + k];
                let at = if side == 0 { g.left } else { g.right };
                let corner = g.link.is_some_and(|l| self.wall_at(g.raw[side], at[1], l));
                Stop { point: PathPoint { at, via: None, corner }, gate: first + k, step: false }
            }).collect();
            // A bend the string runs straight through is none
            let mut k = 0;
            while k < bends.len() {
                let before = if k == 0 { from } else { bends[k - 1].point.at };
                let after = bends.get(k + 1).map_or(until, |b| b.point.at);
                let (at, span) = (bends[k].point.at, flat(before, after));
                let off = if span < 0.001 { flat(before, at) } else { cross(before, after, at).abs() / span };
                let between = flat(before, at) <= span + 0.001 && flat(at, after) <= span + 0.001;
                if off < 0.01 && between {
                    bends.remove(k);
                } else {
                    k += 1;
                }
            }
            stops.extend(bends);
            // (A ladder's foot the way is already at is not made for twice)
            if !same(until, stops.last().unwrap().point.at) {
                stops.push(Stop { point: PathPoint { at: until, via: None, corner: false }, gate: last, step: false });
            }
            if !at_end {
                let l = gates[last].link.unwrap();
                stops.push(Stop { point: PathPoint { at: l.b, via: Some(l.kind), corner: false }, gate: last, step: false });
            }
            first = last;
        }
        stops
    }

    /// Whether a wall is at a crossing's end `end`: round a corner of the cells within half a
    /// cell of it, the square of four cells is missing one, among the floors near `y` of the
    /// link's polygons and those beside them
    fn wall_at(&self, end: V3, y: f32, link: &Link) -> bool {
        let mut near = vec![link.from, link.to];
        for p in [link.from, link.to] {
            near.extend(self.links_from(p).iter().filter(|l| !l.kind.hop()).map(|l| l.to));
        }
        near.sort_unstable();
        near.dedup();
        let floor = |cx: i32, cz: i32| near.iter().any(|&p| {
            let q = &self.polys[p as usize];
            (q.min.0..=q.max.0).contains(&cx) && (q.min.1..=q.max.1).contains(&cz)
                && (self.height_at(p, (cx as f32 + 0.5) * CELL, (cz as f32 + 0.5) * CELL) - y).abs() <= STEP
        });
        let (vx, vz) = ((end[0] / CELL).floor() as i32, (end[2] / CELL).floor() as i32);
        [(vx, vz), (vx + 1, vz), (vx, vz + 1), (vx + 1, vz + 1)].into_iter()
            .filter(|&(x, z)| flat([x as f32 * CELL, 0.0, z as f32 * CELL], end) <= CELL / 2.0 + 0.01)
            .any(|(x, z)| !(floor(x - 1, z - 1) && floor(x, z - 1) && floor(x - 1, z) && floor(x, z)))
    }

    /// A way from feet at `from` (in the rooms `start`) to `to` (in `end`), over the grid's mesh:
    /// glass shuts a link until it breaks, and every leg is one a body fits along (`leg_fits`,
    /// clear of glass), but a doorway's grid edge. None only when `from` is nowhere on the grid.
    #[allow(clippy::too_many_arguments)]
    pub fn path(&self, grid: &Grid, world: &CollisionWorld, from: V3, start: &[u32], to: V3, end: &[u32],
                shut: &[bool]) -> Option<MeshPath> {
        self.path_with(grid, world, from, start, to, end, shut, |p, q| grid.leg_fits(world, p, q) && world.pane_path_clear(p, q))
    }

    /// As `path`, with `leg` saying whether a body fits along each straight leg (`path`'s is
    /// `Grid::leg_fits` and clear of glass): for a caller that times or counts the legs
    #[allow(clippy::too_many_arguments)]
    pub fn path_with(&self, grid: &Grid, world: &CollisionWorld, from: V3, start: &[u32], to: V3, end: &[u32],
                     shut: &[bool], leg: impl Fn(V3, V3) -> bool) -> Option<MeshPath> {
        let first = self.start_of(grid, world, from, start)?;
        let mut path = self.route(first, self.goal_of(grid, world, to, end), shut, glass_open(world), leg);
        on_to_feet(&mut path, to);
        Some(path)
    }

    /// Where a way from feet at `from` (in the rooms `start`) starts: its polygon and the
    /// grid's place the feet attach to; none when they attach nowhere on the mesh
    pub(crate) fn start_of(&self, grid: &Grid, world: &CollisionWorld, from: V3, start: &[u32]) -> Option<(u32, V3)> {
        self.start_at(grid, grid.attach_place(world, from, start)?)
    }

    /// `start_of`, given the grid's place the feet attach to
    pub(crate) fn start_at(&self, grid: &Grid, place: u32) -> Option<(u32, V3)> {
        Some((self.poly_of(place)?, grid.at(place)))
    }

    /// What a way to feet at `to` (in the rooms `end`) makes for: the polygon and place they
    /// attach to, or the point itself, off the mesh
    pub(crate) fn goal_of(&self, grid: &Grid, world: &CollisionWorld, to: V3, end: &[u32]) -> (Option<u32>, V3) {
        self.goal_at(grid, grid.attach_place(world, to, end), to)
    }

    /// `goal_of`, given the grid's place the feet at `to` attach to, if any
    pub(crate) fn goal_at(&self, grid: &Grid, place: Option<u32>, to: V3) -> (Option<u32>, V3) {
        let goal = place.and_then(|b| Some((self.poly_of(b)?, grid.at(b))));
        (goal.map(|g| g.0), goal.map_or(to, |g| g.1))
    }

    /// Each doorway crossed over one of the grid's own edges across it, the one whose middle is
    /// nearest where the string crosses the doorway (or bends on it): the place before it, the
    /// middle, tagged with the doorway, and the place past it
    fn with_doorways(&self, gates: &[Gate], stops: Vec<Stop>) -> Vec<Stop> {
        let doorway = |k: usize| {
            let g = &gates[k];
            g.link.filter(|l| matches!(l.kind, LinkKind::Doorway(_)) && !self.doorway_steps(g.index).is_empty())
        };
        // A stop where the last already is adds nothing, but a stronger one (on a doorway or a
        // ladder) takes its place
        let push = |out: &mut Vec<Stop>, stop: Stop| match out.last_mut() {
            Some(last) if same(last.point.at, stop.point.at) && (last.point.at[1] - stop.point.at[1]).abs() < 0.01 => {
                if stop.point.via.is_some() || stop.step {
                    *last = stop;
                }
            }
            _ => out.push(stop),
        };
        // Over the edge of doorway gate k that makes the way on from the last stop to `next`
        // shortest (the first on a tie)
        let over = |out: &mut Vec<Stop>, k: usize, next: V3, corner: bool| {
            let l = doorway(k).unwrap();
            let last = out.last().unwrap().point.at;
            let detour = |s: &(V3, V3)| flat(last, s.0) + flat(s.0, s.1) + flat(s.1, next);
            let &(before, past) = self.doorway_steps(gates[k].index).iter().min_by(|p, q| detour(p).total_cmp(&detour(q))).unwrap();
            let point = |at: V3, via: Option<LinkKind>, corner: bool| PathPoint { at, via, corner };
            push(out, Stop { point: point(before, None, false), gate: k - 1, step: false });
            push(out, Stop { point: point(lerp(before, past, 0.5), Some(l.kind), corner), gate: k, step: true });
            push(out, Stop { point: point(past, None, false), gate: k, step: true });
        };
        let mut out: Vec<Stop> = Vec::with_capacity(stops.len());
        for (i, &stop) in stops.iter().enumerate() {
            if let Some(before) = out.last().copied() {
                for k in before.gate + 1..stop.gate {
                    if doorway(k).is_some() {
                        over(&mut out, k, stop.point.at, false);
                    }
                }
            }
            if stop.point.via.is_none() && stop.gate >= 1 && stop.gate + 1 < gates.len() && doorway(stop.gate).is_some() {
                let next = stops.get(i + 1).map_or(stop.point.at, |s| s.point.at);
                over(&mut out, stop.gate, next, stop.point.corner);
            } else {
                push(&mut out, stop);
            }
        }
        out
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::Params;
    use crate::visibility::Visibility;

    fn cell(cx: i32, cz: i32, y: f32) -> V3 {
        [(cx as f32 + 0.5) * CELL, y, (cz as f32 + 0.5) * CELL]
    }

    /// Places for `columns` at height `y` in `room`, joined both ways to the ones beside them
    fn floor(places: &mut Vec<(V3, u32)>, links: &mut Vec<(u32, u32, Option<u32>)>, columns: &[(i32, i32)], y: f32, room: u32) {
        let first = places.len() as u32;
        places.extend(columns.iter().map(|&(x, z)| (cell(x, z, y), room)));
        for (a, &(x, z)) in columns.iter().enumerate() {
            for (b, &(u, v)) in columns.iter().enumerate() {
                if (x - u).abs() + (z - v).abs() == 1 {
                    links.push((first + a as u32, first + b as u32, None));
                }
            }
        }
    }

    fn rect(x: std::ops::Range<i32>, z: std::ops::Range<i32>) -> Vec<(i32, i32)> {
        z.flat_map(|cz| x.clone().map(move |cx| (cx, cz))).collect()
    }

    fn find(places: &[(V3, u32)], at: V3) -> u32 {
        places.iter().position(|p| p.0 == at).unwrap() as u32
    }

    fn flat(a: V3, b: V3) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    fn dist3(a: V3, b: V3) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    fn length(points: &[PathPoint]) -> f32 {
        points.windows(2).map(|w| dist3(w[0].at, w[1].at)).sum()
    }

    /// The route over a hand-made grid between the places at `from` and `to`, every leg fitting
    fn route_between(places: &[(V3, u32)], mesh: &NavMesh, from: V3, to: V3, shut: &[bool], open: impl Fn(&Link) -> bool) -> MeshPath {
        let (a, b) = (mesh.poly_of(find(places, from)).unwrap(), mesh.poly_of(find(places, to)).unwrap());
        mesh.route((a, from), (Some(b), to), shut, open, |_, _| true)
    }

    fn l_floor() -> (Vec<(V3, u32)>, Grid) {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        let mut columns = rect(0..10, 0..3);
        columns.extend(rect(0..3, 3..10));
        floor(&mut places, &mut links, &columns, 0.0, 1);
        let grid = Grid::from_parts(&places, &links);
        (places, grid)
    }

    fn demo() -> (CollisionWorld, Grid, Vec<u32>) {
        let map = crate::demo::map();
        let world = CollisionWorld::from_map(&map, Params::default());
        let vis = Visibility::new(&map);
        let seed = [0.0; 3];
        let rooms = world.floor_rooms(seed);
        let grid = Grid::new(&world, &map, &vis, &[(seed, rooms.clone())]);
        (world, grid, rooms)
    }

    #[test]
    fn a_walk_across_one_room_is_two_points() {
        let (world, grid, rooms) = demo();
        let mesh = NavMesh::build(&grid);
        let (from, to) = ([-300.0, 0.0, -300.0], [300.0, 0.0, 300.0]);
        let path = mesh.path(&grid, &world, from, &rooms, to, &rooms, &[]).expect("a way");
        assert_eq!(path.reached, Reached::Goal);
        assert_eq!(path.points.len(), 2, "{:?}", path.points);
        assert_eq!(path.points[1].at, to);
        assert!(path.points.iter().all(|p| !p.corner && p.via.is_none()));
    }

    #[test]
    fn a_long_leg_costs_by_its_length_over_as_many_slices_as_it_needs() {
        use crate::sim::nav::body_checks_made;
        let (world, grid, rooms) = demo();
        let mesh = NavMesh::build(&grid);
        let (from, to) = ([-300.0, 0.0, -300.0], [300.0, 0.0, 300.0]);
        let start = mesh.start_of(&grid, &world, from, &rooms).unwrap();
        let goal = mesh.goal_of(&grid, &world, to, &rooms);
        let leg = GridLeg { grid: &grid, world: &world };
        let want = mesh.route(start, goal, &[], glass_open(&world), |p, q| grid.leg_fits(&world, p, q) && world.pane_path_clear(p, q));
        // One straight leg across the room, about 85 body checks long
        assert_eq!(want.points.len(), 2, "{want:?}");
        let parts = leg_parts(start.1, goal.1);
        assert!(parts > 80, "{parts}");
        for slice in [1, 7, parts - 1, parts, 1000] {
            let mut search = RouteSearch::new(start, goal, &[]);
            let (mut slices, mut spent, mut made) = (0, 0, 0);
            loop {
                let mut work = Work { expansions: u32::MAX, body_checks: slice };
                let before = body_checks_made();
                let done = search.step(&mesh, &glass_open(&world), &leg, &mut work);
                let now = body_checks_made() - before;
                assert!(now <= u64::from(slice), "slice {slice}: {now} body checks made in one step");
                spent += slice - work.body_checks;
                made += now;
                slices += 1;
                assert!(slices < 10_000);
                if done {
                    break;
                }
            }
            assert_eq!(spent, parts, "slice {slice}: the leg costs one check a part, each part once");
            assert_eq!(made, u64::from(parts), "slice {slice}: every part counted is made, once");
            assert_eq!(slices, parts.div_ceil(slice), "slice {slice}");
            assert_eq!(search.take().unwrap(), want, "slice {slice}: the one-shot route");
        }
    }

    #[test]
    fn a_path_round_an_l_bends_once_at_the_inner_corner() {
        let (places, grid) = l_floor();
        let mesh = NavMesh::build(&grid);
        let path = route_between(&places, &mesh, cell(9, 1, 0.0), cell(1, 9, 0.0), &[], |_| true);
        assert_eq!(path.reached, Reached::Goal);
        assert_eq!(path.points.len(), 3, "{:?}", path.points);
        let bend = path.points[1];
        assert!(bend.corner, "{bend:?}");
        let d = flat(bend.at, [3.0 * CELL, 0.0, 3.0 * CELL]);
        assert!(d <= CELL && d >= CELL / 2.0 - 0.001, "{bend:?} is {d} from the inner corner");
        assert!(!path.points[0].corner && !path.points[2].corner);
    }

    #[test]
    fn a_path_across_a_corner_only_link_pins_at_the_corner() {
        // Two 2x2 floors of one room that touch only at a corner, a step across it joining them
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..2, 0..2), 0.0, 1);
        floor(&mut places, &mut links, &rect(2..4, 2..4), 0.0, 1);
        let (i, j) = (find(&places, cell(1, 1, 0.0)), find(&places, cell(2, 2, 0.0)));
        links.push((i, j, None));
        links.push((j, i, None));
        let grid = Grid::from_parts(&places, &links);
        let mesh = NavMesh::build(&grid);
        assert!(mesh.links.iter().any(|l| l.a == l.b), "{:?}", mesh.links);
        let path = route_between(&places, &mesh, cell(0, 0, 0.0), cell(3, 2, 0.0), &[], |_| true);
        assert_eq!(path.reached, Reached::Goal);
        assert_eq!(path.points.len(), 3, "{:?}", path.points);
        let pin = path.points[1];
        assert!(flat(pin.at, [2.0 * CELL, 0.0, 2.0 * CELL]) < 0.01, "{pin:?}");
        assert!(pin.corner, "walls meet at that corner: {pin:?}");
    }

    /// Two 4x4 rooms side by side, joined by doorway 7 on the rows `rows` only
    fn two_rooms_through(rows: &[i32]) -> (Vec<(V3, u32)>, NavMesh) {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..4), 0.0, 1);
        floor(&mut places, &mut links, &rect(4..8, 0..4), 0.0, 2);
        for &z in rows {
            let (i, j) = (find(&places, cell(3, z, 0.0)), find(&places, cell(4, z, 0.0)));
            links.push((i, j, Some(7)));
            links.push((j, i, Some(7)));
        }
        let mesh = NavMesh::build(&Grid::from_parts(&places, &links));
        (places, mesh)
    }

    /// The way crosses the doorway over one of the grid's own edges: the place before it, the
    /// edge's middle tagged with the doorway, the place past it; that edge's row
    fn crosses_on_an_edge(path: &MeshPath, rows: &[i32]) -> i32 {
        let door: Vec<usize> = (0..path.points.len()).filter(|&k| path.points[k].via == Some(LinkKind::Doorway(7))).collect();
        assert_eq!(door.len(), 1, "{:?}", path.points);
        let k = door[0];
        assert!(k >= 1 && k + 1 < path.points.len(), "{:?}", path.points);
        let row = rows.iter().copied().find(|&z| path.points[k - 1].at == cell(3, z, 0.0)).unwrap_or_else(|| panic!("{:?}", path.points));
        assert_eq!(path.points[k + 1].at, cell(4, row, 0.0), "{:?}", path.points);
        assert!(flat(path.points[k].at, [4.0 * CELL, 0.0, (row as f32 + 0.5) * CELL]) < 0.01, "{:?}", path.points);
        row
    }

    #[test]
    fn a_path_through_a_doorway_has_a_point_tagged_with_it() {
        let rows = [0, 1, 2, 3];
        let (places, mesh) = two_rooms_through(&rows);
        let path = route_between(&places, &mesh, cell(0, 0, 0.0), cell(7, 3, 0.0), &[], |_| true);
        assert_eq!(path.reached, Reached::Goal);
        // The string crosses x = 160 at z = 80, between rows 1 and 2
        let row = crosses_on_an_edge(&path, &rows);
        assert!(row == 1 || row == 2, "{:?}", path.points);
    }

    #[test]
    fn a_doorway_with_a_gap_is_crossed_on_one_of_its_edges() {
        // The doorway's run spans rows 0 to 3, but only rows 0 and 3 are crossed
        let rows = [0, 3];
        let (places, mesh) = two_rooms_through(&rows);
        let path = route_between(&places, &mesh, cell(0, 1, 0.0), cell(7, 2, 0.0), &[], |_| true);
        assert_eq!(path.reached, Reached::Goal);
        crosses_on_an_edge(&path, &rows);
    }

    #[test]
    fn a_corner_only_link_with_floor_all_round_is_no_corner() {
        // As the corner-only case, with the two cells beside the corner there too, in a third
        // room joined to both through doorways kept shut, so the way still pins at the corner
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..2, 0..2), 0.0, 1);
        floor(&mut places, &mut links, &rect(2..4, 2..4), 0.0, 1);
        let (i, j) = (find(&places, cell(1, 1, 0.0)), find(&places, cell(2, 2, 0.0)));
        links.push((i, j, None));
        links.push((j, i, None));
        places.push((cell(1, 2, 0.0), 2));
        places.push((cell(2, 1, 0.0), 2));
        let (side_a, side_b) = (places.len() as u32 - 2, places.len() as u32 - 1);
        for (other, beside) in [(cell(1, 1, 0.0), side_a), (cell(2, 2, 0.0), side_a), (cell(1, 1, 0.0), side_b), (cell(2, 2, 0.0), side_b)] {
            let k = find(&places, other);
            links.push((k, beside, Some(0)));
            links.push((beside, k, Some(0)));
        }
        let grid = Grid::from_parts(&places, &links);
        let mesh = NavMesh::build(&grid);
        let (a, b) = (mesh.poly_of(find(&places, cell(0, 0, 0.0))).unwrap(), mesh.poly_of(find(&places, cell(3, 2, 0.0))).unwrap());
        let path = mesh.route((a, cell(0, 0, 0.0)), (Some(b), cell(3, 2, 0.0)), &[true], |_| true, |_, _| true);
        assert_eq!(path.reached, Reached::Goal);
        assert_eq!(path.points.len(), 3, "{:?}", path.points);
        let pin = path.points[1];
        assert!(flat(pin.at, [2.0 * CELL, 0.0, 2.0 * CELL]) < 0.01, "{pin:?}");
        assert!(!pin.corner, "floor all round that corner: {pin:?}");
    }

    #[test]
    fn a_leg_that_never_fits_ends_the_way_short_of_it() {
        // Legs past x = 220 never fit: the way ends before the first, at the place it reached
        let (places, mesh) = row_of_rooms();
        let (a, b) = (mesh.poly_of(0).unwrap(), mesh.poly_of(9).unwrap());
        let fits = |p: V3, q: V3| p[0].max(q[0]) <= 220.0;
        let path = mesh.route((a, places[0].0), (Some(b), places[9].0), &[], |_| true, fits);
        let Reached::Closest { gap } = path.reached else { panic!("{path:?}") };
        let last = path.points.last().unwrap().at;
        assert!((gap - flat(places[9].0, last)).abs() <= 1.0, "gap {gap} to {last:?}");
        assert!(path.points.windows(2).all(|w| fits(w[0].at, w[1].at)), "{:?}", path.points);
        assert!(last[0] <= 220.0 && last[0] > 100.0, "{:?}", path.points);
    }

    #[test]
    fn a_way_up_a_ladder_from_its_foot_has_no_point_twice() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..2, 0..2), 0.0, 1);
        floor(&mut places, &mut links, &rect(3..5, 0..2), 300.0, 2);
        let (i, j) = (find(&places, cell(1, 0, 0.0)), find(&places, cell(3, 0, 300.0)));
        links.push((i, j, Some(crate::sim::nav::LADDER_TAG | 1)));
        let mesh = NavMesh::build(&Grid::from_parts(&places, &links));
        let path = route_between(&places, &mesh, cell(1, 0, 0.0), cell(4, 1, 300.0), &[], |_| true);
        assert_eq!(path.reached, Reached::Goal);
        assert!(path.points.windows(2).all(|w| w[0].at != w[1].at), "{:?}", path.points);
        assert!(path.points.iter().any(|p| matches!(p.via, Some(LinkKind::Ladder { .. }))), "{:?}", path.points);
    }

    /// One-cell rooms: a start, a goal `across` away, and a third room halfway across and
    /// `up` aside; the start and goal joined by doorway 0, the third room to each by 1 and 2
    fn door_and_detour(across: i32, up: i32) -> (Vec<(V3, u32)>, NavMesh) {
        let places = vec![(cell(0, 0, 0.0), 1), (cell(across, 0, 0.0), 2), (cell(across / 2, up, 0.0), 3)];
        let links = vec![(0, 1, Some(0)), (1, 0, Some(0)), (0, 2, Some(1)), (2, 0, Some(1)), (2, 1, Some(2)), (1, 2, Some(2))];
        let mesh = NavMesh::build(&Grid::from_parts(&places, &links));
        (places, mesh)
    }

    #[test]
    fn a_shut_door_costs_as_the_grid_does() {
        let doors = |p: &MeshPath| p.points.iter().filter_map(|q| q.via).collect::<Vec<_>>();
        // 24 cells across and 16 up: the detour is 320 longer than the doorway
        let (places, mesh) = door_and_detour(24, 16);
        let (from, to) = (places[0].0, places[1].0);
        let open = route_between(&places, &mesh, from, to, &[false], |_| true);
        assert_eq!(doors(&open), [LinkKind::Doorway(0)]);
        let shut = route_between(&places, &mesh, from, to, &[true], |_| true);
        assert_eq!(doors(&shut), [LinkKind::Doorway(1), LinkKind::Doorway(2)]);
        // 36 across and 24 up: 480 longer, more than opening the door costs
        let (places, mesh) = door_and_detour(36, 24);
        let shut = route_between(&places, &mesh, places[0].0, places[1].0, &[true], |_| true);
        assert_eq!(doors(&shut), [LinkKind::Doorway(0)]);
        assert_eq!(shut.reached, Reached::Goal);
    }

    #[test]
    fn a_pane_link_is_closed_until_open_says_so() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..2), 0.0, 1);
        let mut grid = Grid::from_parts(&places, &links);
        for z in 0..2 {
            let (i, j) = (find(&places, cell(1, z, 0.0)), find(&places, cell(2, z, 0.0)));
            grid.set_panes(i, j, vec![3]);
            grid.set_panes(j, i, vec![3]);
        }
        let mesh = NavMesh::build(&grid);
        let (from, to) = (cell(0, 0, 0.0), cell(3, 1, 0.0));
        let shut = route_between(&places, &mesh, from, to, &[], |l| l.panes != [3]);
        assert!(matches!(shut.reached, Reached::Closest { .. }), "{shut:?}");
        let broken = route_between(&places, &mesh, from, to, &[], |_| true);
        assert_eq!(broken.reached, Reached::Goal, "{broken:?}");
        assert_eq!(broken.points.last().unwrap().at, to);
    }

    #[test]
    fn a_goal_nothing_joins_gives_the_closest_place_and_its_gap() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..3, 0..3), 0.0, 1);
        floor(&mut places, &mut links, &rect(10..13, 0..3), 0.0, 2);
        let grid = Grid::from_parts(&places, &links);
        let mesh = NavMesh::build(&grid);
        let goal = cell(11, 1, 0.0);
        let path = route_between(&places, &mesh, cell(0, 0, 0.0), goal, &[], |_| true);
        let Reached::Closest { gap } = path.reached else { panic!("{path:?}") };
        let last = path.points.last().unwrap().at;
        assert!((gap - flat(goal, last)).abs() <= 1.0, "gap {gap} to {last:?}");
        assert_eq!(last, cell(2, 1, 0.0), "the nearest place of the start's floor");
        // Without a polygon for the goal, the same
        let start = mesh.poly_of(0).unwrap();
        let unplaced = mesh.route((start, cell(0, 0, 0.0)), (None, goal), &[], |_| true, |_, _| true);
        assert_eq!(unplaced.points, path.points);
    }

    #[test]
    fn a_start_off_the_mesh_gives_none() {
        let (world, grid, rooms) = demo();
        let mesh = NavMesh::build(&grid);
        assert!(mesh.path(&grid, &world, [2000.0, 0.0, 2000.0], &rooms, [0.0; 3], &rooms, &[]).is_none());
        assert!(mesh.path(&grid, &world, [0.0; 3], &rooms, [100.0, 0.0, 100.0], &rooms, &[]).is_some());
    }

    /// Ten one-cell rooms in a row, each joined both ways to the next
    fn row_of_rooms() -> (Vec<(V3, u32)>, NavMesh) {
        let places: Vec<_> = (0..10).map(|k| (cell(k, 0, 0.0), k as u32)).collect();
        let links: Vec<_> = (0..9u32).flat_map(|k| [(k, k + 1, None), (k + 1, k, None)]).collect();
        let mesh = NavMesh::build(&Grid::from_parts(&places, &links));
        (places, mesh)
    }

    #[test]
    fn a_search_stops_at_its_limit_and_says_so() {
        let (places, mesh) = row_of_rooms();
        let (a, b) = (mesh.poly_of(0).unwrap(), mesh.poly_of(9).unwrap());
        let path = mesh.route_capped((a, places[0].0), (Some(b), places[9].0), &[], |_| true, |_, _| true, 3);
        assert!(matches!(path.reached, Reached::Truncated { .. }), "{path:?}");
        assert!(path.expanded <= 3, "{}", path.expanded);
        let whole = mesh.route((a, places[0].0), (Some(b), places[9].0), &[], |_| true, |_, _| true);
        assert_eq!(whole.reached, Reached::Goal);
        assert!(whole.expanded <= MAX_EXPANDED);
    }

    #[test]
    fn a_leg_that_does_not_fit_is_split_at_the_portals() {
        let (places, mesh) = row_of_rooms();
        let (a, b) = (mesh.poly_of(0).unwrap(), mesh.poly_of(9).unwrap());
        let short = |p: V3, q: V3| flat(p, q) <= 100.0;
        let path = mesh.route((a, places[0].0), (Some(b), places[9].0), &[], |_| true, short);
        assert_eq!(path.reached, Reached::Goal);
        assert!(path.points.len() > 2, "{:?}", path.points);
        let mids: Vec<V3> = mesh.links.iter().map(|l| [0, 1, 2].map(|k| (l.a[k] + l.b[k]) / 2.0)).collect();
        let on_mid = |p: V3| mids.iter().any(|&m| flat(m, p) < 0.01);
        for w in path.points.windows(2) {
            assert!(short(w[0].at, w[1].at) || on_mid(w[0].at) || on_mid(w[1].at), "{w:?}");
        }
        // The L: the legs into and out of the bend are long, with no crossing skipped between,
        // so they are split within their polygons, every part short
        let (places, grid) = l_floor();
        let mesh = NavMesh::build(&grid);
        let (from, to) = (cell(9, 1, 0.0), cell(1, 9, 0.0));
        let (a, b) = (mesh.poly_of(find(&places, from)).unwrap(), mesh.poly_of(find(&places, to)).unwrap());
        let path = mesh.route((a, from), (Some(b), to), &[], |_| true, short);
        assert_eq!(path.reached, Reached::Goal);
        assert_eq!(path.points.first().unwrap().at, from);
        assert_eq!(path.points.last().unwrap().at, to);
        assert!(path.points.windows(2).all(|w| short(w[0].at, w[1].at)), "{:?}", path.points);
    }

    #[test]
    fn the_same_question_gives_the_same_path() {
        let (places, grid) = l_floor();
        let mesh = NavMesh::build(&grid);
        let ask = || route_between(&places, &mesh, cell(9, 2, 0.0), cell(0, 8, 0.0), &[], |_| true);
        assert_eq!(ask(), ask());
    }

    /// The squad's grid of `name` (with its ladders) seeded from its mission spawns, with the
    /// level, or none without the level's data
    fn level(name: &str) -> Option<(crate::sim::Sim, Grid)> {
        let path = format!("data/map/{name}/{name}.map");
        if !std::path::Path::new(&path).exists() {
            eprintln!("SKIPPED: no {path}");
            return None;
        }
        let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        let up = sim.world.params().step_up;
        let feet: Vec<V3> = crate::levels::find_mission_spawns(std::path::Path::new(&path)).into_iter()
            .filter_map(|p| sim.world.ground_at(p[0], p[2], p[1] + up).map(|y| [p[0], y, p[2]])).collect();
        let seeds: Vec<_> = feet.into_iter().map(|p| (p, sim.standing_rooms(p, None).0)).collect();
        let grid = Grid::with_ladders(&sim.world, &sim.level, &sim.visibility, &seeds, &sim.ladders, false, None);
        Some((sim, grid))
    }

    const LEVELS: [&str; 2] = ["rm05", "cl11"];

    /// 50 pairs of places, from the front of the grid's list and the back
    fn pairs(grid: &Grid) -> Vec<((V3, u32), (V3, u32))> {
        let points: Vec<(V3, u32)> = grid.points().step_by((grid.len() / 50).max(1)).map(|(_, at, room)| (at, room)).collect();
        points.iter().copied().zip(points.iter().rev().copied()).take(50).collect()
    }

    #[test]
    fn mesh_paths_are_no_longer_than_grid_paths() {
        for name in LEVELS {
            let Some((sim, grid)) = level(name) else { continue };
            let mesh = NavMesh::build(&grid);
            let (mut found, mut ratio, mut worst, mut longer) = (0, 0.0f64, 0.0f32, Vec::new());
            let (mut expanded, mut grid_ms, mut mesh_ms, mut search_ms) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for ((from, a), (to, b)) in pairs(&grid) {
                let began = std::time::Instant::now();
                let way = grid.path(&sim.world, from, &[a], to, &[b], &[]);
                grid_ms.push(began.elapsed().as_secs_f64() * 1000.0);
                let Some(way) = way else { continue };
                let began = std::time::Instant::now();
                let ours = mesh.path(&grid, &sim.world, from, &[a], to, &[b], &[]).expect("the start attaches");
                mesh_ms.push(began.elapsed().as_secs_f64() * 1000.0);
                // The search and the string alone, every leg taken as fitting
                let (pa, pb) = (mesh.poly_of(grid.attach_place(&sim.world, from, &[a]).unwrap()).unwrap(),
                    mesh.poly_of(grid.attach_place(&sim.world, to, &[b]).unwrap()).unwrap());
                let began = std::time::Instant::now();
                let free = mesh.route((pa, from), (Some(pb), to), &[], |_| true, |_, _| true);
                search_ms.push(began.elapsed().as_secs_f64() * 1000.0);
                assert_eq!(ours.reached, Reached::Goal, "{name}: {from:?} to {to:?}: {ours:?}");
                assert!(ours.expanded <= mesh.polys.len(), "{name}: opened {} of {} polygons", ours.expanded, mesh.polys.len());
                let (mine, theirs) = (length(&ours.points), way.windows(2).map(|w| dist3(w[0].0, w[1].0)).sum::<f32>());
                if mine > theirs * 1.02 + 1.0 {
                    longer.push(format!("{from:?} to {to:?}: mesh {mine} ({} before fitting) against grid {theirs}", length(&free.points)));
                }
                found += 1;
                ratio += (mine / theirs.max(1.0)) as f64;
                worst = worst.max(mine / theirs.max(1.0));
                expanded.push(ours.expanded);
            }
            assert!(found > 0, "{name}: no grid paths among the pairs");
            expanded.sort_unstable();
            // Mean, p95 and most of a list of times
            let spread = |times: &mut Vec<f64>| {
                times.sort_by(f64::total_cmp);
                let mean = times.iter().sum::<f64>() / times.len() as f64;
                format!("mean={mean:.3} p95={:.3} max={:.3}", times[(times.len() * 95 / 100).min(times.len() - 1)], times.last().unwrap())
            };
            println!("{name}: pairs={found} mesh_over_grid mean={:.3} worst={worst:.3} polygons_opened median={} most={} of {}",
                ratio / found as f64, expanded[expanded.len() / 2], expanded.last().unwrap(), mesh.polys.len());
            println!("{name}: ms per path: grid {}; mesh path {}; search and string {}", spread(&mut grid_ms), spread(&mut mesh_ms), spread(&mut search_ms));
            for l in &longer {
                println!("{name}: longer: {l}");
            }
            assert!(longer.is_empty(), "{name}: {} mesh paths longer than the grid's", longer.len());
        }
    }

    #[test]
    fn a_goal_in_another_part_of_the_mesh_gives_the_closest_place_at_once() {
        let Some((sim, grid)) = level("rm05") else { return };
        let mesh = NavMesh::build(&grid);
        let group = |i: u32| mesh.polys[mesh.poly_of(i).unwrap() as usize].group;
        let points: Vec<(u32, V3, u32)> = grid.points().collect();
        let (start, from, a) = points[0];
        let (_, to, b) = *points.iter().find(|p| group(p.0) != group(start)).expect("rm05 has a second part");
        let began = std::time::Instant::now();
        let path = mesh.path(&grid, &sim.world, from, &[a], to, &[b], &[]).expect("the start attaches");
        let ms = began.elapsed().as_secs_f64() * 1000.0;
        let Reached::Closest { gap } = path.reached else { panic!("{path:?}") };
        let last = path.points.last().unwrap().at;
        assert!((gap - flat(to, last)).abs() <= 1.0, "gap {gap} to {last:?}");
        let part = mesh.polys.iter().filter(|p| p.group == mesh.polys[mesh.poly_of(start).unwrap() as usize].group).count();
        assert!(path.expanded <= part, "opened {} of the {part} polygons of the start's part", path.expanded);
        // A goal off the mesh altogether, the same
        let off = [to[0] + 100_000.0, to[1], to[2]];
        let away = mesh.path(&grid, &sim.world, from, &[a], off, &[b], &[]).expect("the start attaches");
        assert!(matches!(away.reached, Reached::Closest { .. }), "{away:?}");
        println!("rm05: unreachable goal: gap={gap:.0} points={} polygons_opened={} of {part} ms={ms:.3}", path.points.len(), path.expanded);
    }

    #[test]
    fn every_leg_of_a_mesh_path_fits_a_body() {
        for name in LEVELS {
            let Some((sim, grid)) = level(name) else { continue };
            let mesh = NavMesh::build(&grid);
            // The grid's own doorway edges, which a way crosses a doorway over: the half from
            // the place to the middle and from the middle to the far place
            let mut halves: std::collections::BTreeSet<[u32; 6]> = std::collections::BTreeSet::new();
            let bits = |p: V3, q: V3| [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), q[0].to_bits(), q[1].to_bits(), q[2].to_bits()];
            for k in 0..mesh.links.len() {
                for &(p, q) in mesh.doorway_steps(k) {
                    let m = [0, 1, 2].map(|c| (p[c] + q[c]) / 2.0);
                    halves.insert(bits(p, m));
                    halves.insert(bits(m, q));
                }
            }
            let (mut legs, mut paths, mut steps, mut bad) = (0, 0, 0, Vec::new());
            for ((from, a), (to, b)) in pairs(&grid) {
                let Some(path) = mesh.path(&grid, &sim.world, from, &[a], to, &[b], &[]) else { continue };
                paths += 1;
                for w in path.points.windows(2) {
                    // A ladder's climb is not walked; a doorway is crossed over a grid edge
                    if matches!(w[1].via, Some(LinkKind::Ladder { .. })) {
                        continue;
                    }
                    let doorway = matches!(w[0].via, Some(LinkKind::Doorway(_))) || matches!(w[1].via, Some(LinkKind::Doorway(_)));
                    if doorway && halves.contains(&bits(w[0].at, w[1].at)) {
                        steps += 1;
                        continue;
                    }
                    legs += 1;
                    if !grid.leg_fits(&sim.world, w[0].at, w[1].at) || !sim.world.pane_path_clear(w[0].at, w[1].at) {
                        bad.push(format!("{w:?} fits={} glass_clear={} {}", grid.leg_fits(&sim.world, w[0].at, w[1].at),
                            sim.world.pane_path_clear(w[0].at, w[1].at), grid.leg_misfit(&sim.world, w[0].at, w[1].at)));
                    }
                }
            }
            assert!(paths > 0, "{name}: no paths");
            println!("{name}: paths={paths} legs={legs} doorway_edge_halves={steps} not_fitting={}", bad.len());
            for b in &bad {
                println!("{name}: misfit: {b}");
            }
            assert!(bad.is_empty(), "{name}: {} legs do not fit a body", bad.len());
        }
    }
}
