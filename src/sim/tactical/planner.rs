//! Paths and lines of sight asked of the tactical maps, answered a few ticks later: each tick
//! works a counted slice of the queue, first asked first, so no question stalls a frame.

use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::collision::CollisionWorld;
use crate::sim::nav::{Attaching, Grid};
use crate::sim::Sim;

use super::cover::{CoverMap, CoverPick};
use super::exposure::{exposure, Exposure, Threat};
use super::mesh::NavMesh;
use super::route::{glass_open, on_to_feet, GridLeg, MeshPath, Reached, RouteSearch};
pub use super::route::{LegCheck, Work};

type V3 = [f32; 3];

/// A way over the mesh, as `NavMesh::path` gives it
pub type Route = MeshPath;

/// ours: the work the planner does a tick. Measured with `rrlab --tactical-perf` (release, 60 s,
/// 3 paths asked a second): a way taken off the open set costs about 1 us and a body check 5 to
/// 8 us (rm02's and cl16's the dearest), so a tick costs about 1.6 ms at most. With 160 body
/// checks, the ticks with a request waiting cost a mean of 0.23 ms on rm02 and 0.22 ms on cl16
/// and at most 1.5 ms, and a path is answered in a mean of 26 ticks on rm02, as when a leg of
/// any length counted as one check; 80 or 120 cut the slowest tick to 0.9 or 1.3 ms but more
/// than double rm02's wait for a path, and 240 lets it reach 1.9 ms
pub const WORK_PER_TICK: Work = Work { expansions: 320, body_checks: 160 };

/// ours: how many rays the exposure and cover queries may cast a tick. A ray across the level
/// costs about 15 to 35 us (rm02's and cl16's the dearest): measured as above, the lines then
/// cost a mean of 0.17 ms a tick on rm02 and 0.10 ms on cl16
pub const LINE_RAYS_PER_TICK: u32 = 6;

/// ours: a line is clear when a shot along it gets this near its far end
pub const LINE_SLACK: f32 = 1.0;

/// A way asked for: from feet at `from` to feet at `to`, for the member in player slot `by`.
/// `id` is the planner's number for it, which `ask` gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathRequest {
    pub id: u32,
    pub from: V3,
    pub to: V3,
    pub by: usize,
}

/// How a request stands
#[derive(Clone, Debug, PartialEq)]
pub enum PathState {
    /// Queued, not yet started
    Waiting,
    /// Its search is under way
    Working,
    /// A way to the goal
    Done(Route),
    /// A way to the reachable place nearest the goal, this far short of it across the floor
    /// (nothing joins the goal, a leg on to it never fits, or the search reached its limit)
    Closest(Route, f32),
    /// The start attaches nowhere on the mesh (callers keep the grid); also what an id the
    /// planner does not hold reads: one cancelled, replaced by the member's newer request, or
    /// dropped when the maps were turned off
    Failed,
}

static FAILED: PathState = PathState::Failed;

/// A request as the planner holds it
struct Ask {
    request: PathRequest,
    state: PathState,
    /// Where its way starts, once the feet are attached
    start: Option<(u32, V3)>,
    /// The attach of the end being placed (the start, then the goal), while it is under way
    attaching: Option<Attaching>,
    /// The search it waits on, once its ends are attached
    job: Option<u32>,
}

/// What makes two requests the same search: the polygon and place the start attaches to, and
/// the polygon and place (or the point itself, off the mesh) the goal does, as bits
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Key {
    from: (u32, [u32; 3]),
    to: (Option<u32>, [u32; 3]),
}

fn bits(p: V3) -> [u32; 3] {
    p.map(f32::to_bits)
}

/// One search, and the requests waiting on it
struct Job {
    id: u32,
    key: Key,
    from: (u32, V3),
    to: (Option<u32>, V3),
    waiters: Vec<u32>,
    /// None until it is started (with the doors as they are then)
    search: Option<RouteSearch>,
}

/// The queue of ways asked of the mesh. `step` works it a counted slice a tick; requests are
/// served first asked first; a member's newer request cancels its older one (the same request
/// again keeps the older's id); requests whose ends attach to the same places share one search
/// while it has not started. The answers equal `NavMesh::path`'s for the same ends, with the
/// rooms of each end those whose floor is under it, however the work is sliced, as long as the
/// world stands still while a request is worked.
///
/// A request is worked over several ticks, and the world can change in between: the doors are
/// taken as they are when its search starts, but the glass, the attaches and the legs are read
/// as each slice runs. So a door that moves or a pane that breaks while a request is waiting
/// or under way can give an answer that mixes the world before and after, one no one-shot
/// `path` gives. A caller that needs an answer true to one state of the world cancels its
/// requests still waiting or under way when a door crosses half open or a pane breaks, and asks
/// them again (an answer already given is as old after such a change, and is asked again too).
pub struct Planner {
    next: u32,
    asks: BTreeMap<u32, Ask>,
    jobs: VecDeque<Job>,
    next_job: u32,
    /// The doorways shut now, which a search started now takes
    shut: Vec<bool>,
    /// The work the last step did
    spent: Work,
    /// How many searches were started
    started: u64,
    /// The work `Squad` gives it a tick
    pub per_tick: Work,
}

impl Default for Planner {
    fn default() -> Self {
        Planner::new()
    }
}

impl Planner {
    pub fn new() -> Planner {
        Planner { next: 1, asks: BTreeMap::new(), jobs: VecDeque::new(), next_job: 0, shut: Vec::new(), spent: Work::default(), started: 0, per_tick: WORK_PER_TICK }
    }

