//! The PLAN tab's 3D view of a level, as numbers: the level's drawn faces with its doors shut, what
//! a ray meets, and for one floor the stairs that stay whole, the tops of what the cut goes through
//! (walls, furniture, closed space) and the shade at the foot of the walls. No drawing.

use crate::level::Level;

pub type V3 = [f32; 3];

/// The cut's height over the shown floor
pub const CUT: f32 = 130.0;
/// A plan cell of the wall tops, and the most cells a side may have (a larger level has larger cells)
const CELL: f32 = 3.0;
const MOST_CELLS: f32 = 4096.0;
/// A closed space with no floor narrower than this is the inside of a wall
const WALL_WIDEST: f32 = 66.0;
/// A closed outline smaller than this is a piece of furniture or a post
const BOX_MOST: f32 = 16000.0;
/// The shade at the foot of the walls reaches this far
const SHADE_REACH: f32 = 27.0;
/// How far round the floors the plan grid goes
const MARGIN: f32 = 60.0;
/// A side of a square of the ray's grid
const BUCKET: f32 = 256.0;
/// A face this much nearer than a mark hides it
const SLACK: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub p: [V3; 3],
    /// Unit normal
    pub n: V3,
    pub uv: [[f32; 2]; 3],
    pub material: u32,
    pub door: bool,
    /// Its picture has holes (a railing, a fence, leaves): a ray goes through, and it cuts no wall
    pub see_through: bool,
    /// Its picture is of a plant: the 3D view leaves it out, LOOK sees it
    pub plant: bool,
}

/// A rectangle of the level's plane (x, z)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub lo: [f32; 2],
    pub hi: [f32; 2],
}

impl Area {
    /// The box round the points of some triangles; none for none
    pub fn of<'a>(tris: impl Iterator<Item = &'a [V3; 3]>) -> Option<Area> {
        tris.flatten().fold(None, |a: Option<Area>, p| {
            let a = a.unwrap_or(Area { lo: [p[0], p[2]], hi: [p[0], p[2]] });
            Some(Area { lo: [a.lo[0].min(p[0]), a.lo[1].min(p[2])], hi: [a.hi[0].max(p[0]), a.hi[1].max(p[2])] })
        })
    }
}

#[derive(Debug, Default)]
pub struct Mesh {
    pub faces: Vec<Face>,
    /// The faces over each square of the plane, row by row
    buckets: Vec<Vec<u32>>,
    origin: [f32; 2],
    across: usize,
    down: usize,
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// How far along the ray the triangle is met
fn meet(eye: V3, dir: V3, [a, b, c]: [V3; 3]) -> Option<f32> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let h = cross(dir, e2);
    let det = dot(e1, h);
    if det.abs() < 1e-7 {
        return None;
    }
    let s = sub(eye, a);
    let u = dot(s, h) / det;
    let q = cross(s, e1);
    let v = dot(dir, q) / det;
    let t = dot(e2, q) / det;
    ((-1e-4..=1.0001).contains(&u) && v >= -1e-4 && u + v <= 1.0001 && t > 0.0).then_some(t)
}

/// Whether a face is a plant's leaves, which only a man at eye height sees: its picture is a
/// plant's and has holes. Ground painted as grass or jungle is solid and stays; a trunk is solid
/// too, and goes with its tree
fn is_leaves(picture: &str, holed: bool) -> bool {
    crate::leaves::is_plant(picture) && (holed || picture.to_ascii_lowercase().contains("trunk"))
}

impl Mesh {
    pub fn new(faces: Vec<Face>) -> Mesh {
        let Some(area) = Area::of(faces.iter().map(|f| &f.p)) else { return Mesh::default() };
        let across = ((area.hi[0] - area.lo[0]) / BUCKET) as usize + 1;
        let down = ((area.hi[1] - area.lo[1]) / BUCKET) as usize + 1;
        let mut mesh = Mesh { buckets: vec![Vec::new(); across * down], origin: area.lo, across, down, faces };
        for (k, f) in mesh.faces.iter().enumerate() {
            let a = Area::of(std::iter::once(&f.p)).unwrap_or(area);
            let at = |v: f32, o: f32, n: usize| (((v - o) / BUCKET).max(0.0) as usize).min(n - 1);
            for z in at(a.lo[1], area.lo[1], down)..=at(a.hi[1], area.lo[1], down) {
                for x in at(a.lo[0], area.lo[0], across)..=at(a.hi[0], area.lo[0], across) {
                    mesh.buckets[z * across + x].push(k as u32);
                }
            }
        }
        mesh
    }

