//! One thread that holds the loaded level for the PLAN page: the ways between points, the doors a
//! point can reach, and throws at a spot. The page asks and takes answers when they are there; it
//! never waits. The latest request of a kind wins.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

use crate::collision::CollisionWorld;
use crate::plan::edit::Router;
use crate::plan::steps::Grenade;
use crate::shell::plan_route::SimRouter;
use crate::sim::lob;
use crate::sim::nav::Grid;
use crate::sim::squad::team::doors_to_open;

type V3 = [f32; 3];

pub use crate::sim::squad::team::IN_REACH;

/// The names of the doors a mission's own file locks or jams, as the planning screen takes them
pub fn mission_locks(layout: &crate::mission::Layout) -> Vec<String> {
    layout.door_states.iter()
        .filter(|(_, k)| matches!(k, crate::mission::DoorStateKind::Locked | crate::mission::DoorStateKind::Jammed))
        .map(|(n, _)| n.clone())
        .collect()
}

/// Why something cannot be done
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NoFloor,
    NoWay,
    TooFar,
    Wall,
}

impl Why {
    /// The design's words. `who` is the point ("Blue 9"), `from` the one the way starts at
    pub fn words(self, who: &str, from: &str) -> String {

        match self {
            Why::NoFloor => format!("There is no floor here. {who} cannot stand on this spot."),
            Why::NoWay => format!("No way leads from {from} to this spot."),
            Why::TooFar => "Too far. Move the point closer.".to_string(),
            Why::Wall => "A wall is in the way.".to_string(),
        }
    }
}

/// A leg found
#[derive(Clone, Debug, PartialEq)]
pub struct Leg {
    /// Where the point stands: on the floor, clear of the walls
    pub to: V3,
    /// The route points between the two ends
    pub way: Vec<V3>,
}

/// A doorway a point can walk to
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoorAt {
    /// The door, as the level's list counts
    pub door: usize,
    /// The middle of its shut leaf
    pub at: V3,
    /// How far the walk to it is
    pub walk: f32,
    pub locked: bool,
    /// A door that opens by itself: never breached
    pub automatic: bool,
}

/// A throw that goes off near enough to its spot
#[derive(Clone, Debug, PartialEq)]
pub struct Throw {
    /// The flight, from the hand to where it goes off
    pub path: Vec<V3>,
    pub lands: V3,
    /// How far from the spot it goes off
    pub miss: f32,
    /// The door that stands open for it
    pub door: Option<usize>,
    /// Nothing solid stands between the burst and where it is thrown from
    pub exposed: bool,
}

/// The level's work, done on the worker's thread
pub trait Ways {
    fn leg(&mut self, from: V3, to: V3) -> Result<Leg, Why>;
    fn doors(&mut self, from: V3) -> Vec<DoorAt>;
    fn throw(&mut self, from: V3, spot: V3, kind: Grenade) -> Result<Throw, Why>;
}

/// What the page asks. `id` comes back with the answer (the page's point)
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Leg { id: u64, from: V3, to: V3 },
    /// Every leg of the plan, as (id, from, to)
    Check(Vec<(u64, V3, V3)>),
    Doors { id: u64, from: V3 },
    Throw { id: u64, from: V3, spot: V3, kind: Grenade },
}

/// The kinds of request, in the order they are served
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Leg,
    Throw,
    Doors,
    Check,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Leg { id: u64, result: Result<Leg, Why> },
    /// The legs that cannot be walked
    Check(Vec<(u64, Why)>),
    Doors { id: u64, doors: Vec<DoorAt> },
    Throw { id: u64, result: Result<Throw, Why> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Loading,
    Ready,
    Failed,
}

const KINDS: usize = 4;
const LOADING: u8 = 0;
const READY: u8 = 1;
const FAILED: u8 = 2;

impl Request {
    fn kind(&self) -> Kind {
        match self {
            Request::Leg { .. } => Kind::Leg,
            Request::Check(_) => Kind::Check,
            Request::Doors { .. } => Kind::Doors,
            Request::Throw { .. } => Kind::Throw,
        }
    }
}

