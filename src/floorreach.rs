//! `rrlab --floor-reach`: the floors of a mission's level that the squad's walk grid and the planner do not reach
//! from the insertion zones, each with what stands on it and why it seems cut off. A report only: it changes no
//! rule of the game. The reach is that of the grid the game builds (`Navigation`, the planner's `SimRouter`); the
//! floors there are to reach are those a second grid finds when every floor of the level is a place to start from,
//! so that what counts as a floor a body can stand on is the walk grid's rule.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use crate::collision::CollisionWorld;
use crate::ladder::{End, Ladder};
use crate::mission::Zone;
use crate::net::tactics::Navigation;
use crate::plan::edit::Router;
use crate::shell::plan_route::{router_starts, SimRouter};
use crate::sim::nav::{Grid, CELL, STEP};
use crate::visibility::Visibility;

type V3 = [f32; 3];

/// The room of a face that belongs to none
const NO_ROOM: u32 = u32::MAX;

/// An unreached floor counts from this much up (square units), unless something of the mission stands on it
pub const LEAST_AREA: f32 = 600.0 * 600.0;
/// Two places of one column nearer in height than this are one floor
const SAME_HEIGHT: f32 = 30.0;
/// How far across the floor the nearest reached floor is looked for; past this there is no way at all
const NEAR: f32 = 400.0;
/// The most height between a piece and its nearest reached floor for a cause to be read off them
const NEAR_HEIGHT: f32 = 400.0;
/// How far beside one another two places may be for the height between them to be what parts them
const BESIDE: f32 = 2.5 * CELL;
/// How far from a ladder's end a place still stands at it, across the floor
const AT_LADDER: f32 = 3.0 * CELL;
/// How far from a piece's place a person or an object still stands on it, across the floor
const ON_IT: f32 = 1.5 * CELL;
/// How far over a floor's height a thing of the mission still stands on it (an object on a wall, a man's start)
const OVER_IT: f32 = 200.0;
/// How far over a spot the flat map's floor test looks down from
const OVERHEAD: f32 = 100_000.0;
/// How far under
const UNDER_IT: f32 = 60.0;

/// Something of the mission: a person's start, an object, or a box such as the extraction zone
#[derive(Clone, Debug, PartialEq)]
pub enum Thing {
    At(String, V3),
    Box(String, Zone),
}

/// Why a floor seems not to be reached
#[derive(Clone, Debug, PartialEq)]
pub enum Cause {
    /// Only through unbroken glass
    Pane,
    /// A ladder stands between that no ladder line of the level names
    UnlinkedLadder(String),
    /// A ladder stands between that the level names, and the walk grid does not take
    LadderNotTaken(String),
    /// There is a way out of it (a drop or a climb), and none in: its height over the nearest reached floor
    OutOnly(f32),
    /// Beside a reached floor, more than a step higher (or lower, when negative)
    StepTooHigh(f32),
    /// A door's leaf stands between
    Door,
    /// No floor under part of the way there
    Gap,
    /// The floor goes on, and a body does not fit along it (a wall, a rail, a low roof)
    Blocked,
    /// Two rooms with no doorway between them
    NotJoined,
    /// No reached floor near at all
    NoWay,
}

impl std::fmt::Display for Cause {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Cause::Pane => f.write_str("pane of glass"),
            Cause::UnlinkedLadder(n) => write!(f, "ladder in no list ({n})"),
            Cause::LadderNotTaken(n) => write!(f, "ladder the walk does not take ({n})"),
            Cause::OutOnly(h) => write!(f, "way out only, none in ({h:+.0})"),
            Cause::StepTooHigh(h) => write!(f, "step too high ({h:+.0})"),
            Cause::Door => f.write_str("door leaf between"),
            Cause::Gap => f.write_str("gap in the floor or steps"),
            Cause::Blocked => f.write_str("body does not fit between"),
            Cause::NotJoined => f.write_str("rooms with no doorway between"),
            Cause::NoWay => f.write_str("no way at all"),
        }
    }
}