    /// The level's drawn faces, its doors and animated objects as they stand shut, its glass panes
    /// left out; `holes` says whether a material's picture has holes
    pub fn of_level(level: &dyn Level, mut holes: impl FnMut(usize) -> bool) -> Mesh {
        let drawn = level.drawn();
        let doors = level.doors();
        let panes = level.panes();
        let mut skip = vec![false; drawn.objects.len()];
        for k in panes.iter().map(|p| p.object).chain(doors.iter().flat_map(|d| d.attachments.iter().copied().chain([d.model_index]))) {
            if let Some(s) = skip.get_mut(k) {
                *s = true;
            }
        }
        let see: Vec<bool> = (0..drawn.materials.materials.len()).map(&mut holes).collect();
        let plants: Vec<bool> = drawn.materials.materials.iter().zip(&see).map(|(m, &holed)| is_leaves(&m.filename, holed)).collect();
        let mut faces = Vec::new();
        let mut take = |object: &crate::map::Object, door: Option<&[f32; 16]>| {
            for od in &object.object_datas {
                let see_through = see.get(od.material as usize).copied().unwrap_or(false);
                let plant = plants.get(od.material as usize).copied().unwrap_or(false);
                for (i, &(i0, i1, i2)) in od.faces.face_indices.iter().enumerate() {
                    let at = |k: u16| object.vertices.get(k as usize).map(|v| {
                        let p = [v.x, v.y, v.z];
                        door.map_or(p, |m| [0, 1, 2].map(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]))
                    });
                    let (Some(a), Some(b), Some(c)) = (at(i0), at(i1), at(i2)) else { continue };
                    let file = od.faces.normals.get(i).map_or([0.0; 3], |f| [f.x, f.y, f.z]);
                    let file = door.map_or(file, |m| [0, 1, 2].map(|r| m[r] * file[0] + m[4 + r] * file[1] + m[8 + r] * file[2]));
                    let Some(n) = crate::level::unit_normal(file, a, b, c) else { continue };
                    let uv = od.faces.texture_indices.get(i).map_or([[0.0; 2]; 3], |&(t0, t1, t2)| {
                        [t0, t1, t2].map(|t| od.texture_vertices.uv_coords.get(t as usize).map_or([0.0; 2], |u| [u.u, u.v]))
                    });
                    faces.push(Face { p: [a, b, c], n, uv, material: od.material, door: door.is_some(), see_through, plant });
                }
            }
        };
        for (_, object) in drawn.objects.iter().enumerate().filter(|(k, _)| !skip[*k]) {
            take(object, None);
        }
        for d in &doors {
            if let Some(object) = drawn.objects.get(d.model_index) {
                take(object, Some(&d.matrix(0.0)));
            }
        }
        Mesh::new(faces)
    }

    /// The nearest face the ray meets within `most`, of those `keep` takes (the face, and the height
    /// it is met at); faces with holes are passed
    pub fn first_hit(&self, eye: V3, dir: V3, most: f32, keep: impl Fn(usize, f32) -> bool) -> Option<(f32, usize)> {
        if self.faces.is_empty() {
            return None;
        }
        let mut best: Option<(f32, usize)> = None;
        let cell = |v: f32, o: f32| ((v - o) / BUCKET).floor() as i64;
        let (mut x, mut z) = (cell(eye[0], self.origin[0]), cell(eye[2], self.origin[1]));
        let step = |d: f32| if d < 0.0 { -1i64 } else { 1 };
        let (sx, sz) = (step(dir[0]), step(dir[2]));
        let first = |e: f32, d: f32, o: f32, c: i64| {
            if d.abs() < 1e-9 { f32::MAX } else { (o + (c + i64::from(d > 0.0)) as f32 * BUCKET - e) / d }
        };
        let (mut tx, mut tz) = (first(eye[0], dir[0], self.origin[0], x), first(eye[2], dir[2], self.origin[1], z));
        let (dx, dz) = (BUCKET / dir[0].abs().max(1e-9), BUCKET / dir[2].abs().max(1e-9));
        let mut entered = 0.0;
        while entered <= most {
            let past = (sx > 0 && x >= self.across as i64) || (sx < 0 && x < 0) || (sz > 0 && z >= self.down as i64) || (sz < 0 && z < 0);
            if past {
                break;
            }
            if (0..self.across as i64).contains(&x) && (0..self.down as i64).contains(&z) {
                for &k in &self.buckets[z as usize * self.across + x as usize] {
                    let f = &self.faces[k as usize];
                    if f.see_through {
                        continue;
                    }
                    let Some(t) = meet(eye, dir, f.p) else { continue };
                    if t <= most && best.is_none_or(|b| t < b.0) && keep(k as usize, eye[1] + dir[1] * t) {
                        best = Some((t, k as usize));
                    }
                }
            }
            let leave = tx.min(tz);
            if best.is_some_and(|b| b.0 <= leave) {
                break;
            }
            entered = leave;
            if tx < tz {
                (x, tx) = (x + sx, tx + dx);
            } else {
                (z, tz) = (z + sz, tz + dz);
            }
        }
        best
    }

    /// Whether a face of those `keep` takes stands between `eye` and `p`
    pub fn hidden(&self, eye: V3, p: V3, keep: impl Fn(usize, f32) -> bool) -> bool {
        let to = sub(p, eye);
        let far = dot(to, to).sqrt();
        far > SLACK && self.first_hit(eye, to.map(|v| v / far), far - SLACK, keep).is_some()
    }
}

