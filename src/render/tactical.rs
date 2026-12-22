//! What the debug views of the tactical maps draw, as coloured lines: the nav mesh's polygons and
//! links and a way over it (`r_navmesh`), the cover points and door edges (`r_cover`), and the
//! teams' contacts (`r_sightings`). Only the choice of lines is here; `effects::draw_outlines`
//! issues them.

use rogue_reborn::sim::nav::CELL;
use rogue_reborn::sim::tactical::cover::yaw_dir;
use rogue_reborn::sim::tactical::mesh::{LinkKind, NavMesh};
use rogue_reborn::sim::tactical::rooms::{DoorEdge, CHEST};
use rogue_reborn::sim::tactical::sightings::{SightingStore, Sense};
use rogue_reborn::sim::tactical::TacticalState;
use rogue_reborn::sim::Sim;
use crate::state::Toggles;

type V3 = [f32; 3];
pub type Line = (V3, V3, [f32; 3]);

/// The polygons' outlines, by their group (the part of the level they join), in turn
pub const GROUP_COLOURS: [[f32; 3]; 8] = [
    [0.95, 0.45, 0.45],
    [0.45, 0.9, 0.45],
    [0.55, 0.55, 1.0],
    [1.0, 0.7, 0.35],
    [0.75, 0.5, 1.0],
    [0.35, 0.75, 0.6],
    [0.8, 0.8, 0.5],
    [0.95, 0.55, 0.85],
];
pub const DOORWAY: [f32; 3] = [0.0, 1.0, 1.0];
pub const LADDER: [f32; 3] = [1.0, 1.0, 0.0];
pub const PANE: [f32; 3] = [0.55, 0.8, 1.0];
pub const PROBE: [f32; 3] = [1.0, 0.0, 1.0];
pub const PATH: [f32; 3] = [1.0, 1.0, 1.0];
pub const CORNER: [f32; 3] = [1.0, 0.0, 0.0];
pub const COVER_HIGH: [f32; 3] = [0.1, 0.95, 0.1];
pub const COVER_LOW: [f32; 3] = [1.0, 0.9, 0.1];
pub const FRAME: [f32; 3] = [1.0, 0.55, 0.0];
/// Drawn one pixel wide, the rest two
pub const TRACE: [f32; 3] = [0.6, 0.6, 0.6];
pub const SEEN: [f32; 3] = [1.0, 0.0, 0.0];
pub const HEARD: [f32; 3] = [1.0, 0.55, 0.0];
pub const SHOT_FROM: [f32; 3] = [0.65, 0.2, 0.9];
pub const LOST: [f32; 3] = [0.5, 0.5, 0.5];

/// Whether lines of `colour` are drawn over everything, seen through walls: the way, the door
/// edges and the contacts, which are few; the mesh, its links and the cover ticks, which fill the
/// floor, are hidden by what stands in front of them
pub fn on_top(colour: [f32; 3]) -> bool {
    [PATH, CORNER, FRAME, TRACE, SEEN, HEARD, SHOT_FROM, LOST].contains(&colour)
}

/// ours: how far over the floor the mesh's lines are drawn, so the floor does not hide them
const LIFT: f32 = 2.0;
/// ours: a cover point's upright tick, and its tick toward each blocked direction, in map units
const TICK_UP: f32 = 24.0;
const TICK_OUT: f32 = 20.0;
/// ours: half the width of a way's corner cross and of a door edge's corner cross
const SMALL_CROSS: f32 = 10.0;

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(v: V3, k: f32) -> V3 {
    [v[0] * k, v[1] * k, v[2] * k]
}

fn up(p: V3, by: f32) -> V3 {
    [p[0], p[1] + by, p[2]]
}

/// A cross of three lines through `at`, `half` each way along x, y and z
fn cross(out: &mut Vec<Line>, at: V3, half: f32, colour: [f32; 3]) {
    for k in 0..3 {
        let mut d = [0.0; 3];
        d[k] = half;
        out.push((add(at, scale(d, -1.0)), add(at, d), colour));
    }
}

