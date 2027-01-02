//! Which rooms can be seen from a room, by walking the portals that are in view.
//!
//! The levels hold "impossible geometry": the inside of a plane is bigger than its hull,
//! so drawing every room at once shows the hull through the cabin and the cabin through
//! the hull. The original engine drew only the room the player was in plus whatever was
//! visible through the portals, and so does this.

use std::collections::{HashMap, HashSet};

use crate::collision::{Cut, SolidRoom};
use crate::level::Level;

/// A screen rectangle in normalized device coordinates: min x, min y, max x, max y
pub type Rect = [f32; 4];

const FULL: Rect = [-1.0, -1.0, 1.0, 1.0];
/// How close the player must be to a portal's plane to be standing in it
const TOUCH: f32 = 40.0;
/// How far outside a portal's opening (in its plane) the player still stands in it
const OPENING_SLACK: f32 = 10.0;
/// How much of a room's floor plan must lie inside another's for it to stand in it
const NESTED: f32 = 0.6;
/// How far in from a room's volume the doorway cut starts. The walls of the room around it
/// meet the volume's edge to within a couple of units, and the stray surfaces of an
/// overlapping room reach it too; this keeps the first and cuts nearly all of the second.
const WALL: f32 = 4.0;
/// How many portals deep to look
const MAX_DEPTH: usize = 8;
/// The most portals to follow in one frame
const MAX_NODES: usize = 96;
/// Portals seen edge-on have no area; give them this much so they still count
const SLIVER: f32 = 0.005;

pub struct Visibility {
    /// For each room number, the indices of the portals that touch it
    by_room: HashMap<u32, Vec<usize>>,
    /// Rooms whose geometry spans most of the map: the outdoors, which surrounds and
    /// overlaps everything else
    outdoors: HashSet<u32>,
    /// The middle of each room (volume-weighted over its level boxes), to tell which
    /// side of a portal a room is on
    centers: HashMap<u32, [f32; 3]>,
    /// The number of each room, in the order of `map.rooms.rooms`
    numbers: Vec<Option<u32>>,
    /// Where each room is in `map.rooms.rooms`, by number
    index: HashMap<u32, usize>,
    /// Each portal's corners as listed, and in drawing order
    corners: Vec<Vec<[f32; 3]>>,
    polygons: Vec<Vec<[f32; 3]>>,
    /// For each portal, a point on the side of each of its two rooms, when it can be told
    /// which side is which: (room, point) for the room and the room opposite
    sides: Vec<[(u32, Option<[f32; 3]>); 2]>,
    /// The floor plan of each room, by number
    footprints: HashMap<u32, Vec<[f32; 4]>>,
    /// The objects of each room (indices into `map.geometries.objects`), by number
    objects: HashMap<u32, Vec<usize>>,
    /// The objects that belong to no room, and the room of each object
    unowned: Vec<usize>,
    object_rooms: Vec<Option<u32>>,
    /// How low and how high each room's shell goes (the object named after the room, which
    /// every room has; its door leaves and panes are kept near the origin)
    heights: HashMap<u32, [f32; 2]>,
    /// Every volume of every room with the box in map space it lies in, in room order: most volumes are far from any
    /// one point or line, and their box says so for far less than the volume itself
    volumes: Vec<Volume>,
    /// Every room, where the level is one whose rooms cannot be told apart (`Level::every_room`); else none
    every: Vec<u32>,
    /// What has been answered of places: every man's sight asks for the rooms of the same ones over and over
    kept: std::sync::Mutex<HashMap<Asked, Vec<u32>>>,
}

/// A question of the rooms of a place: which, the place to the bit, and the room the asker was in
type Asked = (u8, [u32; 3], Option<usize>);
const OF_PLAYER: u8 = 0;
const HOLDING: u8 = 1;
const LOCATED: u8 = 2;
/// The most answers kept at once
const MOST_KEPT: usize = 1 << 16;

/// One volume of a room: where it is in the level, its box in map space, and that box with the volume stood up to the
/// room's heights (`TransformationWithAABB::crossed_up_to`)
struct Volume {
    room: usize,
    level: usize,
    at: usize,
    flat: [f32; 6],
    up: [f32; 6],
}

/// How much wider than its volume a box is taken, so that the rounding of the two never tells them apart, units
const BOX_SLACK: f32 = 1.0;

fn widened(b: [f32; 6]) -> [f32; 6] {
    std::array::from_fn(|i| if i < 3 { b[i] - BOX_SLACK } else { b[i] + BOX_SLACK })
}

/// Whether `p` lies in the box
fn holds(b: &[f32; 6], p: [f32; 3]) -> bool {
    (0..3).all(|i| p[i] >= b[i] && p[i] <= b[i + 3])
}

/// The box round the segment from `a` to `b`
fn span(a: [f32; 3], b: [f32; 3]) -> [f32; 6] {
    std::array::from_fn(|i| if i < 3 { a[i].min(b[i]) } else { a[i - 3].max(b[i - 3]) })
}

fn meet(a: &[f32; 6], b: &[f32; 6]) -> bool {
    (0..3).all(|i| a[i] <= b[i + 3] && b[i] <= a[i + 3])
}

