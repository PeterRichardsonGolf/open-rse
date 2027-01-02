//! Walks the grid misses: a body walked a short way across the floor in small steps, from the
//! edge of one part of the mesh to the edge of another part that nothing joins it to. A stair
//! too steep for one grid step, or a floor running on into a room with no portal between, is
//! joined this way. Everything here comes from the level's floors and walls as loaded.

use crate::collision::{CollisionWorld, Player, PosedLeaf};
use crate::sim::nav::{self, Grid, CELL, STEP};
use crate::sim::Sim;

use super::mesh::{LinkKind, NavMesh};

type V3 = [f32; 3];

/// ours: the shortest probe is a cell apart, as two places side by side; nearer, the two are
/// one column, a floor over another, which no walk joins
pub const PROBE_MIN: f32 = CELL;
/// ours: the longest probe is six cells (240 units), the widest gap the 40-unit grid can miss on
/// a stair or past a room's edge without the probe reaching across a room to the wrong floor; a
/// seam between two parts gets a probe in each block this wide
pub const PROBE_MAX: f32 = 6.0 * CELL;
/// ours: the two ends of a probe are at most four steps apart in height, a short flight of
/// stairs between two landings
pub const PROBE_HEIGHT: f32 = 4.0 * STEP;
/// ours: each two parts, in each block of a seam between them, try their four nearest pairs of
/// places each way and keep the first a body walks, enough to get past a post or a rail at the
/// nearest without probing every place of two long edges
pub const PROBE_PAIRS: usize = 4;

/// How a probe walks: a sample every `every` units, each floor at most `rise` above and `fall`
/// below the last, the ends `min` to `max` apart across the floor
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProbeLimits {
    pub every: f32,
    pub rise: f32,
    pub fall: f32,
    pub min: f32,
    pub max: f32,
}

/// The probe's limits for a body of `world`: its step up and down, sampled as the grid makes sure
/// a leg fits
pub fn limits(world: &CollisionWorld) -> ProbeLimits {
    let p = world.params();
    ProbeLimits { every: nav::FIT_EVERY, rise: p.step_up, fall: p.step_down, min: PROBE_MIN, max: PROBE_MAX }
}

fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Whether a body walks from `a` to `b` in a straight line across the floor: every `lim.every`
/// units, `floor(x, z, y)` (the floor at x, z near the last height y) is there, at most
/// `lim.rise` above the last and `lim.fall` below it, and `fits` holds for feet on it; the walk
/// ends on `b`'s floor by the same rule. Ends nearer than `lim.min` or farther than `lim.max`
/// across the floor are not tried.
pub fn walk_probe(a: V3, b: V3, lim: &ProbeLimits, floor: impl Fn(f32, f32, f32) -> Option<f32>, fits: impl Fn(V3) -> bool) -> bool {
    let d = flat(a, b);
    if !(d >= lim.min && d <= lim.max) {
        return false;
    }
    let n = (d / lim.every).ceil().max(1.0) as usize;
    let step = |from: f32, to: f32| to - from <= lim.rise && from - to <= lim.fall;
    let mut y = a[1];
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let (x, z) = (a[0] + (b[0] - a[0]) * t, a[2] + (b[2] - a[2]) * t);
        let Some(f) = floor(x, z, y) else { return false };
        if !step(y, f) || !fits([x, f, z]) {
            return false;
        }
        y = f;
    }
    step(y, b[1])
}

/// Whether a body standing at `feet` is clear of the walls of `rooms` and of the rooms whose
/// floor is under it, with head room: the check a grid place and a straight leg make
pub(crate) fn body_fits(world: &CollisionWorld, rooms: &[u32], feet: V3) -> bool {
    let mut all = rooms.to_vec();
    all.extend(world.floor_rooms(feet));
    all.sort_unstable();
    all.dedup();
    all.iter().all(|&r| world.wall_clearance_in(&Player::new(feet), r) >= 0.0) && nav::head_room(world, &all, feet)
}

/// The probe from grid place `i` to place `j`: a body of `world` on its floors, clear of the walls
/// of the rooms that hold either place and of those under the feet; and, as any straight leg of
/// a way, over the grid's places all along (`line`, the leg's `Grid::leg_fits`, the same either
/// way), so a probe never cuts across floor the grid has no place on, as the corner of a room
/// nothing reached. The cheapest checks first: the floors alone, the line, then the body.
pub(crate) fn probe_places(grid: &Grid, world: &CollisionWorld, lim: &ProbeLimits, i: u32, j: u32, line: impl FnOnce() -> bool) -> bool {
    let (a, b) = (grid.at(i), grid.at(j));
    let floor = |x: f32, z: f32, y: f32| world.ground_at(x, z, y + lim.rise);
    if !walk_probe(a, b, lim, floor, |_| true) || !line() {
        return false;
    }
    let mut rooms = grid.walls_of(i).to_vec();
    rooms.extend_from_slice(grid.walls_of(j));
    walk_probe(a, b, lim, floor, |feet| body_fits(world, &rooms, feet))
}

/// The tags of a probe from `a`, in room `from`, to `b`, in room `to`, in the level `sim` holds,
/// from its fixed geometry only (never from how the doors stand now): `door` and `swing` of
/// `LinkKind::Probe`.
///
/// `door` is the doorway the leg goes through, the one its cost goes by: a portal standing
/// upright that it crosses (between its two rooms at a body's middle first, then any at the
/// middle, a standing eye and a step up: an opening can start above the floor), one with a door
/// before one without; else the portal of the first door whose leaf, shut, is on the leg (a leaf
/// reaches past its opening, and opening the door clears it); else a crossed portal with no door.
///
/// `swing` is the first door (by number, a door in no portal too) that is not in the `door`
/// doorway and whose leaf, shut or fully open, is on the leg: it costs nothing, and whoever takes
/// the link checks the leaf as it stands then.
pub fn probe_tags(sim: &Sim, from: u32, to: u32, a: V3, b: V3) -> (Option<u32>, Option<u32>) {
    ProbeTagger::new(sim).tags(from, to, a, b)
}