/// What the page and the thread share
struct Shared {
    /// The request of each kind not yet taken, with its number
    asked: Mutex<[Option<(u64, Request)>; KINDS]>,
    more: Condvar,
    quit: AtomicBool,
    state: AtomicU8,
}

/// The page's end of the thread. Dropping it stops the thread, which frees the level
pub struct PlanWorker {
    shared: Arc<Shared>,
    answers: Receiver<(u64, Kind, Answer)>,
    /// The number of the latest request of each kind, and whether its answer is still to come
    latest: [u64; KINDS],
    waiting: [bool; KINDS],
    asked: u64,
}

impl PlanWorker {
    /// A worker whose thread makes its level with `load` (none: failed)
    pub fn with<W: Ways>(load: impl FnOnce() -> Option<W> + Send + 'static) -> PlanWorker {
        let shared = Arc::new(Shared { asked: Mutex::default(), more: Condvar::new(), quit: AtomicBool::new(false), state: AtomicU8::new(LOADING) });
        let (tell, answers) = channel();
        let theirs = shared.clone();
        let started = std::thread::Builder::new().name("plan-map".to_string()).spawn(move || {
            let guard = FailOnPanic(theirs);
            match load() {
                Some(mut ways) => {
                    guard.0.state.store(READY, Ordering::SeqCst);
                    serve(&mut ways, &guard.0, &tell);
                }
                None => guard.0.state.store(FAILED, Ordering::SeqCst),
            }
        });
        if started.is_err() {
            shared.state.store(FAILED, Ordering::SeqCst);
        }
        PlanWorker { shared, answers, latest: [0; KINDS], waiting: [false; KINDS], asked: 0 }
    }

    /// A worker on the level at `map`, its ways reaching `starts` (`plan_route::router_starts`)
    pub fn open(map: PathBuf, starts: Vec<V3>) -> PlanWorker {
        PlanWorker::with(move || LevelWays::load(&map, &starts))
    }

    /// `open`, the doors the mission locks (`mission_locks`) locked too
    pub fn open_locked(map: PathBuf, starts: Vec<V3>, locked: Vec<String>) -> PlanWorker {
        PlanWorker::with(move || {
            let mut ways = LevelWays::load(&map, &starts)?;
            let level = crate::map::read(&map).ok()?;
            ways.lock(&crate::map_view::wire::locked_doorway_indices_with(&level, &locked));
            Some(ways)
        })
    }

    pub fn state(&self) -> State {
        match self.shared.state.load(Ordering::SeqCst) {
            LOADING => State::Loading,
            READY => State::Ready,
            _ => State::Failed,
        }
    }

    pub fn ask(&mut self, request: Request) {
        let k = request.kind() as usize;
        self.asked += 1;
        (self.latest[k], self.waiting[k]) = (self.asked, true);
        if let Ok(mut slots) = self.shared.asked.lock() {
            slots[k] = Some((self.asked, request));
        }
        self.shared.more.notify_one();
    }

    /// Whether the latest request of a kind has no answer taken yet
    pub fn pending(&self, kind: Kind) -> bool {
        self.waiting[kind as usize] && self.state() != State::Failed
    }

    /// The answers that have come to the latest requests
    pub fn poll(&mut self) -> Vec<Answer> {
        let mut out = Vec::new();
        while let Ok((number, kind, answer)) = self.answers.try_recv() {
            let k = kind as usize;
            if number == self.latest[k] {
                self.waiting[k] = false;
                out.push(answer);
            }
        }
        out
    }
}

impl Drop for PlanWorker {
    /// The thread is told to stop and not waited for: the page never waits
    fn drop(&mut self) {
        // Under the lock, so that a thread about to sleep does not miss it
        let _slots = self.shared.asked.lock();
        self.shared.quit.store(true, Ordering::SeqCst);
        self.shared.more.notify_one();
    }
}

/// Says the worker failed when its thread dies of a fault
struct FailOnPanic(Arc<Shared>);

impl Drop for FailOnPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.state.store(FAILED, Ordering::SeqCst);
        }
    }
}