    /// Queue a request, and its id (also put in the request as held). The member's request
    /// with the same `from` and `to` is kept, answered or not, and its id given: to have it
    /// searched again (after a door or pane changed, say), `cancel` it first.
    pub fn ask(&mut self, r: PathRequest) -> u32 {
        // A member has one request at a time: the same again is the one it has
        let older: Vec<u32> = self.asks.iter().filter(|(_, a)| a.request.by == r.by).map(|(&id, _)| id).collect();
        if let Some(&same) = older.iter().find(|&&id| self.asks[&id].request.from == r.from && self.asks[&id].request.to == r.to) {
            return same;
        }
        for id in older {
            self.cancel(id);
        }
        let id = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        self.asks.insert(id, Ask { request: PathRequest { id, ..r }, state: PathState::Waiting, start: None, attaching: None, job: None });
        id
    }

    pub fn state(&self, id: u32) -> &PathState {
        self.asks.get(&id).map_or(&FAILED, |a| &a.state)
    }

    /// Drop a request; a search no other request waits on is dropped with it
    pub fn cancel(&mut self, id: u32) {
        let Some(ask) = self.asks.remove(&id) else { return };
        let Some(job) = ask.job else { return };
        if let Some(k) = self.jobs.iter().position(|j| j.id == job) {
            self.jobs[k].waiters.retain(|&w| w != id);
            if self.jobs[k].waiters.is_empty() {
                self.jobs.remove(k);
            }
        }
    }

    /// Drop every request
    pub fn clear(&mut self) {
        self.asks.clear();
        self.jobs.clear();
        self.spent = Work::default();
    }

    /// The doorways shut now (by portal), for the searches started from now on
    pub fn set_doors(&mut self, shut: &[bool]) {
        if self.shut != shut {
            self.shut = shut.to_vec();
        }
    }

    /// How many requests are not answered yet
    pub fn waiting(&self) -> usize {
        self.asks.values().filter(|a| matches!(a.state, PathState::Waiting | PathState::Working)).count()
    }

    /// How many searches are queued or under way
    pub fn searches(&self) -> usize {
        self.jobs.len()
    }

    /// How many searches were started
    pub fn started(&self) -> u64 {
        self.started
    }

    /// The work the last step did
    pub fn spent(&self) -> Work {
        self.spent
    }

    /// Whether there is nothing to work on
    pub fn idle(&self) -> bool {
        self.waiting() == 0
    }

    /// Work the queue, no more than `budget`
    pub fn step(&mut self, mesh: &NavMesh, grid: &Grid, world: &CollisionWorld, budget: Work) {
        self.step_with(mesh, grid, world, budget, &GridLeg { grid, world });
    }

    /// As `step`, with `leg` saying whether a body fits along a leg (`step`'s is `GridLeg`:
    /// `Grid::leg_fits` and clear of glass, as `NavMesh::path`'s), a part at a time: for a
    /// caller that counts the legs. A part of a leg costs one body check of the budget, and so
    /// does each of an attach's (`Grid::attach_step`).
    pub fn step_with(&mut self, mesh: &NavMesh, grid: &Grid, world: &CollisionWorld, budget: Work, leg: &impl LegCheck) {
        let mut work = budget;
        // The ends of the requests not yet placed, first asked first: an attach each, worked a
        // body check at a time
        let unplaced: Vec<u32> = self.asks.iter().filter(|(_, a)| a.state == PathState::Waiting && a.job.is_none()).map(|(&id, _)| id).collect();
        for id in unplaced {
            if work.body_checks == 0 {
                break;
            }
            let ask = self.asks.get_mut(&id).unwrap();
            let r = ask.request;
            let from = match ask.start {
                Some(from) => from,
                None => {
                    let a = ask.attaching.get_or_insert_with(|| grid.attaching(r.from, world.floor_rooms(r.from)));
                    let Some(place) = grid.attach_step(world, a, &mut work.body_checks) else { break };
                    ask.attaching = None;
                    let Some(from) = place.and_then(|p| mesh.start_at(grid, p)) else {
                        ask.state = PathState::Failed;
                        continue;
                    };
                    ask.start = Some(from);
                    from
                }
            };
            if work.body_checks == 0 {
                break;
            }
            let a = ask.attaching.get_or_insert_with(|| grid.attaching(r.to, world.floor_rooms(r.to)));
            let Some(place) = grid.attach_step(world, a, &mut work.body_checks) else { break };
            ask.attaching = None;
            let to = mesh.goal_at(grid, place, r.to);
            let key = Key { from: (from.0, bits(from.1)), to: (to.0, bits(to.1)) };
            // The same search, not started yet, is shared
            let job = match self.jobs.iter_mut().find(|j| j.key == key && j.search.is_none()) {
                Some(j) => {
                    j.waiters.push(id);
                    j.id
                }
                None => {
                    let j = self.next_job;
                    self.next_job = self.next_job.wrapping_add(1);
                    self.jobs.push_back(Job { id: j, key, from, to, waiters: vec![id], search: None });
                    j
                }
            };
            self.asks.get_mut(&id).unwrap().job = Some(job);
        }
        // The searches in turn
        let open = glass_open(world);
        while let Some(job) = self.jobs.front_mut() {
            // A search starts only with ways to take
            if job.search.is_none() && work.expansions == 0 {
                break;
            }
            if job.search.is_none() {
                job.search = Some(RouteSearch::new(job.from, job.to, &self.shut));
                self.started += 1;
                for w in &job.waiters {
                    if let Some(a) = self.asks.get_mut(w) {
                        a.state = PathState::Working;
                    }
                }
            }
            let search = job.search.as_mut().unwrap();
            if !search.step(mesh, &open, leg, &mut work) {
                break;
            }
            let path = search.take().expect("a finished search");
            let job = self.jobs.pop_front().unwrap();
            for w in job.waiters {
                let Some(a) = self.asks.get_mut(&w) else { continue };
                let mut mine = path.clone();
                on_to_feet(&mut mine, a.request.to);
                a.state = match mine.reached {
                    Reached::Goal => PathState::Done(mine),
                    Reached::Closest { gap } | Reached::Truncated { gap } => PathState::Closest(mine, gap),
                };
                a.job = None;
            }
        }
        self.spent = work.spent_since(budget);
    }
}