/// One joined unreached floor
#[derive(Clone, Debug)]
pub struct Piece {
    /// Its places, one a spot of floor, in the second grid
    pub places: Vec<V3>,
    /// Square units
    pub area: f32,
    /// Lowest and highest floor
    pub y: (f32, f32),
    /// Its width and depth across the floor
    pub extent: (f32, f32),
    pub rooms: Vec<u32>,
    pub things: Vec<String>,
    pub cause: Cause,
    /// The nearest reached floor, and the place of the piece nearest it
    pub nearest: Option<(V3, V3)>,
}

/// What a survey reads
pub struct Survey<'a> {
    pub world: &'a CollisionWorld,
    pub visibility: &'a Visibility,
    /// The game's walk grid
    pub walk: &'a Grid,
    /// The grid from every floor of the level (`every_floor`)
    pub all: &'a Grid,
    /// Where the reach starts from: places of the walk grid's floors, with their rooms
    pub from: &'a [(V3, Vec<u32>)],
    pub ladders: &'a [Ladder],
    pub things: &'a [Thing],
}

/// The grid from every floor of the level a body fits on: the squad's grid (`Grid::for_squad`) seeded with
/// each of them
pub fn every_floor(world: &CollisionWorld, map: &dyn crate::level::Level, visibility: &Visibility, ladders: &[Ladder], sht: Option<&crate::sht::Sht>) -> Grid {
    let spans: Vec<(u32, [f32; 4])> = world.floor_spans().collect();
    // Faces of no room (props) are looked over only in a world that has none of a room (a made-up one)
    let any_room = spans.iter().any(|s| s.0 != NO_ROOM);
    let cell = |v: f32| (v / CELL).floor() as i32;
    let mut columns: Vec<(u32, i32, i32)> = spans.iter().filter(|s| !any_room || s.0 != NO_ROOM)
        .flat_map(|&(room, [x0, z0, x1, z1])| (cell(x0)..=cell(x1)).flat_map(move |x| (cell(z0)..=cell(z1)).map(move |z| (room, x, z))))
        .collect();
    columns.sort_unstable();
    columns.dedup();
    let middle = |c: i32| (c as f32 + 0.5) * CELL;
    // The grid looks for a seed's place from the column before it across and along first
    let seeds: Vec<(V3, Vec<u32>)> = columns.into_iter()
        .flat_map(|(room, x, z)| world.floors_in(room, middle(x), middle(z)).into_iter().map(move |y| ([middle(x + 1), y, middle(z + 1)], vec![room])))
        .collect();
    Grid::for_squad(world, map, visibility, &seeds, ladders, sht)
}

fn column(at: V3) -> (i32, i32) {
    ((at[0] / CELL).floor() as i32, (at[2] / CELL).floor() as i32)
}

fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Floors by the column they stand in
#[derive(Default)]
struct Columns(HashMap<(i32, i32), Vec<V3>>);

impl Columns {
    fn add(&mut self, at: V3) {
        self.0.entry(column(at)).or_default().push(at);
    }

    fn holds(&self, at: V3) -> bool {
        self.0.get(&column(at)).is_some_and(|v| v.iter().any(|p| (p[1] - at[1]).abs() < SAME_HEIGHT))
    }

    /// Those within `reach` of `at` across the floor
    fn near(&self, at: V3, reach: f32) -> impl Iterator<Item = V3> + '_ {
        let ((x, z), r) = (column(at), (reach / CELL).ceil() as i32);
        (x - r..=x + r).flat_map(move |x| (z - r..=z + r).map(move |z| (x, z)))
            .filter_map(|c| self.0.get(&c)).flatten().copied().filter(move |&p| flat(p, at) <= reach)
    }

    /// The nearest to `at` within `NEAR` across and `NEAR_HEIGHT` up or down that `keep` takes, when it is nearer
    /// than `best`
    fn nearest(&self, at: V3, mut best: f32, keep: impl Fn(V3) -> bool) -> Option<(f32, V3)> {
        let (x, z) = column(at);
        let mut found = None;
        let mut r: i32 = 0;
        while (r as f32 - 1.0) * CELL <= best.min(NEAR) {
            for dx in -r..=r {
                for dz in -r..=r {
                    // The ring at this distance alone
                    if dx.abs() != r && dz.abs() != r {
                        continue;
                    }
                    for &p in self.0.get(&(x + dx, z + dz)).into_iter().flatten() {
                        let d = (flat(p, at).powi(2) + (p[1] - at[1]).powi(2)).sqrt();
                        if d < best && flat(p, at) <= NEAR && (p[1] - at[1]).abs() <= NEAR_HEIGHT && keep(p) {
                            (best, found) = (d, Some((d, p)));
                        }
                    }
                }
            }
            r += 1;
        }
        found
    }
}