#[cfg(test)]
thread_local! {
    /// How often this thread has searched the volumes for the rooms of a place
    pub static ROOM_SEARCHES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl Visibility {
    /// Everything held, in an order that does not change from run to run, for comparing two builds of it
    pub(crate) fn canon(&self) -> String {
        // (Every field named, so that a new one has to be placed: a walk grid kept on disk is keyed by this)
        let Visibility { by_room, outdoors, centers, numbers, index, corners, polygons, sides, footprints, objects, unowned, object_rooms, heights, every,
            // (made of the level's volumes and the fields above, and only spares work)
            volumes: _, kept: _ } = self;
        fn sorted<K: Ord + Copy, V: std::fmt::Debug>(m: &HashMap<K, V>) -> std::collections::BTreeMap<K, &V> {
            m.iter().map(|(k, v)| (*k, v)).collect()
        }
        let outdoors: std::collections::BTreeSet<u32> = outdoors.iter().copied().collect();
        format!("{:?}", ((sorted(by_room), outdoors, sorted(centers), numbers, sorted(index)),
            (corners, polygons, sides, sorted(footprints)),
            (sorted(objects), unowned, object_rooms, sorted(heights))))
            // Said only where it holds, so that a walk grid kept of any other level is still its
            + if every.is_empty() { "" } else { " every room" }
    }

    pub fn new(map: &dyn Level) -> Self {
        let mut by_room: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, p) in map.portals().iter().enumerate() {
            by_room.entry(p.room).or_default().push(i);
            if p.opposite_room != p.room {
                by_room.entry(p.opposite_room).or_default().push(i);
            }
        }

        // An object that covers at least half of the map in both directions is the outdoors. Our
        // rule, not the original's (not known): no field of the level says which room surrounds
        // the others. The rooms' flash setting is not it (on 26 of the 35 levels with such a room,
        // one is not Open, and 523 Open rooms surround nothing), and weather bounds are on one
        // level only.
        let extent = |vertices: &[crate::map::Vertex]| {
            vertices.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |e, v| [e[0].min(v.x), e[1].min(v.z), e[2].max(v.x), e[3].max(v.z)])
        };
        let objects_of_level = map.room_bounds();
        let all: Vec<_> = objects_of_level.iter().flat_map(|o| o.vertices.iter().cloned()).collect();
        let whole = extent(&all);
        let (width, depth) = (whole[2] - whole[0], whole[3] - whole[1]);
        let outdoors = objects_of_level.iter()
            .filter(|o| {
                let e = extent(o.vertices);
                e[2] - e[0] >= width * 0.5 && e[3] - e[1] >= depth * 0.5
            })
            .filter_map(|o| crate::map::object_room(o.name))
            .collect();
        let mut centers = HashMap::new();
        for room in &map.rooms().rooms {
            let Ok(number) = room.section_name.parse::<u32>() else { continue };
            let (mut sum, mut weight) = ([0.0f32; 3], 0.0f32);
            for b in room.sherman_levels.iter().flat_map(|l| &l.tm_with_aabb) {
                let (o, a) = (&b.tm.position, &b.aabb);
                let local = [(a[0] + a[3]) / 2.0, (a[1] + a[4]) / 2.0, (a[2] + a[5]) / 2.0];
                let (x, y, z) = (&b.tm.x_axis, &b.tm.y_axis, &b.tm.z_axis);
                let center = [
                    o.x + x.x * local[0] + y.x * local[1] + z.x * local[2],
                    o.y + x.y * local[0] + y.y * local[1] + z.y * local[2],
                    o.z + x.z * local[0] + y.z * local[1] + z.z * local[2],
                ];
                let volume = ((a[3] - a[0]) * (a[4] - a[1]) * (a[5] - a[2])).abs().max(1.0);
                for i in 0..3 {
                    sum[i] += center[i] * volume;
                }
                weight += volume;
            }
            if weight > 0.0 {
                centers.insert(number, [sum[0] / weight, sum[1] / weight, sum[2] / weight]);
            }
        }

        let numbers: Vec<Option<u32>> = map.rooms().rooms.iter().map(|r| r.section_name.parse().ok()).collect();
        let index: HashMap<u32, usize> = numbers.iter().enumerate().filter_map(|(i, n)| n.map(|n| (n, i))).collect();
        let corners: Vec<Vec<[f32; 3]>> = map.portals().iter()
            .map(|p| p.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect())
            .collect();
        let polygons = corners.iter().map(|c| ordered(c)).collect();
        let sides = map.portals().iter().zip(&corners).map(|(p, c)| owned_sides(map, &index, c, p.room, p.opposite_room)).collect();
        let footprints: HashMap<u32, Vec<[f32; 4]>> = map.rooms().rooms.iter().zip(&numbers)
            .filter_map(|(r, n)| n.map(|n| (n, r.footprints())))
            .collect();
        let mut objects: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut unowned = Vec::new();
        let mut object_rooms = Vec::with_capacity(objects_of_level.len());
        for (i, o) in objects_of_level.iter().enumerate() {
            let room = crate::map::object_room(o.name).filter(|n| index.contains_key(n));
            match room {
                Some(n) => objects.entry(n).or_default().push(i),
                None => unowned.push(i),
            }
            object_rooms.push(room);
        }
        let heights: HashMap<u32, [f32; 2]> = objects_of_level.iter()
            .filter_map(|o| Some((o.name.parse::<u32>().ok().filter(|n| index.contains_key(n))?, o)))
            .filter(|(_, o)| !o.vertices.is_empty())
            .map(|(n, o)| (n, o.vertices.iter().fold([f32::MAX, f32::MIN], |h, v| [h[0].min(v.y), h[1].max(v.y)])))
            .collect();
        let mut volumes = Vec::new();
        for (room, r) in map.rooms().rooms.iter().enumerate() {
            let stood = numbers[room].and_then(|n| heights.get(&n).copied());
            for (level, l) in r.sherman_levels.iter().enumerate() {
                for (at, v) in l.tm_with_aabb.iter().enumerate() {
                    let boxed = |h| if v.square() { widened(v.bounds_up_to(h)) } else { [f32::MIN, f32::MIN, f32::MIN, f32::MAX, f32::MAX, f32::MAX] };
                    volumes.push(Volume { room, level, at, flat: boxed(None), up: boxed(stood) });
                }
            }
        }
        let mut every: Vec<u32> = if map.every_room() { index.keys().copied().collect() } else { Vec::new() };
        every.sort_unstable();
        Self { by_room, outdoors, centers, numbers, index, corners, polygons, sides, footprints, objects, unowned, object_rooms, heights, volumes, kept: Default::default(), every }
    }

    /// The rooms, as places in `map.rooms.rooms` and in that order, with a volume that `near` lets through and `is` holds of
    fn rooms_where(&self, map: &dyn Level, near: impl Fn(&Volume) -> bool, is: impl Fn(usize, &crate::map::TransformationWithAABB) -> bool) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for v in &self.volumes {
            if out.last() != Some(&v.room) && near(v) && is(v.room, &map.rooms().rooms[v.room].sherman_levels[v.level].tm_with_aabb[v.at]) {
                out.push(v.room);
            }
        }
        out
    }

    /// `Rooms::containing`
    fn containing(&self, map: &dyn Level, p: [f32; 3]) -> Vec<usize> {
        self.rooms_where(map, |v| holds(&v.flat, p), |_, v| v.measure(p).0 == 0.0)
    }

    /// `Rooms::well_inside`
    fn well_inside(&self, map: &dyn Level, p: [f32; 3], fraction: f32, max: f32) -> Vec<usize> {
        self.rooms_where(map, |v| holds(&v.flat, p), |_, v| v.depth(p).is_some_and(|d| d >= (v.narrowest() * fraction).min(max)))
    }

    /// The numbers of the rooms whose volumes the segment from `a` to `b` passes through (`Rooms::crossing`)
    pub(crate) fn crossing(&self, map: &dyn Level, a: [f32; 3], b: [f32; 3]) -> Vec<u32> {
        let line = span(a, b);
        self.rooms_where(map, |v| meet(&v.flat, &line), |_, v| v.crossed(a, b)).into_iter().filter_map(|i| self.numbers[i]).collect()
    }

    /// The numbers of the rooms with walls round them (not open to the sky) whose volumes, stood up to the height of
    /// their walls, the segment from `a` to `b` passes through
    pub(crate) fn crossing_stood_up(&self, map: &dyn Level, a: [f32; 3], b: [f32; 3]) -> Vec<u32> {
        let line = span(a, b);
        let walled = |i: usize| map.rooms().rooms[i].flash_space != crate::map::FlashSpace::Open && self.numbers[i].is_some();
        let crossed = |i: usize, v: &crate::map::TransformationWithAABB| v.crossed_up_to(a, b, self.numbers[i].and_then(|n| self.height(n)));
        self.rooms_where(map, |v| meet(&v.up, &line) && walled(v.room), crossed).into_iter().filter_map(|i| self.numbers[i]).collect()
    }

    /// The volume of a room that meets a portal, floor plan only (min x, min z, max x,
    /// max z), for cutting `cut`, the room it overlaps there. A room can hold volumes that
    /// overlap others elsewhere (an upper floor over the whole hall below), so the one at the
    /// doorway is the only one that says where the two rooms overlap there.
    ///
    /// An edge is pulled in by a wall's thickness where `cut`'s own walls meet it, so they
    /// stay. Elsewhere the stray surfaces of `cut` reach the edge, and stopping short of it
    /// would leave a slice of them standing inside the room, in front of its wall.
    fn bounds_at(&self, room: u32, cut: u32, portal: usize) -> Option<[f32; 4]> {
        let corners = &self.corners[portal];
        let span = |axis: usize| corners.iter().map(|c| c[axis]).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let (x, z) = (span(0), span(2));
        let gap = |lo: f32, hi: f32, (a, b): (f32, f32)| (a - hi).max(lo - b).max(0.0);
        let distance = |f: &[f32; 4]| gap(f[0], f[2], x).hypot(gap(f[1], f[3], z));
        let main = self.footprints.get(&room)?.iter().min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        let walls = self.footprints.get(&cut).map(Vec::as_slice).unwrap_or_default();
        // The coordinate of an edge, moved in unless a wall of `cut` stands there
        let edge = |at: f32, axes: [usize; 2], inward: f32| {
            if walls.iter().any(|f| axes.iter().any(|&a| (f[a] - at).abs() <= WALL)) {
                at + inward * WALL
            } else {
                at
            }
        };
        let (x0, x1) = (edge(main[0], [0, 2], 1.0), edge(main[2], [0, 2], -1.0));
        let (z0, z1) = (edge(main[1], [1, 3], 1.0), edge(main[3], [1, 3], -1.0));
        // A volume too small to pull in is used as it is
        let fits = |lo: f32, hi: f32| hi - lo > 0.0;
        Some(if fits(x0, x1) && fits(z0, z1) { [x0, z0, x1, z1] } else { *main })
    }

    /// The volumes of `room` the player is in (a `touch` point is inside) that reach through
    /// `other`, pulled in by a wall's thickness (min x, y, z, max x, y, z). On rm11 the stairs
    /// of room 121 climb through the back wall and the ceiling of room 119, and there 119's
    /// surfaces are not really there. A volume that holds most of `other` where they meet is
    /// only a rough box around both, as a hall's is around the room in its corner: `other`'s
    /// walls inside it are real.
    fn reaching_through(&self, map: &dyn Level, room: u32, other: u32, touch: &[[f32; 3]]) -> Vec<[f32; 6]> {
        let (Some(&mine), Some(&theirs)) = (self.index.get(&room), self.index.get(&other)) else { return Vec::new() };
        let volumes = |i: usize| map.rooms().rooms[i].sherman_levels.iter().flat_map(|l| &l.tm_with_aabb);
        let overlap = |a: &[f32; 6], b: &[f32; 6]| (0..3).all(|i| a[i] < b[i + 3] && b[i] < a[i + 3]);
        let plan = |b: &[f32; 6]| [b[0], b[2], b[3], b[5]];
        let mut holes = Vec::new();
        for v in volumes(mine).filter(|v| touch.iter().any(|&t| v.outside(t) == 0.0)) {
            let b = v.bounds();
            let met: Vec<[f32; 6]> = volumes(theirs).map(|o| o.bounds()).filter(|o| overlap(o, &b)).collect();
            let encloses = met.iter().any(|o| crate::map::nested_fraction(&[plan(o)], &[plan(&b)]) >= 0.5);
            if met.is_empty() || encloses {
                continue;
            }
            holes.push([b[0] + WALL, b[1] + WALL, b[2] + WALL, b[3] - WALL, b[4] - WALL, b[5] - WALL]);
        }
        holes
    }

    /// A point just inside `room`'s side of a portal, if the portal's sides are known. It says
    /// which way the room lies from the portal wherever the camera or the player is: they can
    /// stand on one side while the floor under them, and so the room drawing starts from,
    /// already belongs to the other.
    pub(crate) fn side_point(&self, portal: usize, room: u32) -> Option<[f32; 3]> {
        self.sides.get(portal)?.iter().find(|(r, _)| *r == room).and_then(|(_, p)| *p)
    }

    /// Every room, where the level is one whose rooms cannot be told apart (`Level::every_room`); else none
    pub fn every(&self) -> &[u32] {
        &self.every
    }

    /// The rooms a straight line from `a`, in one of the rooms `from`, passes through to reach
    /// `b`, in one of the rooms `to`: from room to room through the portals it crosses (not those
    /// `blocked` by a closed door), as the original's sight follows a line out through its room's
    /// portals. None when it never gets there: a wall is in the way.
    pub fn rooms_along(&self, from: &[u32], to: &[u32], a: [f32; 3], b: [f32; 3], blocked: &[bool]) -> Option<Vec<u32>> {
        if !self.every.is_empty() {
            return Some(self.every.clone());
        }
        let mut seen: Vec<u32> = from.to_vec();
        let mut at = 0;
        while at < seen.len() {
            let room = seen[at];
            at += 1;
            if to.contains(&room) {
                return Some(seen);
            }
            for &i in self.by_room.get(&room).map(Vec::as_slice).unwrap_or_default() {
                let other = self.sides[i].iter().map(|(r, _)| *r).find(|&r| r != room);
                let Some(other) = other.filter(|o| !seen.contains(o)) else { continue };
                if !blocked.get(i).copied().unwrap_or(false) && crosses(&self.corners[i], a, b) {
                    seen.push(other);
                }
            }
        }
        // With no `to`, every room it gets into
        to.is_empty().then_some(seen)
    }

    /// Whether the way from `eye` along the unit vector `dir` goes through a portal of one of `rooms`
    pub fn portal_ahead(&self, rooms: &[u32], eye: [f32; 3], dir: [f32; 3]) -> bool {
        // Farther than any level is across
        const FAR: f32 = 200_000.0;
        let end = [0, 1, 2].map(|k| eye[k] + dir[k] * FAR);
        !self.every.is_empty()
            || rooms.iter().any(|room| self.by_room.get(room).is_some_and(|list| list.iter().any(|&i| self.portal_crossing(i, eye, end).is_some())))
    }

    /// How far along the unit vector `dir` from `origin`, in `room`, the first face is for a ray that
    /// meets only the room it is in: it leaves a room through the nearest portal it crosses before
    /// a face of that room. `face` gives the nearest face of a room from a point, within a distance.
    pub fn first_face(&self, room: u32, origin: [f32; 3], dir: [f32; 3], max: f32, face: &dyn Fn(u32, [f32; 3], f32) -> Option<f32>) -> Option<f32> {
        let along = |d: f32| [0, 1, 2].map(|k| origin[k] + dir[k] * d);
        let (mut room, mut gone, mut last) = (room, 0.0f32, None);
        // Each turn goes through a portal: no more turns than there are of them
        for _ in 0..=self.corners.len() {
            let (from, left) = (along(gone), max - gone);
            let hit = face(room, from, left);
            let portal = self.by_room.get(&room).map(Vec::as_slice).unwrap_or_default().iter()
                .filter(|&&i| last != Some(i))
                .filter_map(|&i| Some((self.portal_crossing(i, from, along(max))? * left, i)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            match portal {
                Some((d, i)) if hit.is_none_or(|h| d <= h) => {
                    room = self.sides[i].iter().map(|(r, _)| *r).find(|&r| r != room)?;
                    gone += d;
                    last = Some(i);
                }
                _ => return hit.map(|h| gone + h),
            }
        }
        None
    }

    /// A way to walk from `from`, in one of the rooms `start`, to `to`, in one of the rooms
    /// `end`: the points to head for in turn, through the middle of each doorway on the way (a
    /// portal standing upright, not one `blocked` by a closed door), `to` last. The shortest
    /// such way, walking straight across each room. None when no doorway leads there.
    pub fn path(&self, from: [f32; 3], start: &[u32], to: [f32; 3], end: &[u32], blocked: &[bool]) -> Option<Vec<[f32; 3]>> {
        if start.iter().any(|r| end.contains(r)) {
            return Some(vec![to]);
        }
        let dist = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        // Where a doorway is walked through: the middle of its opening, at its foot
        let door = |i: usize| -> Option<[f32; 3]> {
            let c = &self.corners[i];
            let n = plane_normal(c)?;
            if n[1].abs() > 0.5 || blocked.get(i).copied().unwrap_or(false) {
                return None;
            }
            let k = c.len() as f32;
            let low = c.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
            Some([c.iter().map(|p| p[0]).sum::<f32>() / k, low, c.iter().map(|p| p[2]).sum::<f32>() / k])
        };
        let rooms_of = |i: usize| self.sides[i].map(|(r, _)| r);
        let doors_of = |room: u32| self.by_room.get(&room).map(Vec::as_slice).unwrap_or_default();
        // Shortest ways to each doorway, from `from`
        let mut best: HashMap<usize, (f32, Option<usize>)> = HashMap::new();
        let mut open: Vec<(f32, usize)> = Vec::new();
        for &room in start {
            for &i in doors_of(room) {
                if let Some(p) = door(i) {
                    let d = dist(from, p);
                    if best.get(&i).is_none_or(|b| d < b.0) {
                        best.insert(i, (d, None));
                        open.push((d, i));
                    }
                }
            }
        }
        let mut done: HashSet<usize> = HashSet::new();
        let mut finish: Option<(f32, usize)> = None;
        while let Some(k) = (0..open.len()).min_by(|&a, &b| open[a].0.total_cmp(&open[b].0)) {
            let (d, i) = open.swap_remove(k);
            if !done.insert(i) || finish.is_some_and(|f| d >= f.0) {
                continue;
            }
            let here = door(i)?;
            for room in rooms_of(i) {
                if end.contains(&room) {
                    let total = d + dist(here, to);
                    if finish.is_none_or(|f| total < f.0) {
                        finish = Some((total, i));
                    }
                }
                for &j in doors_of(room) {
                    let Some(p) = door(j).filter(|_| !done.contains(&j)) else { continue };
                    let e = d + dist(here, p);
                    if best.get(&j).is_none_or(|b| e < b.0) {
                        best.insert(j, (e, Some(i)));
                        open.push((e, j));
                    }
                }
            }
        }
        let (_, mut i) = finish?;
        let mut way = vec![to];
        loop {
            way.push(door(i)?);
            match best.get(&i)?.1 {
                Some(before) => i = before,
                None => break,
            }
        }
        way.reverse();
        Some(way)
    }

    /// Whether the map has a room with this number
    pub fn is_room(&self, number: u32) -> bool {
        self.index.contains_key(&number)
    }

    /// The first portal standing upright that a step from `from` to `to` goes through at a body's
    /// middle, whichever rooms the step is between
    pub fn portal_crossed(&self, from: [f32; 3], to: [f32; 3]) -> Option<usize> {
        self.portal_crossed_at(from, to, 80.0)
    }

    /// As `portal_crossed`, `up` over the feet rather than at a body's middle
    pub fn portal_crossed_at(&self, from: [f32; 3], to: [f32; 3], up: f32) -> Option<usize> {
        let (p, q) = ([from[0], from[1] + up, from[2]], [to[0], to[1] + up, to[2]]);
        (0..self.corners.len()).find(|&i| plane_normal(&self.corners[i]).is_some_and(|n| n[1].abs() <= 0.5) && crosses(&self.corners[i], p, q))
    }

    /// Every portal standing upright that a step from `from` to `to` goes through `up` over the
    /// feet, in the order of the level's portals
    pub fn portals_crossed_at(&self, from: [f32; 3], to: [f32; 3], up: f32) -> Vec<usize> {
        let (p, q) = ([from[0], from[1] + up, from[2]], [to[0], to[1] + up, to[2]]);
        (0..self.corners.len()).filter(|&i| plane_normal(&self.corners[i]).is_some_and(|n| n[1].abs() <= 0.5) && crosses(&self.corners[i], p, q)).collect()
    }

    /// `portals_crossed_at` at each height of `ups`, in one pass over the portals: for each
    /// height, every portal standing upright the step goes through there, in the level's order
    pub fn portals_crossed_at_each<const N: usize>(&self, from: [f32; 3], to: [f32; 3], ups: [f32; N]) -> [Vec<usize>; N] {
        let mut out: [Vec<usize>; N] = std::array::from_fn(|_| Vec::new());
        for i in 0..self.corners.len() {
            let Some(n) = plane_normal(&self.corners[i]).filter(|n| n[1].abs() <= 0.5) else { continue };
            for (k, &up) in ups.iter().enumerate() {
                if crossing_on(&self.corners[i], n, [from[0], from[1] + up, from[2]], [to[0], to[1] + up, to[2]]).is_some() {
                    out[k].push(i);
                }
            }
        }
        out
    }

    /// The doorway, a portal standing upright, between rooms `a` and `b` that a step from `from`
    /// to `to` goes through at a body's middle, if one does
    pub fn doorway(&self, a: u32, b: u32, from: [f32; 3], to: [f32; 3]) -> Option<usize> {
        let (p, q) = ([from[0], from[1] + 80.0, from[2]], [to[0], to[1] + 80.0, to[2]]);
        self.by_room.get(&a)?.iter().copied().find(|&i| {
            self.sides[i].iter().any(|(r, _)| *r == b)
                && plane_normal(&self.corners[i]).is_some_and(|n| n[1].abs() <= 0.5)
                && crosses(&self.corners[i], p, q)
        })
    }

    /// The room beyond the first of room `room`'s portals, of any slant, that the straight line
    /// from `from` to `to` passes through, if it passes through one
    pub fn through_portal(&self, room: u32, from: [f32; 3], to: [f32; 3]) -> Option<u32> {
        self.by_room.get(&room)?.iter().copied()
            .filter_map(|i| crossing(&self.corners[i], from, to).map(|t| (i, t)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .and_then(|(i, _)| self.sides[i].iter().map(|(r, _)| *r).find(|&r| r != room))
    }

    /// A room's doorways (portals standing upright): each portal, the room on its far side,
    /// and the middle of its opening
    pub fn doorways_of(&self, room: u32) -> Vec<(usize, u32, [f32; 3])> {
        self.by_room.get(&room).map(Vec::as_slice).unwrap_or_default().iter().filter_map(|&i| {
            let c = &self.corners[i];
            plane_normal(c).filter(|n| n[1].abs() <= 0.5)?;
            let other = self.sides[i].iter().map(|(r, _)| *r).find(|&r| r != room)?;
            let k = c.len() as f32;
            Some((i, other, [0, 1, 2].map(|a| c.iter().map(|p| p[a]).sum::<f32>() / k)))
        }).collect()
    }

    /// `room` and the rooms its portals lead to, upright or not
    pub fn with_joined_rooms(&self, room: u32) -> Vec<u32> {
        let mut rooms = vec![room];
        rooms.extend(self.by_room.get(&room).into_iter().flatten().flat_map(|&i| self.sides[i].iter().map(|(r, _)| *r)).filter(|&r| r != room));
        rooms
    }

    /// How far (x, z) is, across the floor, from the nearest point of the edge of portal `portal`'s opening
    pub fn opening_distance(&self, portal: usize, x: f32, z: f32) -> f32 {
        let c = self.polygon(portal);
        (0..c.len()).map(|k| {
            let (a, b) = (c[k], c[(k + 1) % c.len()]);
            let (ex, ez) = (b[0] - a[0], b[2] - a[2]);
            let long = ex * ex + ez * ez;
            let t = if long > 0.0 { (((x - a[0]) * ex + (z - a[2]) * ez) / long).clamp(0.0, 1.0) } else { 0.0 };
            (x - a[0] - ex * t).hypot(z - a[2] - ez * t)
        }).fold(f32::MAX, f32::min)
    }

    /// The middle of a room, by number
    pub fn center(&self, room: u32) -> Option<[f32; 3]> {
        self.centers.get(&room).copied()
    }

    /// Where the room with this number is in `map.rooms.rooms`
    pub fn index_of(&self, number: u32) -> Option<usize> {
        self.index.get(&number).copied()
    }

    /// The number of the room at this index in `map.rooms.rooms`
    pub fn number_of(&self, index: usize) -> Option<u32> {
        self.numbers.get(index).copied().flatten()
    }

    /// The objects (indices into `map.geometries.objects`) that belong to this room
    pub fn objects_of(&self, room: u32) -> &[usize] {
        self.objects.get(&room).map(Vec::as_slice).unwrap_or_default()
    }

    /// The objects that belong to no room
    pub fn unowned_objects(&self) -> &[usize] {
        &self.unowned
    }

    /// How low and how high a room's shell goes
    pub fn height(&self, room: u32) -> Option<[f32; 2]> {
        self.heights.get(&room).copied()
    }

    /// The room an object belongs to, if it belongs to one
    pub fn room_of_object(&self, object: usize) -> Option<u32> {
        self.object_rooms.get(object).copied().flatten()
    }

    /// The rooms the player is in, as room numbers: every room whose volume contains
    /// the point `p` (just above the feet), except the outdoors, which contains the whole
    /// level. Rooms overlap each other in places (a hall and the gallery above it), and
    /// each has to count or its floor or walls would vanish. Standing outside, or in no
    /// volume at all, gives the outdoors or the nearest room.
    pub fn player_rooms(&self, map: &dyn Level, p: [f32; 3], prev: Option<usize>) -> Vec<u32> {
        self.kept((OF_PLAYER, p.map(f32::to_bits), prev), || self.search_player_rooms(map, p, prev))
    }

    /// The answer to `asked`, worked out by `answer` only the first time. The level never changes, so neither does it
    fn kept(&self, asked: Asked, answer: impl FnOnce() -> Vec<u32>) -> Vec<u32> {
        let lock = || self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(found) = lock().get(&asked) {
            return found.clone();
        }
        // (worked out with nothing held: one answer asks for another)
        let found = answer();
        let mut kept = lock();
        if kept.len() >= MOST_KEPT {
            kept.clear();
        }
        kept.insert(asked, found.clone());
        found
    }

    /// `Rooms::locate` of the level these are the rooms of
    pub fn locate(&self, map: &dyn Level, p: [f32; 3], prev: Option<usize>) -> Option<usize> {
        let found = self.kept((LOCATED, p.map(f32::to_bits), prev), || map.rooms().locate(p, prev).map(|i| i as u32).into_iter().collect());
        found.first().map(|&i| i as usize)
    }

    fn search_player_rooms(&self, map: &dyn Level, p: [f32; 3], prev: Option<usize>) -> Vec<u32> {
        #[cfg(test)]
        ROOM_SEARCHES.with(|n| n.set(n.get() + 1));
        let number = |i: usize| self.numbers[i];
        let deep = self.well_inside(map, p, 0.2, 100.0);
        let mut rooms: Vec<u32> = deep.iter().filter_map(|&i| number(i)).filter(|n| !self.outdoors.contains(n)).collect();
        if rooms.is_empty() {
            let inside = self.containing(map, p);
            rooms = inside.iter().filter_map(|&i| number(i)).filter(|n| !self.outdoors.contains(n)).collect();
            if rooms.is_empty() {
                rooms = inside.iter().filter_map(|&i| number(i)).collect();
            }
        }
        if rooms.is_empty() {
            rooms = self.locate(map, p, prev).and_then(number).into_iter().collect();
        }
        rooms.sort();
        rooms
    }

    /// Single room for an eye point: start from the man's own `room` and trace from his body
    /// point (`feet + body_height`) to `eye`. If that segment crosses a doorway of `room`
    /// (hit inside the opening, 0..=1 along the segment), return the room on the other side of
    /// the first such doorway in `room`'s portal list; otherwise return `room`.
    pub fn room_at_eye(&self, room: u32, body: [f32; 3], eye: [f32; 3]) -> u32 {
        for &i in self.by_room.get(&room).map(Vec::as_slice).unwrap_or_default() {
            if crossing(&self.corners[i], body, eye).is_some() {
                if let Some(&(other, _)) = self.sides[i].iter().find(|(r, _)| *r != room) {
                    return other;
                }
            }
        }
        room
    }

    /// The rooms across a doorway of `room` that `p` has gone past: for each portal of `room` not
    /// `blocked`, the room opposite, when `p` is on that room's side of the portal's plane and in
    /// that room's volume. One standing just through a doorway, his floor still the room before it,
    /// is in these too
    pub fn rooms_past(&self, map: &dyn Level, room: u32, p: [f32; 3], blocked: &[bool]) -> Vec<u32> {
        self.past(map, room, p, blocked, false)
    }

    /// `rooms_past` for a view from `p`: also where neither room's volume holds `p`, as in the thickness of a door's
    /// wall, which belongs to no room
    pub fn rooms_seen_past(&self, map: &dyn Level, room: u32, p: [f32; 3]) -> Vec<u32> {
        self.past(map, room, p, &[], true)
    }

    fn past(&self, map: &dyn Level, room: u32, p: [f32; 3], blocked: &[bool], between: bool) -> Vec<u32> {
        let holding: Vec<u32> = self.containing(map, p).into_iter().filter_map(|i| self.numbers[i]).collect();
        let between = between && !holding.contains(&room);
        let mut out = Vec::new();
        for &i in self.by_room.get(&room).map(Vec::as_slice).unwrap_or_default() {
            if blocked.get(i).copied().unwrap_or(false) {
                continue;
            }
            let Some(&(other, Some(there))) = self.sides[i].iter().find(|(r, _)| *r != room) else { continue };
            if !(between || holding.contains(&other)) || out.contains(&other) {
                continue;
            }
            let (Some(c), Some(n)) = (self.corners[i].first(), plane_normal(&self.corners[i])) else { continue };
            let side = |q: [f32; 3]| (q[0] - c[0]) * n[0] + (q[1] - c[1]) * n[1] + (q[2] - c[2]) * n[2];
            let off = side(p);
            let in_plane = [p[0] - off * n[0], p[1] - off * n[1], p[2] - off * n[2]];
            if off * side(there) > 0.0 && distance_to_polygon(&self.corners[i], in_plane) <= OPENING_SLACK {
                out.push(other);
            }
        }
        out
    }

    /// `player_rooms`, and every room whose volume holds `p`: one well inside rm16's grounds
    /// near the wall of a room of the house is in both, and is seen, and seen from, in either
    pub fn rooms_holding(&self, map: &dyn Level, p: [f32; 3], prev: Option<usize>) -> Vec<u32> {
        self.kept((HOLDING, p.map(f32::to_bits), prev), || self.search_rooms_holding(map, p, prev))
    }

    fn search_rooms_holding(&self, map: &dyn Level, p: [f32; 3], prev: Option<usize>) -> Vec<u32> {
        let mut rooms = self.player_rooms(map, p, prev);
        for n in self.containing(map, p).into_iter().filter_map(|i| self.numbers[i]) {
            if !rooms.contains(&n) {
                rooms.push(n);
            }
        }
        rooms.sort();
        rooms
    }

    /// The rooms whose volumes hold `p`, the outdoors only when nothing else does; none when no volume holds it,
    /// however near one is
    pub fn rooms_in_volumes(&self, map: &dyn Level, p: [f32; 3]) -> Vec<u32> {
        let all: Vec<u32> = self.containing(map, p).into_iter().filter_map(|i| self.numbers[i]).collect();
        let mut rooms: Vec<u32> = all.iter().copied().filter(|n| !self.outdoors.contains(n)).collect();
        if rooms.is_empty() {
            rooms = all;
        }
        rooms.sort();
        rooms.dedup();
        rooms
    }

    /// The rooms that stop the player and bullets: the rooms drawing starts from, whole;
    /// the rooms their portals lead to, only beyond the portal (a neighbor overlaps the
    /// player's room, and its walls on this side are not really there); and the other
    /// rooms the player is well inside (`around`), whole, since they can hold the floor.
    ///
    /// Standing in a portal (a `touch` point in its opening, see `stands_in`), the player's own room is
    /// cut at the portal too, as it overlaps the room beyond.
    pub fn solid_rooms(&self, map: &dyn Level, starts: &[u32], around: &[u32], touch: &[[f32; 3]]) -> Vec<SolidRoom> {
        let mut rooms: Vec<SolidRoom> = starts.iter().map(|&r| SolidRoom::whole(r)).collect();
        let mut neighbors: Vec<SolidRoom> = Vec::new();
        for &start in starts {
            let Some(&center) = self.centers.get(&start) else { continue };
            for &i in self.by_room.get(&start).map(Vec::as_slice).unwrap_or_default() {
                let portal = &map.portals()[i];
                let other = if portal.room == start { portal.opposite_room } else { portal.room };
                if starts.contains(&other) {
                    continue;
                }
                let corners = &self.corners[i];
                let touched = stands_in(corners, touch);
                // Positive beyond the portal. The player is on their room's side, which says
                // which that is, even in the doorway (exactly in the plane there is no side,
                // and portal_plane gives none). The room's middle is only a fallback: in a big
                // or L-shaped room it can sit on the far side of a portal.
                let reference = self.side_point(i, start).or(touch.first().copied()).unwrap_or(center);
                let beyond = portal_plane(corners, reference);
                let entry = match neighbors.iter_mut().position(|n| n.room == other) {
                    Some(at) => at,
                    None => {
                        neighbors.push(SolidRoom { room: other, keep: Vec::new(), cut: Vec::new(), holes: Vec::new() });
                        neighbors.len() - 1
                    }
                };
                match beyond {
                    Some(p) => neighbors[entry].keep.push(p),
                    // No plane to cut by: the whole room counts
                    None => neighbors[entry] = SolidRoom::whole(other),
                }
                if let Some(p) = beyond {
                    if touched {
                        if let Some(r) = rooms.iter_mut().find(|r| r.room == start) {
                            // Only where it overlaps the room beyond
                            r.cut.push(Cut { plane: [-p[0], -p[1], -p[2], -p[3]], within: self.bounds_at(other, start, i) });
                        }
                    }
                }
            }
        }
        for &start in starts {
            for n in &mut neighbors {
                n.holes.extend(self.reaching_through(map, start, n.room, touch));
            }
        }
        rooms.extend(neighbors);
        // A room the player is inside but that has no portal to theirs counts only if
        // their room stands mostly within it, like a stairwell in a hall, which can hold the
        // floor beside the stairs. One that merely shares a wall's thickness does not.
        for &n in around {
            if rooms.iter().any(|r| r.room == n) {
                continue;
            }
            let Some(outer) = self.footprints.get(&n) else { continue };
            let holds = starts.iter().filter_map(|s| self.footprints.get(s)).any(|inner| crate::map::nested_fraction(inner, outer) >= NESTED);
            if holds {
                rooms.push(SolidRoom::whole(n));
            }
        }
        rooms
    }

    /// Whether the walls of `other` stand in the way of someone in `room` whom the volume of `other` holds too, by the
    /// rooms `solid_rooms` takes: where a portal joins the two, or where `room` stands mostly within `other` and `other`
    /// is not the outdoors, which holds the whole level
    pub fn walls_count(&self, room: u32, other: u32) -> bool {
        other == room
            || !self.every.is_empty()
            || self.doorways_of(room).iter().any(|&(_, o, _)| o == other)
            || !self.outdoors.contains(&other)
                && self.footprints.get(&room).zip(self.footprints.get(&other)).is_some_and(|(inner, outer)| crate::map::nested_fraction(inner, outer) >= NESTED)
    }

    /// The drawing before `walk` (`--portal-paths`): what to draw from `start`, a room the
    /// player is in: the room, and for each portal of it that is in view the room beyond, and
    /// so on, once for each path through portals. `clip` takes a map-space point
    /// to clip space (x, y, z, w) for the current view, and `eye` is where the camera is.
    ///
    /// The renderer draws each room only through its portal's polygon (stencil), and
    /// only beyond the portal's plane. A room overlapping the one in front of it can have
    /// walls past the portal, inside the room beyond, and those must not show.
    ///
    /// A portal with one of the `touch` points in its opening (the player's feet and
    /// eyes) is one the player is standing in: both rooms are drawn whole, each cut at the
    /// portal's plane.
    ///
    /// `blocked` says, for each portal, whether it is shut (a closed door): nothing is seen
    /// through it.
    pub fn plan<'a>(&'a self, map: &dyn Level, start: u32, touch: &[[f32; 3]], eye: [f32; 3], blocked: &[bool], clip: &dyn Fn([f32; 3]) -> [f32; 4]) -> PlanNode<'a> {
        let mut budget = MAX_NODES;
        let mut node = PlanNode { room: start, plane: None, polygon: &[], touched: false, cut_in_self: None, cut_in_parent: None, cut_in_self_height: None, cut_in_parent_height: None, also: Vec::new(), children: Vec::new() };
        self.grow(map, &mut node, FULL, touch, eye, blocked, clip, &mut vec![start], &mut budget);
        node
    }

    /// The room a view starts in when it is behind the head: the room the line from the head, in
    /// `from`, to the camera reaches, stepping into the room beyond each portal the line crosses
    /// (nearest first), as the original's ray finds the camera's room. The line is clear of the
    /// level already (the camera is pulled in to it), so nothing but portals stops it.
    pub fn room_reached(&self, from: u32, head: [f32; 3], camera: [f32; 3]) -> u32 {
        let (mut room, mut at) = (from, 0.0f32);
        let mut used: Vec<usize> = Vec::new();
        for _ in 0..64 {
            let next = self.by_room.get(&room).map(Vec::as_slice).unwrap_or_default().iter()
                .filter(|i| !used.contains(i))
                .filter_map(|&i| Some((i, self.portal_crossing(i, head, camera).filter(|&t| t >= at)?)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((i, t)) = next else { break };
            let Some(other) = self.sides[i].iter().map(|(r, _)| *r).find(|&r| r != room) else { break };
            used.push(i);
            (room, at) = (other, t);
        }
        room
    }

    /// The original's portal walk: from the rooms `starts` (the room the view is in, each whole in
    /// the full viewport), through every portal the eye looks into, to the rooms beyond, each with
    /// the screen rectangle it is drawn in and how many portals away it is. The rooms come
    /// deepest first, the starts last, as the original draws them. `clip` takes a map-space point
    /// to clip space for the current view, `viewport` is its size in pixels.
    ///
    /// For each portal of a room: it is skipped when it is already on the path being walked (no
    /// other test of rooms reached before, and no depth limit); when the eye is on the far side of
    /// its plane from the room being left (the eye on the plane, within 0.01, passes); when its
    /// sphere is wholly outside the view; when it is wholly behind the eye; or when what is left of
    /// it after the view's four sides cut it is empty. A portal that reaches the eye gives the
    /// whole viewport, any other the box of its corners grown by 2 pixels and held inside it. The
    /// box is cut to the rectangle of the room it was reached from (touching counts); the room
    /// beyond is drawn in the box of every way it was reached, and is walked on from each with the
    /// cut box. No door or "shut" state is looked at.
    pub fn walk(&self, starts: &[u32], eye: [f32; 3], clip: &dyn Fn([f32; 3]) -> [f32; 4], viewport: [f32; 2]) -> Vec<RectRoom> {
        let mut w = Walk {
            vis: self, eye, clip, viewport, planes: frustum_planes(clip, eye),
            out: starts.iter().map(|&room| RectRoom { room, rect: FULL, depth: 0 }).collect(),
            on_path: vec![false; self.corners.len()], seen: vec![None; self.corners.len()], steps: 0,
        };
        for &s in starts {
            w.go(s, FULL, 0);
        }
        let mut out = w.out;
        // Deepest first; equal depths keep the order they were reached in
        out.sort_by_key(|r| std::cmp::Reverse(r.depth));
        out
    }

    /// What the camera, in `room`, sees of `other` through the portals between them other than
    /// `touched` (not shut, not stood in): for each, the planes (a, b, c, d, >= 0 inside) of the
    /// opening's view from the eye, past the opening. CL02's balcony is a strip of room 1 with
    /// doorways into room 302 on two sides. A portal whose sides are known is left out when the
    /// camera is on `other`'s side of it; where they are not known, the camera is taken to be on
    /// `room`'s side, as `grow` takes it.
    #[allow(clippy::too_many_arguments)]
    fn other_doorways(&self, map: &dyn Level, room: u32, other: u32, touched: usize, touch: &[[f32; 3]], eye: [f32; 3], blocked: &[bool]) -> Vec<Vec<[f32; 4]>> {
        self.by_room.get(&room).map(Vec::as_slice).unwrap_or_default().iter().filter_map(|&i| {
            let p = &map.portals()[i];
            let joins = (p.room == room && p.opposite_room == other) || (p.room == other && p.opposite_room == room);
            if i == touched || !joins || blocked.get(i).copied().unwrap_or(false) || stands_in(&self.corners[i], touch) {
                return None;
            }
            // Positive away from the camera
            let plane = portal_plane(&self.corners[i], eye)?;
            if self.side_point(i, other).is_some_and(|b| plane[0] * b[0] + plane[1] * b[1] + plane[2] * b[2] + plane[3] <= 0.0) {
                return None;
            }
            let mut planes = vec![plane];
            planes.extend(view_through(&self.polygons[i], eye)?);
            Some(planes)
        }).collect()
    }

    /// A portal's corners in drawing order
    pub fn polygon(&self, portal: usize) -> &[[f32; 3]] {
        &self.polygons[portal]
    }

    /// Where the segment from `a` to `b` goes through a portal's opening, if it does: 0 at `a`, 1 at `b`
    pub fn portal_crossing(&self, portal: usize, a: [f32; 3], b: [f32; 3]) -> Option<f32> {
        crossing(self.corners.get(portal)?, a, b)
    }

    #[allow(clippy::too_many_arguments)]
    fn grow<'a>(&'a self, map: &dyn Level, node: &mut PlanNode<'a>, rect: Rect, touch: &[[f32; 3]], eye: [f32; 3], blocked: &[bool], clip: &dyn Fn([f32; 3]) -> [f32; 4], path: &mut Vec<u32>, budget: &mut usize) {
        if path.len() > MAX_DEPTH {
            return;
        }
        for &i in self.by_room.get(&node.room).map(Vec::as_slice).unwrap_or_default() {
            let portal = &map.portals()[i];
            let other = if portal.room == node.room { portal.opposite_room } else { portal.room };
            if path.contains(&other) || *budget == 0 || blocked.get(i).copied().unwrap_or(false) {
                continue;
            }
            let corners = &self.corners[i];
            let touched = stands_in(corners, touch);
            let rect = if touched {
                Some(rect)
            } else {
                project(corners, clip).and_then(|r| intersect(r, rect))
            };
            let Some(rect) = rect else { continue };
            *budget -= 1;
            // The camera is on this room's side of the portal, in the doorway too (exactly in
            // its plane there is no side, and portal_plane gives none)
            let near_side = self.side_point(i, node.room).unwrap_or(eye);
            let mut child = PlanNode {
                room: other,
                plane: portal_plane(corners, near_side),
                polygon: &self.polygons[i],
                touched,
                // Each room's cut is limited to where it overlaps the other
                cut_in_self: if touched { self.bounds_at(node.room, other, i) } else { None },
                cut_in_parent: if touched { self.bounds_at(other, node.room, i) } else { None },
                cut_in_self_height: if touched { self.height(node.room) } else { None },
                cut_in_parent_height: if touched { self.height(other) } else { None },
                also: if touched { self.other_doorways(map, node.room, other, i, touch, eye, blocked) } else { Vec::new() },
                children: Vec::new(),
            };
            path.push(other);
            self.grow(map, &mut child, rect, touch, eye, blocked, clip, path, budget);
            path.pop();
            node.children.push(child);
        }
    }
}

/// A room to draw whole, within `rect`, `depth` portals from the view's room
#[derive(Clone, Debug)]
pub struct RectRoom {
    pub room: u32,
    pub rect: Rect,
    pub depth: u32,
}

/// One frame's portal walk (see `Visibility::walk`)
struct Walk<'a> {
    vis: &'a Visibility,
    eye: [f32; 3],
    clip: &'a dyn Fn([f32; 3]) -> [f32; 4],
    viewport: [f32; 2],
    /// The view's six planes (a, b, c, d; positive inside), from `clip`
    planes: Vec<[f32; 4]>,
    out: Vec<RectRoom>,
    /// The portals on the path being walked
    on_path: Vec<bool>,
    /// What each portal showed this frame: None not yet looked at, Some(None) not seen
    seen: Vec<Option<Option<Rect>>>,
    steps: usize,
}

/// The most portal visits one walk makes. The original has no limit; this only keeps a level whose
/// portals loop back on one another from taking the frame.
const MAX_VISITS: usize = 200_000;
/// How far the eye may be on the wrong side of a portal's plane and still look through it
const FACING: f32 = 0.01;
/// A portal's corner this close to the eye plane (or nearer) reaches the eye
const REACHES_EYE: f32 = 0.0001;
/// The pixels a portal's box is grown by on each side
const GROW_PIXELS: f32 = 2.0;

impl Walk<'_> {
    fn go(&mut self, room: u32, rect: Rect, depth: u32) {
        let vis = self.vis;
        for &i in vis.by_room.get(&room).map(Vec::as_slice).unwrap_or_default() {
            self.steps += 1;
            if self.on_path[i] || self.steps > MAX_VISITS || !self.faces_eye(i, room) {
                continue;
            }
            let Some(other) = vis.sides[i].iter().map(|(r, _)| *r).find(|&r| r != room) else { continue };
            let Some(seen) = self.project(i) else { continue };
            let Some(rect) = intersect_touching(seen, rect) else { continue };
            match self.out.iter_mut().find(|r| r.room == other) {
                // Reached before: only its rectangle grows; its depth stays
                Some(r) => r.rect = [r.rect[0].min(rect[0]), r.rect[1].min(rect[1]), r.rect[2].max(rect[2]), r.rect[3].max(rect[3])],
                None => self.out.push(RectRoom { room: other, rect, depth: depth + 1 }),
            }
            self.on_path[i] = true;
            self.go(other, rect, depth + 1);
            self.on_path[i] = false;
        }
    }

    /// Whether the eye is on `room`'s side of portal `i` (on the plane within `FACING` counts). The first of the portal's two
    /// rooms lies where its corners' normal points: rooms overlap, and their volumes do not say it (ep03's room 100 stands
    /// all round a patch of the outdoors)
    fn faces_eye(&self, i: usize, room: u32) -> bool {
        let corners = &self.vis.corners[i];
        let Some(n) = plane_normal(corners) else { return true };
        let c = corners[0];
        let eye = (self.eye[0] - c[0]) * n[0] + (self.eye[1] - c[1]) * n[1] + (self.eye[2] - c[2]) * n[2];
        eye.abs() <= FACING || (eye > 0.0) == (self.vis.sides[i][0].0 == room)
    }

    /// The part of the viewport portal `i` shows, once for the frame (None: not seen)
    fn project(&mut self, i: usize) -> Option<Rect> {
        if let Some(done) = self.seen[i] {
            return done;
        }
        let r = portal_rect(&self.vis.corners[i], &self.planes, self.clip, self.viewport);
        self.seen[i] = Some(r);
        r
    }
}

