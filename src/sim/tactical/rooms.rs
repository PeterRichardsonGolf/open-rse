//! The level's doorways seen from each side, and its rooms: for every doorway, an edge into
//! each of the two rooms it joins, with the frame, the leaf's hinge and swing, and how far the
//! walls go beside and ahead of a body just inside; for every room, its polygons of the mesh, its
//! floor area and its edges. All of it comes from the level's own portals, doors and walls as
//! loaded, and the mesh built from its walk grid.

use std::collections::BTreeMap;

use super::mesh::NavMesh;
use crate::sim::nav::CELL;
use super::doorway::{Doorway, Side, leaf_doorway, portal_doorway, swings_toward};
use crate::sim::Sim;

type V3 = [f32; 3];

/// ours: how far into the room the inner door point is, about a body's width past the frame
pub const INNER: f32 = 60.0;
/// ours: the longest wall trace, longer than any room a team clears from one doorway
pub const TRACE: f32 = 2000.0;
/// ours: a wall this near the inner door point along the doorway is a wall beside the door,
/// leaving no room for a body to stand on that side
pub const WALL_BESIDE: f32 = 150.0;
/// ours: a room no trace of which reaches this far is a closet
pub const SHORT: f32 = 300.0;
/// ours: a room with this much floor (40 square metres) is open ground, watched in arcs rather
/// than taken from its doorways
pub const OPEN_AREA: f32 = 400_000.0;
/// ours: an opening in reach weighs as much as this many times four cells of floor, since a
/// threat comes through it from all the ground beyond
pub const OPENING_WEIGHT: f32 = 4.0;
/// ours: the traces run at a standing chest, this share of a standing body's height
pub const CHEST: f32 = 0.65;

/// How far the walls are from the inner door point: along the doorway each way, and into the room
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Traces {
    pub minus: f32,
    pub plus: f32,
    /// Read by `feed` only for `Short`: a door onto a hall running across it (long sides, a
    /// short `deep`) is `CentreFed`, so a reader that cares tells it apart by this
    pub deep: f32,
}

/// What a doorway gives onto
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    /// Room on both sides of the door; also a hall running across the door (see `Traces::deep`)
    CentreFed,
    /// A wall beside the door on one side; the room runs on, out of sight, to the other
    CornerFed { hidden: Side },
    /// Walls beside the door on both sides
    Corridor,
    /// A small room: nothing goes far
    Short,
}

/// A doorway seen from one side: going through it into `room`
#[derive(Clone, Debug, PartialEq)]
pub struct DoorEdge {
    /// The level's portal in the doorway, none for a door that stands in no portal
    pub portal: Option<usize>,
    /// The doors in it
    pub doors: Vec<usize>,
    /// The room it leads into
    pub room: u32,
    /// The doorway, its normal out of `room`, toward the side a team stacks on
    pub frame: Doorway,
    /// The side of the doorway the leaf turns about: none for a sliding leaf, no door, or leaves
    /// hung on both sides
    pub hinge: Option<Side>,
    /// Whether a leaf swings out to the team's side
    pub swings_toward: bool,
    pub traces: Traces,
    pub feed: Feed,
    /// The two near corners inside: on the minus side, then the plus side
    pub corners: [V3; 2],
}

/// A room of the level as the mesh covers it
#[derive(Clone, Debug, PartialEq)]
pub struct RoomRecord {
    pub room: u32,
    /// Its polygons of the mesh
    pub polys: Vec<u32>,
    /// Its floor's area, from its polygons' cells
    pub area: f32,
    /// The door edges that lead into it
    pub edges: Vec<u32>,
    /// Open ground: no doorway into it, or a large floor
    pub open: bool,
}

pub struct Rooms {
    pub edges: Vec<DoorEdge>,
    /// By room number
    pub rooms: Vec<RoomRecord>,
}

