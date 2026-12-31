//! The walk grid's places merged into rectangles across each room's floors, and the ways from
//! rectangle to rectangle: over a border, through a doorway, up or down a ladder. A rectangle
//! is the unit later work costs and remembers things by (danger, what was seen), so it stays
//! within one room and one floor and is never larger than `MAX_SIDE` cells a side.
//!
//! Everything here comes from the grid as built from the level's own files, and the result
//! does not depend on the order of the grid's places: the rectangles are found in the order of
//! their positions, and ties break by position, then index.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::sim::nav::{self, Grid, CELL};
use crate::sim::Sim;

use super::probe::{self, ProbeLimits, PROBE_HEIGHT, PROBE_PAIRS};

type V3 = [f32; 3];

/// ours: a rectangle is at most 16 cells (640 units) a side, so the polygons stay local enough
/// for cover and room sectors to be told apart within them
pub const MAX_SIDE: usize = 16;

const NONE: u32 = u32::MAX;

/// What the indices of a mesh read back (`NavMesh::from_bytes`) must stay under: its grid's
/// places, and the level's portals, doors and ladders
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub places: usize,
    pub portals: usize,
    pub doors: usize,
    pub ladders: usize,
}

impl Bounds {
    /// Those of a mesh over `grid` in the level `sim` holds
    pub fn of(grid: &Grid, sim: &Sim) -> Bounds {
        Bounds { places: grid.len(), portals: sim.level.portals().len(), doors: sim.doors.len(), ladders: sim.ladders.len() }
    }
}

/// A rectangle of grid columns, `min` to `max` inclusive, on one floor of one room
#[derive(Clone, Debug, PartialEq)]
pub struct Poly {
    pub room: u32,
    /// The polygons joined to this one, through links either way, share its group
    pub group: u32,
    pub min: (i32, i32),
    pub max: (i32, i32),
    /// Its lowest and highest floor
    pub y: [f32; 2],
    /// The grid places, row by row from `min`: z rows, x within each
    pub cells: Vec<u32>,
}

/// How a link crosses from one polygon to the next
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LinkKind {
    /// Over the border between two polygons of one room
    Walk,
    /// Through a doorway's portal into another room
    Doorway(u32),
    /// Up or down one of the level's ladders
    Ladder { ladder: usize, up: bool },
    /// Walked from `a` to `b` where the grid has no step: a stair too steep for one, or a floor
    /// running on into a room with no portal between (see `probe`). `door` is the doorway's
    /// portal it crosses, where the grid did not link that part of it (a wide opening is
    /// linked near its middle only), or the portal of a door whose shut leaf is on it: shut or
    /// open as a doorway's link is, and charged as one. `swing` is a door (by its number) not in
    /// that doorway whose leaf, shut or fully open, is on it: it costs nothing here, and whoever takes the link
    /// checks the leaf as it stands then (see `probe::probe_tags`)
    Probe { door: Option<u32>, swing: Option<u32> },
}

impl LinkKind {
    /// Whether the link is taken from its place `a` to its place `b`, as a ladder or a probe,
    /// rather than across anywhere along a crossing
    pub fn hop(&self) -> bool {
        matches!(self, LinkKind::Ladder { .. } | LinkKind::Probe { .. })
    }
}

/// A way from polygon `from` to polygon `to`
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub from: u32,
    pub to: u32,
    pub kind: LinkKind,
    /// The ends of the crossing: a walk's shared border run, out to the end cells' outer edges,
    /// at floor height (a corner, where the polygons only touch there); a doorway's outermost
    /// crossing midpoints; a ladder's grid edge's two places; a probe's two places
    pub a: V3,
    pub b: V3,
    /// The cost beyond the leg's length: a ladder's climb, else 0
    pub extra: f32,
    /// The panes of glass on the crossing, which shut it until they break
    pub panes: Vec<u32>,
}

#[derive(Clone, PartialEq)]
pub struct NavMesh {
    pub polys: Vec<Poly>,
    pub links: Vec<Link>,
    /// Where each polygon's links begin in `links`, one more than there are polygons
    starts: Vec<u32>,
    /// The polygon holding each grid place
    place_poly: Vec<u32>,
    /// Each grid place's floor
    floor: Vec<f32>,
    /// Each doorway link's grid edges (`doorway_steps`), and where each link's begin
    steps: Vec<(V3, V3)>,
    step_starts: Vec<u32>,
}

/// The order places are taken in: across the floor row by row, then up, then by index
fn by_position(pos: &[(i32, i32, f32)], i: u32, j: u32) -> std::cmp::Ordering {
    let (p, q) = (pos[i as usize], pos[j as usize]);
    p.0.cmp(&q.0).then(p.1.cmp(&q.1)).then(p.2.total_cmp(&q.2)).then(i.cmp(&j))
}

/// The four sides of a column, as steps across the floor: +x, -x, +z, -z
const SIDES: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const PLUS_X: usize = 0;
const MINUS_X: usize = 1;
const MINUS_Z: usize = 3;

/// The border two polygons share, from a walk link's crossings: the run along the one grid line
/// its 4-neighbour crossings cross, out to the end cells' outer edges, each end at its crossing's
/// height. None when there is no such crossing or they cross more than one line.
fn border_run(grid: &Grid, edges: &[(u32, u32, f32)]) -> Option<(V3, V3)> {
    let mut mids: Vec<(usize, V3)> = Vec::new();
    for &(i, j, _) in edges {
        let ((x, z), (u, v)) = (grid.column_of(i), grid.column_of(j));
        if (x - u).abs() + (z - v).abs() != 1 {
            continue;
        }
        let (p, q) = (grid.at(i), grid.at(j));
        // Across an x border the run goes along z, and the other way round
        let along = if x != u { 2 } else { 0 };
        mids.push((along, [0, 1, 2].map(|k| (p[k] + q[k]) / 2.0)));
    }
    let &(along, first) = mids.first()?;
    let across = 2 - along;
    if mids.iter().any(|&(k, m)| k != along || m[across] != first[across]) {
        return None;
    }
    // One crossing a row of the border, as a polygon has one place a column
    let low = mids.iter().map(|m| m.1).min_by(|p, q| p[along].total_cmp(&q[along]).then(cmp_v3(p, q)))?;
    let high = mids.iter().map(|m| m.1).max_by(|p, q| p[along].total_cmp(&q[along]).then(cmp_v3(p, q)))?;
    let (mut a, mut b) = (low, high);
    a[along] -= CELL / 2.0;
    b[along] += CELL / 2.0;
    Some((a, b))
}

/// Whether the grid's edge from place `i` to `j` goes a step or more up or down: over a ledge
fn over_ledge(grid: &Grid, i: u32, j: u32) -> bool {
    (grid.at(j)[1] - grid.at(i)[1]).abs() >= nav::STEP
}

fn cmp_v3(a: &V3, b: &V3) -> std::cmp::Ordering {
    a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2]))
}