/// The floors the walk grid reaches from `from`, through any door, and through glass only once it is broken
fn reach(s: &Survey) -> Columns {
    let mut seen = vec![false; s.walk.len()];
    let mut queue: VecDeque<u32> = s.from.iter().filter_map(|(at, rooms)| s.walk.locate(*at, rooms)).collect();
    for &i in &queue {
        seen[i as usize] = true;
    }
    while let Some(i) = queue.pop_front() {
        for (j, _, _) in s.walk.links_of(i) {
            if !seen[j as usize] && s.walk.panes_of(i, j).iter().all(|&p| s.world.pane_broken(p)) {
                seen[j as usize] = true;
                queue.push_back(j);
            }
        }
    }
    let mut out = Columns::default();
    for (i, at, _) in s.walk.points() {
        if seen[i as usize] {
            out.add(at);
        }
    }
    out
}

fn root(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        parent[i as usize] = parent[parent[i as usize] as usize];
        i = parent[i as usize];
    }
    i
}

fn join(parent: &mut [u32], a: u32, b: u32) {
    let (a, b) = (root(parent, a), root(parent, b));
    parent[a as usize] = b;
}

/// The crossings between a piece and the reached floor in the second grid
#[derive(Default, Clone, Copy)]
struct Crossings {
    /// An edge through unbroken glass
    pane: bool,
    /// An edge off the piece to a reached floor
    out: bool,
}