/// The six planes of the view (left, right, bottom, top, near, far; positive inside), from `clip`.
/// They are found about the eye: a level's camera sits tens of thousands of units from the origin,
/// and planes taken from the clip of the origin there are off by more than a doorway's size.
fn frustum_planes(clip: &dyn Fn([f32; 3]) -> [f32; 4], eye: [f32; 3]) -> Vec<[f32; 4]> {
    const STEP: f32 = 256.0;
    let o = clip(eye);
    let at = |k: usize| {
        let mut p = eye;
        p[k] += STEP;
        clip(p)
    };
    let (x, y, z) = (at(0), at(1), at(2));
    // Row r of the matrix about the eye: its coefficients on x, y, z and its value at the eye
    let row = |r: usize| [(x[r] - o[r]) / STEP, (y[r] - o[r]) / STEP, (z[r] - o[r]) / STEP, o[r]];
    let (rx, ry, rz, rw) = (row(0), row(1), row(2), row(3));
    let add = |a: [f32; 4], b: [f32; 4], s: f32| -> [f32; 4] { std::array::from_fn(|k| a[k] + s * b[k]) };
    [add(rw, rx, 1.0), add(rw, rx, -1.0), add(rw, ry, 1.0), add(rw, ry, -1.0), add(rw, rz, 1.0), add(rw, rz, -1.0)]
        .into_iter()
        .filter_map(|p| {
            let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            // The plane's constant in world space, from its value at the eye (in f64: the eye's
            // coordinates are large)
            let d = f64::from(p[3]) - (0..3).map(|k| f64::from(p[k]) * f64::from(eye[k])).sum::<f64>();
            (len > 1e-6).then(|| [p[0] / len, p[1] / len, p[2] / len, (d / f64::from(len)) as f32])
        })
        .collect()
}