fn dist(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

impl NavMesh {
    /// The mesh over every place of `grid`
    pub fn build(grid: &Grid) -> NavMesh {
        let n = grid.len() as u32;
        let pos: Vec<(i32, i32, f32)> = (0..n).map(|i| {
            let (cx, cz) = grid.column_of(i);
            (cz, cx, grid.at(i)[1])
        }).collect();
        let column = |i: u32| (pos[i as usize].1, pos[i as usize].0);
        // The place beside each on each side that it is joined to both ways, in its room, with no
        // doorway, ladder or glass between and less than a step up or down (a way over a ledge is a
        // link, which keeps its cost and where it crosses) (the first by position if there were more)
        let mut side = vec![[NONE; 4]; n as usize];
        for i in 0..n {
            let (cx, cz) = column(i);
            for (j, _, tag) in grid.links_of(i) {
                let (x, z) = column(j);
                let Some(k) = SIDES.iter().position(|&d| d == (x - cx, z - cz)) else { continue };
                let best = side[i as usize][k];
                if tag.is_none() && grid.room_of(i) == grid.room_of(j) && grid.panes_of(i, j).is_empty()
                    && !over_ledge(grid, i, j)
                    && (best == NONE || by_position(&pos, j, best).is_lt()) {
                    side[i as usize][k] = j;
                }
            }
        }
        let one_way = side.clone();
        for i in 0..n as usize {
            for k in 0..4 {
                let j = one_way[i][k];
                if j != NONE && one_way[j as usize][k ^ 1] != i as u32 {
                    side[i][k] = NONE;
                }
            }
        }
        // Sheets: each room's places flooded over those joins, one place a column
        let mut order: Vec<u32> = (0..n).collect();
        order.sort_by(|&i, &j| grid.room_of(i).cmp(&grid.room_of(j)).then(by_position(&pos, i, j)));
        let mut sheet_of = vec![NONE; n as usize];
        let mut sheets: Vec<Vec<u32>> = Vec::new();
        for &seed in &order {
            if sheet_of[seed as usize] != NONE {
                continue;
            }
            let s = sheets.len() as u32;
            let mut columns = std::collections::HashSet::from([column(seed)]);
            let mut members = vec![seed];
            sheet_of[seed as usize] = s;
            let mut todo = VecDeque::from([seed]);
            while let Some(i) = todo.pop_front() {
                let mut next: Vec<u32> = side[i as usize].iter().copied().filter(|&j| j != NONE).collect();
                next.sort_by(|&a, &b| by_position(&pos, a, b));
                for j in next {
                    if sheet_of[j as usize] == NONE && columns.insert(column(j)) {
                        sheet_of[j as usize] = s;
                        members.push(j);
                        todo.push_back(j);
                    }
                }
            }
            sheets.push(members);
        }
        // Rectangles: grown along x from each free cell, then along z a whole row at a time
        let mut place_poly = vec![NONE; n as usize];
        let mut polys: Vec<Poly> = Vec::new();
        for mut members in sheets {
            members.sort_by(|&a, &b| by_position(&pos, a, b));
            let at: HashMap<(i32, i32), u32> = members.iter().map(|&i| (column(i), i)).collect();
            let free = |place_poly: &[u32], c: (i32, i32)| at.get(&c).copied().filter(|&i| place_poly[i as usize] == NONE);
            for &first in &members {
                if place_poly[first as usize] != NONE {
                    continue;
                }
                let (x0, z0) = column(first);
                let mut w = 1;
                while w < MAX_SIDE as i32 {
                    match free(&place_poly, (x0 + w, z0)) {
                        Some(q) if side[at[&(x0 + w - 1, z0)] as usize][PLUS_X] == q => w += 1,
                        _ => break,
                    }
                }
                let mut h = 1;
                while h < MAX_SIDE as i32 && (0..w).all(|dx| {
                    let Some(q) = free(&place_poly, (x0 + dx, z0 + h)) else { return false };
                    let joins = side[q as usize];
                    joins[MINUS_Z] == at[&(x0 + dx, z0 + h - 1)] && (dx == 0 || joins[MINUS_X] == at[&(x0 + dx - 1, z0 + h)])
                }) {
                    h += 1;
                }
                let cells: Vec<u32> = (0..h).flat_map(|dz| (0..w).map(move |dx| (x0 + dx, z0 + dz))).map(|c| at[&c]).collect();
                let k = polys.len() as u32;
                for &c in &cells {
                    place_poly[c as usize] = k;
                }
                let heights = cells.iter().map(|&c| pos[c as usize].2);
                let y = [heights.clone().fold(f32::INFINITY, f32::min), heights.fold(f32::NEG_INFINITY, f32::max)];
                polys.push(Poly { room: grid.room_of(first), group: 0, min: (x0, z0), max: (x0 + w - 1, z0 + h - 1), y, cells });
            }
        }
        // In the order of their positions, whatever the grid's order
        let mut sorted: Vec<u32> = (0..polys.len() as u32).collect();
        sorted.sort_by(|&a, &b| {
            let (p, q) = (&polys[a as usize], &polys[b as usize]);
            p.room.cmp(&q.room)
                .then(((p.y[0] / 10.0).round() as i32).cmp(&((q.y[0] / 10.0).round() as i32)))
                .then(p.min.1.cmp(&q.min.1)).then(p.min.0.cmp(&q.min.0))
                .then(p.y[0].total_cmp(&q.y[0])).then(p.max.1.cmp(&q.max.1)).then(p.max.0.cmp(&q.max.0))
        });
        let mut renumber = vec![NONE; polys.len()];
        for (new, &old) in sorted.iter().enumerate() {
            renumber[old as usize] = new as u32;
        }
        let mut slots: Vec<Option<Poly>> = polys.into_iter().map(Some).collect();
        let polys: Vec<Poly> = sorted.iter().map(|&old| slots[old as usize].take().unwrap()).collect();
        for p in place_poly.iter_mut() {
            *p = renumber[*p as usize];
        }
        // Links: the grid's edges between polygons, one for each way of crossing
        let mut groups: BTreeMap<(u32, u32, LinkKind, Vec<u32>, bool), Vec<(u32, u32, f32)>> = BTreeMap::new();
        for i in 0..n {
            for (j, cost, tag) in grid.links_of(i) {
                let (from, to) = (place_poly[i as usize], place_poly[j as usize]);
                if from == to {
                    continue;
                }
                let kind = match tag {
                    None => LinkKind::Walk,
                    Some(t) => match nav::ladder_of(t) {
                        Some((ladder, up)) => LinkKind::Ladder { ladder, up },
                        None => LinkKind::Doorway(t),
                    },
                };
                let ledge = kind == LinkKind::Walk && over_ledge(grid, i, j);
                groups.entry((from, to, kind, grid.panes_of(i, j).to_vec(), ledge)).or_default().push((i, j, cost));
            }
        }
        let built: Vec<(Link, Vec<(V3, V3)>)> = groups.into_iter().map(|((from, to, kind, panes, ledge), edges)| {
            // A doorway's grid edges, as the places either side, in order of their middles
            let mut steps: Vec<(V3, V3)> = Vec::new();
            if matches!(kind, LinkKind::Doorway(_)) {
                steps = edges.iter().map(|&(i, j, _)| (grid.at(i), grid.at(j))).collect();
                let middle = |s: &(V3, V3)| [0, 1, 2].map(|k| (s.0[k] + s.1[k]) / 2.0);
                steps.sort_by(|p, q| cmp_v3(&middle(p), &middle(q)).then(cmp_v3(&p.0, &q.0)).then(cmp_v3(&p.1, &q.1)));
                steps.dedup();
            }
            let (a, b, extra) = match kind {
                LinkKind::Ladder { .. } => {
                    // The cheapest of its edges, ties by position
                    let &(i, j, cost) = edges.iter().min_by(|p, q| p.2.total_cmp(&q.2)
                        .then(by_position(&pos, p.0, q.0)).then(by_position(&pos, p.1, q.1))).unwrap();
                    let (a, b) = (grid.at(i), grid.at(j));
                    (a, b, cost - dist(a, b))
                }
                _ => {
                    let run = if kind == LinkKind::Walk { border_run(grid, &edges) } else { None };
                    // A way over a ledge costs what its cheapest edge costs over its length (a climb's)
                    let extra = if ledge {
                        edges.iter().map(|&(i, j, cost)| cost - dist(grid.at(i), grid.at(j))).fold(f32::INFINITY, f32::min).max(0.0)
                    } else {
                        0.0
                    };
                    if let Some((a, b)) = run {
                        return (Link { from, to, kind, a, b, extra, panes }, steps);
                    }
                    let mut mids: Vec<V3> = edges.iter().map(|&(i, j, _)| {
                        let (p, q) = (grid.at(i), grid.at(j));
                        [0, 1, 2].map(|k| (p[k] + q[k]) / 2.0)
                    }).collect();
                    mids.sort_by(cmp_v3);
                    mids.dedup();
                    // Else (a doorway, or polygons that touch only at a corner) the farthest
                    // pair, the first found on a tie
                    let mut best = (mids[0], mids[0], -1.0);
                    for (k, &p) in mids.iter().enumerate() {
                        for &q in &mids[k..] {
                            let d = dist(p, q);
                            if d > best.2 {
                                best = (p, q, d);
                            }
                        }
                    }
                    (best.0, best.1, extra)
                }
            };
            (Link { from, to, kind, a, b, extra, panes }, steps)
        }).collect();
        let floor = (0..n).map(|i| grid.at(i)[1]).collect();
        let mut mesh = NavMesh { polys, links: Vec::new(), starts: Vec::new(), place_poly, floor, steps: Vec::new(), step_starts: Vec::new() };
        mesh.set_links(built);
        mesh
    }

    /// The links, each with its doorway's grid edges, put in order of their polygons and where
    /// they go, and the parts the polygons make through them
    fn set_links(&mut self, mut built: Vec<(Link, Vec<(V3, V3)>)>) {
        built.sort_by(|(p, _), (q, _)| p.from.cmp(&q.from).then(p.to.cmp(&q.to)).then(p.kind.cmp(&q.kind))
            .then(cmp_v3(&p.a, &q.a)).then(p.panes.cmp(&q.panes)).then(cmp_v3(&p.b, &q.b)));
        let mut step_starts = vec![0u32];
        let mut steps: Vec<(V3, V3)> = Vec::new();
        let links: Vec<Link> = built.into_iter().map(|(l, s)| {
            steps.extend(s);
            step_starts.push(steps.len() as u32);
            l
        }).collect();
        let mut starts = vec![0u32; self.polys.len() + 1];
        for l in &links {
            starts[l.from as usize + 1] += 1;
        }
        for k in 1..starts.len() {
            starts[k] += starts[k - 1];
        }
        // Groups: joined through links either way, named by their first polygon
        let mut parent: Vec<u32> = (0..self.polys.len() as u32).collect();
        fn root(parent: &mut [u32], mut i: u32) -> u32 {
            while parent[i as usize] != i {
                parent[i as usize] = parent[parent[i as usize] as usize];
                i = parent[i as usize];
            }
            i
        }
        for l in &links {
            let (a, b) = (root(&mut parent, l.from), root(&mut parent, l.to));
            let (low, high) = (a.min(b), a.max(b));
            parent[high as usize] = low;
        }
        for k in 0..self.polys.len() as u32 {
            self.polys[k as usize].group = root(&mut parent, k);
        }
        (self.links, self.starts, self.steps, self.step_starts) = (links, starts, steps, step_starts);
    }

    /// The polygon holding grid place `place`
    pub fn poly_of(&self, place: u32) -> Option<u32> {
        self.place_poly.get(place as usize).copied().filter(|&p| p != NONE)
    }

    /// The links out of polygon `poly`, in order of where they go
    pub fn links_from(&self, poly: u32) -> &[Link] {
        let (begin, end) = (self.starts[poly as usize], self.starts[poly as usize + 1]);
        &self.links[begin as usize..end as usize]
    }

    /// The grid's own edges across doorway link `link` (an index into `links`): the place on
    /// its polygon's side and the place on the far side of each, in order of their middles;
    /// none for a walk or a ladder
    pub fn doorway_steps(&self, link: usize) -> &[(V3, V3)] {
        &self.steps[self.step_starts[link] as usize..self.step_starts[link + 1] as usize]
    }

    /// Where polygon `poly`'s links begin in `links`
    pub fn first_link(&self, poly: u32) -> usize {
        self.starts[poly as usize] as usize
    }

    /// The floor of the cell of polygon `poly` under x, z, or of its nearest cell when outside
    pub fn height_at(&self, poly: u32, x: f32, z: f32) -> f32 {
        let p = &self.polys[poly as usize];
        let cx = ((x / CELL).floor() as i32).clamp(p.min.0, p.max.0);
        let cz = ((z / CELL).floor() as i32).clamp(p.min.1, p.max.1);
        let w = p.max.0 - p.min.0 + 1;
        self.floor[p.cells[((cz - p.min.1) * w + cx - p.min.0) as usize] as usize]
    }

    /// Whether x, z is over polygon `poly`, its rectangle grown by half a cell
    pub fn contains(&self, poly: u32, x: f32, z: f32) -> bool {
        let p = &self.polys[poly as usize];
        let half = CELL / 2.0;
        x >= p.min.0 as f32 * CELL - half && x <= (p.max.0 + 1) as f32 * CELL + half
            && z >= p.min.1 as f32 * CELL - half && z <= (p.max.1 + 1) as f32 * CELL + half
    }

    /// Whether anything joins polygons `a` and `b`, either way
    pub fn joined(&self, a: u32, b: u32) -> bool {
        self.polys[a as usize].group == self.polys[b as usize].group
    }

    /// FNV-1a over the polygons and links in order, by position rather than the grid's indices
    pub fn fingerprint(&self) -> u64 {
        let mut out: Vec<u8> = Vec::new();
        let mut put = |b: &[u8]| out.extend_from_slice(b);
        for p in &self.polys {
            put(&p.room.to_le_bytes());
            put(&p.group.to_le_bytes());
            for v in [p.min.0, p.min.1, p.max.0, p.max.1] {
                put(&v.to_le_bytes());
            }
            put(&p.y[0].to_bits().to_le_bytes());
            put(&p.y[1].to_bits().to_le_bytes());
            put(&(p.cells.len() as u32).to_le_bytes());
            for &c in &p.cells {
                put(&self.floor[c as usize].to_bits().to_le_bytes());
            }
        }
        for l in &self.links {
            put(&l.from.to_le_bytes());
            put(&l.to.to_le_bytes());
            let (tag, value) = match l.kind {
                LinkKind::Walk => (0u8, 0u64),
                LinkKind::Doorway(d) => (1, d as u64),
                LinkKind::Ladder { ladder, up } => (2, ((ladder as u64) << 1) | up as u64),
                LinkKind::Probe { door, swing } => (3, door.map_or(0, |d| d as u64 + 1) | (swing.map_or(0, |d| d as u64 + 1) << 32)),
            };
            put(&[tag]);
            put(&value.to_le_bytes());
            for v in l.a.iter().chain(&l.b).chain([&l.extra]) {
                put(&v.to_bits().to_le_bytes());
            }
            put(&(l.panes.len() as u32).to_le_bytes());
            for &pane in &l.panes {
                put(&pane.to_le_bytes());
            }
        }
        // Each link's doorway grid edges, which a way crosses the doorway over
        for k in 0..self.links.len() {
            let steps = self.doorway_steps(k);
            put(&(steps.len() as u32).to_le_bytes());
            for (p, q) in steps {
                for v in p.iter().chain(q) {
                    put(&v.to_bits().to_le_bytes());
                }
            }
        }
        crate::buildid::fnv(&[&out])
    }

    /// Probed links (`LinkKind::Probe`) between the parts of the mesh nothing joins yet, a hop
    /// about every `PROBE_MAX` along the seam between two parts: the places missing a neighbour
    /// on a side are taken in square blocks `PROBE_MAX` wide; of the `PROBE_PAIRS` nearest pairs
    /// of such places, one in the block and one of another part near it, `PROBE_MIN` to
    /// `PROBE_MAX` apart across the floor and at most `PROBE_HEIGHT` in height, the nearest a
    /// body walks (`probe::probe_places`) is a link that way between their polygons, and the
    /// same the other way. Each probe is tagged with the doorway it goes through and a leaf that swings over it (`probe::probe_tags`). The
    /// parts are found again after. Returns the links added.
    pub fn add_probe_links(&mut self, grid: &Grid, sim: &Sim) -> usize {
        self.add_probe_links_on(grid, sim, spare_cores())
    }

    /// `add_probe_links` with the walks shared over `threads` threads, the same mesh on any number
    fn add_probe_links_on(&mut self, grid: &Grid, sim: &Sim, threads: usize) -> usize {
        let world = &sim.world;
        let lim = probe::limits(world);
        // Each pair's line, checked once for both ways (`leg_fits` gives one answer both ways)
        let lines: Mutex<BTreeMap<(u32, u32), bool>> = Default::default();
        let added = self.add_probes_on(grid, &lim, threads, |i, j| probe::probe_places(grid, world, &lim, i, j, || {
            let ends = (i.min(j), i.max(j));
            if let Some(&fits) = lines.lock().unwrap().get(&ends) {
                return fits;
            }
            // (Walked with the cache free for the others)
            let fits = grid.leg_fits(world, grid.at(ends.0), grid.at(ends.1));
            lines.lock().unwrap().insert(ends, fits);
            fits
        }));
        let tagger = probe::ProbeTagger::new(sim);
        self.tag_probe_doorways(|from, to, a, b| tagger.tags(from, to, a, b));
        added
    }

    /// Each probe link's doorway and swinging leaf: `tags(from room, to room, a, b)` gives the
    /// `door` and `swing` of its `LinkKind::Probe`
    pub(crate) fn tag_probe_doorways(&mut self, tags: impl Fn(u32, u32, V3, V3) -> (Option<u32>, Option<u32>)) {
        if !self.links.iter().any(|l| matches!(l.kind, LinkKind::Probe { .. })) {
            return;
        }
        let built: Vec<(Link, Vec<(V3, V3)>)> = (0..self.links.len()).map(|k| {
            let mut l = self.links[k].clone();
            if matches!(l.kind, LinkKind::Probe { .. }) {
                let (door, swing) = tags(self.polys[l.from as usize].room, self.polys[l.to as usize].room, l.a, l.b);
                l.kind = LinkKind::Probe { door, swing };
            }
            (l, self.doorway_steps(k).to_vec())
        }).collect();
        self.set_links(built);
    }

    /// As `add_probe_links`, with `walks(i, j)` saying whether a body walks from grid place `i`
    /// to place `j`
    pub(crate) fn add_probes_with(&mut self, grid: &Grid, lim: &ProbeLimits, walks: impl Fn(u32, u32) -> bool + Sync) -> usize {
        self.add_probes_on(grid, lim, 1, walks)
    }

    fn add_probes_on(&mut self, grid: &Grid, lim: &ProbeLimits, threads: usize, walks: impl Fn(u32, u32) -> bool + Sync) -> usize {
        if self.polys.iter().all(|p| p.group == self.polys[0].group) {
            return 0;
        }
        let n = grid.len() as u32;
        let pos: Vec<(i32, i32, f32)> = (0..n).map(|i| {
            let (cx, cz) = grid.column_of(i);
            (cz, cx, grid.at(i)[1])
        }).collect();
        let group = |i: u32| self.polys[self.place_poly[i as usize] as usize].group;
        // The places missing a neighbour on a side, in square blocks as wide as the longest
        // probe, each block's in the order of their positions
        let span = (lim.max / CELL).ceil().max(1.0) as i32;
        let mut blocks: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
        for i in 0..n {
            if self.place_poly[i as usize] == NONE {
                continue;
            }
            let (cx, cz) = grid.column_of(i);
            let mut sides = [false; 4];
            for (j, _, _) in grid.links_of(i) {
                let (x, z) = grid.column_of(j);
                if let Some(k) = SIDES.iter().position(|&d| d == (x - cx, z - cz)) {
                    sides[k] = true;
                }
            }
            if sides.contains(&false) {
                blocks.entry((cx.div_euclid(span), cz.div_euclid(span))).or_default().push(i);
            }
        }
        for places in blocks.values_mut() {
            places.sort_by(|&a, &b| by_position(&pos, a, b));
        }
        let parts: BTreeMap<(i32, i32), Vec<u32>> = blocks.iter().map(|(&k, places)| {
            let mut g: Vec<u32> = places.iter().map(|&i| group(i)).collect();
            g.sort_unstable();
            g.dedup();
            (k, g)
        }).collect();
        // Each block's nearest pairs of places of each two parts (across the floor, then in
        // height, then by position), the place of the lower-numbered part first and in the block
        type Pair = (f32, f32, u32, u32);
        let nearer = |p: &Pair, q: &Pair| p.0.total_cmp(&q.0).then(p.1.total_cmp(&q.1))
            .then(by_position(&pos, p.2, q.2)).then(by_position(&pos, p.3, q.3));
        let mut pairs: BTreeMap<((i32, i32), u32, u32), Vec<Pair>> = BTreeMap::new();
        for (&(bx, bz), places) in &blocks {
            let around: Vec<(i32, i32)> = (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (bx + dx, bz + dz))).collect();
            // (Nothing to probe where only one part is near)
            let mut near: Vec<u32> = around.iter().filter_map(|k| parts.get(k)).flatten().copied().collect();
            near.sort_unstable();
            near.dedup();
            if near.len() < 2 {
                continue;
            }
            for &i in places {
                let (part, at) = (group(i), grid.at(i));
                for k in &around {
                    let Some(others) = blocks.get(k) else { continue };
                    for &j in others {
                        if group(j) <= part {
                            continue;
                        }
                        let to = grid.at(j);
                        let across = ((at[0] - to[0]).powi(2) + (at[2] - to[2]).powi(2)).sqrt();
                        let rise = (at[1] - to[1]).abs();
                        if across < lim.min || across > lim.max || rise > PROBE_HEIGHT {
                            continue;
                        }
                        let found = pairs.entry(((bx, bz), part, group(j))).or_default();
                        let pair = (across, rise, i, j);
                        let slot = found.partition_point(|p| nearer(p, &pair).is_lt());
                        if slot < PROBE_PAIRS {
                            found.insert(slot, pair);
                            found.truncate(PROBE_PAIRS);
                        }
                    }
                }
            }
        }
        let mut added: Vec<(Link, Vec<(V3, V3)>)> = Vec::new();
        // Each way, the nearest pair a body walks, between its places' polygons
        let found: Vec<Vec<Pair>> = pairs.into_values().collect();
        let walked = shared_out(found.len(), threads, |k| [true, false].map(|there| {
            found[k].iter().map(|&(_, _, i, j)| if there { (i, j) } else { (j, i) }).find(|&(a, b)| walks(a, b))
        }));
        for (a, b) in walked.into_iter().flatten().flatten() {
            let (from, to) = (self.place_poly[a as usize], self.place_poly[b as usize]);
            added.push((Link { from, to, kind: LinkKind::Probe { door: None, swing: None }, a: grid.at(a), b: grid.at(b), extra: 0.0, panes: Vec::new() }, Vec::new()));
        }
        let count = added.len();
        if count > 0 {
            let mut built: Vec<(Link, Vec<(V3, V3)>)> = (0..self.links.len()).map(|k| (self.links[k].clone(), self.doorway_steps(k).to_vec())).collect();
            built.extend(added);
            self.set_links(built);
        }
        count
    }

    /// The mesh over every place of `grid`, with the probed links of the level `sim` holds
    pub fn with_probes(grid: &Grid, sim: &Sim) -> NavMesh {
        NavMesh::with_probes_on(grid, sim, spare_cores())
    }

    fn with_probes_on(grid: &Grid, sim: &Sim, threads: usize) -> NavMesh {
        let mut mesh = NavMesh::build(grid);
        mesh.add_probe_links_on(grid, sim, threads);
        mesh
    }

    /// The polygons of the largest part: the most any search opens, from anywhere in it
    pub fn largest_part(&self) -> usize {
        let mut size = vec![0usize; self.polys.len()];
        for p in &self.polys {
            size[p.group as usize] += 1;
        }
        size.into_iter().max().unwrap_or(0)
    }

    /// The mesh as bytes, little-endian, for the cache (`cache::save`): the polygons, the links,
    /// where each polygon's links begin, each grid place's polygon and floor, and the doorway
    /// links' grid edges, each list after its length
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let u32s = |out: &mut Vec<u8>, v: &[u32]| {
            out.extend_from_slice(&(v.len() as u64).to_le_bytes());
            v.iter().for_each(|x| out.extend_from_slice(&x.to_le_bytes()));
        };
        let f32s = |out: &mut Vec<u8>, v: &[f32]| v.iter().for_each(|x| out.extend_from_slice(&x.to_bits().to_le_bytes()));
        out.extend_from_slice(&(self.polys.len() as u64).to_le_bytes());
        for p in &self.polys {
            for v in [p.room, p.group, p.min.0 as u32, p.min.1 as u32, p.max.0 as u32, p.max.1 as u32] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            f32s(&mut out, &p.y);
            u32s(&mut out, &p.cells);
        }
        out.extend_from_slice(&(self.links.len() as u64).to_le_bytes());
        for l in &self.links {
            out.extend_from_slice(&l.from.to_le_bytes());
            out.extend_from_slice(&l.to.to_le_bytes());
            let (tag, x, y): (u8, u64, u64) = match l.kind {
                LinkKind::Walk => (0, 0, 0),
                LinkKind::Doorway(d) => (1, d as u64, 0),
                LinkKind::Ladder { ladder, up } => (2, ladder as u64, up as u64),
                LinkKind::Probe { door, swing } => (3, door.map_or(0, |d| d as u64 + 1), swing.map_or(0, |d| d as u64 + 1)),
            };
            out.push(tag);
            out.extend_from_slice(&x.to_le_bytes());
            out.extend_from_slice(&y.to_le_bytes());
            f32s(&mut out, &l.a);
            f32s(&mut out, &l.b);
            f32s(&mut out, &[l.extra]);
            u32s(&mut out, &l.panes);
        }
        u32s(&mut out, &self.starts);
        u32s(&mut out, &self.place_poly);
        out.extend_from_slice(&(self.floor.len() as u64).to_le_bytes());
        f32s(&mut out, &self.floor);
        out.extend_from_slice(&(self.steps.len() as u64).to_le_bytes());
        for (p, q) in &self.steps {
            f32s(&mut out, p);
            f32s(&mut out, q);
        }
        u32s(&mut out, &self.step_starts);
        out
    }

    /// The mesh `to_bytes` wrote, within `bounds`: none when the bytes end early, run on, or do not
    /// hold together as a mesh (an index out of range, a place in a polygon that is not its own,
    /// links out of order)
    pub fn from_bytes(bytes: &[u8], bounds: &Bounds) -> Option<NavMesh> {
        let places = bounds.places;
        struct Take<'a>(&'a [u8]);
        impl Take<'_> {
            fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
                let (head, rest) = self.0.split_at_checked(N)?;
                self.0 = rest;
                head.try_into().ok()
            }
            fn u8(&mut self) -> Option<u8> { Some(self.bytes::<1>()?[0]) }
            fn u32(&mut self) -> Option<u32> { Some(u32::from_le_bytes(self.bytes()?)) }
            fn u64(&mut self) -> Option<u64> { Some(u64::from_le_bytes(self.bytes()?)) }
            fn f32(&mut self) -> Option<f32> { Some(f32::from_bits(self.u32()?)) }
            fn v3(&mut self) -> Option<V3> { Some([self.f32()?, self.f32()?, self.f32()?]) }
            /// A list's length, no more than the bytes left could hold at `each` bytes apiece
            fn len(&mut self, each: usize) -> Option<usize> {
                let n = usize::try_from(self.u64()?).ok()?;
                (n <= self.0.len() / each.max(1)).then_some(n)
            }
            fn u32s(&mut self) -> Option<Vec<u32>> {
                let n = self.len(4)?;
                (0..n).map(|_| self.u32()).collect()
            }
        }
        let mut t = Take(bytes);
        let n = t.len(32)?;
        let mut polys = Vec::with_capacity(n);
        for _ in 0..n {
            let (room, group) = (t.u32()?, t.u32()?);
            let (min, max) = ((t.u32()? as i32, t.u32()? as i32), (t.u32()? as i32, t.u32()? as i32));
            let y = [t.f32()?, t.f32()?];
            let cells = t.u32s()?;
            let (w, h) = (i64::from(max.0) - i64::from(min.0) + 1, i64::from(max.1) - i64::from(min.1) + 1);
            if w <= 0 || h <= 0 || w * h != cells.len() as i64 || cells.iter().any(|&c| c as usize >= places) {
                return None;
            }
            polys.push(Poly { room, group, min, max, y, cells });
        }
        let n = t.len(57)?;
        let mut links = Vec::with_capacity(n);
        for _ in 0..n {
            let (from, to) = (t.u32()?, t.u32()?);
            let (tag, x, y) = (t.u8()?, t.u64()?, t.u64()?);
            let small = |v: u64| u32::try_from(v).ok();
            let tagged = |v: u64| if v == 0 { Some(None) } else { small(v - 1).map(Some) };
            let kind = match tag {
                0 if x == 0 && y == 0 => LinkKind::Walk,
                1 if y == 0 => LinkKind::Doorway(small(x)?),
                2 if y <= 1 => LinkKind::Ladder { ladder: usize::try_from(x).ok()?, up: y == 1 },
                3 => LinkKind::Probe { door: tagged(x)?, swing: tagged(y)? },
                _ => return None,
            };
            // The portals, doors and ladders it names are the level's
            let within = |v: Option<u32>, count: usize| v.is_none_or(|v| (v as usize) < count);
            let named = match kind {
                LinkKind::Walk => true,
                LinkKind::Doorway(d) => within(Some(d), bounds.portals),
                LinkKind::Ladder { ladder, .. } => ladder < bounds.ladders,
                LinkKind::Probe { door, swing } => within(door, bounds.portals) && within(swing, bounds.doors),
            };
            if !named {
                return None;
            }
            let (a, b, extra) = (t.v3()?, t.v3()?, t.f32()?);
            let panes = t.u32s()?;
            if from as usize >= polys.len() || to as usize >= polys.len() {
                return None;
            }
            links.push(Link { from, to, kind, a, b, extra, panes });
        }
        let starts = t.u32s()?;
        let place_poly = t.u32s()?;
        let n = t.len(4)?;
        let floor: Vec<f32> = (0..n).map(|_| t.f32()).collect::<Option<_>>()?;
        let n = t.len(24)?;
        let steps: Vec<(V3, V3)> = (0..n).map(|_| Some((t.v3()?, t.v3()?))).collect::<Option<_>>()?;
        let step_starts = t.u32s()?;
        if !t.0.is_empty() || place_poly.len() != places || floor.len() != places
            || place_poly.iter().any(|&p| p != NONE && p as usize >= polys.len())
            || polys.iter().any(|p| p.group as usize >= polys.len())
            || polys.iter().enumerate().any(|(k, p)| p.cells.iter().any(|&c| place_poly[c as usize] != k as u32)) {
            return None;
        }
        // Each polygon's links where `starts` says, and each link's grid edges where `step_starts` says
        let ordered = |starts: &[u32], count: usize| starts.first() == Some(&0) && starts.last() == Some(&(count as u32))
            && starts.windows(2).all(|w| w[0] <= w[1]);
        if starts.len() != polys.len() + 1 || !ordered(&starts, links.len()) || step_starts.len() != links.len() + 1 || !ordered(&step_starts, steps.len())
            || (0..polys.len()).any(|p| links[starts[p] as usize..starts[p + 1] as usize].iter().any(|l| l.from as usize != p)) {
            return None;
        }
        Some(NavMesh { polys, links, starts, place_poly, floor, steps, step_starts })
    }

    /// About how much memory the mesh holds
    pub fn estimated_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.polys.capacity() * std::mem::size_of::<Poly>()
            + self.polys.iter().map(|p| p.cells.capacity() * 4).sum::<usize>()
            + self.links.capacity() * std::mem::size_of::<Link>()
            + self.links.iter().map(|l| l.panes.capacity() * 4).sum::<usize>()
            + (self.starts.capacity() + self.place_poly.capacity() + self.floor.capacity() + self.step_starts.capacity()) * 4
            + self.steps.capacity() * std::mem::size_of::<(V3, V3)>()
    }
}