/// An exposure or cover question, asked of the lines of sight
#[derive(Clone, Debug)]
pub enum LineQuery {
    /// `exposure(feet, eyes, threats, ..)`
    Exposure { feet: V3, eyes: [f32; 2], threats: Vec<Threat> },
    /// `CoverMap::best_against(near, within, threats, k, ..)`
    Cover { near: V3, within: f32, threats: Vec<V3>, k: usize },
}

/// A line question's answer
#[derive(Clone, Debug, PartialEq)]
pub enum LineAnswer {
    Exposure(Exposure),
    Cover(Vec<CoverPick>),
}

/// The queue of exposure and cover questions: `step` casts at most its count of rays a tick,
/// first asked first, and an answer is the one the question gets asked at once with
/// `line_clear` (`rooms_first` as set here; whatever the slicing: a question's rays are kept by their ends while it is
/// worked, and it is asked again from them in the next tick when the rays ran out part way),
/// as long as the world stands still while it is worked.
///
/// A question can be worked over several ticks, its rays cast as each slice runs: a door that
/// moves or a pane that breaks part way can give an answer that mixes the world before and
/// after, one no question asked at once gives. A caller that needs an answer true to one state
/// of the world cancels its questions still waiting when a door moves or a pane breaks, and
/// asks them again (an answer already given is as old after such a change). Answers are kept
/// until taken (`take`) or cancelled, so a caller takes each one.
#[derive(Default)]
pub struct Lines {
    next: u32,
    asks: BTreeMap<u32, LineQuery>,
    order: VecDeque<u32>,
    answers: BTreeMap<u32, LineAnswer>,
    /// The rays of the question being worked, by their ends' bits
    rays: HashMap<[u32; 6], bool>,
    /// The rays the last step cast
    spent: u32,
    /// The rays `Squad` gives it a tick (`LINE_RAYS_PER_TICK` unless changed)
    pub per_tick: Option<u32>,
    /// Whether a line the rooms rule out (`rooms_rule_out`) is taken as blocked without a ray.
    /// Ours: off. The rooms' portals miss some openings a shot goes through (on ew03, m02,
    /// cl11 and rm02 about 1 in 100 of the lines they rule out is clear end to end), so with it
    /// on the answers differ from the plain ray's there; off, every line is the ray's.
    pub rooms_first: bool,
}

impl Lines {
    pub fn new() -> Lines {
        Lines::default()
    }

    /// Queue a question, and its id
    pub fn ask(&mut self, q: LineQuery) -> u32 {
        self.next = self.next.wrapping_add(1).max(1);
        self.asks.insert(self.next, q);
        self.order.push_back(self.next);
        self.next
    }

    /// The answer, once there is one
    pub fn answer(&self, id: u32) -> Option<&LineAnswer> {
        self.answers.get(&id)
    }

    /// The answer, taken out of the queue, once there is one
    pub fn take(&mut self, id: u32) -> Option<LineAnswer> {
        self.answers.remove(&id)
    }

    /// Drop a question, or its answer; the rays kept are the question being worked's, so they
    /// go with it
    pub fn cancel(&mut self, id: u32) {
        if self.asks.remove(&id).is_some() {
            if self.order.front() == Some(&id) {
                self.rays.clear();
            }
            self.order.retain(|&k| k != id);
        }
        self.answers.remove(&id);
    }

    pub fn clear(&mut self) {
        self.asks.clear();
        self.order.clear();
        self.answers.clear();
        self.rays.clear();
        self.spent = 0;
    }

    /// How many questions are not answered yet
    pub fn waiting(&self) -> usize {
        self.order.len()
    }

    /// The rays the last step cast
    pub fn spent(&self) -> u32 {
        self.spent
    }

    /// Answer what `rays` rays a tick allow
    pub fn step(&mut self, sim: &Sim, cover: &CoverMap, rays: u32) {
        self.step_with(sim, cover, rays, |a, b| ray_clear(sim, a, b));
    }

    /// As `step`, with `ray` the ray a line not ruled out by the rooms casts (`step`'s is
    /// `ray_clear`): for a caller that counts them
    pub fn step_with(&mut self, sim: &Sim, cover: &CoverMap, rays: u32, ray: impl Fn(V3, V3) -> bool) {
        let left = std::cell::Cell::new(rays);
        let starved = std::cell::Cell::new(false);
        let mut rooms = RoomCheck::default();
        let rooms_first = self.rooms_first;
        while let Some(&id) = self.order.front() {
            starved.set(false);
            let memo = &mut self.rays;
            let mut sees = |a: V3, b: V3| {
                let key = [a[0].to_bits(), a[1].to_bits(), a[2].to_bits(), b[0].to_bits(), b[1].to_bits(), b[2].to_bits()];
                if let Some(&clear) = memo.get(&key) {
                    return clear;
                }
                if rooms_first && rooms.rule_out(sim, a, b) {
                    memo.insert(key, false);
                    return false;
                }
                if starved.get() || left.get() == 0 {
                    starved.set(true);
                    return true;
                }
                left.set(left.get() - 1);
                let clear = ray(a, b);
                memo.insert(key, clear);
                clear
            };
            let answer = match &self.asks[&id] {
                LineQuery::Exposure { feet, eyes, threats } => LineAnswer::Exposure(exposure(*feet, *eyes, threats, &mut sees)),
                LineQuery::Cover { near, within, threats, k } => LineAnswer::Cover(cover.best_against(*near, *within, threats, *k, &mut sees)),
            };
            if starved.get() {
                break;
            }
            self.order.pop_front();
            self.asks.remove(&id);
            self.answers.insert(id, answer);
            self.rays.clear();
        }
        self.spent = rays - left.get();
    }
}