/// The unreached floors that count, those with something of the mission first, then the largest
pub fn survey(s: &Survey) -> Vec<Piece> {
    let reached = reach(s);
    let n = s.all.len();
    let mut at = vec![[0.0; 3]; n];
    let mut every = Columns::default();
    for (i, p, _) in s.all.points() {
        at[i as usize] = p;
        every.add(p);
    }
    let cut: Vec<bool> = at.iter().map(|&p| !reached.holds(p)).collect();
    let mut parent: Vec<u32> = (0..n as u32).collect();
    let mut by_column: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
    for i in (0..n as u32).filter(|&i| cut[i as usize]) {
        for (j, _, _) in s.all.links_of(i) {
            // Glass does not part unreached floors: a place beside a pane has it on each of its ways
            if cut[j as usize] {
                join(&mut parent, i, j);
            }
        }
        // Rooms that overlap hold one floor twice
        let column = by_column.entry(column(at[i as usize])).or_default();
        for &j in column.iter().filter(|&&j| (at[j as usize][1] - at[i as usize][1]).abs() < SAME_HEIGHT) {
            join(&mut parent, i, j);
        }
        column.push(i);
    }
    let mut pieces: HashMap<u32, Vec<u32>> = HashMap::new();
    for i in (0..n as u32).filter(|&i| cut[i as usize]) {
        pieces.entry(root(&mut parent, i)).or_default().push(i);
    }
    let mut crossings: HashMap<u32, Crossings> = HashMap::new();
    for i in 0..n as u32 {
        for (j, _, _) in s.all.links_of(i) {
            let (a, b) = (cut[i as usize], cut[j as usize]);
            if a == b {
                continue;
            }
            let glass = s.all.panes_of(i, j).iter().any(|&p| !s.world.pane_broken(p));
            let c = crossings.entry(root(&mut parent, if a { i } else { j })).or_default();
            c.pane |= glass;
            c.out |= a && !glass;
        }
    }
    let things = things_on(s, &every, &reached, &pieces, &at);
    let mut out: Vec<Piece> = pieces.into_iter().filter_map(|(id, members)| {
        let mut spots = Columns::default();
        let mut places = Vec::new();
        let mut rooms = HashSet::new();
        for &i in &members {
            let p = at[i as usize];
            if !spots.holds(p) {
                spots.add(p);
                places.push(p);
            }
            rooms.insert(s.all.room_of(i));
        }
        let area = places.len() as f32 * CELL * CELL;
        let things = things.get(&id).cloned().unwrap_or_default();
        if area < LEAST_AREA && things.is_empty() {
            return None;
        }
        let range = |k: usize| places.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
        let ((x0, x1), y, (z0, z1)) = (range(0), range(1), range(2));
        let mut rooms: Vec<u32> = rooms.into_iter().filter(|&r| r != NO_ROOM).collect();
        rooms.sort_unstable();
        // The nearest reached floor beside the piece; one under or over it only when there is no other
        let under = |p: V3| places.iter().any(|q| column(*q) == column(p));
        let nearest = |keep: &dyn Fn(V3) -> bool| {
            let mut best: Option<(f32, V3, V3)> = None;
            for &p in &places {
                if let Some((d, q)) = reached.nearest(p, best.map_or(f32::MAX, |b| b.0), keep) {
                    best = Some((d, q, p));
                }
            }
            best.map(|(_, q, p)| (q, p))
        };
        let nearest = nearest(&|p| !under(p)).or_else(|| nearest(&|_| true));
        let cause = cause(s, &places, &reached, crossings.get(&id).copied().unwrap_or_default(), nearest);
        Some(Piece { area, y, extent: (x1 - x0 + CELL, z1 - z0 + CELL), rooms, things, cause, nearest, places })
    }).collect();
    let first = |p: &Piece| (p.places[0][0], p.places[0][1], p.places[0][2]);
    out.sort_by(|a, b| b.things.len().cmp(&a.things.len()).then(b.area.total_cmp(&a.area))
        .then_with(|| first(a).partial_cmp(&first(b)).unwrap_or(std::cmp::Ordering::Equal)));
    out
}

/// What of the mission stands on each piece
fn things_on(s: &Survey, every: &Columns, reached: &Columns, pieces: &HashMap<u32, Vec<u32>>, at: &[V3]) -> HashMap<u32, Vec<String>> {
    let mut piece_of: HashMap<(i32, i32), Vec<(f32, u32)>> = HashMap::new();
    for (&id, members) in pieces {
        for &i in members {
            piece_of.entry(column(at[i as usize])).or_default().push((at[i as usize][1], id));
        }
    }
    let piece = |p: V3| piece_of.get(&column(p)).and_then(|v| v.iter().find(|(y, _)| (y - p[1]).abs() < SAME_HEIGHT)).map(|v| v.1);
    let mut out: HashMap<u32, Vec<String>> = HashMap::new();
    let mut add = |id: u32, label: &str| {
        let v = out.entry(id).or_default();
        if !v.iter().any(|l| l == label) {
            v.push(label.to_string());
        }
    };
    for thing in s.things {
        match thing {
            Thing::At(label, p) => {
                // The floor it stands on: the highest one under it, then the one most under it
                let floor = every.near(*p, ON_IT).filter(|q| q[1] <= p[1] + UNDER_IT && p[1] - q[1] <= OVER_IT)
                    .max_by(|a, b| a[1].total_cmp(&b[1]).then(flat(*b, *p).total_cmp(&flat(*a, *p))));
                if let Some(id) = floor.and_then(piece) {
                    add(id, label);
                }
            }
            Thing::Box(label, zone) => {
                let inside: Vec<V3> = every.0.values().flatten().copied().filter(|&q| zone.contains(q)).collect();
                // A box that holds some reached floor can be reached
                if inside.iter().all(|&q| !reached.holds(q)) {
                    for id in inside.into_iter().filter_map(piece) {
                        add(id, label);
                    }
                }
            }
        }
    }
    out
}