/// The lines the debug views that are on draw: none when all are off. `feet` is where the way of
/// `r_navmesh 2` starts; `stores` are the teams' records of what they sensed.
pub fn tactical_lines(sim: &Sim, maps: &TacticalState, stores: &[&SightingStore], toggles: &Toggles, feet: V3) -> Vec<Line> {
    let mut out = Vec::new();
    if toggles.r_navmesh >= 1 {
        mesh_lines(&maps.maps.mesh, &mut out);
    }
    if let (2.., Some(goal)) = (toggles.r_navmesh, toggles.nav_goal) {
        path_lines(sim, maps, feet, goal, &mut out);
    }
    if toggles.r_cover {
        cover_lines(maps, &mut out);
        for edge in &maps.maps.rooms.edges {
            edge_lines(sim, edge, &mut out);
        }
    }
    if toggles.r_sightings {
        contact_lines(sim, stores, &mut out);
    }
    out
}

/// Each polygon's outline over its cells' floor (`poly_outline`), in its group's colour;
/// then the links but those over a plain border: a doorway's grid edges across it (or its ends'
/// line when it has none), a ladder's, a probe's and one shut by glass from end to end
fn mesh_lines(mesh: &NavMesh, out: &mut Vec<Line>) {
    for (k, p) in mesh.polys.iter().enumerate() {
        poly_outline(mesh, k as u32, GROUP_COLOURS[p.group as usize % GROUP_COLOURS.len()], out);
    }
    for (i, l) in mesh.links.iter().enumerate() {
        let colour = match l.kind {
            _ if !l.panes.is_empty() => PANE,
            LinkKind::Walk => continue,
            LinkKind::Doorway(_) => DOORWAY,
            LinkKind::Ladder { .. } => LADDER,
            LinkKind::Probe { .. } => PROBE,
        };
        let steps = if matches!(l.kind, LinkKind::Doorway(_)) { mesh.doorway_steps(i) } else { &[] };
        if steps.is_empty() {
            out.push((up(l.a, LIFT), up(l.b, LIFT), colour));
        }
        for &(a, b) in steps {
            out.push((up(a, LIFT), up(b, LIFT), colour));
        }
    }
}

/// Polygon `k`'s outline, round its rectangle's border half a cell at a time, level runs and
/// upright risers over its floor: a polygon over stairs is drawn on its treads, not as straight
/// lines from corner to corner, which run inside the steps and are hidden by them. The grid knows
/// a cell's floor at its middle only, and a step's edge may lie anywhere between two middles, so
/// each half cell is drawn at the higher of its own cell's floor and the floor of the cell beyond
/// its outer end: over a step's edge the line is on the higher tread or above the lower one, never
/// inside the step. A flat polygon is its four sides.
fn poly_outline(mesh: &NavMesh, k: u32, colour: [f32; 3], out: &mut Vec<Line>) {
    let p = &mesh.polys[k as usize];
    let half = CELL / 2.0;
    // A cell's floor; past the polygon's end, `height_at` gives the end cell's own
    let floor = |c: (i32, i32)| mesh.height_at(k, c.0 as f32 * CELL + half, c.1 as f32 * CELL + half) + LIFT;
    // The half cells along each side in turn, going round, as their height and their ends in half
    // cells
    let mut runs: Vec<(f32, (i32, i32), (i32, i32))> = Vec::new();
    let mut side = |cells: Vec<(i32, i32)>, mut at: (i32, i32), dir: (i32, i32)| {
        for (i, &c) in cells.iter().enumerate() {
            let before = if i > 0 { cells[i - 1] } else { c };
            let after = cells.get(i + 1).copied().unwrap_or(c);
            for y in [floor(before).max(floor(c)), floor(c).max(floor(after))] {
                let to = (at.0 + dir.0, at.1 + dir.1);
                runs.push((y, at, to));
                at = to;
            }
        }
    };
    let ((x0, z0), (x1, z1)) = (p.min, (p.max.0 + 1, p.max.1 + 1));
    side((x0..x1).map(|cx| (cx, z0)).collect(), (2 * x0, 2 * z0), (1, 0));
    side((z0..z1).map(|cz| (p.max.0, cz)).collect(), (2 * x1, 2 * z0), (0, 1));
    side((x0..x1).rev().map(|cx| (cx, p.max.1)).collect(), (2 * x1, 2 * z1), (-1, 0));
    side((z0..z1).rev().map(|cz| (x0, cz)).collect(), (2 * x0, 2 * z1), (0, -1));
    let at = |c: (i32, i32), y: f32| [c.0 as f32 * half, y, c.1 as f32 * half];
    // The loop's turns: where it rises or falls, where it rounds a corner of the rectangle
    let mut points = vec![at(runs[0].1, runs[0].0)];
    for (i, &(y, a, b)) in runs.iter().enumerate() {
        if points.last().unwrap()[1] != y {
            points.push(at(a, y));
        }
        let next = runs.get(i + 1);
        let straight_on = next.is_some_and(|n| n.0 == y && (n.2.0 - n.1.0, n.2.1 - n.1.1) == (b.0 - a.0, b.1 - a.1));
        if !straight_on {
            points.push(at(b, y));
        }
    }
    for w in points.windows(2) {
        out.push((w[0], w[1], colour));
    }
}