/// The thread's work until it is told to stop. A check goes a leg at a time, so that whatever else is asked is
/// served between two legs
fn serve<W: Ways>(ways: &mut W, shared: &Shared, tell: &Sender<(u64, Kind, Answer)>) {
    // The check under way: its number, the legs left, the broken ones
    let mut check: Option<(u64, std::vec::IntoIter<(u64, V3, V3)>, Vec<(u64, Why)>)> = None;
    loop {
        let job = {
            let Ok(mut slots) = shared.asked.lock() else { return };
            loop {
                if shared.quit.load(Ordering::SeqCst) {
                    return;
                }
                if let Some((number, Request::Check(legs))) = slots[Kind::Check as usize].take() {
                    check = Some((number, legs.into_iter(), Vec::new()));
                }
                let job = slots.iter_mut().find_map(Option::take);
                if job.is_some() || check.is_some() {
                    break job;
                }
                let Ok(next) = shared.more.wait(slots) else { return };
                slots = next;
            }
        };
        // (the receiver gone: the page has dropped the worker, which the next turn sees)
        if let Some((number, request)) = job {
            let kind = request.kind();
            let answer = match request {
                Request::Leg { id, from, to } => Answer::Leg { id, result: ways.leg(from, to) },
                Request::Doors { id, from } => Answer::Doors { id, doors: ways.doors(from) },
                Request::Throw { id, from, spot, kind } => Answer::Throw { id, result: ways.throw(from, spot, kind) },
                Request::Check(_) => continue,
            };
            let _ = tell.send((number, kind, answer));
        } else if let Some((number, mut legs, mut broken)) = check.take() {
            match legs.next() {
                Some((id, from, to)) => {
                    if let Err(why) = ways.leg(from, to) {
                        broken.push((id, why));
                    }
                    check = Some((number, legs, broken));
                }
                None => {
                    let _ = tell.send((number, Kind::Check, Answer::Check(broken)));
                }
            }
        }
    }
}

/// The level's ways, as the teams walk them and throw
pub struct LevelWays {
    router: SimRouter,
}

impl LevelWays {
    pub fn load(map: &std::path::Path, starts: &[V3]) -> Option<LevelWays> {

        SimRouter::new(map, starts).map(|router| LevelWays { router })
    }
}

impl LevelWays {
    /// The places the ways go over, for measuring
    #[cfg(test)]
    fn places(&mut self) -> Vec<V3> {
        self.router.parts().1.grid.points().map(|p| p.1).collect()
    }
}

impl LevelWays {
    /// Lock the doors that stand in the doorways `portals`
    fn lock(&mut self, portals: &std::collections::HashSet<usize>) {
        let (sim, _) = self.router.parts();
        let doors: Vec<usize> = sim.doors.iter().enumerate().filter(|(_, d)| d.portal.is_some_and(|p| portals.contains(&p))).map(|(i, _)| i).collect();
        self.router.lock_doors(doors);
    }

    /// Where a point stands: on the floor under it, clear of the walls
    fn stand(&self, p: V3) -> Option<V3> {
        self.router.floor_under(p).map(|f| self.router.free_spot(f))
    }
}

impl Ways for LevelWays {
    fn leg(&mut self, from: V3, to: V3) -> Result<Leg, Why> {
        let to = self.stand(to).ok_or(Why::NoFloor)?;
        let way = self.router.route(from, to).ok_or(Why::NoWay)?;
        Ok(Leg { to, way })
    }

    fn doors(&mut self, from: V3) -> Vec<DoorAt> {
        let Some(at) = self.stand(from) else { return Vec::new() };
        let (sim, nav) = self.router.parts();
        let rooms = sim.standing_rooms(at, None).0;
        // One flood from the point gives the walk to every place of the grid
        let far = nav.grid.distances(&sim.world, at, &rooms, &[]);
        let walk_to = |p: V3| {
            let floor = Grid::floor(&sim.world, p, &sim.standing_rooms(p, None).0)?;
            let node = nav.grid.locate(floor, &sim.standing_rooms(floor, None).0)?;
            Some(far[node as usize]).filter(|walk| walk.is_finite())
        };
        let mut seen = Vec::new();
        let mut out: Vec<DoorAt> = sim.doors.iter().enumerate().filter_map(|(door, d)| {
            // Each doorway once, however many leaves stand in it
            let portal = d.portal.filter(|p| !seen.contains(p))?;
            let centre = d.center(0.0);
            let across = d.axes[d.thin_axis];
            let long = across[0].hypot(across[2]).max(f32::EPSILON);
            // A body's width clear of the leaf, on either side of it
            let walk = [2.0, -2.0].into_iter().filter_map(|side| {
                let off = side * crate::sim::sweep::RADIUS / long;
                walk_to([centre[0] + across[0] * off, centre[1], centre[2] + across[2] * off])
            }).min_by(f32::total_cmp)?;
            seen.push(portal);
            Some(DoorAt { door, at: centre, walk, locked: sim.gadgets.locked.contains(&door), automatic: d.auto })
        }).collect();
        out.sort_by(|a, b| a.walk.total_cmp(&b.walk));
        out
    }