/// What `probe_tags` reads of the level `sim` holds, gathered once to tag many probes: each
/// door's leaf posed shut and fully open (each probe then checks a leaf's bounds before the leaf
/// itself), and the portals that have a door
pub struct ProbeTagger<'a> {
    sim: &'a Sim,
    shut: Vec<Option<PosedLeaf>>,
    open: Vec<Option<PosedLeaf>>,
    /// The portals a door stands in, in order
    door_portals: Vec<usize>,
}

impl<'a> ProbeTagger<'a> {
    pub fn new(sim: &'a Sim) -> ProbeTagger<'a> {
        let pose = |open: f32| (0..sim.doors.len()).map(|k| sim.world.pose_leaf(k, open)).collect();
        let mut door_portals: Vec<usize> = sim.doors.iter().filter_map(|d| d.portal).collect();
        door_portals.sort_unstable();
        door_portals.dedup();
        ProbeTagger { sim, shut: pose(0.0), open: pose(1.0), door_portals }
    }

    /// Whether door `k`'s leaf, shut or (`open`) fully open, is on the leg from `a` to `b`
    fn blocks(&self, k: usize, open: bool, a: V3, b: V3) -> bool {
        let leaf = if open { &self.open[k] } else { &self.shut[k] };
        leaf.as_ref().is_some_and(|l| self.sim.world.posed_leaf_blocks(l, a, b))
    }

    /// `probe_tags` of a probe from `a`, in room `from`, to `b`, in room `to`
    pub fn tags(&self, from: u32, to: u32, a: V3, b: V3) -> (Option<u32>, Option<u32>) {
        let sim = self.sim;
        let p = sim.world.params();
        let mut crossed: Vec<usize> = Vec::new();
        if from != to {
            crossed.extend(sim.visibility.doorway(from, to, a, b));
        }
        // One pass over the portals for the three heights, each height's in the level's order
        for at in sim.visibility.portals_crossed_at_each(a, b, [0.5 * p.body_height(false), p.eye(false), p.step_up]) {
            for d in at {
                if !crossed.contains(&d) {
                    crossed.push(d);
                }
            }
        }
        let has_door = |d: usize| self.door_portals.binary_search(&d).is_ok();
        let door = crossed.iter().copied().find(|&d| has_door(d))
            .or_else(|| (0..sim.doors.len()).find_map(|k| sim.doors[k].portal.filter(|_| self.blocks(k, false, a, b))))
            .or_else(|| crossed.first().copied());
        let swing = (0..sim.doors.len()).find(|&k| sim.doors[k].portal.is_none_or(|q| Some(q) != door)
            && (self.blocks(k, false, a, b) || self.blocks(k, true, a, b)));
        (door.map(|d| d as u32), swing.map(|k| k as u32))
    }
}

/// The doorway a leg goes through, as `probe_tags` gives its `door`
pub fn doorway_on_leg(sim: &Sim, from: u32, to: u32, a: V3, b: V3) -> Option<usize> {
    probe_tags(sim, from, to, a, b).0.map(|d| d as usize)
}

/// A probe link that crosses a doorway or a door's leaf
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThroughDoor {
    /// The link's index in the mesh's links
    pub link: usize,
    /// The doorway it goes through (`doorway_on_leg`)
    pub portal: Option<usize>,
    /// The first door standing in no portal, or in another than the one the link carries, whose
    /// leaf, shut, is on its leg
    pub leaf: Option<usize>,
    /// It carries the doorway it goes through, and no other door's leaf is on it
    pub carried: bool,
}

/// The probe links of `mesh` that cross a doorway or a door's leaf, as the level `sim` holds it
pub fn probes_through_doors(mesh: &NavMesh, sim: &Sim) -> Vec<ThroughDoor> {
    let tagger = ProbeTagger::new(sim);
    mesh.links.iter().enumerate().filter_map(|(k, l)| {
        let LinkKind::Probe { door, .. } = l.kind else { return None };
        let (from, to) = (mesh.polys[l.from as usize].room, mesh.polys[l.to as usize].room);
        let portal = tagger.tags(from, to, l.a, l.b).0.map(|d| d as usize);
        let carried = door.map(|d| d as usize);
        let leaf = (0..sim.doors.len()).find(|&d| sim.doors[d].portal.is_none_or(|p| Some(p) != carried) && tagger.blocks(d, false, l.a, l.b));
        (portal.is_some() || leaf.is_some()).then_some(ThroughDoor { link: k, portal, leaf, carried: leaf.is_none() && portal == carried })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;


    const LIM: ProbeLimits = ProbeLimits { every: 10.0, rise: 61.0, fall: 45.0, min: CELL, max: 6.0 * CELL };

    /// A floor rising `rise` at every multiple of `every` along x
    fn stairs(every: f32, rise: f32) -> impl Fn(f32, f32, f32) -> Option<f32> {
        move |x, _, _| Some(rise * (x / every + 1e-4).floor())
    }

    #[test]
    fn a_probe_up_low_steps_passes() {
        assert!(walk_probe([0.0, 0.0, 0.0], [160.0, 120.0, 0.0], &LIM, stairs(40.0, 30.0), |_| true));
        // and down them
        assert!(walk_probe([160.0, 120.0, 0.0], [0.0, 0.0, 0.0], &LIM, stairs(40.0, 30.0), |_| true));
    }

    #[test]
    fn a_probe_over_a_step_too_high_fails() {
        let floor = |x: f32, _: f32, _: f32| Some(if x >= 80.0 { 80.0 } else { 0.0 });
        assert!(!walk_probe([0.0, 0.0, 0.0], [160.0, 80.0, 0.0], &LIM, floor, |_| true));
        // A drop of 80 is no step down either
        assert!(!walk_probe([160.0, 80.0, 0.0], [0.0, 0.0, 0.0], &LIM, floor, |_| true));
    }

    #[test]
    fn a_probe_over_a_gap_with_no_floor_fails() {
        let floor = |x: f32, _: f32, _: f32| (!(70.0..90.0).contains(&x)).then_some(0.0);
        assert!(!walk_probe([0.0, 0.0, 0.0], [160.0, 0.0, 0.0], &LIM, floor, |_| true));
        assert!(walk_probe([0.0, 0.0, 0.0], [60.0, 0.0, 0.0], &LIM, floor, |_| true), "short of the gap");
    }

    #[test]
    fn a_probe_where_a_body_does_not_fit_fails() {
        let flat_floor = |_: f32, _: f32, _: f32| Some(0.0);
        assert!(!walk_probe([0.0, 0.0, 0.0], [160.0, 0.0, 0.0], &LIM, flat_floor, |f| !(100.0..=110.0).contains(&f[0])));
        assert!(walk_probe([0.0, 0.0, 0.0], [160.0, 0.0, 0.0], &LIM, flat_floor, |f| f[1] == 0.0));
    }

    #[test]
    fn a_probe_too_short_or_too_long_is_not_tried() {
        let asked = std::cell::Cell::new(0);
        let floor = |_: f32, _: f32, _: f32| { asked.set(asked.get() + 1); Some(0.0) };
        assert!(!walk_probe([0.0, 0.0, 0.0], [30.0, 0.0, 0.0], &LIM, floor, |_| true));
        assert!(!walk_probe([0.0, 0.0, 0.0], [0.0, 0.0, 250.0], &LIM, floor, |_| true));
        // Height does not count toward the length
        assert!(!walk_probe([0.0, 0.0, 0.0], [0.0, 100.0, 20.0], &LIM, floor, |_| true));
        assert_eq!(asked.get(), 0);
        assert!(walk_probe([0.0, 0.0, 0.0], [0.0, 0.0, 240.0], &LIM, floor, |_| true));
    }

    #[test]
    fn the_limits_come_from_the_bodys_steps() {
        let map = crate::demo::map();
        let world = CollisionWorld::from_map(&map, crate::collision::Params::default());
        let lim = limits(&world);
        assert_eq!((lim.rise, lim.fall), (world.params().step_up, world.params().step_down));
        assert_eq!((lim.every, lim.min, lim.max), (10.0, CELL, 6.0 * CELL));
    }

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

    #[test]
    fn probe_links_only_join_different_groups() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        // Two floors 80 apart across the floor and 30 in height, nothing joining them
        floor(&mut places, &mut links, &rect(0..4, 0..4), 0.0, 1);
        floor(&mut places, &mut links, &rect(6..10, 0..4), 30.0, 2);
        // Two more far off, as near and as high, but joined by the grid already
        floor(&mut places, &mut links, &rect(0..4, 100..104), 0.0, 3);
        floor(&mut places, &mut links, &rect(6..10, 100..104), 30.0, 4);
        let (i, j) = (places.iter().position(|p| p.0 == cell(3, 100, 0.0)).unwrap() as u32, places.iter().position(|p| p.0 == cell(6, 100, 30.0)).unwrap() as u32);
        links.push((i, j, None));
        links.push((j, i, None));
        let grid = Grid::from_parts(&places, &links);
        let mut mesh = NavMesh::build(&grid);
        let (a, b) = (mesh.poly_of(0).unwrap(), mesh.poly_of(16).unwrap());
        assert!(!mesh.joined(a, b));
        let before = mesh.links.len();
        // The floor rises from 0 to 30 halfway across the gap
        let ground = |x: f32, _: f32, _: f32| Some(if x < 200.0 { 0.0 } else { 30.0 });
        let added = mesh.add_probes_with(&grid, &LIM, |i, j| walk_probe(grid.at(i), grid.at(j), &LIM, ground, |_| true));
        assert_eq!(added, 2, "one each way: {:?}", mesh.links);
        assert_eq!(mesh.links.len(), before + added);
        assert!(mesh.joined(a, b));
        let probes: Vec<_> = mesh.links.iter().filter(|l| matches!(l.kind, LinkKind::Probe { .. })).collect();
        assert_eq!(probes.len(), added);
        // The nearest pair, straight across the gap at its nearest (a row of the two floors' edges)
        for l in &probes {
            assert!((flat(l.a, l.b) - 3.0 * CELL).abs() < 0.01, "{l:?}");
        }
        for l in &probes {
            assert!([(a, b), (b, a)].contains(&(l.from, l.to)), "{l:?}");
            assert!(flat(l.a, l.b) >= LIM.min && flat(l.a, l.b) <= LIM.max, "{l:?}");
        }
        assert!(probes.iter().any(|l| l.from == a) && probes.iter().any(|l| l.from == b), "each way");
        // Links stay in order of their polygon, and each polygon's own are found
        for (k, l) in mesh.links.iter().enumerate() {
            assert!(mesh.links_from(l.from).contains(l), "link {k}");
        }
        // Nothing was added again on a second pass: they are joined now
        assert_eq!(mesh.add_probes_with(&grid, &LIM, |_, _| true), 0);
    }

    #[test]
    fn a_path_takes_a_probe_link_from_place_to_place() {
        use crate::sim::tactical::route::Reached;
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..4), 0.0, 1);
        floor(&mut places, &mut links, &rect(6..10, 0..4), 30.0, 2);
        let grid = Grid::from_parts(&places, &links);
        let mut mesh = NavMesh::build(&grid);
        mesh.add_probes_with(&grid, &LIM, |_, _| true);
        let (a, b) = (mesh.poly_of(0).unwrap(), mesh.poly_of(16).unwrap());
        let (from, to) = (cell(0, 0, 0.0), cell(9, 3, 30.0));
        let path = mesh.route((a, from), (Some(b), to), &[], |_| true, |_, _| true);
        assert_eq!(path.reached, Reached::Goal, "{path:?}");
        let k = path.points.iter().position(|p| matches!(p.via, Some(LinkKind::Probe { .. }))).expect("over the probe");
        // From one of the probe's places to the other, both on their floors
        let l = mesh.links.iter().find(|l| matches!(l.kind, LinkKind::Probe { .. }) && l.b == path.points[k].at).expect("a probe's far place");
        assert_eq!(path.points[k - 1].at, l.a, "{path:?}");
        assert_eq!(path.points.last().unwrap().at, to);
    }