/// The top of the opening a door edge's frame stands in, as the level gives it: its portal's
/// highest corner, or, for a door in no portal, the top of its leaf shut
fn opening_top(sim: &Sim, e: &DoorEdge) -> f32 {
    if let Some(poly) = e.portal.map(|p| sim.visibility.polygon(p)).filter(|p| !p.is_empty()) {
        return poly.iter().map(|c| c[1]).fold(f32::MIN, f32::max);
    }
    let mut top = f32::MIN;
    for &i in &e.doors {
        let door = &sim.doors[i];
        let (lo, hi) = rogue_reborn::door::leaf_box(&sim.level, door);
        if lo[0] > hi[0] {
            continue;
        }
        for n in 0..8 {
            let corner = [0, 1, 2].map(|a| if n >> a & 1 == 0 { lo[a] } else { hi[a] });
            top = top.max(door.place(corner, 0.0)[1]);
        }
    }
    top
}

/// The way over the mesh from `feet` to `goal`, the doors as they stand (a shut one costs what
/// the grid charges), leg by leg; a red cross at each point where it bends round a wall's corner
/// and a white one at the goal, so a way that stops short shows its gap
fn path_lines(sim: &Sim, maps: &TacticalState, feet: V3, goal: V3, out: &mut Vec<Line>) {
    let grid = &maps.nav.grid;
    let mut shut = vec![false; sim.level.portals.portals.len()];
    for (d, door) in sim.doors.iter().enumerate() {
        if let Some(p) = door.portal.filter(|_| sim.door_states.get(d).is_some_and(rogue_reborn::door::counts_shut)) {
            if let Some(s) = shut.get_mut(p) {
                *s = true;
            }
        }
    }
    let (start, end) = (sim.standing_rooms(feet, None).0, sim.standing_rooms(goal, None).0);
    cross(out, up(goal, LIFT), SMALL_CROSS, PATH);
    let Some(way) = maps.maps.mesh.path(grid, &sim.world, feet, &start, goal, &end, &shut) else { return };
    let mut from = feet;
    for p in &way.points {
        out.push((up(from, LIFT), up(p.at, LIFT), PATH));
        if p.corner {
            cross(out, up(p.at, LIFT), SMALL_CROSS, CORNER);
        }
        from = p.at;
    }
}