/// Which faces belong to a stair that starts on the floor with the walkable triangles `walk`: those
/// over a rising one, no higher than its head
pub fn stairs(mesh: &Mesh, walk: &[[V3; 3]]) -> Vec<bool> {
    let rising: Vec<(Area, f32, f32, [V3; 3])> = walk.iter().filter_map(|t| {
        let (low, high) = t.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
        (high - low > SLACK).then(|| (Area::of(std::iter::once(t)).unwrap_or(Area { lo: [0.0; 2], hi: [0.0; 2] }), low, high, *t))
    }).collect();
    mesh.faces.iter().map(|f| {
        let mid = [0, 1, 2].map(|i| (f.p[0][i] + f.p[1][i] + f.p[2][i]) / 3.0);
        rising.iter().any(|(a, low, high, t)| {
            mid[0] >= a.lo[0] && mid[0] <= a.hi[0] && mid[2] >= a.lo[1] && mid[2] <= a.hi[1]
                && f.p.iter().all(|p| p[1] >= low - SLACK && p[1] <= high + SLACK)
                && meet([mid[0], 1.0e6, mid[2]], [0.0, -1.0, 0.0], *t).is_some()
        })
    }).collect()
}

/// What a plan cell is at the cut
pub const OPEN: u8 = 0;
/// The inside of a wall the cut goes through
pub const WALL: u8 = 1;
/// The inside of a piece of furniture or a post
pub const PIECE: u8 = 2;
/// Closed space with no room in it
pub const BLOCK: u8 = 3;

/// One floor's plan grid: what is at the cut over each cell, and the shade on the floor there
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tops {
    pub origin: [f32; 2],
    pub cell: f32,
    pub across: usize,
    pub down: usize,
    pub class: Vec<u8>,
    pub shade: Vec<u8>,
}

impl Tops {
    pub fn at(&self, x: f32, z: f32) -> u8 {
        let (i, j) = ((x - self.origin[0]) / self.cell, (z - self.origin[1]) / self.cell);
        if i < 0.0 || j < 0.0 || i as usize >= self.across || j as usize >= self.down {
            return OPEN;
        }
        self.class[j as usize * self.across + i as usize]
    }

    /// The cells of a class as rectangles of the plane, each cell in one rectangle
    pub fn rects(&self, class: u8) -> Vec<Area> {
        let mut out = Vec::new();
        // Runs of the row before: (from, to, first row)
        let mut open: Vec<(usize, usize, usize)> = Vec::new();
        for j in 0..=self.down {
            let mut runs = Vec::new();
            let mut i = 0;
            while j < self.down && i < self.across {
                if self.class[j * self.across + i] == class {
                    let from = i;
                    while i < self.across && self.class[j * self.across + i] == class {
                        i += 1;
                    }
                    runs.push((from, i));
                } else {
                    i += 1;
                }
            }
            let corner = |i: usize, j: usize| [self.origin[0] + i as f32 * self.cell, self.origin[1] + j as f32 * self.cell];
            open.retain(|&(from, to, first)| {
                let goes_on = runs.contains(&(from, to));
                if !goes_on {
                    out.push(Area { lo: corner(from, first), hi: corner(to, j) });
                }
                goes_on
            });
            for (from, to) in runs {
                if !open.iter().any(|o| (o.0, o.1) == (from, to)) {
                    open.push((from, to, j));
                }
            }
        }
        out
    }