fn cause(s: &Survey, places: &[V3], reached: &Columns, crossings: Crossings, nearest: Option<(V3, V3)>) -> Cause {
    if crossings.pane {
        return Cause::Pane;
    }
    let mut spots = Columns::default();
    places.iter().for_each(|&p| spots.add(p));
    let at = |floors: &Columns, end: V3| floors.near(end, AT_LADDER).any(|p| (p[1] - end[1]).abs() <= STEP);
    for ladder in s.ladders {
        let (foot, top) = (ladder.exit(End::Bottom, 0.0), ladder.exit(End::Top, 0.0));
        if (at(reached, foot) && at(&spots, top)) || (at(reached, top) && at(&spots, foot)) {
            let name = ladder.name.clone();
            return if ladder.linked { Cause::LadderNotTaken(name) } else { Cause::UnlinkedLadder(name) };
        }
    }
    let Some((from, to)) = nearest else { return Cause::NoWay };
    let rise = to[1] - from[1];
    if crossings.out {
        return Cause::OutOnly(rise);
    }
    if flat(from, to) <= BESIDE && rise.abs() > STEP {
        return Cause::StepTooHigh(rise);
    }
    if (0..s.world.doors().count()).any(|d| !s.world.door_path_clear(from, to, d)) {
        return Cause::Door;
    }
    let steps = (flat(from, to) / (CELL / 2.0)).ceil().max(1.0) as usize;
    let floored = (0..=steps).all(|k| {
        let p = [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * k as f32 / steps as f32);
        s.world.ground_at(p[0], p[2], from[1].max(to[1]) + STEP).is_some_and(|y| y >= from[1].min(to[1]) - STEP)
    });
    if !floored {
        return Cause::Gap;
    }
    let (a, b) = (s.world.floor_rooms(from), s.world.floor_rooms(to));
    let joined = a.iter().any(|&r| b.contains(&r) || s.visibility.doorways_of(r).iter().any(|&(_, o, _)| b.contains(&o)));
    if !joined && !a.is_empty() && !b.is_empty() {
        return Cause::NotJoined;
    }
    Cause::Blocked
}

/// A piece of a mission's report, with what the planner makes of it
#[derive(Clone, Debug)]
pub struct Row {
    pub piece: Piece,
    /// The planning level its middle is on, by the map file's number
    pub level: Option<f32>,
    /// Of `samples` spots of it: how many a waypoint may be placed on (the flat map's own floor test)
    pub placeable: usize,
    /// and how many a route from a start of the planner reaches, the spot staying on this floor
    pub routed: usize,
    pub samples: usize,
}

/// One mission's survey
#[derive(Clone, Debug)]
pub struct Report {
    /// The mission file's name
    pub mission: String,
    pub map: String,
    pub walk_places: usize,
    /// The places of it reached from the starts
    pub reached: usize,
    pub all_places: usize,
    pub rows: Vec<Row>,
    pub notes: Vec<String>,
}

/// The spots of a piece the planner is asked about
const SAMPLES: usize = 9;
/// The places of one insertion zone the reach starts from
const ZONE_SEEDS: usize = 8;
/// How far off an insertion zone's floor a place of it may be
const ZONE_HEIGHT: f32 = 100.0;

fn spread<T: Copy>(v: &[T], most: usize) -> Vec<T> {
    (0..most.min(v.len())).map(|k| v[(2 * k + 1) * v.len() / (2 * most.min(v.len()))]).collect()
}