/// The machine's cores but one, left for everything else it is doing
fn spare_cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)).max(1)
}

/// `job(0..count)` in order, the jobs shared over `threads` threads, each taking the next one
/// not yet taken
fn shared_out<T: Send>(count: usize, threads: usize, job: impl Fn(usize) -> T + Sync) -> Vec<T> {
    if threads < 2 || count < 2 {
        return (0..count).map(job).collect();
    }
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(count)).map(|_| scope.spawn(|| {
            let mut mine = Vec::new();
            loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                if k >= count {
                    return mine;
                }
                mine.push((k, job(k)));
            }
        })).collect();
        workers.into_iter().flat_map(|w| w.join().expect("a probe thread")).collect()
    });
    done.sort_by_key(|&(k, _)| k);
    done.into_iter().map(|(_, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::{CollisionWorld, Params};
    use crate::sim::nav::LADDER_TAG;
    use crate::visibility::Visibility;

    /// A place in the middle of column (cx, cz), on a floor at y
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

    /// Every place in exactly one polygon, each a full rectangle row by row, none over
    /// `MAX_SIDE` a side, and `poly_of` agreeing
    fn check_cover(grid: &Grid, mesh: &NavMesh) {
        let mut seen = vec![0; grid.len()];
        for (k, p) in mesh.polys.iter().enumerate() {
            let (w, h) = (p.max.0 - p.min.0 + 1, p.max.1 - p.min.1 + 1);
            assert!(w >= 1 && h >= 1 && w as usize <= MAX_SIDE && h as usize <= MAX_SIDE, "poly {k}: {p:?}");
            assert_eq!(p.cells.len(), (w * h) as usize, "poly {k} is not a full rectangle");
            for (n, &c) in p.cells.iter().enumerate() {
                let n = n as i32;
                assert_eq!(grid.column_of(c), (p.min.0 + n % w, p.min.1 + n / w), "poly {k}'s cells out of order");
                assert_eq!(grid.room_of(c), p.room);
                assert_eq!(mesh.poly_of(c), Some(k as u32));
                seen[c as usize] += 1;
            }
        }
        for (i, &s) in seen.iter().enumerate() {
            assert_eq!(s, 1, "place {i} at {:?} is in {s} polygons", grid.at(i as u32));
        }
    }

    #[test]
    fn the_demo_room_is_a_few_full_rectangles() {
        let map = crate::demo::map();
        let world = CollisionWorld::from_map(&map, Params::default());
        let vis = Visibility::new(&map);
        let from = [0.0; 3];
        let rooms = world.floor_rooms(from);
        let grid = Grid::new(&world, &map, &vis, &[(from, rooms.clone())]);
        let mesh = NavMesh::build(&grid);
        check_cover(&grid, &mesh);
        assert!(mesh.polys.len() <= 4, "{} polys", mesh.polys.len());
        for l in &mesh.links {
            assert_eq!(l.kind, LinkKind::Walk);
            assert_eq!(mesh.links.iter().filter(|m| m.from == l.to && m.to == l.from && m.kind == LinkKind::Walk).count(), 1);
        }
        let start = grid.attach_place(&world, from, &rooms).unwrap();
        let poly = mesh.poly_of(start).unwrap();
        assert!(mesh.contains(poly, from[0], from[2]));
        assert_eq!(mesh.height_at(poly, from[0], from[2]), 0.0);
        assert!((0..mesh.polys.len() as u32).all(|p| mesh.joined(poly, p)));
    }

    #[test]
    fn an_l_shaped_floor_is_covered_once_by_full_rectangles() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        let mut columns = rect(0..10, 0..3);
        columns.extend(rect(0..3, 3..10));
        floor(&mut places, &mut links, &columns, 0.0, 1);
        let grid = Grid::from_parts(&places, &links);
        let mesh = NavMesh::build(&grid);
        check_cover(&grid, &mesh);
        assert!(mesh.polys.len() <= 3, "{:?}", mesh.polys);
        for p in &mesh.polys {
            assert_eq!(p.cells.len() as i32, (p.max.0 - p.min.0 + 1) * (p.max.1 - p.min.1 + 1));
        }
    }

    #[test]
    fn two_rooms_through_a_doorway_get_a_doorway_link_each_way() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..4), 0.0, 1);
        floor(&mut places, &mut links, &rect(4..8, 0..4), 0.0, 2);
        for z in 0..4 {
            let (i, j) = (find(&places, cell(3, z, 0.0)), find(&places, cell(4, z, 0.0)));
            links.push((i, j, Some(7)));
            links.push((j, i, Some(7)));
        }
        let grid = Grid::from_parts(&places, &links);
        let mesh = NavMesh::build(&grid);
        check_cover(&grid, &mesh);
        let (a, b) = (mesh.poly_of(0).unwrap(), mesh.poly_of(16).unwrap());
        assert_ne!(a, b);
        for (from, to) in [(a, b), (b, a)] {
            let doors: Vec<_> = mesh.links_from(from).iter().filter(|l| l.kind == LinkKind::Doorway(7)).collect();
            assert_eq!(doors.len(), 1, "{:?}", mesh.links);
            assert_eq!(doors[0].to, to);
        }
        assert_eq!(mesh.links.len(), 2);
        assert!(mesh.joined(a, b));
        // Each keeps its four grid edges, from its own side to the far one
        for (k, l) in mesh.links.iter().enumerate() {
            let steps = mesh.doorway_steps(k);
            assert_eq!(steps.len(), 4, "{steps:?}");
            assert!(steps.iter().all(|s| mesh.contains(l.from, s.0[0], s.0[2]) && mesh.contains(l.to, s.1[0], s.1[2])), "{steps:?}");
        }
    }

    #[test]
    fn a_walk_link_spans_the_shared_border() {
        // Two 4x2 floors side by side, joined across their border
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..2), 0.0, 1);
        floor(&mut places, &mut links, &rect(4..8, 0..2), 0.0, 2);
        for z in 0..2 {
            let (i, j) = (find(&places, cell(3, z, 0.0)), find(&places, cell(4, z, 0.0)));
            links.push((i, j, None));
            links.push((j, i, None));
        }
        // A corridor 2 cells wide and longer than a rectangle's side, cut in two
        floor(&mut places, &mut links, &rect(0..20, 10..12), 0.0, 3);
        let grid = Grid::from_parts(&places, &links);
        let mesh = NavMesh::build(&grid);
        check_cover(&grid, &mesh);
        let walks: Vec<_> = mesh.links.iter().filter(|l| l.kind == LinkKind::Walk).collect();
        assert_eq!(walks.len(), 4, "{:?}", mesh.links);
        for l in walks {
            assert!((dist(l.a, l.b) - 2.0 * CELL).abs() < 0.01, "{l:?}");
            assert_eq!(l.a[0], l.b[0], "the run lies along the border: {l:?}");
            assert!([4.0 * CELL, MAX_SIDE as f32 * CELL].contains(&l.a[0]), "{l:?}");
        }
    }

    #[test]
    fn a_pane_between_two_cells_is_a_link_with_its_pane() {
        // A 4x2 floor with glass between columns 1 and 2 in its first row only
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..2), 0.0, 1);
        let (i, j) = (find(&places, cell(1, 0, 0.0)), find(&places, cell(2, 0, 0.0)));
        let mut grid = Grid::from_parts(&places, &links);
        grid.set_panes(i, j, vec![5]);
        grid.set_panes(j, i, vec![5]);
        let mesh = NavMesh::build(&grid);
        check_cover(&grid, &mesh);
        let (a, b) = (mesh.poly_of(i).unwrap(), mesh.poly_of(j).unwrap());
        assert_ne!(a, b, "the glass splits the floor");
        for (from, to) in [(a, b), (b, a)] {
            let out: Vec<_> = mesh.links_from(from).iter().filter(|l| l.to == to).collect();
            assert_eq!(out.len(), 2, "a clear crossing and a glass one: {out:?}");
            assert!(out.iter().all(|l| l.kind == LinkKind::Walk));
            assert!(out.iter().any(|l| l.panes.is_empty()) && out.iter().any(|l| l.panes == [5]));
            assert!(out.iter().all(|l| (dist(l.a, l.b) - CELL).abs() < 0.01), "{out:?}");
        }
    }

    #[test]
    fn a_ladder_edge_becomes_a_ladder_link_with_the_grids_cost() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..2, 0..2), 0.0, 1);
        floor(&mut places, &mut links, &rect(3..5, 0..2), 300.0, 2);
        let (i, j) = (find(&places, cell(1, 0, 0.0)), find(&places, cell(3, 0, 300.0)));
        let tag = LADDER_TAG | (2 << 1) | 1;
        links.push((i, j, Some(tag)));
        let grid = Grid::from_parts(&places, &links);
        let mesh = NavMesh::build(&grid);
        check_cover(&grid, &mesh);
        let cost = grid.links_of(i).find(|e| e.0 == j).unwrap().1;
        let ladders: Vec<_> = mesh.links.iter().filter(|l| matches!(l.kind, LinkKind::Ladder { .. })).collect();
        assert_eq!(ladders.len(), 1, "{:?}", mesh.links);
        let l = ladders[0];
        assert_eq!(l.kind, LinkKind::Ladder { ladder: 2, up: true });
        assert_eq!((l.from, l.to), (mesh.poly_of(i).unwrap(), mesh.poly_of(j).unwrap()));
        assert!((l.extra + dist(l.a, l.b) - cost).abs() < 0.01, "{l:?} against {cost}");
    }

    #[test]
    fn a_one_way_drop_stays_one_way() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..2, 0..2), 100.0, 1);
        floor(&mut places, &mut links, &rect(2..4, 0..2), 0.0, 1);
        let (i, j) = (find(&places, cell(1, 0, 100.0)), find(&places, cell(2, 0, 0.0)));
        links.push((i, j, None));
        let grid = Grid::from_parts(&places, &links);
        let mesh = NavMesh::build(&grid);
        check_cover(&grid, &mesh);
        let (a, b) = (mesh.poly_of(i).unwrap(), mesh.poly_of(j).unwrap());
        assert_ne!(a, b);
        assert_eq!(mesh.links_from(a).iter().filter(|l| l.to == b).count(), 1);
        assert_eq!(mesh.links_from(b).iter().filter(|l| l.to == a).count(), 0);
        assert!(mesh.joined(a, b), "a one-way link still joins the group, as the grid's does");
    }

    #[test]
    fn a_ledge_climbed_both_ways_is_a_link_with_the_climbs_cost_not_one_polygon() {
        // A platform 96 high beside the floor, in one room, its edge walked off and climbed on each row
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..2, 0..2), 96.0, 1);
        floor(&mut places, &mut links, &rect(2..4, 0..2), 0.0, 1);
        let mut ledges = Vec::new();
        for z in 0..2 {
            let (top, foot) = (find(&places, cell(1, z, 96.0)), find(&places, cell(2, z, 0.0)));
            links.push((top, foot, None));
            links.push((foot, top, None));
            ledges.push((top, foot));
        }
        let mut grid = Grid::from_parts(&places, &links);
        for &(top, foot) in &ledges {
            let up = grid.links_of(foot).find(|e| e.0 == top).unwrap().1;
            grid.set_cost(foot, top, up + 600.0);
        }
        let mesh = NavMesh::build(&grid);
        check_cover(&grid, &mesh);
        for p in &mesh.polys {
            assert!(p.y[1] - p.y[0] < crate::sim::nav::STEP, "{p:?} spans the ledge");
        }
        let (top, foot) = ledges[0];
        let (a, b) = (mesh.poly_of(top).unwrap(), mesh.poly_of(foot).unwrap());
        assert_ne!(a, b);
        let down: Vec<_> = mesh.links_from(a).iter().filter(|l| l.to == b).collect();
        let up: Vec<_> = mesh.links_from(b).iter().filter(|l| l.to == a).collect();
        assert_eq!((down.len(), up.len()), (1, 1), "{:?}", mesh.links);
        // The climb's cost is kept, and the walk off costs its length
        assert!((up[0].extra - 600.0).abs() < 0.01, "{:?}", up[0]);
        assert!(down[0].extra.abs() < 0.01, "{:?}", down[0]);
        // Crossed where the grid crosses it: on the border between the two rows of places
        for l in [up[0], down[0]] {
            assert!((l.a[0] - 2.0 * CELL).abs() < 0.01 && (l.b[0] - 2.0 * CELL).abs() < 0.01, "{l:?}");
        }
    }

    #[test]
    fn a_floor_over_another_in_one_room_is_two_polygons() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..4), 0.0, 1);
        floor(&mut places, &mut links, &rect(0..4, 0..4), 300.0, 1);
        let grid = Grid::from_parts(&places, &links);
        let mesh = NavMesh::build(&grid);
        check_cover(&grid, &mesh);
        assert!(mesh.polys.len() >= 2);
        for p in &mesh.polys {
            assert!(p.y[1] - p.y[0] < 1.0, "{p:?} spans both floors");
        }
        assert!(mesh.links.is_empty());
        let (low, high) = (mesh.poly_of(0).unwrap(), mesh.poly_of(16).unwrap());
        assert!(!mesh.joined(low, high));
        assert_eq!(mesh.height_at(high, 60.0, 60.0), 300.0);
    }

    #[test]
    fn the_fingerprint_counts_each_doorways_grid_edges() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        floor(&mut places, &mut links, &rect(0..4, 0..4), 0.0, 1);
        floor(&mut places, &mut links, &rect(4..8, 0..4), 0.0, 2);
        for z in 0..4 {
            let (i, j) = (find(&places, cell(3, z, 0.0)), find(&places, cell(4, z, 0.0)));
            links.push((i, j, Some(7)));
            links.push((j, i, Some(7)));
        }
        let grid = Grid::from_parts(&places, &links);
        let mut mesh = NavMesh::build(&grid);
        assert!(!mesh.steps.is_empty());
        let before = mesh.fingerprint();
        // Only an edge moved: the links' ends are the same
        mesh.steps[1].0[0] += 1.0;
        assert_ne!(mesh.fingerprint(), before);
    }

    #[test]
    fn the_largest_part_counts_its_polygons_whichever_way_its_links_go() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        // Three floors of one room, each its own polygon: a and b joined by a ladder only down from
        // b (no search from a reaches b), c alone
        floor(&mut places, &mut links, &rect(0..2, 0..2), 0.0, 1);
        floor(&mut places, &mut links, &rect(0..2, 0..2), 300.0, 1);
        floor(&mut places, &mut links, &rect(0..2, 0..2), 600.0, 1);
        links.push((find(&places, cell(1, 1, 300.0)), find(&places, cell(0, 0, 0.0)), Some(LADDER_TAG)));
        let mesh = NavMesh::build(&Grid::from_parts(&places, &links));
        assert_eq!(mesh.polys.len(), 3);
        assert_eq!(mesh.largest_part(), 2);
    }

    #[test]
    fn the_mesh_does_not_depend_on_the_grids_order() {
        let (mut places, mut links) = (Vec::new(), Vec::new());
        let mut columns = rect(0..20, 0..3);
        columns.extend(rect(0..3, 3..20));
        floor(&mut places, &mut links, &columns, 0.0, 1);
        floor(&mut places, &mut links, &rect(20..24, 0..4), 0.0, 2);
        floor(&mut places, &mut links, &rect(0..4, 0..4), 300.0, 1);
        for z in 0..3 {
            let (i, j) = (find(&places, cell(19, z, 0.0)), find(&places, cell(20, z, 0.0)));
            links.push((i, j, Some(7)));
            links.push((j, i, Some(7)));
        }
        let (i, j) = (find(&places, cell(1, 1, 0.0)), find(&places, cell(3, 3, 300.0)));
        links.push((i, j, Some(LADDER_TAG | 1)));
        links.push((j, i, Some(LADDER_TAG)));
        let forward = NavMesh::build(&Grid::from_parts(&places, &links));
        let n = places.len() as u32;
        let back_places: Vec<_> = places.iter().rev().copied().collect();
        let back_links: Vec<_> = links.iter().rev().map(|&(i, j, t)| (n - 1 - i, n - 1 - j, t)).collect();
        let backward = NavMesh::build(&Grid::from_parts(&back_places, &back_links));
        assert!(!forward.polys.is_empty());
        assert_eq!(forward.polys.len(), backward.polys.len());
        assert_eq!(forward.links, backward.links);
        assert_eq!(forward.fingerprint(), backward.fingerprint());
    }

    /// The squad's grid of `name` seeded from its mission spawns (reversed if asked), or none
    /// without the level's data
    fn level_grid(name: &str, reversed: bool) -> Option<(Grid, f64)> {
        let path = format!("data/map/{name}/{name}.map");
        if !std::path::Path::new(&path).exists() {
            eprintln!("SKIPPED: no {path}");
            return None;
        }
        let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        let up = sim.world.params().step_up;
        let mut feet: Vec<V3> = crate::levels::find_mission_spawns(std::path::Path::new(&path)).into_iter()
            .filter_map(|p| sim.world.ground_at(p[0], p[2], p[1] + up).map(|y| [p[0], y, p[2]])).collect();
        if reversed {
            feet.reverse();
        }
        let seeds: Vec<_> = feet.into_iter().map(|p| (p, sim.standing_rooms(p, None).0)).collect();
        let grid = Grid::with_ladders(&sim.world, &sim.level, &sim.visibility, &seeds, &sim.ladders, false, None);
        let began = std::time::Instant::now();
        let mesh = NavMesh::build(&grid);
        let ms = began.elapsed().as_secs_f64() * 1000.0;
        let kinds = |f: fn(&LinkKind) -> bool| mesh.links.iter().filter(|l| f(&l.kind)).count();
        let corners = mesh.links.iter().filter(|l| l.kind == LinkKind::Walk && l.a == l.b).count();
        println!("{name}: places={} polys={} links={} (walk={} of them corners={corners} doorway={} ladder={}) groups={} build_ms={ms:.1} bytes={}",
            grid.len(), mesh.polys.len(), mesh.links.len(), kinds(|k| *k == LinkKind::Walk), kinds(|k| matches!(k, LinkKind::Doorway(_))),
            kinds(|k| matches!(k, LinkKind::Ladder { .. })), mesh.polys.iter().enumerate().filter(|(k, p)| p.group as usize == *k).count(),
            mesh.estimated_bytes());
        Some((grid, ms))
    }

    const LEVELS: [&str; 2] = ["rm05", "cl11"];

    #[test]
    fn every_grid_place_is_in_one_polygon() {
        for name in LEVELS {
            let Some((grid, _)) = level_grid(name, false) else { continue };
            assert!(grid.len() > 0, "{name}: no grid");
            check_cover(&grid, &NavMesh::build(&grid));
        }
    }

    #[test]
    fn every_grid_edge_is_inside_a_polygon_or_a_link() {
        for name in LEVELS {
            let Some((grid, _)) = level_grid(name, false) else { continue };
            let mesh = NavMesh::build(&grid);
            assert!(!mesh.polys.is_empty(), "{name}: no polygons");
            let mut crossings: BTreeMap<(u32, u32, Vec<u32>), Vec<V3>> = BTreeMap::new();
            for i in 0..grid.len() as u32 {
                for (j, _, tag) in grid.links_of(i) {
                    let (Some(a), Some(b)) = (mesh.poly_of(i), mesh.poly_of(j)) else { panic!("{name}: edge {i}->{j} off the mesh") };
                    assert!(a == b || mesh.links_from(a).iter().any(|l| l.to == b), "{name}: edge {i}->{j} has no link {a}->{b}");
                    assert!(mesh.joined(a, b));
                    if a == b {
                        // Nothing a crossing carries is lost inside a polygon
                        assert!(tag.is_none_or(|t| nav::ladder_of(t).is_some()), "{name}: doorway {tag:?} inside poly {a}");
                        assert!(grid.panes_of(i, j).is_empty(), "{name}: glass inside poly {a} on {i}->{j}");
                    } else if tag.is_none() {
                        let (p, q) = (grid.at(i), grid.at(j));
                        crossings.entry((a, b, grid.panes_of(i, j).to_vec())).or_default().push([0, 1, 2].map(|k| (p[k] + q[k]) / 2.0));
                    }
                }
            }
            // Each walk link's crossings lie on one border line, along x or along z
            let on_line = |v: f32| (v / CELL).round() * CELL == v;
            let mut off = Vec::new();
            for ((a, b, panes), mids) in &crossings {
                let along_x = on_line(mids[0][0]) && mids.iter().all(|m| m[0] == mids[0][0]);
                let along_z = on_line(mids[0][2]) && mids.iter().all(|m| m[2] == mids[0][2]);
                if !(along_x || along_z) {
                    off.push((*a, *b, panes.clone(), mids.len(), mids[0], *mids.last().unwrap()));
                }
            }
            for o in &off {
                println!("{name}: walk link {}->{} (panes {:?}) has {} crossings off one line, from {:?} to {:?}", o.0, o.1, o.2, o.3, o.4, o.5);
            }
            assert!(off.is_empty(), "{name}: {} walk links off one line", off.len());
            if name == "rm05" {
                let ladders: Vec<_> = mesh.links.iter().filter(|l| matches!(l.kind, LinkKind::Ladder { .. })).collect();
                assert!(!ladders.is_empty(), "rm05 has ladders");
                assert!(ladders.iter().all(|l| l.extra > 0.0), "a climb costs more than its length: {ladders:?}");
            }
            // The mesh's groups are the grid's, one for one
            let (mut ours, mut theirs) = (BTreeMap::new(), BTreeMap::new());
            for i in 0..grid.len() as u32 {
                let group = mesh.polys[mesh.poly_of(i).unwrap() as usize].group;
                assert_eq!(*ours.entry(grid.group_of(i)).or_insert(group), group, "{name}: place {i}");
                assert_eq!(*theirs.entry(group).or_insert(grid.group_of(i)), grid.group_of(i), "{name}: place {i}");
            }
        }
    }

    #[test]
    fn every_walk_links_border_run_is_crossed_on_every_row() {
        for name in LEVELS {
            let Some((grid, _)) = level_grid(name, false) else { continue };
            let mesh = NavMesh::build(&grid);
            // The rows each link's 4-neighbour crossings cross, in half cells along its border; a run's
            // length across the floor is a whole number of cells, one a row
            let mut rows: BTreeMap<(u32, u32, Vec<u32>), std::collections::BTreeSet<i32>> = BTreeMap::new();
            for i in 0..grid.len() as u32 {
                for (j, _, tag) in grid.links_of(i) {
                    let ((x, z), (u, v)) = (grid.column_of(i), grid.column_of(j));
                    let (Some(a), Some(b)) = (mesh.poly_of(i), mesh.poly_of(j)) else { continue };
                    if a == b || tag.is_some() || (x - u).abs() + (z - v).abs() != 1 {
                        continue;
                    }
                    let along = if x != u { grid.at(i)[2] } else { grid.at(i)[0] };
                    rows.entry((a, b, grid.panes_of(i, j).to_vec())).or_default().insert((along / (CELL / 2.0)).round() as i32);
                }
            }
            let mut broken = Vec::new();
            let mut runs = 0;
            for l in mesh.links.iter().filter(|l| l.kind == LinkKind::Walk && l.a != l.b) {
                runs += 1;
                let cells = (((l.a[0] - l.b[0]).powi(2) + (l.a[2] - l.b[2]).powi(2)).sqrt() / CELL).round() as usize;
                let crossed = rows.get(&(l.from, l.to, l.panes.clone())).map_or(0, |r| r.len());
                if crossed != cells {
                    broken.push((l.from, l.to, l.panes.clone(), crossed, cells, l.a, l.b));
                }
            }
            for b in &broken {
                println!("{name}: walk link {}->{} (panes {:?}) crosses {} of its {} rows, {:?} to {:?}", b.0, b.1, b.2, b.3, b.4, b.5, b.6);
            }
            println!("{name}: border runs={runs} with rows not crossed={}", broken.len());
            assert!(broken.is_empty(), "{name}: {} walk links span rows they do not cross", broken.len());
            // A doorway's run from a to b: its grid edges' middles along it, reported where two
            // are more than a cell apart (a way through it is taken over one of its own edges,
            // so a gap is not walked through, only reported)
            let (mut doorways, mut gaps) = (0, 0);
            for (k, l) in mesh.links.iter().enumerate().filter(|(_, l)| matches!(l.kind, LinkKind::Doorway(_))) {
                doorways += 1;
                let steps = mesh.doorway_steps(k);
                assert!(!steps.is_empty(), "{name}: doorway link {k} has no edges");
                let run = ((l.b[0] - l.a[0]).powi(2) + (l.b[2] - l.a[2]).powi(2)).sqrt();
                if run < 0.001 {
                    continue;
                }
                let mut along: Vec<f32> = steps.iter().map(|s| {
                    let m = [0, 1, 2].map(|c| (s.0[c] + s.1[c]) / 2.0);
                    ((m[0] - l.a[0]) * (l.b[0] - l.a[0]) + (m[2] - l.a[2]) * (l.b[2] - l.a[2])) / run
                }).collect();
                along.sort_by(f32::total_cmp);
                if along.windows(2).any(|w| w[1] - w[0] > CELL + 0.01) {
                    gaps += 1;
                    println!("{name}: doorway link {k} {:?} {}->{} has a gap: {along:?}", l.kind, l.from, l.to);
                }
            }
            println!("{name}: doorway links={doorways} with a gap over a cell={gaps}");
        }
    }

    #[test]
    fn the_mesh_is_the_same_from_seeds_in_another_order() {
        for name in LEVELS {
            let Some((forward, _)) = level_grid(name, false) else { continue };
            let Some((backward, _)) = level_grid(name, true) else { continue };
            let (a, b) = (NavMesh::build(&forward), NavMesh::build(&backward));
            assert!(!a.polys.is_empty(), "{name}: no polygons");
            assert_eq!(a.polys.len(), b.polys.len(), "{name}");
            assert_eq!(a.fingerprint(), b.fingerprint(), "{name}");
        }
    }

    #[test]
    fn the_probes_of_a_level_are_the_same_on_any_number_of_threads() {
        let mut probed = 0;
        for name in ["rm04", "cl11", "bt02"] {
            let path = format!("data/map/{name}/{name}.map");
            if !std::path::Path::new(&path).exists() {
                eprintln!("SKIPPED: no {path}");
                continue;
            }
            let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
            let mut sim = crate::net::setup::build_sim(&setup).unwrap();
            sim.use_live_ladders(&[]);
            sim.set_original_slopes(crate::recording::live_original_slopes());
            sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
            let grid = crate::net::tactics::Navigation::for_squad(&sim, &path, None).grid;
            let one = NavMesh::with_probes_on(&grid, &sim, 1);
            probed += one.links.iter().filter(|l| matches!(l.kind, LinkKind::Probe { .. })).count();
            for threads in [2, 7] {
                assert_eq!(NavMesh::with_probes_on(&grid, &sim, threads).to_bytes(), one.to_bytes(), "{name} on {threads} threads");
            }
        }
        if std::path::Path::new("data/map/rm04/rm04.map").exists() {
            assert!(probed > 0, "no level of the sample has a probe link");
        }
    }
}