/// The rectangle (NDC) a portal shows in a viewport of `viewport` pixels, as the original finds it:
/// None when the portal's sphere is wholly outside one of the view's planes, when no corner is in
/// front of the eye, or when nothing is left of it after the four sides cut it; the whole viewport
/// when what is left reaches the eye; else the box of what is left, grown by 2 pixels each side
/// and held inside the viewport.
pub fn portal_rect(corners: &[[f32; 3]], planes: &[[f32; 4]], clip: &dyn Fn([f32; 3]) -> [f32; 4], viewport: [f32; 2]) -> Option<Rect> {
    if corners.is_empty() {
        return None;
    }
    // The portal's sphere: the middle of its box, out to its farthest corner
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for c in corners {
        for k in 0..3 {
            lo[k] = lo[k].min(c[k]);
            hi[k] = hi[k].max(c[k]);
        }
    }
    let middle = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
    let radius = corners.iter().map(|c| ((c[0] - middle[0]).powi(2) + (c[1] - middle[1]).powi(2) + (c[2] - middle[2]).powi(2)).sqrt()).fold(0.0, f32::max);
    if planes.iter().any(|p| p[0] * middle[0] + p[1] * middle[1] + p[2] * middle[2] + p[3] < -radius) {
        return None;
    }
    let mut poly: Vec<[f32; 4]> = corners.iter().map(|&c| clip(c)).collect();
    if !poly.iter().any(|p| p[3] >= -REACHES_EYE) {
        return None;
    }
    // Sutherland-Hodgman against the four sides: w + x, w - x, w + y, w - y, all >= 0
    for (axis, sign) in [(0, 1.0f32), (0, -1.0), (1, 1.0), (1, -1.0)] {
        let inside = |p: [f32; 4]| p[3] + sign * p[axis];
        let mut kept: Vec<[f32; 4]> = Vec::new();
        for k in 0..poly.len() {
            let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
            let (da, db) = (inside(a), inside(b));
            if da >= 0.0 {
                kept.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                kept.push(std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t));
            }
        }
        poly = kept;
        if poly.is_empty() {
            return None;
        }
    }
    if poly.iter().any(|p| p[3] < REACHES_EYE) {
        return Some(FULL);
    }
    let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in &poly {
        let (x, y) = (p[0] / p[3], p[1] / p[3]);
        r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
    }
    // 2 pixels each side, in NDC (the viewport is 2 wide)
    let (gx, gy) = (GROW_PIXELS * 2.0 / viewport[0], GROW_PIXELS * 2.0 / viewport[1]);
    let r = [(r[0] - gx).max(-1.0), (r[1] - gy).max(-1.0), (r[2] + gx).min(1.0), (r[3] + gy).min(1.0)];
    (r[0] <= r[2] && r[1] <= r[3]).then_some(r)
}