    /// The edges of the blocks' outlines, as pairs of points of the plane
    pub fn block_edges(&self) -> Vec<[[f32; 2]; 2]> {
        let is = |i: i64, j: i64| i >= 0 && j >= 0 && (i as usize) < self.across && (j as usize) < self.down && self.class[j as usize * self.across + i as usize] == BLOCK;
        let at = |i: i64, j: i64| [self.origin[0] + i as f32 * self.cell, self.origin[1] + j as f32 * self.cell];
        let mut out = Vec::new();
        for (dx, dz) in [(0i64, -1i64), (0, 1), (-1, 0), (1, 0)] {
            // Along the side that faces (dx, dz), a run of edge cells is one edge
            let along_x = dz != 0;
            let (lines, long) = if along_x { (self.down, self.across) } else { (self.across, self.down) };
            for line in 0..lines as i64 {
                let mut from = None;
                for k in 0..=long as i64 {
                    let (i, j) = if along_x { (k, line) } else { (line, k) };
                    let edge = is(i, j) && !is(i + dx, j + dz);
                    match (edge, from) {
                        (true, None) => from = Some(k),
                        (false, Some(a)) => {
                            let side = line + i64::from(dx + dz > 0);
                            out.push(if along_x { [at(a, side), at(k, side)] } else { [at(side, a), at(side, k)] });
                            from = None;
                        }
                        _ => {}
                    }
                }
            }
        }
        out
    }
}

/// A grid of the plane being filled
struct Grid {
    w: usize,
    h: usize,
    at: Vec<bool>,
}

impl Grid {
    fn new(w: usize, h: usize) -> Grid {
        Grid { w, h, at: vec![false; w * h] }
    }
    fn set(&mut self, i: i64, j: i64) {
        if i >= 0 && j >= 0 && (i as usize) < self.w && (j as usize) < self.h {
            self.at[j as usize * self.w + i as usize] = true;
        }
    }
    /// A line between two points in cell units
    fn line(&mut self, a: [f32; 2], b: [f32; 2]) {
        let n = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()) * 2.0).ceil().max(1.0) as usize;
        for k in 0..=n {
            let t = k as f32 / n as f32;
            self.set((a[0] + (b[0] - a[0]) * t).floor() as i64, (a[1] + (b[1] - a[1]) * t).floor() as i64);
        }
    }
    /// A triangle in cell units: the cells whose middle it covers, and its outline
    fn triangle(&mut self, p: [[f32; 2]; 3]) {
        let low = |k: usize| p.iter().map(|p| p[k]).fold(f32::MAX, f32::min);
        let high = |k: usize| p.iter().map(|p| p[k]).fold(f32::MIN, f32::max);
        for j in (low(1).floor().max(0.0) as usize)..(high(1).ceil().max(0.0) as usize).min(self.h) {
            let y = j as f32 + 0.5;
            let (mut from, mut to) = (f32::MAX, f32::MIN);
            for k in 0..3 {
                let (a, b) = (p[k], p[(k + 1) % 3]);
                if (a[1] <= y) != (b[1] <= y) {
                    let x = a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]);
                    (from, to) = (from.min(x), to.max(x));
                }
            }
            if from <= to {
                for i in ((from - 0.5).ceil().max(0.0) as usize)..((to + 0.5).floor().max(0.0) as usize).min(self.w) {
                    self.at[j * self.w + i] = true;
                }
            }
        }
        for k in 0..3 {
            self.line(p[k], p[(k + 1) % 3]);
        }
    }
    /// Set where any cell within `r` (a square) is (`all`: where every one is)
    fn spread(&self, r: usize, all: bool) -> Grid {
        let pass = |from: &[bool], n: usize, len: usize, at: &dyn Fn(usize, usize) -> usize| {
            let mut out = vec![false; from.len()];
            for line in 0..n {
                let mut count = 0usize;
                let hit = |k: usize| from[at(line, k)] != all;
                for k in 0..r.min(len) {
                    count += usize::from(hit(k));
                }
                for k in 0..len {
                    if k + r < len {
                        count += usize::from(hit(k + r));
                    }
                    out[at(line, k)] = (count > 0) != all;
                    if k >= r {
                        count -= usize::from(hit(k - r));
                    }
                }
            }
            out
        };
        let (w, h) = (self.w, self.h);
        let across = pass(&self.at, h, w, &|j, i| j * w + i);
        Grid { w, h, at: pass(&across, w, h, &|i, j| j * w + i) }
    }
}

