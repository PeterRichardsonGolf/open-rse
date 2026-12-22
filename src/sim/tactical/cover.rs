//! Cover from the level's own walls: points along the walk grid's borders, a few body widths
//! apart, each probed by rays in eight directions at a standing eye and a crouched chest and
//! one straight up. The probes run a slice a tick, nearest the team first, so a large level is
//! covered over a few seconds without a hitch; a query ranks the probed points near a place by
//! the threats their walls face and checks lines of sight for the best few only.
//!
//! Everything here comes from the grid, the mesh and the door edges as built from the level's
//! own files, and the walls as loaded. Door leaves and glass are never cover (they open and
//! break). The output does not depend on anything but those: ties break by index.

use super::mesh::NavMesh;
use super::rooms::Rooms;
use crate::collision::CollisionWorld;
use crate::sim::nav::{Grid, STEP};
use std::collections::HashMap;

type V3 = [f32; 3];

/// ours: cover points are kept at least this far apart (two body widths and a little), so a
/// wall is sampled every couple of grid cells and the scan stays small
pub const COVER_SPACING: f32 = 80.0;
/// ours: a probe that stops this near is a wall to hide behind: a body's radius plus 60
pub const COVER_REACH: f32 = 90.0;
/// ours: a ceiling this near overhead is a roof (it hides the point from above)
pub const ROOF_REACH: f32 = 400.0;
/// ours: a point this near (across the floor) to the end of a doorway's frame is beside it
pub const DOOR_EDGE_NEAR: f32 = 60.0;
/// The rays one point's probes take: eight at each of two heights and one up
pub const RAYS_PER_POINT: usize = 17;
/// ours: the rays one tick's slice of the scan may take, two points, so a slice costs at most
/// 0.15 ms: `RAYS_PER_POINT * max(1, floor(150 / point_us))` with point_us the mean cost of one
/// point's probes on the level where they cost most. Measured with `rrlab --tactical` (release,
/// one point at a time, every installed level): 57.0 us a point on the costliest (mean of
/// all levels 17.4 us; 6.8 us on the level with the most grid places, which alone would allow
/// 22 points a tick and cost about 1.25 ms on the costliest)
pub const COVER_RAYS_PER_TICK: usize = 2 * RAYS_PER_POINT;

/// What a point's probes met: bit k of `high` and `low` is the ray at yaw 45k degrees (0 faces
/// +z, 90 faces -x), set when it stopped within `COVER_REACH`; `high` at a standing eye, `low`
/// at a crouched chest. `roof`: a ray up stopped within `ROOF_REACH`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Probes {
    pub high: u8,
    pub low: u8,
    pub roof: bool,
}

/// The directions of `high` that are a wall's end: blocked, with an open direction beside it
/// (either way round, wrapping), a wall edge to look past
pub fn lean_bits(high: u8) -> u8 {
    high & !(high.rotate_left(1) & high.rotate_right(1))
}

/// How good a point is as cover: its walls, half for a low wall only, its wall ends (at most
/// three), two more for an alcove (five or more walls), and one beside a doorway
pub fn score(p: &Probes, doorway: bool) -> f32 {
    let walls = p.high.count_ones();
    walls as f32 + 0.5 * (p.low & !p.high).count_ones() as f32 + lean_bits(p.high).count_ones().min(3) as f32
        + if walls >= 5 { 2.0 } else { 0.0 } + if doorway { 1.0 } else { 0.0 }
}

/// A place to take cover at
#[derive(Clone, Debug, PartialEq)]
pub struct CoverPoint {
    /// Its feet, on the grid place
    pub at: V3,
    /// The grid place
    pub place: u32,
    /// The mesh polygon holding it
    pub poly: u32,
    /// None until the scan reaches it
    pub probes: Option<Probes>,
    /// The door edge whose frame ends beside it, on the side a team stacks on (the side the
    /// edge's normal points to)
    pub doorway: Option<u32>,
    /// `score` once probed, 0 before
    pub score: f32,
}

/// A point picked against threats, with whether no threat sees its eye crouched and standing
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoverPick {
    pub point: u32,
    pub hidden_crouched: bool,
    pub hidden_standing: bool,
}