/// `a` and `b` where they overlap, touching edges included
fn intersect_touching(a: Rect, b: Rect) -> Option<Rect> {
    let r = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    (r[0] <= r[2] && r[1] <= r[3]).then_some(r)
}

/// A room to draw, and the rooms seen through its portals
#[derive(Clone, Debug)]
pub struct PlanNode<'a> {
    pub room: u32,
    /// The plane of the portal this room is seen through (a, b, c, d), with
    /// a*x + b*y + c*z + d >= 0 on the far side from the camera: the only side that
    /// belongs to the view. None for the room the player is in.
    pub plane: Option<[f32; 4]>,
    /// The portal's corners in drawing order, for masking the screen to its opening
    pub polygon: &'a [[f32; 3]],
    /// The player is standing in this portal: the two rooms are drawn whole, each cut at
    /// the portal's plane, since no polygon on screen describes a doorway the camera is in
    pub touched: bool,
    /// For a touched portal: the box (min x, min z, max x, max z) this room is cut within,
    /// which is where it overlaps the room it was reached from...
    pub cut_in_self: Option<[f32; 4]>,
    /// ...and the box the room it was reached from is cut within, where it overlaps this one
    pub cut_in_parent: Option<[f32; 4]>,
    /// How low and how high each box goes: the height of the room whose floor plan it is
    /// (the room it was reached from for `cut_in_self`, this one for `cut_in_parent`). Above
    /// and below the other room there is nothing of it to show instead (rm08's street, 206,
    /// lost its roof over the door into 208 from the doorway).
    pub cut_in_self_height: Option<[f32; 2]>,
    pub cut_in_parent_height: Option<[f32; 2]>,
    /// For a touched portal: what the camera sees of this room through the other doorways
    /// between the two rooms, from the room it was reached from, each as planes (a, b, c, d,
    /// >= 0 inside: past the opening, within its view from the eye). There this room is kept
    /// whole, as any room seen through a doorway is, though it is on the camera's side of the
    /// touched portal's plane.
    pub also: Vec<Vec<[f32; 4]>>,
    pub children: Vec<PlanNode<'a>>,
}

impl PlanNode<'_> {
    /// Every room in the plan, this one included
    pub fn rooms(&self, out: &mut Vec<u32>) {
        out.push(self.room);
        for c in &self.children {
            c.rooms(out);
        }
    }
}

/// The unit normal of a portal's plane, from the first three corners that are not in a line
pub(crate) fn plane_normal(corners: &[[f32; 3]]) -> Option<[f32; 3]> {
    let origin = *corners.first()?;
    for w in corners.windows(2).skip(1) {
        let (u, v) = ([w[0][0] - origin[0], w[0][1] - origin[1], w[0][2] - origin[2]], [w[1][0] - origin[0], w[1][1] - origin[1], w[1][2] - origin[2]]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 1e-3 {
            return Some([n[0] / len, n[1] / len, n[2] / len]);
        }
    }
    None
}

/// How far from a portal's plane to look for what room is on each side
const PROBES: [f32; 3] = [20.0, 40.0, 80.0];
/// How far from the plane the point standing for a room's side is
const SIDE_DISTANCE: f32 = 20.0;

/// Which side of a portal belongs to each of its rooms: a point on that side. Rooms overlap,
/// so a point near the portal is often in both; but a stairwell's volume ends at the portal's
/// plane and the hall's floor goes on past it, so a point on one side is in the hall alone.
/// Each point in one room only is a vote for that room's side. None when the votes do not say.
fn owned_sides(map: &dyn Level, index: &HashMap<u32, usize>, corners: &[[f32; 3]], a: u32, b: u32) -> [(u32, Option<[f32; 3]>); 2] {
    let unknown = [(a, None), (b, None)];
    let (Some(n), Some(&ia), Some(&ib)) = (plane_normal(corners), index.get(&a), index.get(&b)) else { return unknown };
    let lo = |axis: usize| corners.iter().map(|c| c[axis]).fold(f32::MAX, f32::min);
    let hi = |axis: usize| corners.iter().map(|c| c[axis]).fold(f32::MIN, f32::max);
    let center = [(lo(0) + hi(0)) / 2.0, (lo(1) + hi(1)) / 2.0, (lo(2) + hi(2)) / 2.0];
    // A doorway's volumes are thin floors and boxes: look low in it, where the floor is
    let at = |s: f32, d: f32| {
        let mut p = [center[0] + s * d * n[0], center[1] + s * d * n[1], center[2] + s * d * n[2]];
        if n[1].abs() < 0.5 {
            p[1] = lo(1) + 20.0;
        }
        p
    };
    let (mut score_a, mut score_b) = (0.0f32, 0.0f32);
    for s in [1.0, -1.0] {
        for d in PROBES {
            let p = at(s, d);
            match (map.rooms().rooms[ia].contains(p, 50.0), map.rooms().rooms[ib].contains(p, 50.0)) {
                (true, false) => score_a += s,
                (false, true) => score_b += s,
                _ => {}
            }
        }
    }
    // The two rooms are on opposite sides: one that is sure gives the other's side too
    let side = match (score_a.partial_cmp(&0.0), score_b.partial_cmp(&0.0)) {
        (Some(x), Some(y)) if x == y && x != std::cmp::Ordering::Equal => return unknown,
        (Some(std::cmp::Ordering::Greater), _) | (_, Some(std::cmp::Ordering::Less)) => 1.0,
        (Some(std::cmp::Ordering::Less), _) | (_, Some(std::cmp::Ordering::Greater)) => -1.0,
        _ => match sides_by_volumes(map, ia, ib, center, n) {
            Some(side) => side,
            None => return unknown,
        },
    };
    [(a, Some(at(side, SIDE_DISTANCE))), (b, Some(at(-side, SIDE_DISTANCE)))]
}

/// Where every point near a portal is in both rooms, as in rm11's courtyard, where room 5's
/// ground reaches 1500 units past its portal into room 6: the side of each room's volume at
/// the portal (the nearest, and the smallest of those it is inside), by where its middle is.
/// 1.0 when room `ia` is on the side `n` points to, -1.0 when it is on the other side, and
/// None unless the two middles are on opposite sides.
fn sides_by_volumes(map: &dyn Level, ia: usize, ib: usize, center: [f32; 3], n: [f32; 3]) -> Option<f32> {
    let middle_side = |i: usize| {
        let at = map.rooms().rooms[i].sherman_levels.iter().flat_map(|l| &l.tm_with_aabb)
            .map(|v| (v.outside(center), v.bounds()))
            .min_by(|(d, b), (e, c)| d.total_cmp(e).then(size(b).total_cmp(&size(c))))?.1;
        let middle = [(at[0] + at[3]) / 2.0, (at[1] + at[4]) / 2.0, (at[2] + at[5]) / 2.0];
        Some((0..3).map(|k| (middle[k] - center[k]) * n[k]).sum::<f32>())
    };
    let (sa, sb) = (middle_side(ia)?, middle_side(ib)?);
    (sa * sb < 0.0).then(|| sa.signum())
}

/// The volume of a box (min x, y, z, max x, y, z)
fn size(b: &[f32; 6]) -> f32 {
    (b[3] - b[0]) * (b[4] - b[1]) * (b[5] - b[2])
}

/// A portal's corners in an order that goes around the outline, whatever order the file
/// lists them in, so they can be drawn as a polygon
pub fn ordered(corners: &[[f32; 3]]) -> Vec<[f32; 3]> {
    if corners.len() < 4 {
        return corners.to_vec();
    }
    let n = corners.len() as f32;
    let c = corners.iter().fold([0.0; 3], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n, a[2] + p[2] / n]);
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    // The outline's normal: the one from the first three corners that are not in a line
    let mut normal = [0.0; 3];
    for w in corners.windows(3) {
        let m = cross(sub(w[1], w[0]), sub(w[2], w[0]));
        if dot(m, m) > 1e-6 {
            normal = m;
            break;
        }
    }
    let u = sub(corners[0], c);
    let v = cross(normal, u);
    let mut out = corners.to_vec();
    out.sort_by(|a, b| {
        let angle = |p: &[f32; 3]| dot(sub(*p, c), v).atan2(dot(sub(*p, c), u));
        angle(a).total_cmp(&angle(b))
    });
    out
}