/// The connected parts of the cells that are set (by edges), each as its cells and whether it
/// reaches the grid's border
fn parts(g: &Grid, mut each: impl FnMut(&[usize], bool)) {
    let mut seen = vec![false; g.at.len()];
    let mut cells = Vec::new();
    for start in 0..g.at.len() {
        if !g.at[start] || seen[start] {
            continue;
        }
        cells.clear();
        cells.push(start);
        seen[start] = true;
        let (mut next, mut border) = (0, false);
        while next < cells.len() {
            let c = cells[next];
            next += 1;
            let (i, j) = (c % g.w, c / g.w);
            border |= i == 0 || j == 0 || i + 1 == g.w || j + 1 == g.h;
            let near = [(i > 0).then(|| c - 1), (i + 1 < g.w).then(|| c + 1), (j > 0).then(|| c - g.w), (j + 1 < g.h).then(|| c + g.w)];
            for n in near.into_iter().flatten() {
                if g.at[n] && !seen[n] {
                    seen[n] = true;
                    cells.push(n);
                }
            }
        }
        each(&cells, border);
    }
}

/// The plan grid of the floor cut at `cut`, over the floors' area `house`
pub fn wall_tops(mesh: &Mesh, cut: f32, house: Area) -> Tops {
    let origin = [house.lo[0] - MARGIN, house.lo[1] - MARGIN];
    let size = [house.hi[0] + MARGIN - origin[0], house.hi[1] + MARGIN - origin[1]];
    let cell = CELL.max(size[0].max(size[1]) / MOST_CELLS);
    let (w, h) = ((size[0] / cell).ceil() as usize + 1, (size[1] / cell).ceil() as usize + 1);
    let to = |p: V3| [(p[0] - origin[0]) / cell, (p[2] - origin[1]) / cell];
    let (mut covered, mut lines) = (Grid::new(w, h), Grid::new(w, h));
    for f in &mesh.faces {
        let (low, high) = f.p.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
        if f.see_through || f.plant || low >= cut {
            continue;
        }
        if f.n[1].abs() > 0.35 && low < cut - CELL {
            covered.triangle(f.p.map(to));
        }
        if high > cut {
            let cross: Vec<[f32; 2]> = (0..3).filter_map(|k| {
                let (p, q) = (f.p[k], f.p[(k + 1) % 3]);
                ((p[1] > cut) != (q[1] > cut)).then(|| {
                    let t = (cut - p[1]) / (q[1] - p[1]);
                    to([0, 1, 2].map(|i| p[i] + (q[i] - p[i]) * t))
                })
            }).collect();
            if let [a, b] = cross[..] {
                lines.line(a, b);
            }
        }
    }
    let void = Grid { w, h, at: covered.at.iter().map(|c| !c).collect() };
    let erode = ((WALL_WIDEST / 2.0 / cell).round() as usize).max(1);
    let wide = void.spread(erode, true).spread(erode + 1, false);
    let mut class = vec![OPEN; w * h];
    // Narrow: the inside of a wall
    for k in 0..class.len() {
        if void.at[k] && !wide.at[k] {
            class[k] = WALL;
        }
    }
    // Wide and closed in on every side: a solid block
    parts(&void, |cells, border| {
        if !border {
            for &c in cells.iter().filter(|&&c| wide.at[c]) {
                class[c] = BLOCK;
            }
        }
    });
    // A small closed outline the cut draws: furniture or a post
    let inside = Grid { w, h, at: lines.at.iter().map(|l| !l).collect() };
    let mut small = Grid::new(w, h);
    parts(&inside, |cells, border| {
        if !border && (cells.len() as f32) * cell * cell < BOX_MOST {
            for &c in cells {
                small.at[c] = true;
            }
        }
    });
    for (k, s) in small.spread(1, false).at.iter().enumerate() {
        if *s && class[k] != WALL {
            class[k] = PIECE;
        }
    }
    let walls = Grid { w, h, at: class.iter().map(|&c| c == WALL || c == BLOCK).collect() }.spread(1, false);
    let shade = blur(&walls, ((SHADE_REACH / 3.0 / cell).round() as usize).max(1));
    Tops { origin, cell, across: w, down: h, class, shade }
}