/// The level's cover points, and how far the scan has gone
#[derive(Clone)]
pub struct CoverMap {
    pub points: Vec<CoverPoint>,
    /// The points in the order the scan takes them
    order: Vec<u32>,
    /// How many of `order` are scanned
    next: usize,
    /// Feet to eye, crouched and standing
    eyes: [f32; 2],
    /// Feet to where the probes run: the standing eye and the crouched chest
    heights: [f32; 2],
}

/// ours: the low probes run at a crouched chest, this share of a crouched body's height
const CHEST: f32 = 0.65;

/// The flat unit direction of yaw `45 * k` degrees: 0 faces +z, 90 faces -x
pub fn yaw_dir(k: usize) -> V3 {
    let a = (45.0 * k as f32).to_radians();
    [-a.sin(), 0.0, a.cos()]
}

/// The bit of `Probes` whose direction is within 22.5 degrees of the bearing from `from` to `to`
fn bearing_bit(from: V3, to: V3) -> u8 {
    let yaw = (from[0] - to[0]).atan2(to[2] - from[2]).to_degrees().rem_euclid(360.0);
    1 << (((yaw + 22.5) / 45.0) as u32 % 8)
}

fn dist(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Whether place `i` is at the floor's border: on some side of it along x or z, no plain step
/// (one through no doorway and up no ladder) goes to the place beside it
fn border(grid: &Grid, i: u32) -> bool {
    let (cx, cz) = grid.column_of(i);
    let mut sides = 0u8;
    for (j, _, tag) in grid.links_of(i) {
        if tag.is_some() {
            continue;
        }
        let (x, z) = grid.column_of(j);
        sides |= match (x - cx, z - cz) {
            (1, 0) => 1,
            (-1, 0) => 2,
            (0, 1) => 4,
            (0, -1) => 8,
            _ => 0,
        };
    }
    sides != 0b1111
}

impl CoverMap {
    /// The cover points of a level, unprobed: its grid's border places, taken in the mesh's
    /// order (polygon by polygon, each one's places row by row) and kept when at least
    /// `COVER_SPACING` from every point kept before; each marked with the door edge (if any)
    /// whose frame ends within `DOOR_EDGE_NEAR` of it on the edge's stacking side. The scan
    /// takes them by walking distance from `origin` over the grid, the unreachable (all of
    /// them with no origin) last, ties by index.
    pub fn candidates(grid: &Grid, mesh: &NavMesh, rooms: &Rooms, origin: Option<V3>, world: &CollisionWorld) -> CoverMap {
        let params = world.params();
        let at: Vec<V3> = grid.points().map(|(_, p, _)| p).collect();
        // The kept points by a cube the spacing a side, to look among the near ones only; it is
        // only looked up, never walked
        let cube = |p: V3| [0, 1, 2].map(|k| (p[k] / COVER_SPACING).floor() as i32);
        let mut kept: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        let mut points: Vec<CoverPoint> = Vec::new();
        for (poly, p) in mesh.polys.iter().enumerate() {
            for &place in &p.cells {
                if !border(grid, place) {
                    continue;
                }
                let here = at[place as usize];
                let c = cube(here);
                let crowded = (-1..=1).any(|dx| (-1..=1).any(|dy| (-1..=1).any(|dz| {
                    kept.get(&[c[0] + dx, c[1] + dy, c[2] + dz])
                        .is_some_and(|ks| ks.iter().any(|&k| dist(points[k as usize].at, here) < COVER_SPACING))
                })));
                if crowded {
                    continue;
                }
                kept.entry(c).or_default().push(points.len() as u32);
                points.push(CoverPoint { at: here, place, poly: poly as u32, probes: None, doorway: doorway(rooms, here), score: 0.0 });
            }
        }
        let cost = origin.map(|o| grid.distances(world, o, &world.floor_rooms(o), &[]));
        let walk = |k: u32| cost.as_ref().map_or(f32::INFINITY, |c| c[points[k as usize].place as usize]);
        let mut order: Vec<u32> = (0..points.len() as u32).collect();
        order.sort_by(|&a, &b| walk(a).total_cmp(&walk(b)).then(a.cmp(&b)));
        let heights = [params.eye(false), CHEST * params.body_height(true)];
        CoverMap { points, order, next: 0, eyes: [params.eye(true), params.eye(false)], heights }
    }

    /// Probe the next points in scan order, whole points only, taking at most `rays` rays;
    /// returns the rays taken
    pub fn scan(&mut self, world: &CollisionWorld, grid: &Grid, rays: usize) -> usize {
        let mut spent = 0;
        while self.next < self.order.len() && spent + RAYS_PER_POINT <= rays {
            let point = &mut self.points[self.order[self.next] as usize];
            let probes = probe(world, grid.walls_of(point.place), point.at, self.heights);
            point.probes = Some(probes);
            point.score = score(&probes, point.doorway.is_some());
            self.next += 1;
            spent += RAYS_PER_POINT;
        }
        spent
    }

    /// How many points the scan has probed
    pub fn progress(&self) -> usize {
        self.next
    }

    /// Whether every point is probed
    pub fn complete(&self) -> bool {
        self.next == self.order.len()
    }

    /// Probe every point left
    pub fn scan_all(&mut self, world: &CollisionWorld, grid: &Grid) {
        let left = (self.order.len() - self.next) * RAYS_PER_POINT;
        self.scan(world, grid, left);
    }

    /// The best `k` probed points with a wall beside them (`high` or `low`; one open all round is
    /// no cover) within `within` (across the floor) of `near` against `threats` (their eyes):
    /// first those with the most threats whose bearing falls in a
    /// blocked direction (`high` or `low`), then by `score`, then the nearest, then by index;
    /// for each, whether no threat sees its eye crouched and standing, by `sees(threat, eye)`,
    /// asked for these `k` only, at most twice a threat each
    pub fn best_against(&self, near: V3, within: f32, threats: &[V3], k: usize, mut sees: impl FnMut(V3, V3) -> bool) -> Vec<CoverPick> {
        let mut ranked: Vec<(usize, f32, f32, u32)> = self.points.iter().enumerate().filter_map(|(i, c)| {
            let p = c.probes?;
            let walls = p.high | p.low;
            // A point no probe found a wall beside is no cover
            if walls == 0 {
                return None;
            }
            let d = flat(c.at, near);
            if d > within {
                return None;
            }
            let faced = threats.iter().filter(|&&t| walls & bearing_bit(c.at, t) != 0).count();
            Some((faced, c.score, d, i as u32))
        }).collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)).then(a.2.total_cmp(&b.2)).then(a.3.cmp(&b.3)));
        ranked.truncate(k);
        ranked.into_iter().map(|(_, _, _, i)| {
            let at = self.points[i as usize].at;
            let [crouched, standing] = self.eyes.map(|e| [at[0], at[1] + e, at[2]]);
            let hidden_crouched = !threats.iter().any(|&t| sees(t, crouched));
            let hidden_standing = !threats.iter().any(|&t| sees(t, standing));
            CoverPick { point: i, hidden_crouched, hidden_standing }
        }).collect()
    }

    /// FNV-1a over the points, the scan order and how far the scan has gone
    pub fn fingerprint(&self) -> u64 {
        let mut out: Vec<u8> = Vec::new();
        let mut put = |b: &[u8]| out.extend_from_slice(b);
        for c in &self.points {
            for v in c.at {
                put(&v.to_bits().to_le_bytes());
            }
            put(&c.place.to_le_bytes());
            put(&c.poly.to_le_bytes());
            match c.probes {
                None => put(&[0]),
                Some(p) => put(&[1, p.high, p.low, p.roof as u8]),
            }
            put(&c.doorway.unwrap_or(u32::MAX).to_le_bytes());
            put(&c.score.to_bits().to_le_bytes());
        }
        for &k in &self.order {
            put(&k.to_le_bytes());
        }
        put(&(self.next as u64).to_le_bytes());
        crate::buildid::fnv(&[&out])
    }
}