/// Each scanned cover point with a wall beside it: an upright tick, and a tick out toward each
/// blocked direction; green with a wall high on two sides or more, yellow with less (low walls
/// only, or one high side). Unscanned points, and those open all round, draw nothing.
fn cover_lines(maps: &TacticalState, out: &mut Vec<Line>) {
    for c in &maps.cover.points {
        let Some(p) = c.probes else { continue };
        let walls = p.high | p.low;
        if walls == 0 {
            continue;
        }
        let colour = if p.high.count_ones() >= 2 { COVER_HIGH } else { COVER_LOW };
        let foot = up(c.at, LIFT);
        out.push((foot, up(foot, TICK_UP), colour));
        for k in 0..8 {
            if walls & (1 << k) != 0 {
                out.push((foot, add(foot, scale(yaw_dir(k), TICK_OUT)), colour));
            }
        }
    }
}

/// A door edge: its doorway's frame in orange, round the whole opening (the sill across the
/// edge's width, the sides and the head at the opening's top, `opening_top`), its three wall
/// traces from the inner door point at a standing chest in grey, and its two near corners as
/// orange crosses
fn edge_lines(sim: &Sim, e: &DoorEdge, out: &mut Vec<Line>) {
    let params = sim.world.params();
    let f = &e.frame;
    let tall = params.body_height(false);
    let (l, r) = (add(f.centre, scale(f.along, -f.width / 2.0)), add(f.centre, scale(f.along, f.width / 2.0)));
    let (l, r) = (up(l, LIFT), up(r, LIFT));
    // A door whose leaf has no shape to measure: a standing body's height
    let top = Some(opening_top(sim, e)).filter(|&t| t > l[1]).unwrap_or(l[1] + tall);
    let (lt, rt) = ([l[0], top, l[2]], [r[0], top, r[2]]);
    out.push((l, r, FRAME));
    out.push((l, lt, FRAME));
    out.push((r, rt, FRAME));
    out.push((lt, rt, FRAME));
    let inner = f.inside(rogue_reborn::sim::tactical::rooms::INNER);
    let start = [inner[0], f.centre[1] + CHEST * tall, inner[2]];
    let t = &e.traces;
    for (dir, len) in [(scale(f.along, -1.0), t.minus), (f.along, t.plus), (scale(f.normal, -1.0), t.deep)] {
        out.push((start, add(start, scale(dir, len)), TRACE));
    }
    for c in e.corners {
        cross(out, up(c, LIFT), SMALL_CROSS, FRAME);
    }
}