/// Whether a shot from `a` toward `b` gets within `LINE_SLACK` of it: a ray across the level
pub fn ray_clear(sim: &Sim, a: V3, b: V3) -> bool {
    let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
    sim.shot_reach(a, b) >= d - LINE_SLACK
}

/// The line test of the exposure and cover questions: with `rooms_first`, the rooms first
/// (`rooms_rule_out`), then the ray (`ray_clear`)
pub fn line_clear(sim: &Sim, a: V3, b: V3, rooms_first: bool) -> bool {
    !(rooms_first && rooms_rule_out(sim, a, b)) && ray_clear(sim, a, b)
}

/// Whether the rooms alone say no line joins `a` and `b`: going from the rooms that hold `a`
/// through the portals the line crosses (whatever their doors), it never gets into a room that
/// holds `b`. Rooms that hold both, the outdoors among them, never rule a line out, nor does a
/// line through a pane of glass (broken or not), which a window may hold where no portal is.
pub fn rooms_rule_out(sim: &Sim, a: V3, b: V3) -> bool {
    RoomCheck::default().rule_out(sim, a, b)
}

/// `rooms_rule_out`, keeping the rooms that hold each point asked
#[derive(Default)]
struct RoomCheck {
    holding: HashMap<[u32; 3], Vec<u32>>,
}

impl RoomCheck {
    fn rooms(&mut self, sim: &Sim, p: V3) -> Vec<u32> {
        self.holding.entry(bits(p)).or_insert_with(|| sim.visibility.rooms_holding(&sim.level, p, None)).clone()
    }