    #[test]
    fn a_probe_that_fails_both_ways_adds_nothing() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..4), 0.0, 1);
        floor(&mut places, &mut links, &rect(6..10, 0..4), 30.0, 2);
        let grid = Grid::from_parts(&places, &links);
        let mut mesh = NavMesh::build(&grid);
        assert_eq!(mesh.add_probes_with(&grid, &LIM, |_, _| false), 0);
        assert!(!mesh.joined(mesh.poly_of(0).unwrap(), mesh.poly_of(16).unwrap()));
    }

    #[test]
    fn a_long_seam_gets_a_hop_each_way_in_every_block() {
        // Two floors 40 cells long side by side, 80 apart, each three polygons (16, 16 and 8)
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..40, 0..2), 0.0, 1);
        floor(&mut places, &mut links, &rect(0..40, 4..6), 0.0, 2);
        let grid = Grid::from_parts(&places, &links);
        let mut mesh = NavMesh::build(&grid);
        mesh.add_probes_with(&grid, &LIM, |_, _| true);
        let span = (LIM.max / CELL).ceil() as i32;
        let near = cell(0, 1, 0.0)[2];
        for block in 0..(40 + span - 1) / span {
            let in_block = |at: V3| (at[0] / CELL).floor() as i32 / span == block;
            for (side, other) in [(1, 2), (2, 1)] {
                let hops: Vec<_> = mesh.links.iter().filter(|l| matches!(l.kind, LinkKind::Probe { .. }) && mesh.polys[l.from as usize].room == side
                    && mesh.polys[l.to as usize].room == other && in_block(if side == 1 { l.a } else { l.b })).collect();
                assert_eq!(hops.len(), 1, "block {block}, room {side} to {other}: {hops:?}");
                // From the near floor's edge row, straight across
                let start = if side == 1 { hops[0].a } else { hops[0].b };
                assert_eq!(start[2], near, "{hops:?}");
            }
        }
    }

    #[test]
    fn a_probe_across_a_doorway_carries_it_and_costs_what_a_shut_door_does() {
        use crate::sim::tactical::route::Reached;
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..20, 0..2), 0.0, 1);
        floor(&mut places, &mut links, &rect(0..20, 4..6), 0.0, 2);
        let grid = Grid::from_parts(&places, &links);
        let mut mesh = NavMesh::build(&grid);
        mesh.add_probes_with(&grid, &LIM, |_, _| true);
        let before = mesh.fingerprint();
        // Doorway 7 spans the first block of the seam only
        mesh.tag_probe_doorways(|from, to, a, b| ((from != to && a[0] < LIM.max && b[0] < LIM.max).then_some(7), None));
        assert_ne!(mesh.fingerprint(), before);
        let doors: Vec<_> = mesh.links.iter().filter(|l| l.kind == LinkKind::Probe { door: Some(7), swing: None }).collect();
        assert_eq!(doors.len(), 2, "one each way: {:?}", mesh.links);
        let (start, goal) = (cell(2, 0, 0.0), cell(2, 5, 0.0));
        let on = |room: u32, at: V3| (0..mesh.polys.len() as u32).find(|&p| mesh.polys[p as usize].room == room && mesh.contains(p, at[0], at[2])).unwrap();
        let (a, b) = (on(1, start), on(2, goal));
        let via = |shut: &[bool]| {
            let path = mesh.route((a, start), (Some(b), goal), shut, |_| true, |_, _| true);
            assert_eq!(path.reached, Reached::Goal, "{path:?}");
            path.points.iter().find_map(|p| p.via).unwrap()
        };
        // Open, the nearer probe through the doorway; shut, the next one along, 150 farther
        assert_eq!(via(&[]), LinkKind::Probe { door: Some(7), swing: None });
        let mut shut = vec![false; 8];
        shut[7] = true;
        assert_eq!(via(&shut), LinkKind::Probe { door: None, swing: None });
    }

    #[test]
    fn a_leaf_that_only_swings_over_a_probe_costs_nothing_shut_or_open() {
        use crate::sim::tactical::route::Reached;
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..20, 0..2), 0.0, 1);
        floor(&mut places, &mut links, &rect(0..20, 4..6), 0.0, 2);
        let grid = Grid::from_parts(&places, &links);
        let mut mesh = NavMesh::build(&grid);
        mesh.add_probes_with(&grid, &LIM, |_, _| true);
        let plain = mesh.fingerprint();
        // Door 3 (in portal 7) swings open over the first block's probes, crossing no doorway
        mesh.tag_probe_doorways(|from, to, a, b| (None, (from != to && a[0] < LIM.max && b[0] < LIM.max).then_some(3)));
        assert_ne!(mesh.fingerprint(), plain, "the swing is in the fingerprint");
        let (start, goal) = (cell(2, 0, 0.0), cell(2, 5, 0.0));
        let on = |room: u32, at: V3| (0..mesh.polys.len() as u32).find(|&p| mesh.polys[p as usize].room == room && mesh.contains(p, at[0], at[2])).unwrap();
        let (a, b) = (on(1, start), on(2, goal));
        for shut in [vec![false; 8], vec![true; 8]] {
            let path = mesh.route((a, start), (Some(b), goal), &shut, |_| true, |_, _| true);
            assert_eq!(path.reached, Reached::Goal, "{path:?}");
            assert_eq!(path.points.iter().find_map(|p| p.via), Some(LinkKind::Probe { door: None, swing: Some(3) }), "shut {shut:?}: {path:?}");
        }
    }

    #[test]
    fn a_probe_blocked_at_the_nearest_pair_takes_the_next() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..4), 0.0, 1);
        floor(&mut places, &mut links, &rect(6..10, 0..4), 30.0, 2);
        let grid = Grid::from_parts(&places, &links);
        let mut mesh = NavMesh::build(&grid);
        // A post in the first row of the gap
        let row = cell(0, 0, 0.0)[2];
        assert_eq!(mesh.add_probes_with(&grid, &LIM, |i, j| grid.at(i)[2] != row && grid.at(j)[2] != row), 2);
        for l in mesh.links.iter().filter(|l| matches!(l.kind, LinkKind::Probe { .. })) {
            assert_eq!((l.a[2], l.b[2]), (cell(0, 1, 0.0)[2], cell(0, 1, 0.0)[2]), "{l:?}");
        }
    }

    #[test]
    fn probe_links_are_the_same_from_the_grid_in_another_order() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..4), 0.0, 1);
        floor(&mut places, &mut links, &rect(6..10, 0..4), 30.0, 2);
        floor(&mut places, &mut links, &rect(0..4, 7..9), 0.0, 3);
        let n = places.len() as u32;
        let back_places: Vec<_> = places.iter().rev().copied().collect();
        let back_links: Vec<_> = links.iter().rev().map(|&(i, j, t)| (n - 1 - i, n - 1 - j, t)).collect();
        let (forward, backward) = (Grid::from_parts(&places, &links), Grid::from_parts(&back_places, &back_links));
        let build = |grid: &Grid| {
            let mut mesh = NavMesh::build(grid);
            mesh.add_probes_with(grid, &LIM, |_, _| true);
            mesh
        };
        let (a, b) = (build(&forward), build(&backward));
        assert!(a.links.iter().any(|l| matches!(l.kind, LinkKind::Probe { .. })));
        assert_eq!(a.links, b.links);
        assert_eq!(a.fingerprint(), b.fingerprint());
    }

    /// The squad's grid of level `name` (from its mission spawns and bases), or none without
    /// its data
    fn level(name: &str) -> Option<(crate::sim::Sim, Grid)> {
        let path = format!("data/map/{name}/{name}.map");
        if !std::path::Path::new(&path).exists() {
            eprintln!("SKIPPED: no {path}");
            return None;
        }
        Some(squad_grid(&path))
    }

    fn squad_grid(path: &str) -> (crate::sim::Sim, Grid) {
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        let grid = crate::net::tactics::Navigation::for_squad(&sim, path, None).grid;
        (sim, grid)
    }

    #[test]
    fn probe_links_never_go_through_a_wall() {
        for name in ["rm05", "cl11"] {
            let Some((sim, grid)) = level(name) else { continue };
            let mesh = NavMesh::with_probes(&grid, &sim);
            let probes: Vec<_> = mesh.links.iter().filter(|l| matches!(l.kind, LinkKind::Probe { .. })).collect();
            println!("{name}: probe links={}", probes.len());
            let bad: Vec<String> = probes.iter().filter(|l| !grid.leg_fits(&sim.world, l.a, l.b))
                .map(|l| format!("{l:?}: {}", grid.leg_misfit(&sim.world, l.a, l.b))).collect();
            assert!(bad.is_empty(), "{name}: {} probe links through a wall:\n{}", bad.len(), bad.join("\n"));
        }
    }

    #[test]
    fn every_probe_through_a_doorway_carries_it() {
        for name in ["rm05", "cl11", "cl04"] {
            let Some((sim, grid)) = level(name) else { continue };
            let mesh = NavMesh::with_probes(&grid, &sim);
            let through = probes_through_doors(&mesh, &sim);
            let carried = through.iter().filter(|t| t.carried).count();
            println!("{name}: probe links through a doorway={} carried={carried}", through.len());
            let wrong: Vec<_> = through.iter().filter(|t| !t.carried).map(|t| (&mesh.links[t.link], t, t.leaf.map(|d| (sim.doors[d].portal, sim.doors[d].rooms.clone())))).collect();
            assert_eq!(carried, through.len(), "{name}: {} not carried, the first: {:?}", wrong.len(), &wrong[..wrong.len().min(6)]);
        }
    }

    /// Every installed level: each polygon in one room record, every probe and the legs of 16
    /// mesh paths a body fits along (a doorway's grid edge, crossed in halves, and a climb
    /// excepted), no probe through a doorway the grid did not link, and the largest part under
    /// `MAX_EXPANDED` polygons. Prints one line a level. Run on the build machine with `--ignored`.
    #[test]
    #[ignore]
    fn survey_every_level_mesh() {
        use crate::sim::tactical::route::{lerp, MAX_EXPANDED};
        use crate::sim::tactical::rooms::Rooms;
        let (mut failures, mut over) = (Vec::new(), Vec::new());
        for (_, _, path) in crate::levels::list_levels() {
            let path = path.to_string_lossy().into_owned();
            let (sim, grid) = squad_grid(&path);
            let began = std::time::Instant::now();
            let mesh = NavMesh::with_probes(&grid, &sim);
            let rooms = Rooms::build(&sim, &mesh);
            let ms = began.elapsed().as_secs_f64() * 1000.0;
            // Each polygon in one room's record, its own
            let mut held = vec![0; mesh.polys.len()];
            for r in &rooms.rooms {
                for &p in &r.polys {
                    held[p as usize] += 1;
                    if mesh.polys[p as usize].room != r.room {
                        failures.push(format!("{path}: poly {p} of room {} in room {}'s record", mesh.polys[p as usize].room, r.room));
                    }
                }
            }
            if let Some(p) = held.iter().position(|&h| h != 1) {
                failures.push(format!("{path}: poly {p} in {} room records", held[p]));
            }
            let probes: Vec<_> = mesh.links.iter().filter(|l| matches!(l.kind, LinkKind::Probe { .. })).collect();
            for l in &probes {
                if !grid.leg_fits(&sim.world, l.a, l.b) {
                    failures.push(format!("{path}: probe {l:?}: {}", grid.leg_misfit(&sim.world, l.a, l.b)));
                }
            }
            // 16 paths, from the front of the grid's list to the back
            let mut halves: std::collections::BTreeSet<[u32; 6]> = std::collections::BTreeSet::new();
            let bits = |p: V3, q: V3| [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), q[0].to_bits(), q[1].to_bits(), q[2].to_bits()];
            for k in 0..mesh.links.len() {
                for &(p, q) in mesh.doorway_steps(k) {
                    let m = lerp(p, q, 0.5);
                    halves.insert(bits(p, m));
                    halves.insert(bits(m, q));
                }
            }
            let points: Vec<(V3, u32)> = grid.points().step_by((grid.len() / 16).max(1)).map(|(_, at, room)| (at, room)).collect();
            let (mut legs, mut paths) = (0, 0);
            for ((from, a), (to, b)) in points.iter().copied().zip(points.iter().rev().copied()).take(16) {
                let Some(way) = mesh.path(&grid, &sim.world, from, &[a], to, &[b], &[]) else { continue };
                paths += 1;
                for w in way.points.windows(2) {
                    if matches!(w[1].via, Some(LinkKind::Ladder { .. } | LinkKind::Probe { .. })) {
                        continue;
                    }
                    let doorway = matches!(w[0].via, Some(LinkKind::Doorway(_))) || matches!(w[1].via, Some(LinkKind::Doorway(_)));
                    if doorway && halves.contains(&bits(w[0].at, w[1].at)) {
                        continue;
                    }
                    legs += 1;
                    if !grid.leg_fits(&sim.world, w[0].at, w[1].at) {
                        failures.push(format!("{path}: leg {w:?}: {}", grid.leg_misfit(&sim.world, w[0].at, w[1].at)));
                    }
                }
            }
            let doors = probes_through_doors(&mesh, &sim);
            for t in doors.iter().filter(|t| !t.carried) {
                failures.push(format!("{path}: probe {:?} through a doorway it does not carry: {t:?}", mesh.links[t.link]));
            }
            let most = mesh.largest_part();
            if most >= MAX_EXPANDED {
                over.push(format!("{path}: {most}"));
            }
            println!("{path}: places={} polys={} links={} probes={} through_doors={} paths={paths} legs={legs} largest_part={most} build_ms={ms:.1} bytes={}",
                grid.len(), mesh.polys.len(), mesh.links.len(), probes.len(), doors.len(), mesh.estimated_bytes());
        }
        for f in &failures {
            println!("FAIL {f}");
        }
        for o in &over {
            println!("OVER MAX_EXPANDED {o}");
        }
        assert!(failures.is_empty() && over.is_empty(), "{} failures, {} levels over MAX_EXPANDED", failures.len(), over.len());
    }

    #[test]
    fn the_door_tags_are_the_same_with_the_doors_open_or_shut() {
        let path = "data/map/cl04/cl04.map";
        if !std::path::Path::new(path).exists() {
            eprintln!("SKIPPED: no {path}");
            return;
        }
        let build = |open: &dyn Fn(&mut crate::sim::Sim)| {
            let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
            let mut sim = crate::net::setup::build_sim(&setup).unwrap();
            open(&mut sim);
            let grid = crate::net::tactics::Navigation::for_squad(&sim, path, None).grid;
            let mesh = NavMesh::with_probes(&grid, &sim);
            let tagged = mesh.links.iter().filter(|l| matches!(l.kind, LinkKind::Probe { door: Some(_), .. })).count();
            (grid.len(), mesh.fingerprint(), tagged)
        };
        let shut = build(&|_| {});
        let one = build(&|sim| {
            sim.door_states[0].open = 1.0;
            sim.world.set_door_open(0, 1.0);
        });
        let all = build(&|sim| sim.set_doors_open(1.0));
        println!("cl04: places, mesh fingerprint and probes carrying a door: shut {shut:?}, door 0 open {one:?}, all open {all:?}");
        assert!(shut.2 > 0, "no probe on cl04 carries a door");
        assert_eq!(one, shut, "door 0 open");
        assert_eq!(all, shut, "every door open");
    }

    /// The unit normal of the flat polygon `corners` (in any order): the largest cross product
    /// of two corners taken from the first
    fn polygon_normal(corners: &[V3]) -> Option<V3> {
        let o = *corners.first()?;
        let mut best = ([0.0f32; 3], 0.0f32);
        for i in 1..corners.len() {
            for j in i + 1..corners.len() {
                let (u, v) = ([0, 1, 2].map(|a| corners[i][a] - o[a]), [0, 1, 2].map(|a| corners[j][a] - o[a]));
                let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                if l > best.1 {
                    best = (n, l);
                }
            }
        }
        (best.1 > 1e-3).then(|| best.0.map(|v| v / best.1))
    }

    /// Whether the segment from `p` to `q` passes through the flat polygon `corners` (in any
    /// order): the plane from `polygon_normal`, the point where the segment meets it, and that
    /// point inside the corners taken round their middle, or within `EDGE` of their outline (the
    /// game's own test allows a unit). Apart from `Visibility`'s own test.
    fn through_polygon(corners: &[V3], p: V3, q: V3) -> bool {
        const EDGE: f32 = 1.0;
        if corners.len() < 3 {
            return false;
        }
        let k = corners.len() as f32;
        let c = [0, 1, 2].map(|a| corners.iter().map(|v| v[a]).sum::<f32>() / k);
        let Some(n) = polygon_normal(corners) else { return false };
        let side = |x: V3| (x[0] - c[0]) * n[0] + (x[1] - c[1]) * n[1] + (x[2] - c[2]) * n[2];
        let (sp, sq) = (side(p), side(q));
        if sp * sq > 0.0 || sp == sq {
            return false;
        }
        let t = sp / (sp - sq);
        let hit = [0, 1, 2].map(|a| p[a] + (q[a] - p[a]) * t);
        // Into the plane's two axes, the corners in turn round the middle
        let drop = (0..3).max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs())).unwrap();
        let (u, v) = match drop { 0 => (1, 2), 1 => (0, 2), _ => (0, 1) };
        let mut ring: Vec<(f32, f32)> = corners.iter().map(|x| (x[u], x[v])).collect();
        ring.sort_by(|a, b| (a.1 - c[v]).atan2(a.0 - c[u]).total_cmp(&(b.1 - c[v]).atan2(b.0 - c[u])));
        let (hx, hy) = (hit[u], hit[v]);
        let mut inside = false;
        let mut near = f32::INFINITY;
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            if (a.1 > hy) != (b.1 > hy) && hx < a.0 + (hy - a.1) * (b.0 - a.0) / (b.1 - a.1) {
                inside = !inside;
            }
            let (ex, ey) = (b.0 - a.0, b.1 - a.1);
            let t = (((hx - a.0) * ex + (hy - a.1) * ey) / (ex * ex + ey * ey).max(1e-6)).clamp(0.0, 1.0);
            near = near.min(((a.0 + ex * t - hx).powi(2) + (a.1 + ey * t - hy).powi(2)).sqrt());
        }
        inside || near <= EDGE
    }

    #[test]
    fn through_polygon_finds_a_segment_through_a_doorway() {
        let door = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 200.0, 0.0], [0.0, 200.0, 0.0]];
        assert!(through_polygon(&door, [50.0, 80.0, -40.0], [50.0, 80.0, 40.0]));
        assert!(!through_polygon(&door, [150.0, 80.0, -40.0], [150.0, 80.0, 40.0]));
        assert!(!through_polygon(&door, [50.0, 80.0, 10.0], [50.0, 80.0, 40.0]));
        // In any order of the corners
        let mixed = [door[0], door[2], door[1], door[3]];
        assert!(through_polygon(&mixed, [50.0, 150.0, 40.0], [50.0, 150.0, -40.0]));
    }

    /// For each level: the probes that cross an upright portal at a body's knee, middle or eye
    /// (`through_polygon` over the level's portals as loaded, apart from `Visibility`), against
    /// their tags. A probe that crosses a portal with a door carries one of those; one that
    /// crosses only portals with no door carries one of them, or the portal of a door whose shut
    /// leaf is on it; one that crosses none carries only the portal of such a door;
    /// `swing` is the first door not in the `door` doorway whose leaf, shut or open, is on it.
    #[test]
    fn probe_doorways_agree_with_an_independent_count() {
        for name in ["rm05", "cl11", "cl04", "cl16"] {
            let Some((sim, grid)) = level(name) else { continue };
            let mesh = NavMesh::with_probes(&grid, &sim);
            let p = *sim.world.params();
            let heights = [p.step_up + 1.0, 0.5 * p.body_height(false), p.eye(false)];
            let portals: Vec<(usize, Vec<V3>)> = sim.level.portals().iter().enumerate()
                .map(|(i, q)| (i, q.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect::<Vec<V3>>()))
                .filter(|(_, c)| upright(c)).collect();
            let has_door = |d: usize| (0..sim.doors.len()).any(|k| sim.doors[k].portal == Some(d));
            let shut_leaf = |d: usize, l: &crate::sim::tactical::mesh::Link| (0..sim.doors.len())
                .any(|k| sim.doors[k].portal == Some(d) && sim.world.leaf_blocks(l.a, l.b, k, 0.0));
            let (mut probes, mut crossing, mut agree, mut by_leaf, mut swings) = (0, 0, 0, 0, 0);
            let mut wrong: Vec<String> = Vec::new();
            for l in mesh.links.iter() {
                let LinkKind::Probe { door, swing } = l.kind else { continue };
                probes += 1;
                let crossed: Vec<usize> = portals.iter().filter(|(_, c)| heights.iter().any(|&h| {
                    through_polygon(c, [l.a[0], l.a[1] + h, l.a[2]], [l.b[0], l.b[1] + h, l.b[2]])
                })).map(|(i, _)| *i).collect();
                let door = door.map(|d| d as usize);
                if !crossed.is_empty() {
                    crossing += 1;
                    let doored = crossed.iter().any(|&c| has_door(c));
                    match door {
                        Some(d) if crossed.contains(&d) && (has_door(d) || !doored) => agree += 1,
                        Some(d) if !doored && shut_leaf(d, l) => by_leaf += 1,
                        _ => wrong.push(format!("{:?}->{:?} crosses {crossed:?}, carries {door:?}", l.a, l.b)),
                    }
                } else if let Some(d) = door {
                    if shut_leaf(d, l) {
                        by_leaf += 1;
                    } else {
                        wrong.push(format!("{:?}->{:?} crosses none, carries {d} with no shut leaf on it", l.a, l.b));
                    }
                }
                // The first leaf on the leg, shut or open, of a door not in the doorway `door` is
                let other = (0..sim.doors.len()).find(|&k| sim.doors[k].portal.is_none_or(|q| Some(q) != door)
                    && (sim.world.leaf_blocks(l.a, l.b, k, 0.0) || sim.world.leaf_blocks(l.a, l.b, k, 1.0)));
                if swing.map(|k| k as usize) != other {
                    wrong.push(format!("{:?}->{:?} swing {swing:?}, the first other leaf on it {other:?}", l.a, l.b));
                }
                swings += usize::from(swing.is_some());
            }
            let tagged = mesh.links.iter().filter(|l| matches!(l.kind, LinkKind::Probe { door: Some(_), .. })).count();
            println!("{name}: probes={probes} door={tagged} crossing_a_portal={crossing} carry_one_crossed={agree} door_by_shut_leaf={by_leaf} swing={swings} wrong={}", wrong.len());
            for w in wrong.iter().take(8) {
                println!("{name}: wrong {w}");
            }
            assert!(wrong.is_empty(), "{name}: {} probes tagged against the rule", wrong.len());
        }
    }

    /// Whether a portal's corners stand upright (a doorway, not a hatch in a floor)
    fn upright(c: &[V3]) -> bool {
        polygon_normal(c).is_some_and(|n| n[1].abs() <= 0.5)
    }

    /// For each level, a sample of its probe links walked by a body as the game moves a player
    /// (running toward the far end, turning toward it each tick, the doors as loaded): each must
    /// end on the far place within four seconds. A probe through a door is walked again with the
    /// doors open if the shut door stopped it.
    #[test]
    fn a_body_walks_the_probe_links() {
        use crate::collision::Player;
        for name in ["rm05", "cl16"] {
            let Some((mut sim, grid)) = level(name) else { continue };
            let mesh = NavMesh::with_probes(&grid, &sim);
            let probes: Vec<(V3, V3, Option<u32>)> = mesh.links.iter().filter_map(|l| match l.kind {
                LinkKind::Probe { door, .. } => Some((l.a, l.b, door)),
                _ => None,
            }).collect();
            let every = (probes.len() / 40).max(1);
            let sample: Vec<_> = probes.iter().copied().step_by(every).collect();
            sim.respawn = false;
            sim.god = true;
            let slot = sim.add_player(sample.first().map_or([0.0; 3], |s| s.0)).expect("a player");
            let walk = |sim: &mut crate::sim::Sim, a: V3, b: V3| -> (bool, V3) {
                sim.players[slot].player = Player::new(a);
                sim.players[slot].drop_peek();
                // He did not walk here: no way up of the last walk slows him
                sim.players[slot].climb = Default::default();
                for _ in 0..(4.0 / crate::sim::TICK) as usize {
                    let at = sim.players[slot].player.pos;
                    if flat(at, b) <= 15.0 && (at[1] - b[1]).abs() <= STEP {
                        return (true, at);
                    }
                    if at[1] < a[1].min(b[1]) - 100.0 {
                        return (false, at);
                    }
                    let mut input = crate::sim::Input { forward: true, run: true, ..Default::default() };
                    input.set_look(crate::net::bot::yaw_of([b[0] - at[0], b[1] - at[1], b[2] - at[2]]), 0.0);
                    let mut inputs = vec![crate::sim::Input::default(); sim.players.len()];
                    inputs[slot] = input;
                    sim.tick(&inputs, crate::sim::TICK);
                }
                (false, sim.players[slot].player.pos)
            };
            let mut failed = Vec::new();
            let mut opened = 0;
            for &(a, b, door) in &sample {
                let (ok, end) = walk(&mut sim, a, b);
                if ok {
                    continue;
                }
                if door.is_some() {
                    let loaded: Vec<f32> = sim.door_states.iter().map(|s| s.open).collect();
                    sim.set_doors_open(1.0);
                    let (again, _) = walk(&mut sim, a, b);
                    for (i, open) in loaded.into_iter().enumerate() {
                        sim.door_states[i].open = open;
                        sim.door_states[i].opening = open > 0.5;
                        sim.world.set_door_open(i, open);
                    }
                    if again {
                        opened += 1;
                        continue;
                    }
                }
                failed.push((a, b, door, end, flat(end, b)));
            }
            println!("{name}: probe links={} walked={} of them through an opened door={opened} failed={}", probes.len(), sample.len(), failed.len());
            for f in &failed {
                println!("{name}: not walked {f:?}");
            }
            assert!(failed.len() * 10 <= sample.len(), "{name}: {} of {} sampled probes a body cannot walk", failed.len(), sample.len());
        }
    }
}