/// The plane of a portal, facing away from the camera at `eye`; None when the corners do
/// not make a plane or the camera is in it
pub fn portal_plane(corners: &[[f32; 3]], eye: [f32; 3]) -> Option<[f32; 4]> {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let origin = *corners.first()?;
    let mut normal = None;
    for w in corners.windows(2).skip(1) {
        let (u, v) = (sub(w[0], origin), sub(w[1], origin));
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let len = dot(n, n).sqrt();
        if len > 1e-3 {
            normal = Some([n[0] / len, n[1] / len, n[2] / len]);
            break;
        }
    }
    let n = normal?;
    let d = -dot(n, origin);
    let side = dot(n, eye) + d;
    if side.abs() < 0.5 {
        return None;
    }
    // Positive on the side away from the camera
    let flip = if side > 0.0 { -1.0 } else { 1.0 };
    Some([n[0] * flip, n[1] * flip, n[2] * flip, d * flip])
}

/// The planes through the eye and each edge of a convex polygon in drawing order, each positive
/// on the polygon's side: what is seen through it lies inside all of them. None for a polygon
/// seen edge-on or with fewer than three corners.
fn view_through(polygon: &[[f32; 3]], eye: [f32; 3]) -> Option<Vec<[f32; 4]>> {
    if polygon.len() < 3 {
        return None;
    }
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let n = polygon.len() as f32;
    let middle = polygon.iter().fold([0.0; 3], |m, p| [m[0] + p[0] / n, m[1] + p[1] / n, m[2] + p[2] / n]);
    let mut planes = Vec::with_capacity(polygon.len());
    for k in 0..polygon.len() {
        let (a, b) = (sub(polygon[k], eye), sub(polygon[(k + 1) % polygon.len()], eye));
        let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let len = dot(c, c).sqrt();
        if len < 1e-3 {
            continue;
        }
        let mut plane = [c[0] / len, c[1] / len, c[2] / len, -dot(c, eye) / len];
        if dot([plane[0], plane[1], plane[2]], middle) + plane[3] < 0.0 {
            plane = plane.map(|v| -v);
        }
        planes.push(plane);
    }
    (planes.len() >= 3).then_some(planes)
}

/// The screen rectangle a convex polygon covers, or None when it is entirely behind the
/// camera. The part in front of the near plane is kept, so a doorway the camera is
/// standing in still counts.
pub fn project(corners: &[[f32; 3]], clip: &dyn Fn([f32; 3]) -> [f32; 4]) -> Option<Rect> {
    const NEAR_W: f32 = 0.01;
    let pts: Vec<[f32; 4]> = corners.iter().map(|&c| clip(c)).collect();
    // Sutherland-Hodgman against the plane w = NEAR_W
    let mut kept: Vec<[f32; 4]> = Vec::new();
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let (a_in, b_in) = (a[3] > NEAR_W, b[3] > NEAR_W);
        if a_in {
            kept.push(a);
        }
        if a_in != b_in {
            let t = (NEAR_W - a[3]) / (b[3] - a[3]);
            kept.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t));
        }
    }
    if kept.is_empty() {
        return None;
    }
    let mut rect = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in &kept {
        let (x, y) = (p[0] / p[3], p[1] / p[3]);
        rect = [rect[0].min(x), rect[1].min(y), rect[2].max(x), rect[3].max(y)];
    }
    Some([rect[0] - SLIVER, rect[1] - SLIVER, rect[2] + SLIVER, rect[3] + SLIVER])
}

/// Whether one of the `touch` points (the player's feet and eyes) stands in a portal: within
/// `TOUCH` of its plane, and within its opening. Near its edge is not in it: on rm02's
/// stairwell, the feet on the top landing are 30 units above the top of the doorway below.
/// Whether the segment from `a` to `b` goes through a portal's opening
fn crosses(corners: &[[f32; 3]], a: [f32; 3], b: [f32; 3]) -> bool {
    crossing(corners, a, b).is_some()
}

/// Where the segment from `a` to `b` goes through a portal's opening, if it does: 0 at `a`, 1 at `b`
fn crossing(corners: &[[f32; 3]], a: [f32; 3], b: [f32; 3]) -> Option<f32> {
    crossing_on(corners, plane_normal(corners)?, a, b)
}

/// `crossing`, with the portal's plane normal `n` already found
fn crossing_on(corners: &[[f32; 3]], n: [f32; 3], a: [f32; 3], b: [f32; 3]) -> Option<f32> {
    let c = corners[0];
    let side = |p: [f32; 3]| (p[0] - c[0]) * n[0] + (p[1] - c[1]) * n[1] + (p[2] - c[2]) * n[2];
    let (sa, sb) = (side(a), side(b));
    if sa * sb > 0.0 || sa == sb {
        return None;
    }
    let t = sa / (sa - sb);
    let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
    (distance_to_polygon(corners, p) <= 1.0).then_some(t)
}

fn stands_in(corners: &[[f32; 3]], touch: &[[f32; 3]]) -> bool {
    let Some(n) = plane_normal(corners) else {
        return touch.iter().any(|&p| distance_to_polygon(corners, p) <= TOUCH);
    };
    let c = corners[0];
    touch.iter().any(|&p| {
        let off = (p[0] - c[0]) * n[0] + (p[1] - c[1]) * n[1] + (p[2] - c[2]) * n[2];
        let in_plane = [p[0] - off * n[0], p[1] - off * n[1], p[2] - off * n[2]];
        off.abs() <= TOUCH && distance_to_polygon(corners, in_plane) <= OPENING_SLACK
    })
}