impl Rooms {
    /// The door edges and room records of the level `sim` holds, over its mesh `mesh`: the
    /// doorways the squad's room orders know (`team::portal_doorway`, and a door standing in no
    /// portal by its leaf), in the order of the level's portals, then its doors
    pub fn build(sim: &Sim, mesh: &NavMesh) -> Rooms {
        let edges = door_edges(sim);
        let mut by_room: BTreeMap<u32, RoomRecord> = BTreeMap::new();
        let record = |room: u32| RoomRecord { room, polys: Vec::new(), area: 0.0, edges: Vec::new(), open: false };
        for (k, p) in mesh.polys.iter().enumerate() {
            let r = by_room.entry(p.room).or_insert_with(|| record(p.room));
            r.polys.push(k as u32);
            r.area += p.cells.len() as f32 * CELL * CELL;
        }
        for (k, e) in edges.iter().enumerate() {
            by_room.entry(e.room).or_insert_with(|| record(e.room)).edges.push(k as u32);
        }
        let rooms = by_room.into_values().map(|mut r| {
            r.open = r.edges.is_empty() || r.area >= OPEN_AREA;
            r
        }).collect();
        Rooms { edges, rooms }
    }

    /// The record of room `room`
    pub fn room(&self, room: u32) -> Option<&RoomRecord> {
        self.rooms.binary_search_by_key(&room, |r| r.room).ok().map(|k| &self.rooms[k])
    }

    /// FNV-1a over the edges and the records in order
    pub fn fingerprint(&self) -> u64 {
        let mut out: Vec<u8> = Vec::new();
        let mut put = |b: &[u8]| out.extend_from_slice(b);
        let side = |s: Option<Side>| match s {
            None => 0u8,
            Some(Side::Minus) => 1,
            Some(Side::Plus) => 2,
        };
        for e in &self.edges {
            put(&e.portal.map_or(u64::MAX, |p| p as u64).to_le_bytes());
            put(&(e.doors.len() as u32).to_le_bytes());
            for &d in &e.doors {
                put(&(d as u64).to_le_bytes());
            }
            put(&e.room.to_le_bytes());
            let feed = match e.feed {
                Feed::CentreFed => 0u8,
                Feed::CornerFed { hidden } => 1 + side(Some(hidden)),
                Feed::Corridor => 4,
                Feed::Short => 5,
            };
            put(&[side(e.hinge), e.swings_toward as u8, feed]);
            let f = &e.frame;
            let floats = f.centre.iter().chain(&f.along).chain(&f.normal).chain([&f.width, &e.traces.minus, &e.traces.plus, &e.traces.deep])
                .chain(e.corners.iter().flatten());
            for v in floats {
                put(&v.to_bits().to_le_bytes());
            }
        }
        for r in &self.rooms {
            put(&r.room.to_le_bytes());
            put(&(r.polys.len() as u32).to_le_bytes());
            for &p in &r.polys {
                put(&p.to_le_bytes());
            }
            put(&r.area.to_bits().to_le_bytes());
            put(&(r.edges.len() as u32).to_le_bytes());
            for &k in &r.edges {
                put(&k.to_le_bytes());
            }
            put(&[r.open as u8]);
        }
        crate::buildid::fnv(&[&out])
    }
}

/// The door edges of the level `sim` holds, in the order of its portals, then its doors: they
/// need no mesh
pub fn door_edges(sim: &Sim) -> Vec<DoorEdge> {
    let mut edges = Vec::new();
    for portal in 0..sim.level.portals().len() {
        let Some(frame) = portal_doorway(sim, portal) else { continue };
        let p = &sim.level.portals()[portal];
        let (a, b) = (p.room, p.opposite_room);
        // Which way room `a` lies from the doorway; a portal whose sides are not known is left out
        let Some(side) = room_side(sim, portal, &frame, a, b) else { continue };
        let doors: Vec<usize> = (0..sim.doors.len()).filter(|&i| sim.doors[i].portal == Some(portal)).collect();
        for (room, sign) in [(a, -side), (b, side)] {
            let frame = Doorway { normal: scale(frame.normal, sign), ..frame };
            edges.push(edge(sim, Some(portal), doors.clone(), room, frame, &[a, b]));
        }
    }
    for i in 0..sim.doors.len() {
        if sim.doors[i].portal.is_some() {
            continue;
        }
        // A door standing in no portal is within one room: an edge for each side of its leaf
        let (Some(frame), Some(&room)) = (leaf_doorway(sim, i), sim.doors[i].rooms.first()) else { continue };
        for sign in [1.0, -1.0] {
            let frame = Doorway { normal: scale(frame.normal, sign), ..frame };
            edges.push(edge(sim, None, vec![i], room, frame, &[room]));
        }
    }
    edges
}