    fn throw(&mut self, from: V3, spot: V3, kind: Grenade) -> Result<Throw, Why> {
        let spot = self.router.floor_under(spot).ok_or(Why::NoFloor)?;
        let at = self.stand(from).ok_or(Why::NoFloor)?;
        let (sim, _) = self.router.parts();
        let eye = [at[0], at[1] + sim.world.params().eye_height, at[2]];
        let near = doors_to_open(sim, at);
        let mut throw = throw_at(&mut sim.world, &near, eye, spot, kind)?;
        // The burst is judged with the door it went through standing open
        let open = throw.door.map(|d| (d, sim.door_states[d].open));
        if let Some((door, _)) = open {
            sim.world.set_door_open(door, 1.0);
        }
        throw.exposed = [at, eye].iter().any(|&man| sim.blast_clear(None, throw.lands, [man[0], (man[1] + eye[1]) / 2.0, man[2]]));
        if let Some((door, was)) = open {
            sim.world.set_door_open(door, was);
        }
        Ok(throw)
    }
}

/// The fuse the original's grenade of a kind has
fn fuse_of(kind: Grenade) -> f32 {
    match kind {
        Grenade::Flashbang => crate::grenade::ORIGINAL_FLASH_FUSE,
        Grenade::FragGrenade => crate::grenade::ORIGINAL_FRAG_FUSE,
    }
}

/// Why no throw from `eye` comes near `spot`
pub fn no_throw(eye: V3, spot: V3, kind: Grenade) -> Why {
    // Past what the arm gives on open ground it is the distance; nearer than that, something stands in the way
    let across = (spot[0] - eye[0]).hypot(spot[2] - eye[2]);
    if across > lob::open_reach(fuse_of(kind), eye[1] - spot[1]) + IN_REACH { Why::TooFar } else { Why::Wall }
}