/// How far a point is from the bounding box of a polygon (portals are flat rectangles)
fn distance_to_polygon(corners: &[[f32; 3]], p: [f32; 3]) -> f32 {
    let mut sum = 0.0;
    for axis in 0..3 {
        let lo = corners.iter().map(|c| c[axis]).fold(f32::MAX, f32::min);
        let hi = corners.iter().map(|c| c[axis]).fold(f32::MIN, f32::max);
        let past = (lo - p[axis]).max(p[axis] - hi).max(0.0);
        sum += past * past;
    }
    f32::sqrt(sum)
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let r = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::Map;

    // The rooms whose volumes hold a point, and none for a point no volume holds, however near one is
    #[test]
    fn a_point_outside_every_volume_is_in_no_room_though_one_is_near() {
        let map = crate::demo::map();
        let vis = Visibility::new(&map);
        assert_eq!(vis.rooms_in_volumes(&map, [0.0, 10.0, 0.0]), vec![1]);
        let outside = [crate::demo::WIDTH / 2.0 + 5.0, 10.0, 0.0];
        assert_eq!(vis.rooms_holding(&map, outside, None), vec![1], "the nearest room, as the player's own rooms read it");
        assert!(vis.rooms_in_volumes(&map, outside).is_empty());
    }

    // A camera at the origin looking down +z with a 90 degree view: clip = (x, y, z, z)
    fn view(p: [f32; 3]) -> [f32; 4] {
        [p[0], p[1], p[2], p[2]]
    }

    #[test]
    fn a_portal_ahead_covers_part_of_the_screen() {
        let door = [[-1.0, -1.0, 4.0], [1.0, -1.0, 4.0], [1.0, 1.0, 4.0], [-1.0, 1.0, 4.0]];
        let r = project(&door, &view).unwrap();
        assert!((r[0] + 0.25).abs() < 0.01 && (r[2] - 0.25).abs() < 0.01, "{r:?}");
    }

    #[test]
    fn a_portal_behind_the_camera_is_not_visible() {
        let door = [[-1.0, -1.0, -4.0], [1.0, -1.0, -4.0], [1.0, 1.0, -4.0], [-1.0, 1.0, -4.0]];
        assert!(project(&door, &view).is_none());
    }

    #[test]
    fn a_doorway_around_the_camera_fills_the_screen() {
        // One side of the doorway is behind the camera, the rest in front
        let door = [[-1.0, -1.0, -1.0], [-1.0, -1.0, 3.0], [-1.0, 1.0, 3.0], [-1.0, 1.0, -1.0]];
        let r = project(&door, &view).unwrap();
        assert!(r[2] - r[0] > 0.1, "{r:?}");
    }

    #[test]
    fn a_portal_to_the_side_is_off_screen() {
        let door = [[10.0, -1.0, 4.0], [12.0, -1.0, 4.0], [12.0, 1.0, 4.0], [10.0, 1.0, 4.0]];
        let r = project(&door, &view).unwrap();
        assert!(intersect(r, FULL).is_none());
    }

    #[test]
    fn distance_to_a_portal_is_measured_to_its_box() {
        let door = [[0.0, 0.0, 0.0], [0.0, 100.0, 0.0], [0.0, 100.0, 50.0], [0.0, 0.0, 50.0]];
        assert_eq!(distance_to_polygon(&door, [0.0, 50.0, 25.0]), 0.0);
        assert_eq!(distance_to_polygon(&door, [7.0, 50.0, 25.0]), 7.0);
        assert_eq!(distance_to_polygon(&door, [0.0, 50.0, 80.0]), 30.0);
    }

    #[test]
    fn standing_in_a_portal_means_in_its_opening() {
        let door = [[0.0, 0.0, 0.0], [0.0, 100.0, 0.0], [0.0, 100.0, 50.0], [0.0, 0.0, 50.0]];
        assert!(stands_in(&door, &[[30.0, 10.0, 25.0]]), "in the doorway, 30 units from its plane");
        assert!(!stands_in(&door, &[[50.0, 10.0, 25.0]]), "too far from its plane");
        // rm02's stairwell: on the landing above, close to the plane but over the doorway
        assert!(!stands_in(&door, &[[-20.0, 130.0, 25.0]]), "30 units above the doorway");
    }

    #[test]
    fn a_portal_plane_faces_away_from_the_camera() {
        // A doorway in the plane x = 10
        let door = [[10.0, 0.0, 0.0], [10.0, 5.0, 0.0], [10.0, 5.0, 3.0], [10.0, 0.0, 3.0]];
        let side = |plane: [f32; 4], p: [f32; 3]| plane[0] * p[0] + plane[1] * p[1] + plane[2] * p[2] + plane[3];
        for eye in [[0.0, 2.0, 1.0], [20.0, 2.0, 1.0]] {
            let plane = portal_plane(&door, eye).unwrap();
            assert!(side(plane, eye) < 0.0, "the camera is on the near side");
            // The far side is the one the camera is not on
            assert!(side(plane, [if eye[0] < 10.0 { 15.0 } else { 5.0 }, 2.0, 1.0]) > 0.0);
        }
        // In the doorway: no plane to cut by
        assert!(portal_plane(&door, [10.0, 2.0, 1.0]).is_none());
    }

    #[test]
    fn corners_listed_out_of_order_are_put_in_order() {
        // A square given as a bow tie: (0,0) (1,1) (1,0) (0,1)
        let bowtie = [[0.0, 0.0, 5.0], [1.0, 1.0, 5.0], [1.0, 0.0, 5.0], [0.0, 1.0, 5.0]];
        let o = ordered(&bowtie);
        // Going around, each corner shares a coordinate with the next
        for i in 0..4 {
            let (a, b) = (o[i], o[(i + 1) % 4]);
            assert!((a[0] == b[0]) != (a[1] == b[1]), "{o:?}");
        }
    }

    // On rm11, rooms 119 and 121 overlap and are joined by a doorway at x = 29477. Standing in
    // 119, only the part of 121 past that doorway is really 121.
    #[test]
    fn a_neighbor_counts_only_beyond_the_portal() {
        let path = std::path::Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let map = crate::map::read(path).expect("rm11 loads");
        let vis = Visibility::new(&map);
        let feet = [29737.0, 32777.0, 40042.5];
        let eye = [feet[0], feet[1] + 155.0, feet[2]];
        let rooms = vis.solid_rooms(&map, &[119], &[], &[feet, eye]);
        let r121 = rooms.iter().find(|r| r.room == 121).expect("121 is next to 119");
        assert!(!r121.keep.is_empty());
        let counts = |p: [f32; 3]| r121.keep.iter().any(|k| k[0] * p[0] + k[1] * p[1] + k[2] * p[2] + k[3] >= 0.0);
        assert!(counts([29000.0, 32900.0, 39557.0]), "inside 121, past the doorway");
        assert!(!counts([29737.0, 32900.0, 40042.5]), "where the player stands, in 119");
        // Room 119 itself is whole
        assert!(rooms.iter().any(|r| r.room == 119 && r.keep.is_empty() && r.cut.is_empty()));
    }

    // On rm11 the stairs of room 121 stand inside room 119. Standing in the doorway, 121 is
    // cut where it overlaps 119, out to 119's walls: stopping a few units short left a slice
    // of the stairs standing in front of the wall.
    #[test]
    fn the_overlapping_room_is_cut_out_to_the_walls() {
        let path = std::path::Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let map = crate::map::read(path).expect("rm11 loads");
        let vis = Visibility::new(&map);
        let door = map.portals.portals.iter().position(|p| p.name == "pd119_121").expect("the door's portal");
        let feet = [29491.9, 32767.0, 39544.6];
        let eye = [feet[0], feet[1] + 165.0, feet[2]];
        let everywhere = |_: [f32; 3]| [0.0, 0.0, 0.0, 1.0];
        let blocked = vec![false; map.portals.portals.len()];
        let plan = vis.plan(&map, 119, &[feet, eye], eye, &blocked, &everywhere);
        let node = plan.children.iter().find(|c| c.room == 121).expect("121 is seen from the doorway");
        let b = node.cut_in_self.expect("121 is cut within 119");
        // 119 spans x 29477..29957 and z 39317..40117; 121's own walls are not at its far edges
        assert_eq!(b, [29477.0, 39317.0, 29957.0, 40117.0], "portal {door}");
    }

    // On rm11 the stairs volume of room 121 reaches through the back wall and the ceiling of
    // room 119: on the stairs, 119 does not count there. 121's ground floor volume is a
    // rough box around all of 119, and in the hall 119's walls are real.
    #[test]
    fn a_neighbor_does_not_count_where_the_players_room_reaches_through_it() {
        let path = std::path::Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let map = crate::map::read(path).expect("rm11 loads");
        let vis = Visibility::new(&map);
        let holes = |feet: [f32; 3]| {
            let rooms = vis.solid_rooms(&map, &[121], &[], &[feet, [feet[0], feet[1] + 155.0, feet[2]]]);
            rooms.iter().find(|r| r.room == 119).expect("119 is next to 121").holes.clone()
        };
        let on_stairs = holes([29863.0, 33057.0, 40087.0]);
        assert_eq!(on_stairs.len(), 1, "{on_stairs:?}");
        let h = on_stairs[0];
        let inside = |p: [f32; 3]| (0..3).all(|i| p[i] > h[i] && p[i] < h[i + 3]);
        assert!(inside([29863.0, 33080.0, 40117.0]), "119's back wall across the stairs");
        assert!(inside([29901.0, 33127.0, 40031.0]), "119's ceiling over the stairs");
        assert!(holes([29300.0, 32777.0, 39557.0]).is_empty(), "in the hall");
    }

    // On rm11 the door between rooms 119 and 121 is portal pd119_121. Shut, nothing is seen
    // through it; open, room 121 is.
    #[test]
    fn a_shut_door_hides_the_room_behind_it() {
        let path = std::path::Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let map = crate::map::read(path).expect("rm11 loads");
        let vis = Visibility::new(&map);
        let door = map.portals.portals.iter().position(|p| p.name == "pd119_121").expect("the door's portal");
        // A view in which every portal is on screen
        let everywhere = |_: [f32; 3]| [0.0, 0.0, 0.0, 1.0];
        let eye = [29737.0, 32932.0, 40042.5];
        let rooms_beside = |blocked: &[bool]| -> Vec<u32> {
            vis.plan(&map, 119, &[], eye, blocked, &everywhere).children.iter().map(|c| c.room).collect()
        };
        let mut blocked = vec![false; map.portals.portals.len()];
        assert!(rooms_beside(&blocked).contains(&121), "open, 121 is seen from 119");
        blocked[door] = true;
        let beside = rooms_beside(&blocked);
        assert!(!beside.contains(&121), "shut, it is not: {beside:?}");
        assert!(beside.contains(&120), "the other doorways are unaffected");
    }

    // On rm11 the hall (room 121) has a wall at x = 30017 that stands inside room 120, 60 units
    // past the doorway from 119 (p120_119, at x = 29957). From the hall's doorway into 119 it
    // covers part of that far doorway, and the original engine shows it there (BUGS.txt).
    #[test]
    fn the_halls_wall_stands_inside_the_room_past_119() {
        let path = std::path::Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let map = crate::map::read(path).expect("rm11 loads");
        let vis = Visibility::new(&map);
        let p = [30017.0, 32866.5, 40051.4];
        // Whether a point (z, y) is inside a triangle in the plane x = 30017
        let inside = |q: [f32; 2], t: [[f32; 2]; 3]| {
            let side = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]);
            let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
            s.iter().all(|&v| v >= 0.0) || s.iter().all(|&v| v <= 0.0)
        };
        let wall = vis.objects_of(121).iter().map(|&i| &map.geometries.objects[i]).any(|o| {
            o.object_datas.iter().flat_map(|od| &od.faces.face_indices).any(|&(a, b, c)| {
                let v = [a, b, c].map(|k| &o.vertices[k as usize]);
                v.iter().all(|v| (v.x - p[0]).abs() < 0.5) && inside([p[2], p[1]], v.map(|v| [v.z, v.y]))
            })
        });
        assert!(wall, "121 has a wall face there");
        let rooms: Vec<u32> = map.rooms.containing(p).into_iter().filter_map(|i| vis.number_of(i)).collect();
        assert!(rooms.contains(&120) && !rooms.contains(&119), "inside 120: {rooms:?}");
    }

    // The cut a room gets where the player stands in a doorway is limited to where it overlaps
    // the room beyond: rm11's courtyard (room 1) has real ground past the gatehouse
    // doorway's plane, away from room 100.
    #[test]
    fn a_doorway_cut_is_limited_to_the_other_rooms_footprint() {
        let path = std::path::Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let map = crate::map::read(path).expect("rm11 loads");
        let vis = Visibility::new(&map);
        let feet = [33243.0, 32677.0, 34205.0];
        let eye = [feet[0], feet[1] + 155.0, feet[2]];
        let rooms = vis.solid_rooms(&map, &[1], &[], &[feet, eye]);
        let r1 = rooms.iter().find(|r| r.room == 1).unwrap();
        let cut = r1.cut.iter().find(|c| c.within.is_some()).expect("room 1 is cut at the doorway");
        let w = cut.within.unwrap();
        // Room 100's own footprint: inside it, room 1 is cut; elsewhere it is not
        assert!(33113.0 >= w[0] && 33113.0 <= w[2] && 35000.0 >= w[1] && 35000.0 <= w[3]);
        assert!(!(31000.0 >= w[0] && 31000.0 <= w[2]), "ground well to the side is not cut");
    }

    // On rm11 the courtyard (room 1, a shell around the whole building, whose middle is far
    // past the doorway) meets room 100 at the opening p100_01 in the plane z = 34237. Walking
    // in from the courtyard the player is within reach of the opening, and room 100's floor
    // just past it must stay solid.
    #[test]
    fn the_floor_beyond_a_doorway_stays_solid_when_the_room_is_big() {
        let path = std::path::Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let map = crate::map::read(path).expect("rm11 loads");
        let vis = Visibility::new(&map);
        let feet = [33113.0, 32677.0, 34208.0];
        let eye = [feet[0], feet[1] + 155.0, feet[2]];
        let rooms = vis.solid_rooms(&map, &[1], &[], &[feet, eye]);
        let r100 = rooms.iter().find(|r| r.room == 100).expect("100 is next to 1");
        let counts = |p: [f32; 3]| r100.keep.iter().any(|k| k[0] * p[0] + k[1] * p[1] + k[2] * p[2] + k[3] >= 0.0);
        assert!(counts([33113.0, 32667.0, 34238.0]), "the floor just past the opening");
        assert!(counts([33113.0, 32667.0, 35000.0]), "and further in");
        assert!(!counts([33113.0, 32667.0, 34000.0]), "but not the courtyard side");
    }

    // On citystreet_large the stair up from room 3's hall is room 2, joined by the portal p03_02
    // in the plane x = 33317, room 2 on the low side. Walking off the bottom step the floor under
    // the player is room 3's before the player has crossed the plane, so drawing starts from room 3
    // with the camera on room 2's side; room 2 must still be the side the camera is on.
    // On rm11 the courtyard is rooms 5 and 6, joined by portal pt05_06 at x = 32637. Room 5's
    // ground reaches 1500 units past it into 6, so every point near it is in both rooms; the
    // middles of their volumes still say which side is which. Taken from the camera instead,
    // standing in 6 with the camera on 5's side (third person) cut 6's own walls away.
    #[test]
    fn a_courtyard_portal_knows_its_sides_where_both_rooms_reach_past_it() {
        let path = std::path::Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let map = crate::map::read(path).expect("rm11 loads");
        let vis = Visibility::new(&map);
        let i = map.portals.portals.iter().position(|p| p.name == "pt05_06").expect("the courtyard portal");
        let five = vis.side_point(i, 5).expect("room 5's side is known");
        let six = vis.side_point(i, 6).expect("room 6's side is known");
        assert!(five[0] < 32637.0 && six[0] > 32637.0, "5 at {five:?}, 6 at {six:?}");
    }

    #[test]
    fn a_portal_knows_which_side_is_which_room_wherever_the_camera_is() {
        let path = std::path::Path::new("data/map/m00/citystreet_large.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let map = crate::map::read(path).expect("citystreet_large loads");
        let vis = Visibility::new(&map);
        let side = |plane: [f32; 4], x: f32| plane[0] * x + plane[3] + plane[1] * 33000.0 + plane[2] * 35350.0;
        for x in [33300.0, 33313.4, 33330.0] {
            let feet = [x, 32905.8, 35326.3];
            let eye = [x, feet[1] + 165.0, feet[2]];
            // Only what is within a few hundred units is in view, so the rest cannot use up the plan
            let near = |p: [f32; 3]| if (p[0] - x).hypot(p[2] - feet[2]) < 400.0 { [0.0, 0.0, 0.0, 1.0] } else { [0.0, 0.0, 0.0, -1.0] };
            let plan = vis.plan(&map, 3, &[feet, eye], eye, &[], &near);
            let stair = plan.children.iter().find(|c| c.room == 2).unwrap_or_else(|| panic!("room 2 is beside 3: {:?}", plan.children.iter().map(|c| c.room).collect::<Vec<_>>()));
            let plane = stair.plane.expect("the portal has a plane");
            assert!(side(plane, 33200.0) > 0.0, "the stair is on the low side, camera at {x}");
            assert!(side(plane, 33400.0) < 0.0, "and the hall is not, camera at {x}");
            // The collision cut agrees
            let rooms = vis.solid_rooms(&map, &[3], &[], &[feet, eye]);
            let r2 = rooms.iter().find(|r| r.room == 2).expect("room 2 is next to 3");
            let counts = |p: [f32; 3]| r2.keep.iter().any(|k| k[0] * p[0] + k[1] * p[1] + k[2] * p[2] + k[3] >= 0.0);
            assert!(counts([33200.0, 33000.0, 35350.0]), "the stair is solid, camera at {x}");
            assert!(!counts([33400.0, 33000.0, 35350.0]), "the hall is not room 2's, camera at {x}");
        }
    }

    // On ep06 a line from room 304 goes through 305 into 220; with every portal shut by a door,
    // it gets nowhere
    #[test]
    fn a_line_does_not_go_through_a_shut_portal() {
        let path = std::path::Path::new("data/map/ep06/ep06.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let map = crate::map::read(path).expect("ep06 loads");
        let vis = Visibility::new(&map);
        let (a, b) = ([32560.334, 33277.0, 35527.0], [33671.305, 33475.996, 33841.363]);
        assert!(vis.rooms_along(&[304], &[220], a, b, &[]).is_some_and(|rooms| rooms.contains(&220)));
        let blocked = vec![true; map.portals.portals.len()];
        assert_eq!(vis.rooms_along(&[304], &[220], a, b, &blocked), None);
    }

    // A chain of rooms along +z, the camera at the origin in room 1 looking down +z with a 90
    // degree view (clip = (x, y, z, z)) in a 640 x 480 viewport. Portal 0 joins 1 and 2 at z = 10
    // (x, y within 2), portal 1 joins 2 and 3 at z = 20 (within 1); a room's side point is
    // 5 units to its side of the plane.
    fn chain() -> Visibility {
        // The corners go round as a level's do: their normal points into the portal's first room
        let door = |z: f32, h: f32| vec![[-h, -h, z], [-h, h, z], [h, h, z], [h, -h, z]];
        let corners = vec![door(10.0, 2.0), door(20.0, 1.0)];
        let sides = vec![
            [(1, Some([0.0, 0.0, 5.0])), (2, Some([0.0, 0.0, 15.0]))],
            [(2, Some([0.0, 0.0, 15.0])), (3, Some([0.0, 0.0, 25.0]))],
        ];
        let by_room = HashMap::from([(1, vec![0]), (2, vec![0, 1]), (3, vec![1])]);
        Visibility {
            by_room, outdoors: HashSet::new(), centers: HashMap::new(), numbers: Vec::new(), index: HashMap::new(),
            polygons: corners.clone(), corners, sides, footprints: HashMap::new(), objects: HashMap::new(),
            unowned: Vec::new(), object_rooms: Vec::new(), heights: HashMap::new(), volumes: Vec::new(), every: Vec::new(), kept: Default::default(),
        }
    }
    // The boxes only spare work: what they let through is what every volume of the level, asked
    // one by one (`Rooms`), answers, with a room turned on the slant too
    #[test]
    fn the_volumes_boxes_answer_as_every_volume_asked_does() {
        let mut map = crate::demo::map();
        let mut second = map.rooms.rooms[0].clone();
        second.section_name = "2".to_string();
        for b in second.sherman_levels.iter_mut().flat_map(|l| &mut l.tm_with_aabb) {
            let (s, c) = 0.6f32.sin_cos();
            (b.tm.x_axis.x, b.tm.x_axis.y, b.tm.x_axis.z) = (c, 0.0, s);
            (b.tm.z_axis.x, b.tm.z_axis.y, b.tm.z_axis.z) = (-s, 0.0, c);
            b.tm.position.x = 700.0;
            b.aabb = [-200.0, 0.0, -90.0, 200.0, 250.0, 90.0];
        }
        map.rooms.rooms.push(second);
        let vis = Visibility::new(&map);
        let numbers = |found: Vec<usize>| found.into_iter().filter_map(|i| map.rooms.rooms[i].section_name.parse::<u32>().ok()).collect::<Vec<_>>();
        let mut dice = 1u64;
        let mut roll = |span: f32| {
            dice = dice.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (dice >> 40) as f32 / (1u64 << 24) as f32 * span - span / 2.0
        };
        let (mut held, mut crossed) = (0, 0);
        for _ in 0..4000 {
            let a = [roll(2400.0), roll(800.0), roll(2400.0)];
            let b = [a[0] + roll(900.0), a[1] + roll(200.0), a[2] + roll(900.0)];
            assert_eq!(vis.containing(&map, a), map.rooms.containing(a), "{a:?}");
            assert_eq!(vis.well_inside(&map, a, 0.2, 100.0), map.rooms.well_inside(a, 0.2, 100.0), "{a:?}");
            assert_eq!(vis.crossing(&map, a, b), numbers(map.rooms.crossing(a, b)), "{a:?} {b:?}");
            held += vis.containing(&map, a).len();
            crossed += vis.crossing(&map, a, b).len();
        }
        assert!(held > 100 && crossed > 100, "{held} {crossed}: the lines met the rooms");
    }

    const VIEWPORT: [f32; 2] = [640.0, 480.0];

    #[test]
    fn the_walk_starts_in_one_room_whole_and_draws_it_last() {
        let vis = chain();
        let rooms = vis.walk(&[1], [0.0; 3], &view, VIEWPORT);
        assert_eq!(rooms.iter().map(|r| (r.room, r.depth)).collect::<Vec<_>>(), [(3, 2), (2, 1), (1, 0)], "deepest first, the start last");
        assert_eq!(rooms[2].rect, FULL, "the start room is never cut at its portals");
    }

    #[test]
    fn a_portals_box_is_grown_two_pixels_and_cut_to_the_one_in_front() {
        let vis = chain();
        let rooms = vis.walk(&[1], [0.0; 3], &view, VIEWPORT);
        // Portal 0 spans x, y within 2 / 10 = 0.2 of the half view; 2 pixels is 4 / 640 in NDC
        let (gx, gy) = (4.0 / 640.0, 4.0 / 480.0);
        let r2 = rooms.iter().find(|r| r.room == 2).unwrap().rect;
        for (got, want) in r2.iter().zip([-0.2 - gx, -0.2 - gy, 0.2 + gx, 0.2 + gy]) {
            assert!((got - want).abs() < 1e-4, "{r2:?}");
        }
        // Portal 1 is 1 / 20 = 0.05 wide, within room 2's box
        let r3 = rooms.iter().find(|r| r.room == 3).unwrap().rect;
        for (got, want) in r3.iter().zip([-0.05 - gx, -0.05 - gy, 0.05 + gx, 0.05 + gy]) {
            assert!((got - want).abs() < 1e-4, "{r3:?}");
        }
    }

    #[test]
    fn a_box_touching_the_one_in_front_still_counts() {
        assert_eq!(intersect_touching([0.0, 0.0, 1.0, 1.0], [1.0, 0.0, 2.0, 1.0]), Some([1.0, 0.0, 1.0, 1.0]));
        assert_eq!(intersect_touching([0.0, 0.0, 1.0, 1.0], [1.5, 0.0, 2.0, 1.0]), None);
    }

    #[test]
    fn the_walk_does_not_look_back_through_a_portal_from_the_far_side() {
        let vis = chain();
        // The eye on room 2's side of portal 0: from room 1 it is not looked through
        let rooms = vis.walk(&[1], [0.0, 0.0, 12.0], &|p: [f32; 3]| [p[0], p[1], p[2] - 12.0, p[2] - 12.0], VIEWPORT);
        assert_eq!(rooms.iter().map(|r| r.room).collect::<Vec<_>>(), [1]);
        // On the plane (within 0.01) it passes
        let rooms = vis.walk(&[1], [0.0, 0.0, 9.995], &|p: [f32; 3]| [p[0], p[1], p[2] - 9.995, p[2] - 9.995], VIEWPORT);
        assert!(rooms.iter().any(|r| r.room == 2));
    }

    #[test]
    fn a_portal_behind_the_eye_or_off_to_the_side_is_not_walked() {
        let vis = chain();
        let rooms = vis.walk(&[1], [0.0; 3], &|p: [f32; 3]| [p[0], p[1], -p[2], -p[2]], VIEWPORT);
        assert_eq!(rooms.len(), 1, "looking the other way");
        let rooms = vis.walk(&[1], [0.0; 3], &|p: [f32; 3]| [p[2], p[1], -p[0], -p[0]], VIEWPORT);
        assert_eq!(rooms.len(), 1, "looking along x");
    }

    #[test]
    fn from_the_patch_of_the_outdoors_inside_ep03s_hut_the_hut_is_seen_through_the_doorway_ahead() {
        // The owner's mark: the hut (100) stands round a patch of the outdoors (109), a doorway on each side of it; the view
        // from the patch, along +x, showed the hut in a strip at its edge only
        let path = std::path::Path::new("data/map/ep03/ep03.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let vis = Visibility::new(&crate::map::read(path).expect("ep03 loads"));
        let eye = [30661.9f32, 32917.0, 31929.1];
        // Twice as wide as it is high, looking along +x: the doorway ahead reaches past all four edges
        let along_x = |p: [f32; 3]| [(p[2] - eye[2]) / 2.0, p[1] - eye[1], p[0] - eye[0], p[0] - eye[0]];
        let rooms = vis.walk(&[109], eye, &along_x, VIEWPORT);
        let hut = rooms.iter().find(|r| r.room == 100).expect("the hut is seen").rect;
        assert!(hut[0] <= -0.99 && hut[1] <= -0.99 && hut[2] >= 0.99 && hut[3] >= 0.99, "{hut:?}");
    }

    #[test]
    fn a_portal_that_reaches_the_eye_shows_the_whole_viewport() {
        // A doorway in the plane x = 0 that the eye is in, from z = -5 to 5
        let mut vis = chain();
        vis.corners[0] = vec![[0.0, -2.0, -5.0], [0.0, 2.0, -5.0], [0.0, 2.0, 5.0], [0.0, -2.0, 5.0]];
        let rooms = vis.walk(&[1], [0.0; 3], &view, VIEWPORT);
        assert_eq!(rooms.iter().find(|r| r.room == 2).unwrap().rect, FULL);
    }

    #[test]
    fn a_room_reached_twice_is_drawn_in_the_box_of_both_with_its_first_depth() {
        // A second doorway into room 2, off to the left
        let mut vis = chain();
        vis.corners.push(vec![[-8.0, -2.0, 10.0], [-8.0, 2.0, 10.0], [-6.0, 2.0, 10.0], [-6.0, -2.0, 10.0]]);
        vis.sides.push([(1, Some([-7.0, 0.0, 5.0])), (2, Some([-7.0, 0.0, 15.0]))]);
        vis.by_room.get_mut(&1).unwrap().push(2);
        vis.by_room.get_mut(&2).unwrap().push(2);
        let rooms = vis.walk(&[1], [0.0; 3], &view, VIEWPORT);
        assert_eq!(rooms.iter().filter(|r| r.room == 2).count(), 1);
        let r2 = rooms.iter().find(|r| r.room == 2).unwrap();
        assert_eq!(r2.depth, 1);
        assert!(r2.rect[0] < -0.5 && r2.rect[2] > 0.19, "both boxes: {:?}", r2.rect);
    }

    #[test]
    fn the_view_starts_in_the_room_the_line_to_the_camera_reaches() {
        let vis = chain();
        let head = [0.0, 0.0, 0.0];
        assert_eq!(vis.room_reached(1, head, [0.0, 0.0, 8.0]), 1, "a camera still in the room");
        assert_eq!(vis.room_reached(1, head, [0.0, 0.0, 12.0]), 2, "through the doorway");
        assert_eq!(vis.room_reached(1, head, [0.0, 0.0, 22.0]), 3, "through both");
        assert_eq!(vis.room_reached(1, head, [9.0, 0.0, 12.0]), 1, "a line that misses the opening stays");
    }

    #[test]
    fn room_at_eye_returns_one_room_across_first_crossed_doorway_or_own_room() {
        let vis = chain();
        let body = [0.0, 0.0, 8.0];
        // Eye still on room 1's side of the doorway: stays in room 1
        assert_eq!(vis.room_at_eye(1, body, [0.0, 0.0, 9.5]), 1);
        // Line from body to eye crosses room 1's doorway into room 2: single room 2
        assert_eq!(vis.room_at_eye(1, body, [0.0, 0.0, 11.0]), 2);
        // Line misses the doorway opening (x = 9 outside -2..2): stays in room 1
        assert_eq!(vis.room_at_eye(1, body, [9.0, 0.0, 12.0]), 1);
        // Even if eye goes past room 2's portal into room 3, only room 1's own doorways are tested (one hop)
        assert_eq!(vis.room_at_eye(1, body, [0.0, 0.0, 25.0]), 2);
    }

    #[test]
    fn rectangles_combine() {
        assert_eq!(intersect([0.0, 0.0, 1.0, 1.0], [0.5, 0.5, 2.0, 2.0]), Some([0.5, 0.5, 1.0, 1.0]));
        assert_eq!(intersect([0.0, 0.0, 1.0, 1.0], [2.0, 2.0, 3.0, 3.0]), None);
    }
}

#[cfg(test)]
mod far_from_origin {
    use super::*;

    // A frame of a walk on BT09's roof, far out on the map: the camera's own matrices (column
    // major) and the doorway 28 units ahead that fills the view. The view's planes must hold there
    // as they do at the origin, so the doorway is seen and the room past it drawn.
    #[test]
    fn a_doorway_just_ahead_is_seen_far_from_the_origin() {
        let mv = [0.112960316f32, 0.013919401, 0.993502, 0.0, 0.0, 0.9999019, -0.014009066, 0.0, 0.9935995, -0.0015824685, -0.11294924, -0.0, -37778.137, -34313.85, -28444.686, 1.0];
        let pr = [0.75f32, 0.0, 0.0, 0.0, 0.0, 1.3333334, 0.0, 0.0, 0.0, 0.0, -1.0000206, -1.0, 0.0, 0.0, -8.000083, 0.0];
        let mul = |m: &[f32; 16], v: [f32; 4]| -> [f32; 4] { std::array::from_fn(|r| m[r] * v[0] + m[4 + r] * v[1] + m[8 + r] * v[2] + m[12 + r] * v[3]) };
        let clip = |p: [f32; 3]| mul(&pr, mul(&mv, [p[0], p[1], p[2], 1.0]));
        let eye = [33004.91f32, 33912.0, 34269.23];
        let door = [[32977.0f32, 34027.0, 34317.0], [32977.0, 34027.0, 34217.0], [32977.0, 33827.0, 34217.0], [32977.0, 33827.0, 34317.0]];
        let planes = frustum_planes(&clip, eye);
        assert!(portal_rect(&door, &planes, &clip, [1280.0, 720.0]).is_some(), "the doorway ahead was lost: {planes:?}");
    }
}