fn scale(v: V3, k: f32) -> V3 {
    [v[0] * k, v[1] * k, v[2] * k]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// 1.0 when room `a` lies on the side of the doorway its normal points to, -1.0 on the other: from
/// the point the level's portal gives inside either room's side, else from the rooms' middles when
/// they lie either side of it; none when neither says
fn room_side(sim: &Sim, portal: usize, frame: &Doorway, a: u32, b: u32) -> Option<f32> {
    let side = |p: V3| {
        let v = (p[0] - frame.centre[0]) * frame.normal[0] + (p[2] - frame.centre[2]) * frame.normal[2];
        (v.abs() > 1e-3).then(|| v.signum())
    };
    let vis = &sim.visibility;
    vis.side_point(portal, a).and_then(side)
        .or_else(|| vis.side_point(portal, b).and_then(side).map(|s| -s))
        .or_else(|| match (vis.center(a).and_then(side), vis.center(b).and_then(side)) {
            (Some(x), Some(y)) if x != y => Some(x),
            _ => None,
        })
}

/// The edge through `frame` (its normal out of `room`) into `room`, with the doors in it and
/// `rooms` the rooms the doorway joins
fn edge(sim: &Sim, portal: Option<usize>, doors: Vec<usize>, room: u32, frame: Doorway, rooms: &[u32]) -> DoorEdge {
    let params = sim.world.params();
    // Each swinging leaf turns about the line through its own origin, at its edge across the doorway
    let hinges: Vec<Side> = doors.iter().map(|&i| &sim.doors[i]).filter(|d| matches!(d.motion, crate::door::Motion::Swing { .. })).map(|d| {
        let mut edge = d.center_local;
        edge[d.run_axis()] = 0.0;
        if frame.across(d.place(edge, 0.0)) < 0.0 { Side::Minus } else { Side::Plus }
    }).collect();
    let hinge = hinges.first().copied().filter(|h| hinges.iter().all(|s| s == h));
    let swings = doors.iter().any(|&i| swings_toward(sim, i, &frame));
    let inner = frame.inside(INNER);
    let start = [inner[0], frame.centre[1] + CHEST * params.body_height(false), inner[2]];
    let mut seen: Vec<u32> = rooms.to_vec();
    seen.extend(sim.view_rooms(start, None).0);
    seen.sort_unstable();
    seen.dedup();
    let trace = |dir: V3| sim.world.cover_hit_in(start, dir, TRACE, &seen).map_or(TRACE, |h| h.dist.min(TRACE));
    let traces = Traces { minus: trace(scale(frame.along, -1.0)), plus: trace(frame.along), deep: trace(scale(frame.normal, -1.0)) };
    DoorEdge { portal, doors, room, frame, hinge, swings_toward: swings, traces, feed: feed(&traces), corners: corners(&frame, &traces, params.radius) }
}

/// What a doorway gives onto, from its traces: `Short` when none reaches `SHORT`, else
/// `Corridor` with a wall beside the door on both sides, `CornerFed` on one (the room hidden on
/// the other), `CentreFed` on neither
pub fn feed(t: &Traces) -> Feed {
    if t.minus.max(t.plus).max(t.deep) < SHORT {
        return Feed::Short;
    }
    match (t.minus < WALL_BESIDE, t.plus < WALL_BESIDE) {
        (true, true) => Feed::Corridor,
        (true, false) => Feed::CornerFed { hidden: Side::Plus },
        (false, true) => Feed::CornerFed { hidden: Side::Minus },
        (false, false) => Feed::CentreFed,
    }
}

/// The two near corners inside a doorway: from the inner door point, along the doorway each way
/// to a body's `radius` short of the wall
pub fn corners(frame: &Doorway, t: &Traces, radius: f32) -> [V3; 2] {
    let inner = frame.inside(INNER);
    [add(inner, scale(frame.along, -(t.minus - radius))), add(inner, scale(frame.along, t.plus - radius))]
}

/// The bin of the bearing from `from` to `to`: 22.5 degrees each, the first centred on yaw 0
/// (+z), yaw turning toward -x as a view's does
fn bearing_bin(from: V3, to: V3) -> usize {
    let yaw = (from[0] - to[0]).atan2(to[2] - from[2]).to_degrees().rem_euclid(360.0);
    ((yaw + 11.25) / 22.5) as usize % 16
}

/// How much there is to watch from `from` in each of 16 bearings (22.5 degrees each, the first
/// centred on yaw 0, +z, yaw turning toward -x): the floor of `group`'s cells within `reach`, and
/// `OPENING_WEIGHT` times four cells for each doorway whose middle is within it. Geometry only:
/// no sight lines.
pub fn watch_weights(mesh: &NavMesh, rooms: &Rooms, from: V3, group: u32, reach: f32) -> [f32; 16] {
    let mut out = [0.0f32; 16];
    let near = |p: V3| {
        let d = [p[0] - from[0], p[1] - from[1], p[2] - from[2]];
        let flat = (d[0] * d[0] + d[2] * d[2]).sqrt();
        // The cell underfoot has no bearing
        flat >= 1.0 && (flat * flat + d[1] * d[1]).sqrt() <= reach
    };
    for (k, p) in mesh.polys.iter().enumerate() {
        if p.group != group {
            continue;
        }
        let w = p.max.0 - p.min.0 + 1;
        for n in 0..p.cells.len() as i32 {
            let (x, z) = ((p.min.0 + n % w) as f32 * CELL + CELL / 2.0, (p.min.1 + n / w) as f32 * CELL + CELL / 2.0);
            let at = [x, mesh.height_at(k as u32, x, z), z];
            if near(at) {
                out[bearing_bin(from, at)] += CELL * CELL;
            }
        }
    }
    // A doorway's two edges share its middle: each opening counts once
    let mut openings: Vec<V3> = rooms.edges.iter().map(|e| e.frame.centre).collect();
    openings.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
    openings.dedup();
    for c in openings {
        if near(c) {
            out[bearing_bin(from, c)] += OPENING_WEIGHT * 4.0 * CELL * CELL;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::nav::Grid;

    fn traces(minus: f32, plus: f32, deep: f32) -> Traces {
        Traces { minus, plus, deep }
    }

    #[test]
    fn feed_reads_the_three_traces() {
        assert_eq!(feed(&traces(500.0, 500.0, 800.0)), Feed::CentreFed);
        assert_eq!(feed(&traces(100.0, 600.0, 800.0)), Feed::CornerFed { hidden: Side::Plus });
        assert_eq!(feed(&traces(600.0, 100.0, 800.0)), Feed::CornerFed { hidden: Side::Minus });
        assert_eq!(feed(&traces(100.0, 120.0, 900.0)), Feed::Corridor);
        assert_eq!(feed(&traces(200.0, 250.0, 280.0)), Feed::Short);
    }

    #[test]
    fn the_corners_sit_a_body_off_the_side_walls() {
        let frame = Doorway::new([0.0; 3], [1.0, 0.0, 0.0], 90.0).unwrap();
        let c = corners(&frame, &traces(300.0, 500.0, 800.0), 30.0);
        assert!((frame.across(c[0]) + 270.0).abs() < 0.01, "{c:?}");
        assert!((frame.across(c[1]) - 470.0).abs() < 0.01, "{c:?}");
        for p in c {
            assert!((frame.depth(p) - INNER).abs() < 0.01, "{c:?}");
            assert!((p[0] - frame.across(p)).abs() < 0.01, "along +x: {c:?}");
        }
    }

    /// The demo room's sim, its grid from the middle of the room, and the mesh
    fn demo() -> (Sim, Grid, NavMesh) {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let from = [0.0; 3];
        let grid = Grid::new(&sim.world, &sim.level, &sim.visibility, &[(from, sim.world.floor_rooms(from))]);
        let mesh = NavMesh::build(&grid);
        (sim, grid, mesh)
    }

    /// The grid place nearest `at` across the floor, first by index on a tie
    fn nearest(grid: &Grid, at: V3) -> (u32, V3) {
        let d = |p: V3| (p[0] - at[0]).powi(2) + (p[2] - at[2]).powi(2);
        grid.points().map(|(i, p, _)| (i, p)).min_by(|a, b| d(a.1).total_cmp(&d(b.1)).then(a.0.cmp(&b.0))).unwrap()
    }

    #[test]
    fn watch_weights_in_the_middle_of_the_demo_room_are_even() {
        let (sim, grid, mesh) = demo();
        let rooms = Rooms::build(&sim, &mesh);
        let (place, from) = nearest(&grid, [0.0; 3]);
        let group = mesh.polys[mesh.poly_of(place).unwrap() as usize].group;
        let w = watch_weights(&mesh, &rooms, from, group, 400.0);
        let mean = w.iter().sum::<f32>() / 16.0;
        assert!(mean > 0.0, "{w:?}");
        for (k, v) in w.iter().enumerate() {
            assert!((v - mean).abs() <= 0.25 * mean, "bin {k}: {w:?}");
        }
    }

    #[test]
    fn watch_weights_at_a_wall_are_zero_toward_it() {
        let (sim, grid, mesh) = demo();
        let rooms = Rooms::build(&sim, &mesh);
        // The places' centres are half a cell off the grid lines, so two rows are as near
        // (0, 0, -440): the one against the wall is meant
        let wall = -crate::demo::DEPTH / 2.0;
        let last = grid.points().map(|(_, p, _)| p[2]).fold(f32::INFINITY, f32::min);
        assert!(last - wall <= 60.0, "the last row is {} inside the wall", last - wall);
        let (place, from) = nearest(&grid, [0.0, 0.0, last]);
        let group = mesh.polys[mesh.poly_of(place).unwrap() as usize].group;
        let w = watch_weights(&mesh, &rooms, from, group, 400.0);
        assert!(w.iter().sum::<f32>() > 0.0, "{w:?}");
        for (k, v) in w.iter().enumerate().take(11).skip(6) {
            assert_eq!(*v, 0.0, "bin {k}, toward the wall: {w:?}");
        }
    }

    #[test]
    fn the_demo_room_is_one_open_room_with_no_edges() {
        let (sim, _, mesh) = demo();
        let rooms = Rooms::build(&sim, &mesh);
        assert!(rooms.edges.is_empty(), "{:?}", rooms.edges);
        assert_eq!(rooms.rooms.len(), 1);
        let r = &rooms.rooms[0];
        assert!(r.open && r.edges.is_empty());
        assert_eq!(r.polys, (0..mesh.polys.len() as u32).collect::<Vec<_>>());
        let cells: usize = mesh.polys.iter().map(|p| p.cells.len()).sum();
        assert_eq!(r.area, cells as f32 * CELL * CELL);
        assert_eq!(rooms.room(r.room), Some(r));
        assert_eq!(Rooms::build(&sim, &mesh).fingerprint(), rooms.fingerprint());
    }

    /// The level `name`'s sim, and the squad's mesh grown from its mission spawns and `seed`;
    /// none without the level's data
    fn level(dir: &str, file: &str, seed: Option<V3>) -> Option<(Sim, NavMesh)> {
        let path = format!("data/map/{dir}/{file}.map");
        if !std::path::Path::new(&path).exists() {
            eprintln!("SKIPPED: no {path}");
            return None;
        }
        let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        let grid = crate::net::tactics::Navigation::for_squad(&sim, &path, seed).grid;
        let mesh = NavMesh::build(&grid);
        Some((sim, mesh))
    }

    fn flat_to_segment(p: V3, a: V3, b: V3) -> f32 {
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let t = (((p[0] - a[0]) * dx + (p[2] - a[2]) * dz) / (dx * dx + dz * dz).max(1e-6)).clamp(0.0, 1.0);
        ((a[0] + dx * t - p[0]).powi(2) + (a[2] + dz * t - p[2]).powi(2)).sqrt()
    }

    // The door the stack scene on rm05 taps from 32307,32067,27322, looking along +z
    const STACK_FEET: V3 = [32307.0, 32067.0, 27322.0];
    const STACK_LOOK: V3 = [32307.0, 32180.0, 28200.0];

    #[test]
    fn a_doorway_has_an_edge_for_each_side() {
        let Some((sim, mesh)) = level("rm05", "rm05", Some(STACK_FEET)) else { return };
        let rooms = Rooms::build(&sim, &mesh);
        let (first, gap) = rooms.edges.iter().enumerate()
            .filter(|(_, e)| (e.frame.centre[1] - STACK_FEET[1]).abs() < 150.0)
            .map(|(k, e)| (k, flat_to_segment(e.frame.centre, STACK_FEET, STACK_LOOK)))
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0))).expect("edges");
        assert!(gap < 150.0, "no doorway on the stack scene's line: nearest {gap}");
        let e = &rooms.edges[first];
        let pair: Vec<usize> = (0..rooms.edges.len()).filter(|&k| rooms.edges[k].portal == e.portal && rooms.edges[k].doors == e.doors).collect();
        println!("rm05 stack door: {:?}", pair.iter().map(|&k| &rooms.edges[k]).collect::<Vec<_>>());
        assert_eq!(pair.len(), 2, "{pair:?}");
        let (a, b) = (&rooms.edges[pair[0]], &rooms.edges[pair[1]]);
        assert!(!a.doors.is_empty(), "the stack door has its door");
        let n = a.frame.normal[0] * b.frame.normal[0] + a.frame.normal[2] * b.frame.normal[2];
        assert!((n + 1.0).abs() < 1e-3, "the normals are opposite: {:?} {:?}", a.frame.normal, b.frame.normal);
        assert_eq!(a.frame.centre, b.frame.centre);
        for &k in &pair {
            let r = rooms.room(rooms.edges[k].room).expect("its room's record");
            assert!(r.edges.contains(&(k as u32)), "room {} lists edge {k}: {r:?}", r.room);
        }
        // The edge whose normal points back to the team leads into the room beyond the door (13),
        // not the one the team stands in; the other leads into the team's room
        let toward = |e: &DoorEdge| e.frame.normal[0] * (STACK_FEET[0] - e.frame.centre[0]) + e.frame.normal[2] * (STACK_FEET[2] - e.frame.centre[2]);
        let (ahead, behind) = if toward(a) > 0.0 { (a, b) } else { (b, a) };
        assert!(toward(behind) < 0.0);
        let standing = sim.standing_rooms(STACK_FEET, None).0;
        assert_eq!(ahead.room, 13, "{ahead:?}");
        assert!(!standing.contains(&ahead.room), "the team stands in {standing:?}: {ahead:?}");
        assert!(standing.contains(&behind.room), "the team stands in {standing:?}: {behind:?}");
        for e in [ahead, behind] {
            assert!(rooms.room(e.room).is_some_and(|r| !r.polys.is_empty()), "room {} has polygons", e.room);
        }
    }

    /// Places for the columns `x` by `z` on a floor at height 0 in room 1, joined to the ones beside them
    fn floor_grid(x: std::ops::Range<i32>, z: std::ops::Range<i32>) -> Grid {
        let columns: Vec<(i32, i32)> = z.flat_map(|cz| x.clone().map(move |cx| (cx, cz))).collect();
        let places: Vec<(V3, u32)> = columns.iter().map(|&(cx, cz)| ([(cx as f32 + 0.5) * CELL, 0.0, (cz as f32 + 0.5) * CELL], 1)).collect();
        let mut links = Vec::new();
        for (a, &(x, z)) in columns.iter().enumerate() {
            for (b, &(u, v)) in columns.iter().enumerate() {
                if (x - u).abs() + (z - v).abs() == 1 {
                    links.push((a as u32, b as u32, None));
                }
            }
        }
        Grid::from_parts(&places, &links)
    }

    /// The two edges of a doorway at `centre` across x, into rooms 1 and 2
    fn doorway_edges(centre: V3) -> Vec<DoorEdge> {
        let frame = Doorway::new(centre, [1.0, 0.0, 0.0], 90.0).unwrap();
        let t = traces(500.0, 500.0, 800.0);
        [(1, 1.0), (2, -1.0)].map(|(room, sign)| {
            let frame = Doorway { normal: scale(frame.normal, sign), ..frame };
            DoorEdge { portal: Some(0), doors: Vec::new(), room, frame, hinge: None, swings_toward: false, traces: t, feed: feed(&t), corners: corners(&frame, &t, 30.0) }
        }).into()
    }

    #[test]
    fn watch_weights_count_each_opening_in_reach_once_in_its_bearing() {
        let grid = floor_grid(0..12, 0..12);
        let mesh = NavMesh::build(&grid);
        let (place, from) = nearest(&grid, [220.0, 0.0, 220.0]);
        let group = mesh.polys[mesh.poly_of(place).unwrap() as usize].group;
        let bare = Rooms { edges: Vec::new(), rooms: Vec::new() };
        let without = watch_weights(&mesh, &bare, from, group, 300.0);
        // One doorway ahead (+z, bin 0), one to the side (-x, yaw 90, bin 4), one out of reach
        let mut edges = doorway_edges([from[0], 0.0, from[2] + 200.0]);
        edges.extend(doorway_edges([from[0] - 150.0, 0.0, from[2]]));
        edges.extend(doorway_edges([from[0], 0.0, from[2] - 900.0]));
        let with = watch_weights(&mesh, &Rooms { edges, rooms: Vec::new() }, from, group, 300.0);
        let opening = OPENING_WEIGHT * 4.0 * CELL * CELL;
        for k in 0..16 {
            let want = if k == 0 || k == 4 { opening } else { 0.0 };
            assert!((with[k] - without[k] - want).abs() < 0.01, "bin {k}: {with:?} against {without:?}");
        }
    }

    #[test]
    fn the_hinge_is_on_the_side_the_leaf_turns_about() {
        let Some((sim, mesh)) = level("rm05", "rm05", Some(STACK_FEET)) else { return };
        let rooms = Rooms::build(&sim, &mesh);
        let mut checked = 0;
        for e in &rooms.edges {
            let swinging: Vec<usize> = e.doors.iter().copied().filter(|&i| matches!(sim.doors[i].motion, crate::door::Motion::Swing { .. })).collect();
            if swinging.is_empty() {
                assert_eq!(e.hinge, None, "{e:?}");
                continue;
            }
            // The leaf turns about the line through its own origin
            let sides: Vec<Side> = swinging.iter().map(|&i| if e.frame.across(sim.doors[i].origin) < 0.0 { Side::Minus } else { Side::Plus }).collect();
            if sides.iter().all(|s| *s == sides[0]) {
                assert_eq!(e.hinge, Some(sides[0]), "{e:?}");
                checked += 1;
            } else {
                assert_eq!(e.hinge, None, "leaves hung on both sides: {e:?}");
            }
        }
        assert!(checked > 0, "no swinging door on rm05");
    }

    #[test]
    fn cover_rays_pass_door_leaves_and_glass() {
        let Some((sim, _)) = level("rm06", "rm06", None) else { return };
        // rm06's low window, 15_glass02
        let (from, to) = ([33220.0, 32767.0, 31460.0], [33220.0, 32767.0, 31620.0]);
        let mut rooms = sim.standing_rooms(from, None).0;
        rooms.extend(sim.standing_rooms(to, None).0);
        let (eye, aim) = ([from[0], from[1] + 150.0, from[2]], [to[0], to[1] + 120.0, to[2]]);
        let d = [aim[0] - eye[0], aim[1] - eye[1], aim[2] - eye[2]];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let dir = d.map(|v| v / l);
        assert!(sim.world.bullet_hit_in(eye, dir, l, &rooms).is_some(), "the pane stops a bullet");
        assert!(sim.world.cover_hit_in(eye, dir, l, &rooms).is_none(), "{:?}", sim.world.cover_hit_in(eye, dir, l, &rooms));
        // A shut door's leaf, struck square from 60 off its face
        let leaf = sim.world.doors().enumerate().find_map(|(i, door)| {
            let (c, n) = (door.center(0.0), door.normal());
            let eye = [c[0] - n[0] * 60.0, c[1], c[2] - n[2] * 60.0];
            let hit = sim.world.bullet_hit_in(eye, n, 120.0, &door.rooms)?;
            (hit.door == Some(i)).then_some((i, eye, n, hit.dist))
        });
        let (i, eye, n, dist) = leaf.expect("a shut door on rm06");
        let rooms = &sim.doors[i].rooms;
        let cover = sim.world.cover_hit_in(eye, n, 120.0, rooms);
        assert!(cover.is_none_or(|h| h.door.is_none() && h.dist > dist + 1.0), "door {i}: {cover:?}");
    }

    /// For each level: how many door edges of each kind, and the rooms
    #[test]
    fn door_edges_by_class() {
        for (dir, file) in [("BT02", "bt02"), ("rm05", "rm05"), ("cl11", "cl11")] {
            let Some((sim, mesh)) = level(dir, file, None) else { continue };
            let began = std::time::Instant::now();
            let rooms = Rooms::build(&sim, &mesh);
            let ms = began.elapsed().as_secs_f64() * 1000.0;
            assert!(!rooms.edges.is_empty(), "{dir}: no door edges");
            let count = |f: &dyn Fn(&DoorEdge) -> bool| rooms.edges.iter().filter(|e| f(e)).count();
            let doorways = (0..sim.level.portals().len()).filter(|&p| portal_doorway(&sim, p).is_some()).count();
            let sided = rooms.edges.iter().filter(|e| e.portal.is_some()).count() / 2;
            println!("{dir}: doorway portals={doorways} (sides unknown, left out: {}) edges={} centre={} corner={} corridor={} short={} hinged={} swing_toward={} leaves_without_portal={} rooms={} open={} build_ms={ms:.1}",
                doorways - sided, rooms.edges.len(), count(&|e| e.feed == Feed::CentreFed), count(&|e| matches!(e.feed, Feed::CornerFed { .. })),
                count(&|e| e.feed == Feed::Corridor), count(&|e| e.feed == Feed::Short), count(&|e| e.hinge.is_some()),
                count(&|e| e.swings_toward), count(&|e| e.portal.is_none()), rooms.rooms.len(), rooms.rooms.iter().filter(|r| r.open).count());
            for (k, e) in rooms.edges.iter().enumerate() {
                for t in [e.traces.minus, e.traces.plus, e.traces.deep] {
                    assert!(t > 0.0 && t <= TRACE, "{dir} edge {k}: {e:?}");
                }
                assert_eq!(e.feed, feed(&e.traces));
                assert!(rooms.room(e.room).is_some_and(|r| r.edges.contains(&(k as u32))), "{dir} edge {k}");
            }
            // Each portal edge's inner point is in the room it leads into, as the views find rooms
            // (they pick one of overlapping rooms, so the misses are counted), and those it misses
            // are inside that room's volumes at least as often as the other side's
            let inside = |e: &DoorEdge| e.frame.inside(INNER);
            let volumes = |p: V3| -> Vec<u32> {
                sim.level.rooms().containing([p[0], p[1] + 50.0, p[2]]).into_iter().filter_map(|i| sim.visibility.number_of(i)).collect()
            };
            let wrong_side: Vec<usize> = (0..rooms.edges.len()).filter(|&k| {
                let e = &rooms.edges[k];
                e.portal.is_some() && !sim.view_rooms(inside(e), None).0.contains(&e.room)
            }).collect();
            let portal_edges = count(&|e| e.portal.is_some());
            // Portal edges come first, a doorway's two together: the other side of edge k is k ^ 1
            let (mut own, mut other, mut neither) = (0, 0, 0);
            for &k in &wrong_side {
                let (e, f) = (&rooms.edges[k], &rooms.edges[k ^ 1]);
                assert_eq!(e.portal, f.portal);
                let (here, there) = (volumes(inside(e)), volumes(inside(f)));
                match (here.contains(&e.room) && !there.contains(&e.room), here.contains(&f.room) && !there.contains(&f.room)) {
                    (true, _) => own += 1,
                    (false, true) => other += 1,
                    _ => neither += 1,
                }
            }
            println!("{dir}: of the view misses, {own} are in their own room's volumes only on their side, {other} in the other room's, {neither} neither");
            assert_eq!(other, 0, "{dir}: inner points on the other room's side");
            let bare: Vec<u32> = rooms.edges.iter().map(|e| e.room).filter(|&r| rooms.room(r).is_some_and(|r| r.polys.is_empty())).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
            let no_polys = count(&|e| rooms.room(e.room).is_some_and(|r| r.polys.is_empty()));
            println!("{dir}: inner point not in its room: {} of {portal_edges} portal edges {wrong_side:?}; edges into rooms with no polygons: {no_polys} (rooms {bare:?}); centre-fed with deep < SHORT: {}, with deep > 2x wide: {}",
                wrong_side.len(), count(&|e| e.feed == Feed::CentreFed && e.traces.deep < SHORT),
                count(&|e| e.feed == Feed::CentreFed && e.traces.deep > 2.0 * (e.traces.minus + e.traces.plus)));
            assert!(rooms.rooms.iter().any(|r| !r.polys.is_empty() && !r.edges.is_empty()), "{dir}: no room with edges has polygons");
            for r in &rooms.rooms {
                assert!(r.edges.iter().all(|&k| rooms.edges[k as usize].room == r.room));
                assert!(r.polys.iter().all(|&p| mesh.polys[p as usize].room == r.room));
                assert_eq!(r.open, r.edges.is_empty() || r.area >= OPEN_AREA);
            }
            assert!(rooms.rooms.windows(2).all(|w| w[0].room < w[1].room));
            assert_eq!(Rooms::build(&sim, &mesh).fingerprint(), rooms.fingerprint(), "{dir}: two builds differ");
        }
    }
}