/// A throw from an eye at `eye` at `spot`, with the doors `near` (door, how far it stands open)
/// each tried open when it cannot be made as they stand. The world's doors are as before on return
pub fn throw_at(world: &mut CollisionWorld, near: &[(usize, f32)], eye: V3, spot: V3, kind: Grenade) -> Result<Throw, Why> {
    let fuse = fuse_of(kind);
    let (lob, door) = crate::sim::squad::team::solve_spot(world, near, eye, spot, fuse, false).ok_or_else(|| no_throw(eye, spot, kind))?;
    // The flight found, drawn with that door open
    let was = door.map(|d| near.iter().find(|n| n.0 == d).map_or(0.0, |n| n.1));
    if let Some(d) = door {
        world.set_door_open(d, 1.0);
    }
    let mut path = Vec::new();
    lob::flight_original_traced(world, lob.from, lob.dir, lob.charge, fuse, false, &mut |p| path.push(p));
    if let (Some(d), Some(open)) = (door, was) {
        world.set_door_open(d, open);
    }
    Ok(Throw { path, lands: lob.lands, miss: lob.miss, door, exposed: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Ways a test drives: each leg waits for the gate, and says what it was asked
    struct Gated {
        asked: Sender<V3>,
        gate: Receiver<()>,
        _alive: Arc<()>,
    }

    impl Ways for Gated {
        fn leg(&mut self, _: V3, to: V3) -> Result<Leg, Why> {
            self.asked.send(to).ok();
            self.gate.recv().ok();
            if to[0] < 0.0 { Err(Why::NoWay) } else { Ok(Leg { to, way: vec![to] }) }
        }
        fn doors(&mut self, at: V3) -> Vec<DoorAt> {
            vec![DoorAt { door: 1, at, walk: 2.0, locked: false, automatic: false }]
        }
        fn throw(&mut self, _: V3, _: V3, _: Grenade) -> Result<Throw, Why> {
            Err(Why::Wall)
        }
    }

    fn at(x: f32) -> V3 {
        [x, 0.0, 0.0]
    }

    fn until<T>(mut f: impl FnMut() -> Option<T>) -> T {
        let began = Instant::now();
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn gated() -> (PlanWorker, Receiver<V3>, Sender<()>, std::sync::Weak<()>) {
        let ((asked, seen), (open, gate)) = (channel(), channel());
        let alive = Arc::new(());
        let weak = Arc::downgrade(&alive);
        (PlanWorker::with(move || Some(Gated { asked, gate, _alive: alive })), seen, open, weak)
    }

    #[test]
    fn the_latest_request_of_a_kind_wins_and_an_older_answer_is_dropped() {
        let (mut w, seen, open, _) = gated();
        w.ask(Request::Leg { id: 1, from: at(0.0), to: at(1.0) });
        assert_eq!(seen.recv().unwrap(), at(1.0));
        // While the first is worked on, two more: the middle one is never worked on
        w.ask(Request::Leg { id: 2, from: at(0.0), to: at(2.0) });
        w.ask(Request::Leg { id: 3, from: at(0.0), to: at(3.0) });
        w.ask(Request::Doors { id: 4, from: at(4.0) });
        assert!(w.pending(Kind::Leg) && w.pending(Kind::Doors) && !w.pending(Kind::Throw));
        open.send(()).unwrap();
        assert_eq!(seen.recv().unwrap(), at(3.0));
        open.send(()).unwrap();
        let mut got = Vec::new();
        until(|| {
            got.extend(w.poll());
            (!w.pending(Kind::Leg) && !w.pending(Kind::Doors)).then_some(())
        });
        assert!(got.contains(&Answer::Leg { id: 3, result: Ok(Leg { to: at(3.0), way: vec![at(3.0)] }) }), "{got:?}");
        assert!(got.iter().all(|a| !matches!(a, Answer::Leg { id: 1 | 2, .. })), "{got:?}");
        assert!(matches!(&got[..], [_, _]), "{got:?}");
        assert_eq!(w.state(), State::Ready);
    }

    #[test]
    fn a_check_names_the_broken_legs_and_lets_a_leg_in_between() {
        let (mut w, seen, open, _) = gated();
        w.ask(Request::Check(vec![(1, at(0.0), at(1.0)), (2, at(0.0), at(-2.0)), (3, at(0.0), at(3.0))]));
        assert_eq!(seen.recv().unwrap(), at(1.0));
        w.ask(Request::Leg { id: 9, from: at(0.0), to: at(9.0) });
        for _ in 0..4 {
            open.send(()).unwrap();
        }
        assert_eq!(seen.recv().unwrap(), at(9.0), "the leg is not held up by the check");
        let mut got = Vec::new();
        until(|| {
            got.extend(w.poll());
            (!w.pending(Kind::Check) && !w.pending(Kind::Leg)).then_some(())
        });
        assert!(got.contains(&Answer::Check(vec![(2, Why::NoWay)])), "{got:?}");
    }

    #[test]
    fn loading_then_ready_or_failed_and_requests_made_while_loading_are_served() {
        let (hold, held) = channel::<()>();
        let mut w = PlanWorker::with(move || {
            held.recv().ok();
            None::<Gated>
        });
        assert_eq!(w.state(), State::Loading);
        w.ask(Request::Doors { id: 1, from: at(0.0) });
        hold.send(()).unwrap();
        until(|| (w.state() == State::Failed).then_some(()));
        assert!(w.poll().is_empty() && !w.pending(Kind::Doors));
        let (_seen, _open);
        let (mut w, seen, open, _) = gated();
        (_seen, _open) = (seen, open);
        w.ask(Request::Doors { id: 1, from: at(0.0) });
        until(|| (!w.poll().is_empty()).then_some(()));
    }

    #[test]
    fn dropping_the_worker_stops_the_thread_and_frees_the_level_without_waiting() {
        let (mut w, seen, open, alive) = gated();
        w.ask(Request::Check(vec![(1, at(0.0), at(1.0)), (2, at(0.0), at(2.0))]));
        seen.recv().unwrap();
        // The thread is inside a leg: dropping does not wait for it
        drop(w);
        assert!(alive.upgrade().is_some());
        open.send(()).unwrap();
        until(|| alive.upgrade().is_none().then_some(()));
        assert!(seen.try_recv().is_err(), "the check's next leg was not started");
    }

    #[test]
    fn the_words_are_the_designs() {
        assert_eq!(Why::NoFloor.words("Blue 9", "Blue 8"), "There is no floor here. Blue 9 cannot stand on this spot.");
        assert_eq!(Why::NoWay.words("Blue 9", "Blue 8"), "No way leads from Blue 8 to this spot.");
        assert_eq!(Why::TooFar.words("", ""), "Too far. Move the point closer.");
        assert_eq!(Why::Wall.words("", ""), "A wall is in the way.");
    }

    // The demo room is about 1000 units across, its floor at 0
    #[test]
    fn in_the_demo_room_a_leg_is_found_and_a_throw_goes_off_near_its_spot() {
        let mut ways = LevelWays::load(std::path::Path::new("demo"), &[[0.0, 0.0, -300.0]]).expect("the demo level");
        let leg = ways.leg([0.0, 0.0, -300.0], [0.0, 0.0, 300.0]).expect("a way");
        assert!((leg.to[2] - 300.0).abs() < 1.0, "{leg:?}");
        assert_eq!(ways.leg([0.0, 0.0, -300.0], [9000.0, 0.0, 0.0]), Err(Why::NoFloor));
        let throw = ways.throw([0.0, 0.0, -300.0], [0.0, 0.0, 150.0], Grenade::FragGrenade).expect("in reach");
        assert!(throw.miss <= IN_REACH && throw.door.is_none(), "{throw:?}");
        assert!(throw.exposed, "nothing stands between the burst and the thrower in the open room");
        assert_eq!(throw.path.last(), Some(&throw.lands));
        assert!(throw.path.len() > 10 && throw.path[0][1] > 100.0, "from the eye: {:?}", &throw.path[..2]);
        assert_eq!(ways.throw([0.0, 0.0, -300.0], [9000.0, 0.0, 0.0], Grenade::Flashbang), Err(Why::NoFloor));
    }

    #[test]
    fn a_spot_within_any_throw_is_blocked_by_something_and_one_past_it_is_too_far() {
        let eye = [0.0, 165.0, 0.0];
        assert_eq!(no_throw(eye, [0.0, 0.0, 500.0], Grenade::FragGrenade), Why::Wall);
        assert_eq!(no_throw(eye, [0.0, 0.0, 15_000.0], Grenade::FragGrenade), Why::TooFar);
    }

    /// A wall across the floor with a doorway 100 wide and 250 high, its sliding leaf shut
    fn doorway_world() -> crate::collision::CollisionWorld {
        let walls = [([-20_000.0, 0.0, 200.0], [-50.0, 9_000.0, 220.0]), ([50.0, 0.0, 200.0], [20_000.0, 9_000.0, 220.0]), ([-50.0, 250.0, 200.0], [50.0, 9_000.0, 220.0])];
        crate::collision::CollisionWorld::floor_with_door(0.0, 20_000.0, &walls, ([-50.0, 0.0, 205.0], [50.0, 250.0, 215.0]))
    }

    #[test]
    fn a_spot_behind_a_shut_door_near_the_point_counts_with_the_door_open() {
        let mut world = doorway_world();
        let (eye, spot) = ([0.0, 165.0, 0.0], [0.0, 0.0, 500.0]);
        assert_eq!(throw_at(&mut world, &[], eye, spot, Grenade::FragGrenade), Err(Why::Wall));
        let throw = throw_at(&mut world, &[(0, 0.0)], eye, spot, Grenade::FragGrenade).expect("through the doorway");
        assert_eq!(throw.door, Some(0));
        assert!(throw.miss <= IN_REACH && throw.lands[2] > 220.0, "{throw:?}");
        assert_eq!(throw_at(&mut world, &[], eye, spot, Grenade::FragGrenade), Err(Why::Wall), "the door is shut again");
    }

    #[test]
    fn on_cl01_the_doors_a_point_can_walk_to_come_nearest_first() {
        let map = std::path::Path::new("data/map/cl01/cl01.map");
        if !map.exists() {
            eprintln!("SKIPPED: no game data for cl01");
            return;
        }
        let starts = crate::levels::find_mission_spawns(map);
        let mut ways = LevelWays::load(map, &starts).expect("cl01");
        let doors = ways.doors(starts[0]);
        assert!(!doors.is_empty(), "no door from the start");
        assert!(doors.windows(2).all(|w| w[0].walk <= w[1].walk), "{doors:?}");
        assert!(doors.iter().all(|d| d.walk > 0.0));
    }

    // What the design asks to be measured: run by name on a build machine, RR_MEASURE_MAP the level
    #[test]
    #[ignore]
    fn measure_the_worker_on_a_level() {
        let map = std::env::var("RR_MEASURE_MAP").expect("RR_MEASURE_MAP");
        measure(std::path::Path::new(&map));
    }

    fn resident_mb() -> f64 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        status.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|v| v.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0) / 1024.0
    }

    /// Median and worst, in milliseconds
    fn spread(mut t: Vec<f64>) -> (f64, f64, usize) {
        t.sort_by(f64::total_cmp);
        (t.get(t.len() / 2).copied().unwrap_or(0.0), t.last().copied().unwrap_or(0.0), t.len())
    }

    /// Loads the level as a worker does and prints what it costs
    fn measure(map: &std::path::Path) {
        let starts = crate::levels::find_mission_spawns(map);
        let (before, began) = (resident_mb(), Instant::now());
        let mut ways = LevelWays::load(map, &starts).expect("the level loads");
        let (ready, after) = (began.elapsed().as_secs_f64(), resident_mb());
        let places = ways.places();
        assert!(places.len() > 1, "no places");
        let mut rng = 0x2545_f491_4f6c_dd1du64;
        let mut pick = |n: usize| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng % n as u64) as usize
        };
        let (mut legs, mut found, mut broken) = (Vec::new(), 0, Vec::new());
        for _ in 0..100 {
            let (a, b) = (places[pick(places.len())], places[pick(places.len())]);
            let t = Instant::now();
            let r = ways.leg(a, b);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            match r {
                Ok(_) => { found += 1; legs.push(ms) }
                Err(_) => broken.push(ms),
            }
        }
        let (mut throws, mut hit, mut misses) = (Vec::new(), 0, Vec::new());
        let mut tried = 0;
        while tried < 60 {
            let a = places[pick(places.len())];
            let near: Vec<V3> = places.iter().copied().filter(|p| (300.0..1200.0).contains(&(p[0] - a[0]).hypot(p[2] - a[2])) && (p[1] - a[1]).abs() < 100.0).collect();
            if near.is_empty() {
                continue;
            }
            tried += 1;
            let b = near[pick(near.len())];
            let t = Instant::now();
            let r = ways.throw(a, b, Grenade::FragGrenade);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            if r.is_ok() { hit += 1; throws.push(ms) } else { misses.push(ms) }
        }
        let doors: Vec<f64> = (0..20).map(|_| {
            let a = places[pick(places.len())];
            let t = Instant::now();
            ways.doors(a);
            t.elapsed().as_secs_f64() * 1000.0
        }).collect();
        println!("MEASURE {}", map.display());
        println!("MEASURE ready {ready:.2} s, memory {:.0} MB (process {before:.0} -> {after:.0} MB, at end {:.0}), places {}", after - before, resident_mb(), places.len());
        println!("MEASURE legs found {found}/100 (median, worst, n) ms {:?}; broken {:?}", spread(legs), spread(broken));
        println!("MEASURE throws in reach {hit}/60 (median, worst, n) ms {:?}; out {:?}", spread(throws), spread(misses));
        println!("MEASURE doors (median, worst, n) ms {:?}", spread(doors));
    }
}