/// The mission whose teams file is `file`, set up as a game and the planning pages set it up
pub fn mission(file: &Path) -> Result<Report, String> {
    let map_path = crate::mission::map_of(file).ok_or("its level is not in data/map")?;
    let path = map_path.to_string_lossy().into_owned();
    let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).map_err(|e| format!("{e:#}"))?;
    // The ladders, floors and walls a live game has (as `rrlab --tactical-bake` sets them)
    sim.use_live_ladders(&[]);
    sim.set_original_slopes(crate::recording::live_original_slopes());
    sim.set_eye_heights(crate::recording::live_eye_heights(&[]));
    sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
    let mut notes = Vec::new();
    let layout = crate::mission::layout(file);
    let all = every_floor(&sim.world, &sim.level, &sim.visibility, &sim.ladders, sim.sht.as_ref());
    if all.len() >= crate::sim::nav::MAX_PLACES {
        notes.push("the grid of every floor is full: floors are missing from the survey".to_string());
    }
    let plan = crate::mission::insertion_of(file, crate::plan::StartRule::live(0));
    let spawns = crate::levels::find_mission_spawns(&map_path);
    let alone = Navigation::alone_feet(&sim.world, plan.as_ref(), &spawns, 0, |p| sim.room_with_floor(p));
    let mut starts = match alone {
        Some((feet, from_plan)) => Navigation::squad_starts(&sim.world, feet, plan.as_ref().filter(|_| from_plan)),
        None => Vec::new(),
    };
    let mut everywhere: Vec<V3> = all.points().map(|p| p.1).collect();
    everywhere.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[2].total_cmp(&b[2])).then(a[1].total_cmp(&b[1])));
    for (k, zone) in layout.insertions.iter().enumerate() {
        let floor: Vec<V3> = everywhere.iter().copied().filter(|&p| zone.contains(p) && (p[1] - zone.min[1]).abs() <= ZONE_HEIGHT).collect();
        if floor.is_empty() {
            notes.push(format!("insertion zone {} has no floor a body fits on", k + 1));
        }
        starts.extend(spread(&floor, ZONE_SEEDS));
    }
    if starts.is_empty() {
        return Err("no place to start".to_string());
    }
    let walk = Navigation::for_squad_from(&sim, &path, &starts).grid;
    let from: Vec<(V3, Vec<u32>)> = starts.iter().map(|&p| (p, sim.standing_rooms(p, None).0)).collect();
    let mut things = Vec::new();
    for team in crate::mission::read(file).map_err(|e| format!("{e:#}"))? {
        if team.members.is_empty() {
            continue;
        }
        let what = if team.terrorists { "terrorists" } else { "hostages" };
        things.extend(team.starts.iter().map(|s| Thing::At(format!("{what} {}", team.name), s.0)));
    }
    things.extend(layout.objects.iter().map(|o| Thing::At(format!("{} {}", o.action, o.name), o.at)));
    things.extend(layout.extraction.map(|z| Thing::Box("extraction zone".to_string(), z)));
    let input = Survey { world: &sim.world, visibility: &sim.visibility, walk: &walk, all: &all, from: &from, ladders: &sim.ladders, things: &things };
    let reached = reach(&input).0.values().map(Vec::len).sum();
    let pieces = survey(&input);

    // The planning pages' own map and way finder
    let map = crate::map::read(&map_path).map_err(|e| format!("{e:#}"))?;
    let scene = crate::shell::plan_map_ui::build_scene(&map, &layout);
    let shipped = crate::mission::default_plan(file).and_then(|p| crate::plan::read(&p).ok());
    if shipped.is_none() {
        notes.push("no default plan: the planner starts from the insertion zones alone".to_string());
    }
    let planner_starts = router_starts(&shipped.unwrap_or_default(), Some(&scene));
    let mut router = SimRouter::new(&map_path, &planner_starts);
    if router.is_none() {
        notes.push("the planner's way finder could not be made".to_string());
    }
    let rows = pieces.into_iter().map(|piece| {
        let spots = spread(&piece.places, SAMPLES);
        let placeable = spots.iter().filter(|p| (0..scene.levels.len()).any(|k| {
            // Straight down, so the flat map's squash of heights moves nothing across the floor
            scene.floor_hit(k, [p[0], p[1] + OVERHEAD, p[2]], [0.0, -1.0, 0.0], |q| q).is_some_and(|hit| (hit[1] - p[1]).abs() < SAME_HEIGHT)
        })).count();
        let routed = router.as_mut().map_or(0, |router| spots.iter().filter(|&&p| {
            let to = router.free_spot(p);
            (to[1] - p[1]).abs() < SAME_HEIGHT && planner_starts.iter().any(|&s| router.route(s, to).is_some())
        }).count());
        let level = scene.level_by_height((piece.y.0 + piece.y.1) / 2.0).map(|k| scene.levels[k].key);
        Row { samples: spots.len(), placeable, routed, level, piece }
    }).collect();
    let name = |p: &Path| p.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Ok(Report { mission: name(file), map: name(&map_path), walk_places: walk.len(), reached, all_places: all.len(), rows, notes })
}