    fn rule_out(&mut self, sim: &Sim, a: V3, b: V3) -> bool {
        let (from, to) = (self.rooms(sim, a), self.rooms(sim, b));
        if from.is_empty() || to.is_empty() || sim.visibility.rooms_along(&from, &to, a, b, &[]).is_some() {
            return false;
        }
        let length = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
        if length < 1e-3 {
            return false;
        }
        let dir = [(b[0] - a[0]) / length, (b[1] - a[1]) / length, (b[2] - a[2]) / length];
        !sim.panes.iter().any(|p| p.raycast(a, dir).is_some_and(|d| d <= length))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::tactical::route::Reached;

    /// The squad's grid of `name` (with its ladders) seeded from its mission spawns, with the
    /// level, or none without the level's data
    fn level(name: &str) -> Option<(Sim, Grid)> {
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

    /// The demo level and its grid
    fn demo() -> (Sim, Grid) {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let seed = [0.0; 3];
        let grid = Grid::new(&sim.world, &sim.level, &sim.visibility, &[(seed, sim.world.floor_rooms(seed))]);
        (sim, grid)
    }

    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
    }

    /// The one-shot answer `NavMesh::path` gives a request, as a state
    fn one_shot(mesh: &NavMesh, grid: &Grid, world: &CollisionWorld, r: &PathRequest, shut: &[bool]) -> PathState {
        match mesh.path(grid, world, r.from, &world.floor_rooms(r.from), r.to, &world.floor_rooms(r.to), shut) {
            None => PathState::Failed,
            Some(p) => match p.reached {
                Reached::Goal => PathState::Done(p),
                Reached::Closest { gap } | Reached::Truncated { gap } => PathState::Closest(p, gap),
            },
        }
    }

    fn answered(s: &PathState) -> bool {
        !matches!(s, PathState::Waiting | PathState::Working)
    }

    #[test]
    fn a_sliced_search_gives_the_one_shot_route() {
        for name in ["rm05", "cl11"] {
            let Some((sim, grid)) = level(name) else { continue };
            let mesh = NavMesh::with_probes(&grid, &sim);
            let points: Vec<V3> = grid.points().map(|(_, at, _)| at).collect();
            let mut rng = Lcg(0x5eed ^ name.len() as u64);
            // Some doorways shut, the same for both
            let shut: Vec<bool> = (0..sim.level.portals.portals.len()).map(|_| rng.next() % 3 == 0).collect();
            let requests: Vec<PathRequest> = (0..30).map(|k| {
                let (a, b) = (points[rng.next() as usize % points.len()], points[rng.next() as usize % points.len()]);
                PathRequest { id: 0, from: a, to: b, by: k }
            }).collect();
            let mut planner = Planner::new();
            planner.set_doors(&shut);
            let ids: Vec<u32> = requests.iter().map(|&r| planner.ask(r)).collect();
            let mut answered_at: Vec<Option<u32>> = vec![None; ids.len()];
            let mut tick = 0u32;
            while answered_at.iter().any(Option::is_none) {
                // Any slice from 1 to 64 of each
                let budget = Work { expansions: 1 + rng.next() % 64, body_checks: 1 + rng.next() % 64 };
                planner.step(&mesh, &grid, &sim.world, budget);
                assert!(planner.spent().expansions <= budget.expansions && planner.spent().body_checks <= budget.body_checks);
                for (k, &id) in ids.iter().enumerate() {
                    if answered_at[k].is_none() && answered(planner.state(id)) {
                        answered_at[k] = Some(tick);
                    }
                }
                tick += 1;
                assert!(tick < 2_000_000, "{name}: never answered");
            }
            let (mut goals, mut closest) = (0, 0);
            for (k, r) in requests.iter().enumerate() {
                let want = one_shot(&mesh, &grid, &sim.world, r, &shut);
                assert_eq!(planner.state(ids[k]), &want, "{name}: request {k} {r:?}");
                goals += usize::from(matches!(want, PathState::Done(_)));
                closest += usize::from(matches!(want, PathState::Closest(..)));
            }
            // First asked, first answered
            assert!(answered_at.windows(2).all(|w| w[0] <= w[1]), "{name}: {answered_at:?}");
            println!("{name}: 30 requests sliced over {tick} ticks: {goals} to the goal, {closest} closest");
            assert!(goals > 0, "{name}: no way reached its goal");
        }
    }

    /// A survey, slow: 600 requests over rm05, cl11 and cl04 (feet on places and off them, about
    /// a third of the doors shut), worked in small random slices that cut long legs and attaches
    /// part way, each equal to the one-shot `NavMesh::path`
    #[test]
    #[ignore]
    fn six_hundred_sliced_routes_equal_the_one_shot_routes() {
        let mut total = 0;
        for name in ["rm05", "cl11", "cl04"] {
            let Some((sim, grid)) = level(name) else { continue };
            let mesh = NavMesh::with_probes(&grid, &sim);
            let points: Vec<V3> = grid.points().map(|(_, at, _)| at).collect();
            let mut rng = Lcg(0x600 ^ name.len() as u64);
            let shut: Vec<bool> = (0..sim.level.portals.portals.len()).map(|_| rng.next() % 3 == 0).collect();
            let mut feet = || {
                let p = points[rng.next() as usize % points.len()];
                let off = (rng.next() % 3) as f32 * 9.7;
                [p[0] + off, p[1], p[2] - off]
            };
            let requests: Vec<PathRequest> = (0..200).map(|k| PathRequest { id: 0, from: feet(), to: feet(), by: k }).collect();
            let mut planner = Planner::new();
            planner.set_doors(&shut);
            let ids: Vec<u32> = requests.iter().map(|&r| planner.ask(r)).collect();
            let mut ticks = 0u32;
            while !planner.idle() {
                planner.step(&mesh, &grid, &sim.world, Work { expansions: 1 + rng.next() % 64, body_checks: 1 + rng.next() % 24 });
                ticks += 1;
                assert!(ticks < 50_000_000, "{name}: never answered");
            }
            let (mut goals, mut closest, mut failed) = (0, 0, 0);
            for (k, r) in requests.iter().enumerate() {
                let want = one_shot(&mesh, &grid, &sim.world, r, &shut);
                assert_eq!(planner.state(ids[k]), &want, "{name}: request {k} {r:?}");
                goals += usize::from(matches!(want, PathState::Done(_)));
                closest += usize::from(matches!(want, PathState::Closest(..)));
                failed += usize::from(want == PathState::Failed);
            }
            total += requests.len();
            println!("{name}: 200 sliced routes over {ticks} ticks equal the one-shot: {goals} to the goal, {closest} closest, {failed} with no start");
        }
        println!("{total} sliced routes equal the one-shot routes");
    }

    #[test]
    fn a_sliced_search_on_the_demo_gives_the_one_shot_route() {
        let (sim, grid) = demo();
        let mesh = NavMesh::with_probes(&grid, &sim);
        let points: Vec<V3> = grid.points().map(|(_, at, _)| at).collect();
        let mut rng = Lcg(7);
        for slice in [1, 2, 5, 64] {
            let mut planner = Planner::new();
            let requests: Vec<PathRequest> = (0..10).map(|k| PathRequest { id: 0, from: points[rng.next() as usize % points.len()], to: points[rng.next() as usize % points.len()], by: k }).collect();
            let ids: Vec<u32> = requests.iter().map(|&r| planner.ask(r)).collect();
            for _ in 0..100_000 {
                if planner.idle() {
                    break;
                }
                planner.step(&mesh, &grid, &sim.world, Work { expansions: slice, body_checks: slice });
            }
            for (k, r) in requests.iter().enumerate() {
                assert_eq!(planner.state(ids[k]), &one_shot(&mesh, &grid, &sim.world, r, &[]), "slice {slice}: {r:?}");
            }
        }
    }

    #[test]
    fn a_newer_request_cancels_the_older() {
        let (sim, grid) = demo();
        let mesh = NavMesh::build(&grid);
        let (from, to1, to2) = ([-300.0, 0.0, -300.0], [300.0, 0.0, 300.0], [300.0, 0.0, -300.0]);
        let mut planner = Planner::new();
        let a = planner.ask(PathRequest { id: 0, from, to: to1, by: 0 });
        assert_eq!(planner.state(a), &PathState::Waiting);
        let b = planner.ask(PathRequest { id: 0, from, to: to2, by: 0 });
        assert_ne!(a, b);
        assert_eq!(planner.state(a), &PathState::Failed, "the older is dropped");
        assert_eq!(planner.waiting(), 1);
        // The same request again is the one the member has
        assert_eq!(planner.ask(PathRequest { id: 0, from, to: to2, by: 0 }), b);
        // Another member's does not cancel it
        let c = planner.ask(PathRequest { id: 0, from, to: to1, by: 1 });
        assert_eq!(planner.waiting(), 2);
        // Cancelled outright
        let d = planner.ask(PathRequest { id: 0, from: to1, to: from, by: 2 });
        planner.cancel(d);
        assert_eq!(planner.state(d), &PathState::Failed);
        for _ in 0..1000 {
            planner.step(&mesh, &grid, &sim.world, WORK_PER_TICK);
        }
        assert!(matches!(planner.state(b), PathState::Done(p) if p.points.last().unwrap().at == to2), "{:?}", planner.state(b));
        assert!(matches!(planner.state(c), PathState::Done(p) if p.points.last().unwrap().at == to1), "{:?}", planner.state(c));
        assert_eq!(planner.state(a), &PathState::Failed);
        assert_eq!(planner.started(), 2, "the cancelled ones were never searched");
        // A newer request drops the older's answer too
        let e = planner.ask(PathRequest { id: 0, from, to: to1, by: 0 });
        assert_eq!(planner.state(b), &PathState::Failed);
        assert_eq!(planner.state(e), &PathState::Waiting);
    }

    #[test]
    fn identical_requests_share_one_search() {
        let (sim, grid) = demo();
        let mesh = NavMesh::build(&grid);
        let from = [-300.0, 0.0, -300.0];
        // Feet a little apart, at the same place of the grid: the place itself, and beside it
        let place = |p: V3| grid.attach_place(&sim.world, p, &sim.world.floor_rooms(p)).unwrap();
        let near = grid.at(place([300.0, 0.0, 300.0]));
        let to = [near[0] + 3.0, near[1], near[2] - 2.0];
        assert_eq!(place(to), place(near));
        let mut planner = Planner::new();
        let a = planner.ask(PathRequest { id: 0, from, to, by: 0 });
        let b = planner.ask(PathRequest { id: 0, from, to: near, by: 1 });
        let c = planner.ask(PathRequest { id: 0, from, to, by: 2 });
        planner.step(&mesh, &grid, &sim.world, Work { expansions: 0, body_checks: 64 });
        assert_eq!(planner.searches(), 1, "one search for the three");
        for _ in 0..1000 {
            planner.step(&mesh, &grid, &sim.world, WORK_PER_TICK);
        }
        assert_eq!(planner.started(), 1);
        for (id, goal) in [(a, to), (b, near), (c, to)] {
            let r = PathRequest { id, from, to: goal, by: 0 };
            assert_eq!(planner.state(id), &one_shot(&mesh, &grid, &sim.world, &r, &[]), "each its own feet");
        }
        // Asked in a later tick, a search not yet started is still shared
        let d = planner.ask(PathRequest { id: 0, from, to, by: 3 });
        let e = planner.ask(PathRequest { id: 0, from: to, to: from, by: 4 });
        planner.step(&mesh, &grid, &sim.world, Work { expansions: 0, body_checks: 64 });
        assert_eq!(planner.searches(), 2);
        let f = planner.ask(PathRequest { id: 0, from, to, by: 5 });
        planner.step(&mesh, &grid, &sim.world, Work { expansions: 0, body_checks: 64 });
        assert_eq!(planner.searches(), 2, "f waits on d's search");
        // Once that search has started, the same request is a search of its own
        planner.step(&mesh, &grid, &sim.world, Work { expansions: 1, body_checks: 0 });
        assert_eq!(planner.state(d), &PathState::Working);
        let g = planner.ask(PathRequest { id: 0, from, to, by: 6 });
        planner.step(&mesh, &grid, &sim.world, Work { expansions: 0, body_checks: 64 });
        assert_eq!(planner.searches(), 3, "d started, e and g queued");
        for _ in 0..1000 {
            planner.step(&mesh, &grid, &sim.world, WORK_PER_TICK);
        }
        assert_eq!(planner.started(), 4);
        assert!(answered(planner.state(d)));
        assert_eq!(planner.state(d), planner.state(f));
        assert_eq!(planner.state(d), planner.state(g));
        assert!(answered(planner.state(e)));
    }

    /// `GridLeg`, counting the parts it is asked
    struct Counted<'a> {
        leg: GridLeg<'a>,
        asked: &'a std::cell::Cell<u32>,
    }