/// The probes from feet `at` among the faces of `rooms`: eight rays at each of `heights`
/// (standing eye, crouched chest) and one up from just over the floor
fn probe(world: &CollisionWorld, rooms: &[u32], at: V3, heights: [f32; 2]) -> Probes {
    let mut bits = [0u8; 2];
    for (h, out) in heights.iter().zip(&mut bits) {
        let from = [at[0], at[1] + h, at[2]];
        for k in 0..8 {
            if world.cover_hit_in(from, yaw_dir(k), COVER_REACH, rooms).is_some() {
                *out |= 1 << k;
            }
        }
    }
    let roof = world.cover_hit_in([at[0], at[1] + 1.0, at[2]], [0.0, 1.0, 0.0], ROOF_REACH, rooms).is_some();
    Probes { high: bits[0], low: bits[1], roof }
}

/// The door edge whose frame has an end within `DOOR_EDGE_NEAR` of `at` across the floor (and
/// within a step up or down), with `at` on its stacking side: the nearest, first by index
fn doorway(rooms: &Rooms, at: V3) -> Option<u32> {
    let mut best: Option<(f32, u32)> = None;
    for (k, e) in rooms.edges.iter().enumerate() {
        let f = &e.frame;
        if (at[1] - f.centre[1]).abs() > STEP || f.depth(at) > 0.0 {
            continue;
        }
        let half = f.width / 2.0;
        for s in [-half, half] {
            let end = [f.centre[0] + f.along[0] * s, f.centre[1], f.centre[2] + f.along[2] * s];
            let d = flat(end, at);
            if d <= DOOR_EDGE_NEAR && best.is_none_or(|(b, _)| d < b) {
                best = Some((d, k as u32));
            }
        }
    }
    best.map(|(_, k)| k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::nav::CELL;
    use crate::sim::Sim;

    #[test]
    fn lean_bits_mark_a_wall_that_ends() {
        assert_eq!(lean_bits(0b0000_0001), 0b0000_0001);
        assert_eq!(lean_bits(0xFF), 0);
        assert_eq!(lean_bits(0b0000_0111), 0b0000_0101);
        assert_eq!(lean_bits(0), 0);
        // Wrapping: bits 7 and 0 are neighbours
        assert_eq!(lean_bits(0b1000_0001), 0b1000_0001);
        assert_eq!(lean_bits(0b1100_0001), 0b0100_0001);
    }

    #[test]
    fn an_alcove_scores_more_than_a_flat_wall() {
        let p = |high: u8, low: u8| Probes { high, low, roof: false };
        assert_eq!(score(&p(0b0001_1111, 0), false), 9.0);
        assert_eq!(score(&p(0b0000_0111, 0), false), 5.0);
        assert_eq!(score(&p(0, 0b1), false), 0.5);
        assert_eq!(score(&p(0b0000_0111, 0), true), 6.0);
        // A low wall under a high one counts once; the roof scores nothing
        assert_eq!(score(&Probes { high: 0b0000_0111, low: 0b0000_0111, roof: true }, false), 5.0);
        // At most three wall ends count
        assert_eq!(score(&p(0b0101_0101, 0), false), 4.0 + 3.0);
    }

    /// The demo room's sim, its grid from the middle of the room, the mesh and the door edges
    fn demo() -> (Sim, Grid, NavMesh, Rooms) {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let from = [0.0; 3];
        let grid = Grid::new(&sim.world, &sim.level, &sim.visibility, &[(from, sim.world.floor_rooms(from))]);
        let mesh = NavMesh::build(&grid);
        let rooms = Rooms::build(&sim, &mesh);
        (sim, grid, mesh, rooms)
    }

    /// The places beside place `i` along x or z, joined to it by a plain step (no doorway or ladder)
    fn plain_neighbours(grid: &Grid, i: u32) -> usize {
        let (cx, cz) = grid.column_of(i);
        grid.links_of(i).filter(|&(j, _, tag)| {
            let (x, z) = grid.column_of(j);
            tag.is_none() && (x - cx).abs() + (z - cz).abs() == 1
        }).count()
    }

    fn dist(a: V3, b: V3) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    fn flat(a: V3, b: V3) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    #[test]
    fn candidates_are_border_places_spaced_apart() {
        let (sim, grid, mesh, rooms) = demo();
        let map = CoverMap::candidates(&grid, &mesh, &rooms, Some([0.0; 3]), &sim.world);
        assert!(map.points.len() >= 8, "{}", map.points.len());
        let places: Vec<(u32, V3)> = grid.points().map(|(i, p, _)| (i, p)).collect();
        for (k, c) in map.points.iter().enumerate() {
            assert_eq!(places[c.place as usize].1, c.at, "point {k}");
            assert_eq!(mesh.poly_of(c.place), Some(c.poly), "point {k}");
            assert!(plain_neighbours(&grid, c.place) < 4, "point {k} {c:?}");
            assert!(flat(c.at, [0.0; 3]) > 200.0, "point {k} {c:?}");
            assert_eq!((c.probes, c.doorway, c.score), (None, None, 0.0), "point {k}: no rays and no doorways yet");
            for (j, d) in map.points.iter().enumerate().skip(k + 1) {
                assert!(dist(c.at, d.at) >= COVER_SPACING, "points {k} and {j}: {:?} {:?}", c.at, d.at);
            }
        }
        // Every border place has a point within the spacing: the greedy pass left no gap
        for &(i, p) in &places {
            if plain_neighbours(&grid, i) < 4 {
                assert!(map.points.iter().any(|c| dist(c.at, p) < COVER_SPACING), "place {i} at {p:?}");
            }
        }
        assert!(!map.complete());
        let again = CoverMap::candidates(&grid, &mesh, &rooms, Some([0.0; 3]), &sim.world);
        assert_eq!(again.fingerprint(), map.fingerprint(), "two builds differ");
    }

    #[test]
    fn a_scan_never_spends_more_than_its_budget() {
        let (sim, grid, mesh, rooms) = demo();
        for budget in [0, 16, 17, 100] {
            let mut map = CoverMap::candidates(&grid, &mesh, &rooms, Some([0.0; 3]), &sim.world);
            let spent = map.scan(&sim.world, &grid, budget);
            assert!(spent <= budget, "budget {budget}: spent {spent}");
            assert_eq!(spent % RAYS_PER_POINT, 0, "whole points only: {spent}");
            let scanned = map.points.iter().filter(|c| c.probes.is_some()).count();
            assert_eq!(scanned * RAYS_PER_POINT, spent, "budget {budget}");
            if budget >= RAYS_PER_POINT {
                assert!(spent >= RAYS_PER_POINT, "budget {budget}: no progress");
            } else {
                assert_eq!(spent, 0);
            }
        }
        assert!(COVER_RAYS_PER_TICK >= RAYS_PER_POINT && COVER_RAYS_PER_TICK % RAYS_PER_POINT == 0);
    }

    #[test]
    fn a_sliced_scan_ends_as_a_whole_scan_does() {
        let (sim, grid, mesh, rooms) = demo();
        let mut sliced = CoverMap::candidates(&grid, &mesh, &rooms, Some([0.0; 3]), &sim.world);
        let unscanned = sliced.fingerprint();
        let mut slices = 0;
        while !sliced.complete() {
            assert!(sliced.scan(&sim.world, &grid, 34) > 0, "a slice made no progress");
            slices += 1;
            assert!(slices <= sliced.points.len(), "the scan does not end");
        }
        assert_eq!(slices, sliced.points.len().div_ceil(2));
        assert_eq!(sliced.scan(&sim.world, &grid, 34), 0, "nothing is left to scan");
        let mut whole = CoverMap::candidates(&grid, &mesh, &rooms, Some([0.0; 3]), &sim.world);
        whole.scan_all(&sim.world, &grid);
        assert!(whole.complete());
        assert!(whole.points.iter().all(|c| c.probes.is_some()));
        assert_eq!(sliced.fingerprint(), whole.fingerprint());
        assert_ne!(whole.fingerprint(), unscanned);
    }

    #[test]
    fn points_near_the_origin_are_scanned_first() {
        let (sim, grid, mesh, rooms) = demo();
        let origin = [-400.0, 0.0, -400.0];
        let cost = grid.distances(&sim.world, origin, &sim.world.floor_rooms(origin), &[]);
        let mut map = CoverMap::candidates(&grid, &mesh, &rooms, Some(origin), &sim.world);
        let mut order = Vec::new();
        while !map.complete() {
            map.scan(&sim.world, &grid, RAYS_PER_POINT);
            let new: Vec<usize> = (0..map.points.len()).filter(|&k| map.points[k].probes.is_some() && !order.contains(&k)).collect();
            assert_eq!(new.len(), 1, "{new:?}");
            order.push(new[0]);
        }
        let walk: Vec<f32> = order.iter().map(|&k| cost[map.points[k].place as usize]).collect();
        assert!(walk.iter().all(|c| c.is_finite()), "{walk:?}");
        assert!(walk.windows(2).all(|w| w[0] <= w[1]), "scanned out of walking order: {walk:?}");
        // The first is the corner's point, a diagonal cell and a half from the origin
        assert!(flat(map.points[order[0]].at, origin) <= 3.0 * CELL, "first: {:?}", map.points[order[0]].at);
        // With no origin the points are scanned in their own order
        let mut map = CoverMap::candidates(&grid, &mesh, &rooms, None, &sim.world);
        map.scan(&sim.world, &grid, 2 * RAYS_PER_POINT);
        assert!(map.points[0].probes.is_some() && map.points[1].probes.is_some());
        assert!(map.points[2..].iter().all(|c| c.probes.is_none()));
    }

    /// The point nearest `at` across the floor, first by index on a tie
    fn nearest(map: &CoverMap, at: V3) -> usize {
        (0..map.points.len()).min_by(|&a, &b| flat(map.points[a].at, at).total_cmp(&flat(map.points[b].at, at)).then(a.cmp(&b))).unwrap()
    }

    #[test]
    fn the_demo_rooms_corners_score_above_its_mid_walls() {
        let (sim, grid, mesh, rooms) = demo();
        let mut map = CoverMap::candidates(&grid, &mesh, &rooms, Some([0.0; 3]), &sim.world);
        map.scan_all(&sim.world, &grid);
        let (hx, hz) = (crate::demo::WIDTH / 2.0, crate::demo::DEPTH / 2.0);
        let corners = [[-hx, 0.0, -hz], [hx, 0.0, -hz], [-hx, 0.0, hz], [hx, 0.0, hz]].map(|c| nearest(&map, c));
        let mids = [[0.0, 0.0, -hz], [0.0, 0.0, hz], [-hx, 0.0, 0.0], [hx, 0.0, 0.0]].map(|c| nearest(&map, c));
        for &c in &corners {
            let p = &map.points[c];
            for &m in &mids {
                let q = &map.points[m];
                assert!(p.score > q.score, "corner {c} {p:?} against mid wall {m} {q:?}");
            }
        }
        for &m in &mids {
            let q = &map.points[m];
            let probes = q.probes.unwrap();
            assert_eq!(probes.high.count_ones(), 3, "a flat wall fills three directions: {q:?}");
            assert_eq!(probes.low, probes.high, "the walls are full height: {q:?}");
            assert!(probes.roof, "the ceiling is 300 up: {q:?}");
        }
        // The middle of the +z wall faces it with bit 0, the -z wall with bit 4
        assert!(map.points[mids[1]].probes.unwrap().high & 1 != 0, "{:?}", map.points[mids[1]]);
        assert!(map.points[mids[0]].probes.unwrap().high & (1 << 4) != 0, "{:?}", map.points[mids[0]]);
        // The -x wall is at yaw 90, the +x wall at 270
        assert!(map.points[mids[2]].probes.unwrap().high & (1 << 2) != 0, "{:?}", map.points[mids[2]]);
        assert!(map.points[mids[3]].probes.unwrap().high & (1 << 6) != 0, "{:?}", map.points[mids[3]]);
    }

    #[test]
    fn best_against_checks_lines_only_for_the_best_k() {
        let (sim, grid, mesh, rooms) = demo();
        let mut map = CoverMap::candidates(&grid, &mesh, &rooms, Some([0.0; 3]), &sim.world);
        map.scan_all(&sim.world, &grid);
        let threats = [[0.0, 165.0, 2000.0], [2000.0, 165.0, 0.0], [-300.0, 165.0, -300.0]];
        for k in [0, 1, 3, 8] {
            for answer in [false, true] {
                let mut calls = 0;
                let picks = map.best_against([0.0; 3], 1000.0, &threats, k, |_, _| { calls += 1; answer });
                assert!(calls <= 2 * k * threats.len(), "k {k}: {calls} calls");
                assert_eq!(picks.len(), k.min(map.points.len()), "k {k}");
                for p in &picks {
                    assert_eq!((p.hidden_crouched, p.hidden_standing), (!answer, !answer), "k {k}: {p:?}");
                }
            }
        }
        // No threats: no lines to check, and nothing sees the points
        let mut calls = 0;
        let picks = map.best_against([0.0; 3], 1000.0, &[], 4, |_, _| { calls += 1; true });
        assert_eq!(calls, 0);
        assert!(picks.iter().all(|p| p.hidden_crouched && p.hidden_standing));
        // Only points within reach; an unscanned map has none to give
        let picks = map.best_against([0.0, 0.0, -460.0], 100.0, &threats, 8, |_, _| false);
        assert!(!picks.is_empty() && picks.iter().all(|p| flat(map.points[p.point as usize].at, [0.0, 0.0, -460.0]) <= 100.0), "{picks:?}");
        let fresh = CoverMap::candidates(&grid, &mesh, &rooms, Some([0.0; 3]), &sim.world);
        assert!(fresh.best_against([0.0; 3], 1000.0, &threats, 8, |_, _| false).is_empty());
    }

    #[test]
    fn best_against_prefers_walls_that_face_the_threat() {
        let (sim, grid, mesh, rooms) = demo();
        let mut map = CoverMap::candidates(&grid, &mesh, &rooms, Some([0.0; 3]), &sim.world);
        map.scan_all(&sim.world, &grid);
        let threat = [0.0, 165.0, 2000.0];
        let params = *sim.world.params();
        let mut seen = Vec::new();
        let picks = map.best_against([0.0; 3], 1000.0, &[threat], 4, |from, to| {
            seen.push((from, to));
            let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            sim.world.cover_hit_in(from, d.map(|v| v / l), l, &sim.world.floor_rooms([0.0; 3])).is_none()
        });
        let first = &map.points[picks[0].point as usize];
        assert!(first.at[2] > 300.0, "{first:?}");
        assert!(first.probes.unwrap().high & 1 != 0, "{first:?}");
        // The wall between hides every pick, and the lines were asked from the threat to each
        // pick's eye, crouched and standing
        assert!(picks.iter().all(|p| p.hidden_crouched && p.hidden_standing), "{picks:?}");
        for p in &picks {
            let at = map.points[p.point as usize].at;
            for crouched in [true, false] {
                let eye = [at[0], at[1] + params.eye(crouched), at[2]];
                assert!(seen.contains(&(threat, eye)), "{p:?} crouched {crouched}");
            }
        }
    }

    /// The level `name`'s sim, the squad's grid grown from its mission spawns, the mesh, the door
    /// edges and the first spawn; none without the level's data
    fn level(dir: &str, file: &str) -> Option<(Sim, Grid, NavMesh, Rooms, Option<V3>)> {
        let path = format!("data/map/{dir}/{file}.map");
        if !std::path::Path::new(&path).exists() {
            eprintln!("SKIPPED: no {path}");
            return None;
        }
        let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        let grid = crate::net::tactics::Navigation::for_squad(&sim, &path, None).grid;
        let mesh = NavMesh::build(&grid);
        let rooms = Rooms::build(&sim, &mesh);
        let up = sim.world.params().step_up;
        let origin = crate::levels::find_mission_spawns(std::path::Path::new(&path)).into_iter()
            .find_map(|p| sim.world.ground_at(p[0], p[2], p[1] + up).map(|y| [p[0], y, p[2]]));
        Some((sim, grid, mesh, rooms, origin))
    }

    /// For each level: the cover points by kind, built twice to the same result
    #[test]
    fn cover_points_by_level() {
        for (dir, file) in [("BT02", "bt02"), ("rm05", "rm05"), ("cl11", "cl11")] {
            let Some((sim, grid, mesh, rooms, origin)) = level(dir, file) else { continue };
            let began = std::time::Instant::now();
            let mut map = CoverMap::candidates(&grid, &mesh, &rooms, origin, &sim.world);
            let candidates_ms = began.elapsed().as_secs_f64() * 1000.0;
            let began = std::time::Instant::now();
            map.scan_all(&sim.world, &grid);
            let scan_ms = began.elapsed().as_secs_f64() * 1000.0;
            assert!(!map.points.is_empty(), "{dir}: no cover points");
            assert!(map.complete());
            let count = |f: &dyn Fn(&CoverPoint, Probes) -> bool| map.points.iter().filter(|c| f(c, c.probes.unwrap())).count();
            println!("{dir}: places={} points={} wall={} wall_end={} alcove={} low_only={} open={} roof={} doorway={} candidates_ms={candidates_ms:.1} scan_ms={scan_ms:.1} point_us={:.1}",
                grid.len(), map.points.len(), count(&|_, p| p.high != 0), count(&|_, p| lean_bits(p.high) != 0),
                count(&|_, p| p.high.count_ones() >= 5), count(&|_, p| p.high == 0 && p.low != 0),
                count(&|_, p| p.high == 0 && p.low == 0), count(&|_, p| p.roof), count(&|c, _| c.doorway.is_some()),
                scan_ms * 1000.0 / map.points.len() as f64);
            for (k, c) in map.points.iter().enumerate() {
                assert_eq!(c.score, score(&c.probes.unwrap(), c.doorway.is_some()), "{dir} point {k}");
                assert!(c.doorway.is_none_or(|e| (e as usize) < rooms.edges.len()), "{dir} point {k}");
            }
            let mut again = CoverMap::candidates(&grid, &mesh, &rooms, origin, &sim.world);
            again.scan_all(&sim.world, &grid);
            assert_eq!(again.fingerprint(), map.fingerprint(), "{dir}: two builds differ");
        }
    }

    #[test]
    fn best_against_skips_points_open_all_round() {
        let point = |at: V3, high: u8, low: u8| CoverPoint { at, place: 0, poly: 0, probes: Some(Probes { high, low, roof: false }), doorway: None, score: score(&Probes { high, low, roof: false }, false) };
        // An open point beside the place, a walled one farther, a low wall farther still
        let map = CoverMap {
            points: vec![point([10.0, 0.0, 0.0], 0, 0), point([50.0, 0.0, 0.0], 0b111, 0b111), point([90.0, 0.0, 0.0], 0, 0b1)],
            order: vec![0, 1, 2],
            next: 3,
            eyes: [100.0, 165.0],
            heights: [165.0, 70.0],
        };
        let picks = map.best_against([0.0; 3], 1000.0, &[], 3, |_, _| false);
        assert_eq!(picks.iter().map(|p| p.point).collect::<Vec<_>>(), vec![1, 2], "{picks:?}");
        let picks = map.best_against([0.0; 3], 1000.0, &[[0.0, 165.0, 2000.0]], 3, |_, _| true);
        assert!(picks.iter().all(|p| p.point != 0), "{picks:?}");
    }

    #[test]
    fn a_point_beside_a_doorways_frame_is_marked_with_the_edge_of_its_side() {
        use crate::sim::squad::team::room::Doorway;
        use crate::sim::tactical::rooms::{DoorEdge, Feed, Traces};
        // Two rooms through a doorway 90 wide across x at z 200: room 1 on +z, room 2 on -z
        let centre = [200.0, 0.0, 200.0];
        let frame = Doorway::new(centre, [1.0, 0.0, 0.0], 90.0).unwrap();
        let edge = |room: u32, sign: f32| DoorEdge {
            portal: Some(0), doors: Vec::new(), room, frame: Doorway { normal: frame.normal.map(|v| v * sign), ..frame },
            hinge: None, swings_toward: false, traces: Traces { minus: 500.0, plus: 500.0, deep: 800.0 }, feed: Feed::CentreFed, corners: [[0.0; 3]; 2],
        };
        // Into room 1 the team stacks on -z (the normal points out of the room it leads into)
        let into_1 = edge(1, if frame.normal[2] < 0.0 { 1.0 } else { -1.0 });
        let into_2 = edge(2, if frame.normal[2] < 0.0 { -1.0 } else { 1.0 });
        assert!(into_1.frame.normal[2] < 0.0 && into_2.frame.normal[2] > 0.0);
        let rooms = Rooms { edges: vec![into_1, into_2], rooms: Vec::new() };
        // Beside the frame's ends, on either side
        assert_eq!(doorway(&rooms, [155.0, 0.0, 170.0]), Some(0));
        assert_eq!(doorway(&rooms, [245.0, 0.0, 170.0]), Some(0));
        assert_eq!(doorway(&rooms, [245.0, 0.0, 230.0]), Some(1));
        assert_eq!(doorway(&rooms, [150.0, 0.0, 240.0]), Some(1));
        // Too far from either end, though on a side; or a floor above
        assert_eq!(doorway(&rooms, [155.0, 0.0, 100.0]), None);
        assert_eq!(doorway(&rooms, [200.0, 0.0, 120.0]), None);
        assert_eq!(doorway(&rooms, [155.0, 200.0, 170.0]), None);
        // Nearest end first: a point between the ends near both picks by distance, then index
        assert_eq!(doorway(&rooms, [200.0, 0.0, 190.0]), Some(0));
    }
}