impl Report {
    /// The mission's part of the report, as markdown
    pub fn render(&self) -> String {
        use std::fmt::Write;
        let mut out = format!("## {} (level {})\n\nPlaces: walk grid {} ({} reached from the starts), every floor {}. Unreached pieces listed: {} ({} with something of the mission).\n",
            self.mission, self.map, self.walk_places, self.reached, self.all_places, self.rows.len(), self.rows.iter().filter(|r| !r.piece.things.is_empty()).count());
        for note in &self.notes {
            let _ = writeln!(out, "Note: {note}.");
        }
        if self.rows.is_empty() {
            return out;
        }
        let _ = writeln!(out, "\n| # | on it | height | size (area; across) | planning level | rooms | likely cause | nearest reached floor, then the piece | waypoint / route |\n|---|---|---|---|---|---|---|---|---|");
        let at = |p: V3| format!("{:.0} {:.0} {:.0}", p[0], p[1], p[2]);
        for (k, r) in self.rows.iter().enumerate() {
            let p = &r.piece;
            let things = if p.things.is_empty() { "-".to_string() } else { p.things.join(", ") };
            let rooms = p.rooms.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
            let near = p.nearest.map_or("-".to_string(), |(a, b)| format!("{} / {}", at(a), at(b)));
            let _ = writeln!(out, "| {} | {things} | {:.0}..{:.0} | {:.2} M; {:.0} x {:.0} | {} | {rooms} | {} | {near} | {}/{} of {} |",
                k + 1, p.y.0, p.y.1, p.area / 1e6, p.extent.0, p.extent.1, r.level.map_or("-".to_string(), |l| format!("{l}")), p.cause, r.placeable, r.routed, r.samples);
        }
        out
    }
}