    impl LegCheck for Counted<'_> {
        fn parts(&self, p: V3, q: V3) -> u32 {
            self.leg.parts(p, q)
        }

        fn fits(&self, p: V3, q: V3, parts: std::ops::Range<u32>) -> bool {
            self.asked.set(self.asked.get() + parts.len() as u32);
            self.leg.fits(p, q, parts)
        }
    }

    /// The planner given random slices, some empty: never more body checks made (on legs or
    /// attaches, counted where they are made, not by the planner's word) or ways taken than it
    /// was given
    fn within_budget(sim: &Sim, grid: &Grid, mesh: &NavMesh, label: &str) {
        use crate::sim::nav::body_checks_made;
        let points: Vec<V3> = grid.points().map(|(_, at, _)| at).collect();
        let mut rng = Lcg(99);
        let mut planner = Planner::new();
        for k in 0..8 {
            planner.ask(PathRequest { id: 0, from: points[rng.next() as usize % points.len()], to: points[rng.next() as usize % points.len()], by: k });
        }
        let asked = std::cell::Cell::new(0u32);
        let leg = Counted { leg: GridLeg { grid, world: &sim.world }, asked: &asked };
        let (mut ticks, mut most) = (0, Work::default());
        while !planner.idle() {
            let budget = Work { expansions: rng.next() % 9, body_checks: rng.next() % 40 };
            asked.set(0);
            let before = body_checks_made();
            planner.step_with(mesh, grid, &sim.world, budget, &leg);
            let made = body_checks_made() - before;
            let spent = planner.spent();
            assert!(made <= u64::from(budget.body_checks), "{label}: {made} body checks made, given {budget:?}");
            assert!(made <= u64::from(spent.body_checks), "{label}: {made} body checks made, {spent:?} counted");
            assert!(spent.body_checks >= asked.get(), "{label}: the legs' parts asked are counted");
            assert!(spent.expansions <= budget.expansions && spent.body_checks <= budget.body_checks, "{label}: {spent:?} given {budget:?}");
            if budget.is_empty() {
                assert!(spent.is_empty());
            }
            most = Work { expansions: most.expansions.max(spent.expansions), body_checks: most.body_checks.max(spent.body_checks) };
            ticks += 1;
            assert!(ticks < 1_000_000, "{label}: never done");
        }
        // Legs longer than any slice were among them, checked over several
        let longest = planner.asks.values().filter_map(|a| match &a.state {
            PathState::Done(r) | PathState::Closest(r, _) => r.points.windows(2).filter(|w| w[0].via.is_none() && w[1].via.is_none())
                .map(|w| crate::sim::nav::leg_parts(w[0].at, w[1].at)).max(),
            _ => None,
        }).max().unwrap_or(0);
        assert!(longest >= 40, "{label}: the longest leg takes {longest} body checks, no more than a slice may");
        println!("{label}: 8 requests in {ticks} ticks, the most a tick {most:?}, the longest leg {longest} body checks");
    }

    #[test]
    fn the_planner_never_does_more_than_its_budget_a_tick() {
        let (sim, grid) = demo();
        within_budget(&sim, &grid, &NavMesh::with_probes(&grid, &sim), "demo");
        if let Some((sim, grid)) = level("rm05") {
            within_budget(&sim, &grid, &NavMesh::with_probes(&grid, &sim), "rm05");
        }
    }

    #[test]
    fn an_unreachable_goal_ends_as_closest_without_a_full_search() {
        let Some((sim, grid)) = level("rm05") else { return };
        // Without the probes, whose links join rm05's parts
        let mesh = NavMesh::build(&grid);
        let group = |i: u32| mesh.polys[mesh.poly_of(i).unwrap() as usize].group;
        let points: Vec<(u32, V3, u32)> = grid.points().collect();
        let (start, from, _) = points[0];
        let (_, to, _) = *points.iter().find(|p| group(p.0) != group(start)).expect("rm05 has a second part");
        let mut planner = Planner::new();
        let id = planner.ask(PathRequest { id: 0, from, to, by: 0 });
        let mut ticks = 0;
        while !planner.idle() {
            planner.step(&mesh, &grid, &sim.world, WORK_PER_TICK);
            ticks += 1;
            assert!(ticks < 10_000);
        }
        let PathState::Closest(route, gap) = planner.state(id) else { panic!("{:?}", planner.state(id)) };
        let part = mesh.polys.iter().filter(|p| p.group == group(start)).count();
        assert!(*gap > 0.0);
        assert!(route.expanded < part, "opened {} of the {part} polygons of the start's part", route.expanded);
        println!("rm05: unreachable goal: closest by {gap:.0} in {ticks} ticks, {} of {part} polygons opened", route.expanded);
    }

    /// A few feet and threats' eyes at places of the grid, for the line questions
    fn line_questions(grid: &Grid, sim: &Sim, cover: &CoverMap, rng: &mut Lcg) -> Vec<LineQuery> {
        let params = *sim.world.params();
        let points: Vec<V3> = grid.points().map(|(_, at, _)| at).collect();
        let mut pick = || points[rng.next() as usize % points.len()];
        let mut out = Vec::new();
        for k in 0..12 {
            let threats: Vec<Threat> = (0..1 + k % 3).map(|_| {
                let t = pick();
                Threat { eye: [t[0], t[1] + params.eye(false), t[2]], firsthand: true }
            }).collect();
            if k % 4 == 3 && !cover.points.is_empty() {
                out.push(LineQuery::Cover { near: pick(), within: 600.0, threats: threats.iter().map(|t| t.eye).collect(), k: 8 });
            } else {
                out.push(LineQuery::Exposure { feet: pick(), eyes: [params.eye(true), params.eye(false)], threats });
            }
        }
        out
    }

    fn at_once(q: &LineQuery, sim: &Sim, cover: &CoverMap, rooms_first: bool) -> LineAnswer {
        match q {
            LineQuery::Exposure { feet, eyes, threats } => LineAnswer::Exposure(exposure(*feet, *eyes, threats, |a, b| line_clear(sim, a, b, rooms_first))),
            LineQuery::Cover { near, within, threats, k } => LineAnswer::Cover(cover.best_against(*near, *within, threats, *k, |a, b| line_clear(sim, a, b, rooms_first))),
        }
    }

    fn cover_of(sim: &Sim, grid: &Grid) -> CoverMap {
        let mesh = NavMesh::build(grid);
        let rooms = crate::sim::tactical::rooms::Rooms::build(sim, &mesh);
        let mut cover = CoverMap::candidates(grid, &mesh, &rooms, None, &sim.world);
        cover.scan_all(&sim.world, grid);
        cover
    }

    #[test]
    fn budgeted_line_queries_answer_as_unbudgeted() {
        for name in ["rm05", "cl11"] {
            let Some((sim, grid)) = level(name) else { continue };
            let cover = cover_of(&sim, &grid);
            let mut rng = Lcg(3);
            let questions = line_questions(&grid, &sim, &cover, &mut rng);
            for rooms_first in [false, true] {
                let mut lines = Lines { rooms_first, ..Lines::new() };
                let ids: Vec<u32> = questions.iter().map(|q| lines.ask(q.clone())).collect();
                let mut ticks = 0;
                while lines.waiting() > 0 {
                    let rays = rng.next() % 5;
                    lines.step(&sim, &cover, rays);
                    assert!(lines.spent() <= rays);
                    ticks += 1;
                    assert!(ticks < 100_000, "{name}: never answered");
                }
                for (q, id) in questions.iter().zip(&ids) {
                    assert_eq!(lines.answer(*id), Some(&at_once(q, &sim, &cover, rooms_first)), "{name}: rooms first {rooms_first}: {q:?}");
                }
                println!("{name}: {} line questions answered over {ticks} ticks, rooms first {rooms_first}", questions.len());
            }
        }
    }

    #[test]
    fn cancelling_the_question_being_worked_drops_its_rays() {
        let (sim, grid) = demo();
        let cover = cover_of(&sim, &grid);
        let questions = line_questions(&grid, &sim, &cover, &mut Lcg(5));
        let mut lines = Lines::new();
        let ids: Vec<u32> = questions.iter().map(|q| lines.ask(q.clone())).collect();
        // Part way through the first question
        lines.step(&sim, &cover, 1);
        assert_eq!(lines.waiting(), questions.len());
        assert!(!lines.rays.is_empty());
        // Cancelling one behind it keeps them, cancelling it drops them
        lines.cancel(ids[1]);
        assert!(!lines.rays.is_empty());
        lines.cancel(ids[0]);
        assert!(lines.rays.is_empty());
        while lines.waiting() > 0 {
            lines.step(&sim, &cover, 3);
        }
        assert_eq!(lines.answer(ids[2]), Some(&at_once(&questions[2], &sim, &cover, false)));
    }

    #[test]
    fn the_line_queue_never_casts_more_than_its_budget_a_tick() {
        let (sim, grid) = demo();
        let cover = cover_of(&sim, &grid);
        let mut rng = Lcg(5);
        let questions = line_questions(&grid, &sim, &cover, &mut rng);
        let mut lines = Lines::new();
        let ids: Vec<u32> = questions.iter().map(|q| lines.ask(q.clone())).collect();
        let cast = std::cell::Cell::new(0u32);
        let mut ticks = 0;
        while lines.waiting() > 0 {
            let rays = rng.next() % 4;
            cast.set(0);
            lines.step_with(&sim, &cover, rays, |a, b| {
                cast.set(cast.get() + 1);
                ray_clear(&sim, a, b)
            });
            assert!(cast.get() <= rays, "{} rays cast, given {rays}", cast.get());
            assert_eq!(lines.spent(), cast.get());
            ticks += 1;
            assert!(ticks < 100_000);
        }
        for (q, id) in questions.iter().zip(&ids) {
            assert_eq!(lines.take(*id), Some(at_once(q, &sim, &cover, false)));
        }
        assert_eq!(lines.answer(ids[0]), None, "taken");
    }

    /// A survey, not a test: how often the rooms rule out a line the ray finds clear (why
    /// `rooms_first` is off), and what each costs
    #[test]
    #[ignore]
    fn the_room_check_against_the_ray() {
        let mut failed: Vec<String> = Vec::new();
        for name in ["rm05", "cl11", "rm02", "cl04", "cl16", "CL08", "bt05", "ew03", "m02"] {
            let Some((sim, grid)) = level(name) else { continue };
            let params = *sim.world.params();
            let points: Vec<V3> = grid.points().map(|(_, at, _)| [at[0], at[1] + params.eye(false), at[2]]).collect();
            let mut rng = Lcg(11);
            let (mut ruled, mut clear, mut wrong) = (0, 0, Vec::new());
            let (mut rooms_time, mut ray_time) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
            for _ in 0..3000 {
                let (a, b) = (points[rng.next() as usize % points.len()], points[rng.next() as usize % points.len()]);
                let t = std::time::Instant::now();
                let out = rooms_rule_out(&sim, a, b);
                rooms_time += t.elapsed();
                let t = std::time::Instant::now();
                let seen = ray_clear(&sim, a, b);
                ray_time += t.elapsed();
                ruled += usize::from(out);
                clear += usize::from(seen);
                if out && seen {
                    wrong.push((a, b));
                }
            }
            println!("{name}: 3000 lines: {clear} clear, {ruled} ruled out by the rooms, {} wrongly; rooms {:.1} us a line, ray {:.1} us",
                wrong.len(), rooms_time.as_secs_f64() * 1e6 / 3000.0, ray_time.as_secs_f64() * 1e6 / 3000.0);
            // Each room by number, with whether it is open to the sky
            let open = |n: u32| (0..sim.level.rooms.rooms.len()).find(|&i| sim.visibility.number_of(i) == Some(n))
                .map(|i| sim.level.rooms.rooms[i].flash_space == crate::map::FlashSpace::Open);
            for &(a, b) in wrong.iter().take(10) {
                let (from, to) = (sim.visibility.rooms_holding(&sim.level, a, None), sim.visibility.rooms_holding(&sim.level, b, None));
                let reached = sim.visibility.rooms_along(&from, &[], a, b, &[]);
                let tag = |rs: &[u32]| rs.iter().map(|&n| format!("{n}{}", if open(n) == Some(true) { "o" } else { "" })).collect::<Vec<_>>().join(",");
                println!("{name}: ruled out but clear: {a:?} [{}] to {b:?} [{}], reached [{}]", tag(&from), tag(&to), tag(reached.as_deref().unwrap_or(&[])));
            }
            failed.extend(wrong.iter().map(|w| format!("{name}: {w:?}")));
        }
        println!("the rooms ruled out {} clear lines in all", failed.len());
    }
}