/// The grid as bytes, each cell the mean of the square of `2 r + 1` round it, twice over
fn blur(g: &Grid, r: usize) -> Vec<u8> {
    let mut a: Vec<f32> = g.at.iter().map(|&s| if s { 1.0 } else { 0.0 }).collect();
    let (w, h) = (g.w, g.h);
    for _ in 0..2 {
        for (lines, len, step, jump) in [(h, w, 1, w), (w, h, w, 1)] {
            let from = a.clone();
            for line in 0..lines {
                let at = |k: usize| from[line * jump + k * step];
                let mut sum: f32 = (0..r.min(len)).map(at).sum();
                for k in 0..len {
                    if k + r < len {
                        sum += at(k + r);
                    }
                    a[line * jump + k * step] = sum / (2 * r + 1) as f32;
                    if k >= r {
                        sum -= at(k - r);
                    }
                }
            }
        }
    }
    a.into_iter().map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn face(p: [V3; 3], n: V3) -> Face {
        Face { p, n, uv: [[0.0; 2]; 3], material: 0, door: false, see_through: false, plant: false }
    }

    /// Two triangles of the rectangle with the corners a, b, c, d in order
    pub(crate) fn quad(a: V3, b: V3, c: V3, d: V3, n: V3) -> [Face; 2] {
        [face([a, b, c], n), face([a, c, d], n)]
    }

    /// A floor of 1000 by 1000 with a wall of two sheets 20 apart across it (x = 500 to 520), 300 high
    pub(crate) fn room() -> Vec<Face> {
        let mut f = Vec::new();
        for (from, to) in [(0.0, 500.0), (520.0, 1000.0)] {
            f.extend(quad([from, 0.0, 0.0], [to, 0.0, 0.0], [to, 0.0, 1000.0], [from, 0.0, 1000.0], [0.0, 1.0, 0.0]));
        }
        for (x, n) in [(500.0, -1.0), (520.0, 1.0)] {
            f.extend(quad([x, 0.0, 0.0], [x, 0.0, 1000.0], [x, 300.0, 1000.0], [x, 300.0, 0.0], [n, 0.0, 0.0]));
        }
        f
    }

    #[test]
    fn a_ray_meets_the_nearest_face_and_passes_holes_and_what_is_cut_off() {
        let mut faces = room();
        let mesh = Mesh::new(faces.clone());
        let all = |_: usize, _: f32| true;
        let (t, k) = mesh.first_hit([100.0, 100.0, 500.0], [1.0, 0.0, 0.0], 5000.0, all).unwrap();
        assert!((t - 400.0).abs() < 0.01 && mesh.faces[k].p[0][0] == 500.0, "{t} {k}");
        assert_eq!(mesh.first_hit([100.0, 100.0, 500.0], [1.0, 0.0, 0.0], 300.0, all), None);
        assert_eq!(mesh.first_hit([100.0, 200.0, 500.0], [1.0, 0.0, 0.0], 5000.0, |_, y| y <= 130.0), None);
        assert!(mesh.hidden([100.0, 100.0, 500.0], [900.0, 100.0, 500.0], all));
        assert!(!mesh.hidden([100.0, 100.0, 500.0], [499.0, 100.0, 500.0], all));
        for f in faces.iter_mut().filter(|f| f.n[0] != 0.0) {
            f.see_through = true;
        }
        assert!(!Mesh::new(faces).hidden([100.0, 100.0, 500.0], [900.0, 100.0, 500.0], all));
    }

    #[test]
    fn a_walls_inside_is_a_wall_top_and_the_floor_beside_it_is_open() {
        let house = Area { lo: [0.0, 0.0], hi: [1000.0, 1000.0] };
        let tops = wall_tops(&Mesh::new(room()), CUT, house);
        assert_eq!(tops.at(510.0, 500.0), WALL);
        assert_eq!(tops.at(400.0, 500.0), OPEN);
        assert_eq!(tops.at(600.0, 500.0), OPEN);
        let area: f32 = tops.rects(WALL).iter().filter(|a| a.lo[0] > 450.0 && a.hi[0] < 570.0).map(|a| (a.hi[0] - a.lo[0]) * (a.hi[1] - a.lo[1])).sum();
        assert!((10_000.0..30_000.0).contains(&area), "{area}");
        let shade = |x: f32| tops.shade[((500.0 - tops.origin[1]) / tops.cell) as usize * tops.across + ((x - tops.origin[0]) / tops.cell) as usize];
        assert!(shade(495.0) > 40 && shade(300.0) == 0, "{} {}", shade(495.0), shade(300.0));
    }

    #[test]
    fn a_small_closed_outline_is_furniture_and_a_wide_closed_space_a_block() {
        let mut f = Vec::new();
        // A floor with a square hole 300 wide: no room there
        for (x0, x1, z0, z1) in [(0.0, 1000.0, 0.0, 300.0), (0.0, 1000.0, 600.0, 1000.0), (0.0, 300.0, 300.0, 600.0), (600.0, 1000.0, 300.0, 600.0)] {
            f.extend(quad([x0, 0.0, z0], [x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1], [0.0, 1.0, 0.0]));
        }
        // A post 60 by 60 standing to above the cut
        for (a, b, n) in [([750.0, 750.0], [810.0, 750.0], [0.0, 0.0, -1.0]), ([810.0, 750.0], [810.0, 810.0], [1.0, 0.0, 0.0]), ([810.0, 810.0], [750.0, 810.0], [0.0, 0.0, 1.0]), ([750.0, 810.0], [750.0, 750.0], [-1.0, 0.0, 0.0])] {
            f.extend(quad([a[0], 0.0, a[1]], [b[0], 0.0, b[1]], [b[0], 200.0, b[1]], [a[0], 200.0, a[1]], n));
        }
        let tops = wall_tops(&Mesh::new(f), CUT, Area { lo: [0.0, 0.0], hi: [1000.0, 1000.0] });
        assert_eq!(tops.at(450.0, 450.0), BLOCK);
        assert_eq!(tops.at(780.0, 780.0), PIECE);
        assert_eq!(tops.at(100.0, 100.0), OPEN);
        // Outside the floors is no block
        assert_eq!(tops.at(-40.0, -40.0), OPEN);
        let edges = tops.block_edges();
        let long: f32 = edges.iter().map(|e| (e[1][0] - e[0][0]).abs() + (e[1][1] - e[0][1]).abs()).sum();
        assert!((1100.0..1300.0).contains(&long), "{long}");
    }

    #[test]
    fn a_stair_over_a_rising_floor_stays_and_a_ceiling_over_a_flat_one_does_not() {
        let slope = [[0.0, 0.0, 0.0], [300.0, 0.0, 0.0], [300.0, 300.0, 600.0]];
        let flat = [[600.0, 0.0, 0.0], [900.0, 0.0, 0.0], [900.0, 0.0, 600.0]];
        let step = face([[200.0, 150.0, 300.0], [260.0, 150.0, 300.0], [260.0, 150.0, 330.0]], [0.0, 1.0, 0.0]);
        let over = face([[800.0, 150.0, 100.0], [860.0, 150.0, 100.0], [860.0, 150.0, 130.0]], [0.0, 1.0, 0.0]);
        let above = face([[200.0, 500.0, 300.0], [260.0, 500.0, 300.0], [260.0, 500.0, 330.0]], [0.0, 1.0, 0.0]);
        assert_eq!(stairs(&Mesh::new(vec![step, over, above]), &[slope, flat]), [true, false, false]);
    }

    fn resident_mb() -> f64 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        status.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|v| v.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0) / 1024.0
    }

    // What the 3D view costs, on every level of the data folder: run by name on a build machine
    #[test]
    #[ignore]
    fn measure_the_view_on_every_level() {
        use std::time::Instant;
        let root = std::path::PathBuf::from(std::env::var("RR_DATA").expect("RR_DATA")).join("map");
        let mut levels: Vec<(usize, std::path::PathBuf)> = std::fs::read_dir(&root).expect("map folder").flatten()
            .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten().map(|f| f.path()))
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")))
            .filter_map(|p| Some((Mesh::of_level(&crate::map::read(&p).ok()?, |_| false).faces.len(), p)))
            .collect();
        levels.sort();
        println!("MEASURE {} levels", levels.len());
        for (_, path) in levels.iter().rev().take(4) {
            let before = resident_mb();
            let t = Instant::now();
            let map = crate::map::read(path).expect("reads");
            let read = t.elapsed();
            let t = Instant::now();
            let mesh = Mesh::of_level(&map, |_| false);
            let built = t.elapsed();
            let scene = crate::shell::plan_map_ui::build_scene(&map, &Default::default());
            let house = Area::of(scene.rooms.iter().flat_map(|r| r.floors.iter()).flat_map(|f| f.tris.iter().filter(|t| !f.beyond.contains(t)))).expect("floors");
            let mut worst = 0.0f64;
            let mut held = Vec::new();
            for l in &scene.levels {
                let t = Instant::now();
                let tops = wall_tops(&mesh, l.height + CUT, house);
                let rects: usize = [WALL, PIECE, BLOCK].iter().map(|&c| tops.rects(c).len()).sum::<usize>() + tops.block_edges().len();
                worst = worst.max(t.elapsed().as_secs_f64());
                held.push((tops, rects));
            }
            // A ray for each of the picks a redraw of the routes makes
            let eye = [house.lo[0], scene.levels[0].height + 1500.0, house.lo[1]];
            let t = Instant::now();
            for k in 0..2000 {
                let at = [house.lo[0] + (house.hi[0] - house.lo[0]) * (k % 50) as f32 / 50.0, scene.levels[0].height + 5.0, house.lo[1] + (house.hi[1] - house.lo[1]) * (k / 50) as f32 / 40.0];
                std::hint::black_box(mesh.hidden(eye, at, |_, _| true));
            }
            let rays = t.elapsed().as_secs_f64() * 1000.0;
            println!("MEASURE {} faces {} floors {} size {:.0}x{:.0}", path.display(), mesh.faces.len(), scene.levels.len(), house.hi[0] - house.lo[0], house.hi[1] - house.lo[1]);
            println!("MEASURE   read {:.0} ms, mesh {:.0} ms, wall tops of the slowest floor {:.0} ms, 2000 rays {rays:.1} ms, rects per floor {:?}", read.as_secs_f64() * 1000.0, built.as_secs_f64() * 1000.0, worst * 1000.0, held.iter().map(|h| h.1).collect::<Vec<_>>());
            println!("MEASURE   memory {:.0} MB more (with the level itself)", resident_mb() - before);
        }
    }

    #[test]
    fn pictures_of_plants_are_told_by_their_names() {
        for name in ["tree_01.rsb", "texture/Big_BUSH.rsb", "Cedres.rsb", "feuillage.rsb"] {
            assert!(crate::leaves::is_plant(name), "{name}");
        }
        for name in ["rail1.rsb", "01_chain.rsb", "treefence.rsb", "woodfloor.rsb", "plantwall.rsb", "street_01.rsb"] {
            assert!(!crate::leaves::is_plant(name), "{name}");
        }
    }

    #[test]
    fn ground_painted_as_grass_or_jungle_is_not_leaves() {
        assert!(is_leaves("tree_01.rsb", true));
        // A trunk is painted solid and goes with its tree
        assert!(is_leaves("tree_trunk_2.bmp", false));
        assert!(!is_leaves("rail1.rsb", true));
        for ground in ["grass_01.rsb", "jungle_floor.rsb", "forest.rsb"] {
            assert!(!is_leaves(ground, false), "{ground}");
        }
    }

    #[test]
    fn a_plant_is_no_furniture_at_the_cut() {
        let mut f = Vec::new();
        for (a, b, n) in [([750.0, 750.0], [810.0, 750.0], [0.0, 0.0, -1.0]), ([810.0, 750.0], [810.0, 810.0], [1.0, 0.0, 0.0]), ([810.0, 810.0], [750.0, 810.0], [0.0, 0.0, 1.0]), ([750.0, 810.0], [750.0, 750.0], [-1.0, 0.0, 0.0])] {
            f.extend(quad([a[0], 0.0, a[1]], [b[0], 0.0, b[1]], [b[0], 200.0, b[1]], [a[0], 200.0, a[1]], n));
        }
        let house = Area { lo: [0.0, 0.0], hi: [1000.0, 1000.0] };
        assert_eq!(wall_tops(&Mesh::new(f.clone()), CUT, house).at(780.0, 780.0), PIECE);
        f.iter_mut().for_each(|f| f.plant = true);
        assert_eq!(wall_tops(&Mesh::new(f), CUT, house).at(780.0, 780.0), OPEN);
    }
}