/// What the report's numbers mean
pub fn legend() -> String {
    format!("Unreached floors, by mission. Reach: the squad's walk grid (ladders and ledges) from every insertion zone, through any door, \
and through glass only once broken. A piece is listed from {:.0} x {:.0} units up (a choice of this report), or with anything of the mission on it at any size; \
area counts {CELL:.0} x {CELL:.0} spots a body fits on. 'waypoint / route' is of up to {SAMPLES} spots of the piece: on how many the flat plan map takes a click, and to how \
many the planner finds a route from a start, staying on that floor. The cause is a likely one, read off the nearest reached floor. M is a million square units.\n",
        LEAST_AREA.sqrt(), LEAST_AREA.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Level {
        world: CollisionWorld,
        map: crate::map::Map,
        visibility: Visibility,
    }

    impl Level {
        fn of(world: CollisionWorld) -> Level {
            let map = crate::demo::map();
            let visibility = Visibility::new(&map);
            Level { world, map, visibility }
        }

        /// The survey from the floor at the origin's side, with these ladders known and things on the level
        fn survey(&self, from: V3, ladders: &[Ladder], things: &[Thing]) -> Vec<Piece> {
            // The made-up floor is of no room
            let rooms = vec![NO_ROOM];
            let walk = Grid::for_squad(&self.world, &self.map, &self.visibility, &[(from, rooms.clone())], &[], None);
            let all = every_floor(&self.world, &self.map, &self.visibility, &[], None);
            survey(&Survey { world: &self.world, visibility: &self.visibility, walk: &walk, all: &all, from: &[(from, rooms)], ladders, things })
        }
    }

    /// A floor 3000 either way, and on it a platform `height` high over x from -`half` to `half`, z from -1500 on
    /// by `depth`
    fn platform(height: f32, half: f32, depth: f32) -> Level {
        let mut world = CollisionWorld::flat_floor(0.0, 3000.0);
        world.add_ledge(-1500.0, height, half, depth);
        Level::of(world)
    }

    const FROM: V3 = [0.0, 0.0, 1000.0];
    const ON_TOP: V3 = [0.0, 400.0, -1100.0];

    #[test]
    fn a_platform_no_step_leads_to_is_named_with_what_stands_on_it() {
        let level = platform(400.0, 500.0, 800.0);
        let pieces = level.survey(FROM, &[], &[Thing::At("terrorist Alpha".into(), ON_TOP), Thing::At("terrorist Bravo".into(), FROM)]);
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        let p = &pieces[0];
        assert_eq!(p.y, (400.0, 400.0));
        // Spots on its edges count whole
        assert!(p.area >= LEAST_AREA && p.area <= 1040.0 * 840.0, "{}", p.area);
        assert!(p.extent.0 > 800.0 && p.extent.1 > 600.0, "{:?}", p.extent);
        assert_eq!(p.things, ["terrorist Alpha"]);
        assert_eq!(p.cause, Cause::StepTooHigh(400.0));
        assert!(p.nearest.is_some_and(|(reached, its)| reached[1] == 0.0 && its[1] == 400.0));
    }

    #[test]
    fn a_platform_the_squad_climbs_to_is_not_named() {
        assert!(platform(40.0, 500.0, 800.0).survey(FROM, &[], &[]).is_empty());
    }

    #[test]
    fn a_small_floor_counts_only_with_something_of_the_mission_on_it() {
        let level = platform(400.0, 200.0, 400.0);
        assert!(level.survey(FROM, &[], &[]).is_empty());
        let bomb = [Thing::Box("extraction zone".into(), Zone::new([-50.0, 400.0, -1350.0], [50.0, 400.0, -1250.0]))];
        let pieces = level.survey(FROM, &[], &bomb);
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        assert_eq!(pieces[0].things, ["extraction zone"]);
    }

    #[test]
    fn a_floor_beyond_a_pane_is_reached_by_no_one_until_it_breaks() {
        let pane = [[0.0, 0.0, -3000.0], [0.0, 0.0, 3000.0], [0.0, 400.0, 3000.0], [0.0, 400.0, -3000.0]];
        let level = Level::of(CollisionWorld::floor_with_panes(0.0, 3000.0, &[], &[("glass", pane)]));
        let pieces = level.survey([1000.0, 0.0, 0.0], &[], &[]);
        assert_eq!(pieces.len(), 1, "{:?}", pieces.iter().map(|p| (&p.cause, p.area)).collect::<Vec<_>>());
        assert_eq!(pieces[0].cause, Cause::Pane);
    }

    #[test]
    fn a_floor_beyond_a_wall_is_named_as_a_body_not_fitting() {
        let level = Level::of(CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-10.0, 0.0, -3000.0], [10.0, 400.0, 3000.0])]));
        let pieces = level.survey([1000.0, 0.0, 0.0], &[], &[]);
        assert!(pieces.iter().any(|p| p.cause == Cause::Blocked && p.places.iter().all(|q| q[0] < 0.0)), "{:?}", pieces.iter().map(|p| (&p.cause, p.area, p.y)).collect::<Vec<_>>());
    }

    #[test]
    fn a_ladder_between_that_no_list_names_is_the_cause() {
        let level = platform(400.0, 500.0, 800.0);
        let ladder = Ladder { name: "strip 1".into(), mid: [0.0, 400.0, -1500.0], along: [1.0, 0.0], out: [0.0, -1.0], width: 80.0, top: 400.0, bottom: 0.0, top_floor: 400.0, strip: None, linked: false };
        let pieces = level.survey(FROM, std::slice::from_ref(&ladder), &[]);
        assert_eq!(pieces[0].cause, Cause::UnlinkedLadder("strip 1".into()));
        let pieces = level.survey(FROM, &[Ladder { linked: true, ..ladder }], &[]);
        assert_eq!(pieces[0].cause, Cause::LadderNotTaken("strip 1".into()));
    }

}