/// Each contact of each record where it was last sensed: a post from its feet to a standing
/// body's height and a cross at the chest, red seen, orange heard, purple shot from, grey once
/// lost
fn contact_lines(sim: &Sim, stores: &[&SightingStore], out: &mut Vec<Line>) {
    let params = sim.world.params();
    let tall = params.body_height(false);
    for store in stores {
        for c in store.contacts() {
            let Some(&(_, at, _)) = c.samples.last() else { continue };
            let colour = match c.how {
                _ if c.lost => LOST,
                Sense::Seen => SEEN,
                Sense::Heard => HEARD,
                Sense::ShotFrom => SHOT_FROM,
            };
            out.push((at, up(at, tall), colour));
            let chest = up(at, CHEST * tall);
            let half = params.radius * 2.0;
            out.push((add(chest, [-half, 0.0, -half]), add(chest, [half, 0.0, half]), colour));
            out.push((add(chest, [-half, 0.0, half]), add(chest, [half, 0.0, -half]), colour));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Args;
    use rogue_reborn::net::tactics::Navigation;
    use rogue_reborn::sim::tactical::cover::{CoverMap, RAYS_PER_POINT};
    use rogue_reborn::sim::tactical::sightings::{Sensed, LOST_AFTER};
    use rogue_reborn::sim::tactical::Tactical;
    use std::rc::Rc;

    /// The demo's box room with one player, and its maps as the squad builds them (cover not
    /// scanned yet); the player's feet
    fn demo() -> (Sim, TacticalState, V3) {
        let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        let feet = rogue_reborn::demo::player_spawns(1)[0];
        let me = sim.add_player(feet).expect("a slot");
        let feet = sim.players[me].player.pos;
        let nav = Navigation::for_map(&sim, "demo", None);
        let maps = Tactical::build(&sim, &nav.grid);
        let cover = CoverMap::candidates(&nav.grid, &maps.mesh, &maps.rooms, Some(feet), &sim.world);
        (sim, TacticalState { maps: Rc::new(maps), cover, nav: Rc::new(nav) }, feet)
    }

    fn off() -> Toggles {
        Toggles::new(&Args::default(), 0)
    }

    fn seen(store: &mut SightingStore, at: V3, now: f32) {
        store.sense(Sensed { by: 0, how: Sense::Seen, npc: Some(0), at, now, room: None });
    }

    #[test]
    fn nothing_is_drawn_with_the_views_off() {
        let (sim, mut maps, feet) = demo();
        maps.cover.scan_all(&sim.world, &maps.nav.grid);
        let mut store = SightingStore::new();
        seen(&mut store, feet, 1.0);
        let mut toggles = off();
        toggles.nav_goal = Some(add(feet, [200.0, 0.0, 0.0]));
        toggles.tactical_maps = true;
        assert!(tactical_lines(&sim, &maps, &[&store], &toggles, feet).is_empty());
    }

    #[test]
    fn navmesh_lines_outline_every_polygon() {
        let (sim, maps, feet) = demo();
        let mesh = &maps.maps.mesh;
        assert!(!mesh.polys.is_empty());
        let mut toggles = off();
        toggles.r_navmesh = 1;
        let lines = tactical_lines(&sim, &maps, &[], &toggles, feet);
        let outlines: Vec<&Line> = lines.iter().filter(|l| GROUP_COLOURS.contains(&l.2)).collect();
        assert_eq!(outlines.len(), 4 * mesh.polys.len());
        for (k, p) in mesh.polys.iter().enumerate() {
            let four = &outlines[4 * k..4 * k + 4];
            assert!(four.iter().all(|l| l.2 == GROUP_COLOURS[p.group as usize % 8]));
            // A closed rectangle round the polygon's cells, over its floor
            let (x0, x1) = (p.min.0 as f32 * CELL, (p.max.0 + 1) as f32 * CELL);
            let (z0, z1) = (p.min.1 as f32 * CELL, (p.max.1 + 1) as f32 * CELL);
            for i in 0..4 {
                assert_eq!(four[i].1, four[(i + 1) % 4].0, "polygon {k}: a closed loop");
                let a = four[i].0;
                assert!((a[0] == x0 || a[0] == x1) && (a[2] == z0 || a[2] == z1), "polygon {k}: {a:?}");
                assert!(a[1] >= p.y[0] && a[1] <= p.y[1] + LIFT + 0.01, "polygon {k}: on its floor");
            }
        }
        // The other lines are the links but the plain borders, each in its kind's colour
        let walks = mesh.links.iter().filter(|l| l.kind == LinkKind::Walk && l.panes.is_empty()).count();
        assert!(lines.len() - outlines.len() >= mesh.links.len() - walks);
        assert!(lines.iter().all(|l| GROUP_COLOURS.contains(&l.2) || [DOORWAY, LADDER, PANE, PROBE].contains(&l.2)));
    }

    #[test]
    fn the_way_to_the_goal_is_drawn_white_from_the_feet_at_navmesh_2_only() {
        let (sim, maps, feet) = demo();
        let mut toggles = off();
        let goal = maps.nav.grid.at(maps.nav.grid.len() as u32 / 2);
        toggles.nav_goal = Some(goal);
        toggles.r_navmesh = 1;
        assert!(!tactical_lines(&sim, &maps, &[], &toggles, feet).iter().any(|l| l.2 == PATH));
        toggles.r_navmesh = 2;
        let lines = tactical_lines(&sim, &maps, &[], &toggles, feet);
        let way: Vec<&Line> = lines.iter().filter(|l| l.2 == PATH).collect();
        // The goal's cross, then legs from the feet, each starting where the last ended
        assert!(way.len() > 3, "{way:?}");
        let legs = &way[3..];
        assert_eq!(legs[0].0, up(feet, LIFT));
        for w in legs.windows(2) {
            assert_eq!(w[0].1, w[1].0);
        }
        let end = legs.last().unwrap().1;
        assert!((end[0] - goal[0]).abs() < 1.0 && (end[2] - goal[2]).abs() < 1.0, "it reaches the goal: {end:?} {goal:?}");
        // Without a goal there is no way
        toggles.nav_goal = None;
        assert!(!tactical_lines(&sim, &maps, &[], &toggles, feet).iter().any(|l| l.2 == PATH));
    }

    #[test]
    fn cover_lines_only_for_scanned_points() {
        let (sim, mut maps, feet) = demo();
        let mut toggles = off();
        toggles.r_cover = true;
        let is_cover = |l: &&Line| l.2 == COVER_HIGH || l.2 == COVER_LOW;
        assert_eq!(tactical_lines(&sim, &maps, &[], &toggles, feet).iter().filter(is_cover).count(), 0, "nothing scanned yet");
        // Two points scanned
        maps.cover.scan(&sim.world, &maps.nav.grid, 2 * RAYS_PER_POINT);
        let scanned: Vec<_> = maps.cover.points.iter().filter(|c| c.probes.is_some()).collect();
        assert_eq!(scanned.len(), 2);
        let lines = tactical_lines(&sim, &maps, &[], &toggles, feet);
        let ticks: Vec<&Line> = lines.iter().filter(is_cover).collect();
        let want: usize = scanned.iter().map(|c| {
            let p = c.probes.unwrap();
            let walls = p.high | p.low;
            if walls == 0 { 0 } else { 1 + walls.count_ones() as usize }
        }).sum();
        assert_eq!(ticks.len(), want);
        assert!(ticks.iter().all(|l| scanned.iter().any(|c| l.0 == up(c.at, LIFT))), "every tick starts at a scanned point");
        for c in &scanned {
            let p = c.probes.unwrap();
            let mine: Vec<&&Line> = ticks.iter().filter(|l| l.0 == up(c.at, LIFT)).collect();
            if p.high | p.low != 0 {
                let colour = if p.high.count_ones() >= 2 { COVER_HIGH } else { COVER_LOW };
                assert!(mine.iter().all(|l| l.2 == colour));
            }
        }
        // All of them, once the scan is done: a point with no wall beside it draws nothing
        maps.cover.scan_all(&sim.world, &maps.nav.grid);
        let lines = tactical_lines(&sim, &maps, &[], &toggles, feet);
        let open = maps.cover.points.iter().filter(|c| c.probes.is_some_and(|p| p.high | p.low == 0));
        for c in open {
            assert!(!lines.iter().any(|l| l.0 == up(c.at, LIFT)), "an open point at {:?}", c.at);
        }
        assert!(lines.iter().filter(is_cover).count() > ticks.len());
    }

    #[test]
    fn the_floors_lines_are_hidden_behind_walls_and_the_few_are_drawn_over() {
        assert!(GROUP_COLOURS.iter().chain(&[DOORWAY, LADDER, PANE, PROBE, COVER_HIGH, COVER_LOW]).all(|&c| !on_top(c)));
        assert!([PATH, CORNER, FRAME, TRACE, SEEN, HEARD, SHOT_FROM, LOST].iter().all(|&c| on_top(c)));
    }

    /// cl11 with the player at the foot of its stairs, and the squad's maps built there (no cache);
    /// none without the level's data
    fn cl11_stairs() -> Option<(Sim, TacticalState)> {
        let path = "data/map/cl11/cl11.map";
        if !std::path::Path::new(path).exists() {
            eprintln!("SKIPPED: no {path}");
            return None;
        }
        let setup = rogue_reborn::net::proto::Setup { map: path.into(), ..rogue_reborn::net::lab::demo_setup() };
        let sim = rogue_reborn::net::setup::build_sim(&setup).unwrap();
        let y = sim.world.ground_at(30900.0, 31395.0, 32877.0).expect("the floor at the stairs' foot");
        let feet = [30900.0, y, 31395.0];
        let nav = Navigation::for_squad(&sim, path, Some(feet));
        let maps = Tactical::build_in(&sim, &nav.grid, None);
        let cover = CoverMap::candidates(&nav.grid, &maps.mesh, &maps.rooms, Some(feet), &sim.world);
        Some((sim, TacticalState { maps: Rc::new(maps), cover, nav: Rc::new(nav) }))
    }

    /// Along a level line of polygon `k`'s outline, at the middle of each half cell: the floor
    /// of the cell beside it there (half a cell in, toward the polygon's middle), and the higher
    /// of that and the floor of the next cell along past the half cell's outer end
    fn floors_along(mesh: &NavMesh, k: u32, line: &Line) -> Vec<(f32, f32)> {
        let p = &mesh.polys[k as usize];
        let centre = [(p.min.0 + p.max.0 + 1) as f32 * CELL / 2.0, (p.min.1 + p.max.1 + 1) as f32 * CELL / 2.0];
        let inward = |m: f32, c: f32| m + (c - m).signum() * CELL / 2.0;
        // Along x (z fixed) or along z
        let along_x = line.0[2] == line.1[2];
        let (a, b) = if along_x { (line.0[0], line.1[0]) } else { (line.0[2], line.1[2]) };
        let (lo, hi) = (a.min(b), a.max(b));
        let mut out = Vec::new();
        let mut u = lo + CELL / 4.0;
        while u < hi {
            // Past the nearer end of its cell, into the next one along
            let cell_mid = ((u / CELL).floor() + 0.5) * CELL;
            let next = u + (u - cell_mid).signum() * CELL / 2.0;
            let floor = |v: f32| if along_x {
                mesh.height_at(k, v, inward(line.0[2], centre[1]))
            } else {
                mesh.height_at(k, inward(line.0[0], centre[0]), v)
            };
            out.push((floor(u), floor(u).max(floor(next))));
            u += CELL / 2.0;
        }
        out
    }

    #[test]
    fn every_outline_follows_its_floor_up_the_stairs() {
        let Some((_, maps)) = cl11_stairs() else { return };
        let mesh = &maps.maps.mesh;
        let mut stairs = 0;
        for k in 0..mesh.polys.len() as u32 {
            let p = &mesh.polys[k as usize];
            let mut lines = Vec::new();
            poly_outline(mesh, k, [1.0; 3], &mut lines);
            assert!(lines.len() >= 4, "polygon {k}");
            // A closed loop of level runs and upright risers, never a slope through the steps
            for (i, l) in lines.iter().enumerate() {
                assert_eq!(l.1, lines[(i + 1) % lines.len()].0, "polygon {k}: a closed loop");
                let upright = l.0[0] == l.1[0] && l.0[2] == l.1[2];
                assert!(upright || l.0[1] == l.1[1], "polygon {k}: a sloped line {l:?}");
                if !upright {
                    // Never under the floor beside it, and at most up to the next cell's
                    for (floor, envelope) in floors_along(mesh, k, l) {
                        assert!(l.0[1] >= floor + LIFT - 0.01, "polygon {k}: {l:?} is under its floor {floor}");
                        assert!((l.0[1] - (envelope + LIFT)).abs() < 0.01, "polygon {k}: {l:?} is not over its floor {envelope}");
                    }
                }
            }
            if p.y[1] - p.y[0] > 100.0 {
                stairs += 1;
                assert!(lines.len() > 4, "polygon {k} on the stairs steps with them");
            }
            if p.y[0] == p.y[1] {
                assert_eq!(lines.len(), 4, "polygon {k}: a flat polygon is its rectangle");
            }
        }
        assert!(stairs > 0, "cl11's stairs are in polygons");
        // The mesh itself has no hole there: every column of the flight the card climbs, its
        // whole width, has a place in a polygon
        let grid = &maps.nav.grid;
        for cz in 784..=786 {
            for cx in 773..=788 {
                let places = grid.places_in((cx, cz));
                assert!(places.iter().any(|&i| mesh.poly_of(i).is_some()), "column {cx},{cz} of the stairs");
            }
        }
    }

    #[test]
    fn a_door_frame_runs_from_the_sill_to_the_top_of_its_opening() {
        let Some((sim, maps)) = cl11_stairs() else { return };
        let edges = &maps.maps.rooms.edges;
        assert!(!edges.is_empty());
        let mut portals = 0;
        for e in edges {
            let mut lines = Vec::new();
            edge_lines(&sim, e, &mut lines);
            let top = opening_top(&sim, e);
            let sill = e.frame.centre[1] + LIFT;
            if let Some(p) = e.portal {
                portals += 1;
                let hi = sim.visibility.polygon(p).iter().map(|c| c[1]).fold(f32::MIN, f32::max);
                assert_eq!(top, hi, "portal {p}: the frame's head is the portal's top");
            }
            assert!(top > sill, "{:?}: the opening stands over its sill", e.portal);
            // The sides go up from the sill at the frame's two ends to the opening's top, and the
            // head joins them there
            let frame: Vec<&Line> = lines.iter().filter(|l| l.2 == FRAME).collect();
            let half = scale(e.frame.along, e.frame.width / 2.0);
            let (l, r) = (up(add(e.frame.centre, scale(half, -1.0)), LIFT), up(add(e.frame.centre, half), LIFT));
            let (lt, rt) = ([l[0], top, l[2]], [r[0], top, r[2]]);
            for want in [(l, r), (l, lt), (r, rt), (lt, rt)] {
                assert!(frame.iter().any(|f| (f.0, f.1) == want), "{:?}: no frame line {want:?} in {frame:?}", e.portal);
            }
        }
        assert!(portals > 0);
    }

    #[test]
    fn a_lost_contact_is_drawn_grey() {
        let (sim, maps, feet) = demo();
        let mut toggles = off();
        toggles.r_sightings = true;
        let mut store = SightingStore::new();
        let at = add(feet, [120.0, 0.0, 40.0]);
        seen(&mut store, at, 1.0);
        let lines = tactical_lines(&sim, &maps, &[&store], &toggles, feet);
        assert_eq!(lines.len(), 3, "a post and a cross");
        assert!(lines.iter().all(|l| l.2 == SEEN));
        assert_eq!(lines[0].0, at, "from its feet");
        store.tick(1.0 + LOST_AFTER + 0.1);
        assert!(store.contacts()[0].lost);
        let lines = tactical_lines(&sim, &maps, &[&store], &toggles, feet);
        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|l| l.2 == LOST));
        assert_eq!(lines[0].0, at, "where it was last");
        // Heard and shot-from contacts have their own colours
        let mut other = SightingStore::new();
        other.sense(Sensed { by: 0, how: Sense::Heard, npc: None, at: add(feet, [-400.0, 0.0, 0.0]), now: 2.0, room: None });
        other.sense(Sensed { by: 0, how: Sense::ShotFrom, npc: None, at: add(feet, [0.0, 0.0, 900.0]), now: 2.0, room: None });
        let colours: Vec<[f32; 3]> = tactical_lines(&sim, &maps, &[&other], &toggles, feet).iter().map(|l| l.2).collect();
        assert!(colours.contains(&HEARD) && colours.contains(&SHOT_FROM), "{colours:?}");
    }
}
