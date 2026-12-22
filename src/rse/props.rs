//! Props of a later-engine level for the research viewer: the mission's placed objects, the ground they stand on, and
//! the foliage that grows round the camera. Positions are Z up, metres, as the files hold them.

use std::collections::HashMap;

use super::map4::Map4;

/// One `<Object .../>` of a mission file
#[derive(Clone, Debug, PartialEq)]
pub struct MissionObject {
    pub file: String,
    pub pos: [f32; 3],
    /// Radians about Z; 0 faces +X
    pub facing: f32,
    pub height: f32,
    pub grounded: bool,
}

/// The `Key = "value"` pairs of one tag
fn attributes(tag: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = tag;
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].trim().rsplit(char::is_whitespace).next().unwrap_or("");
        let after = rest[eq + 1..].trim_start();
        let Some(quoted) = after.strip_prefix('"') else {
            rest = &rest[eq + 1..];
            continue;
        };
        let Some(end) = quoted.find('"') else { break };
        out.push((key, &quoted[..end]));
        rest = &quoted[end + 1..];
    }
    out
}

/// The objects a mission file places. The files are pseudo-XML, so the tags are scanned for as text.
pub fn mission_objects(text: &str) -> Vec<MissionObject> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("<Object ") {
        let tag_end = rest[at..].find('>').map_or(rest.len(), |e| at + e);
        let tag = &rest[at + "<Object".len()..tag_end];
        rest = &rest[tag_end.min(rest.len())..];
        let attrs = attributes(tag);
        let get = |name: &str| attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| *v);
        let Some(file) = get("File").filter(|f| !f.is_empty()) else { continue };
        let mut pos = [0.0; 3];
        if let Some(text) = get("Pos") {
            for (slot, value) in pos.iter_mut().zip(text.split(';')) {
                *slot = value.trim().parse().unwrap_or(0.0);
            }
        }
        let number = |name: &str| get(name).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(0.0);
        out.push(MissionObject {
            file: file.to_owned(),
            pos,
            facing: number("Facing"),
            height: number("Height"),
            grounded: get("Grounded").is_some_and(|v| v.trim() == "1"),
        });
    }
    out
}

/// The row-vector rotation about Z by `facing` radians: 0 leaves +X pointing at +X, a positive angle turns it toward +Y
pub fn facing_rotation(facing: f32) -> [[f32; 3]; 3] {
    let (s, c) = facing.sin_cos();
    [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]]
}

/// Cell width of the floor grid, in metres (viewer choice: speed only)
const CELL: f32 = 8.0;

/// The level's upward-facing triangles, looked up by footprint
pub struct FloorGrid {
    triangles: Vec<[[f32; 3]; 3]>,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

fn cell_of(v: f32) -> i32 {
    (v / CELL).floor() as i32
}

fn normal_of([a, b, c]: [[f32; 3]; 3]) -> [f32; 3] {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len < f32::EPSILON { [0.0, 0.0, 1.0] } else { n.map(|x| x / len) }
}

impl FloorGrid {
    /// The floor is every triangle whose face points up, either winding (viewer choice: which objects are floors
    /// is not read from the level)
    pub fn new(triangles: impl IntoIterator<Item = [[f32; 3]; 3]>) -> Self {
        let mut grid = Self { triangles: Vec::new(), cells: HashMap::new() };
        for t in triangles {
            if normal_of(t)[2].abs() < f32::EPSILON {
                continue;
            }
            let index = grid.triangles.len() as u32;
            let xs = t.map(|p| p[0]);
            let ys = t.map(|p| p[1]);
            let (x0, x1) = (cell_of(xs.into_iter().fold(f32::MAX, f32::min)), cell_of(xs.into_iter().fold(f32::MIN, f32::max)));
            let (y0, y1) = (cell_of(ys.into_iter().fold(f32::MAX, f32::min)), cell_of(ys.into_iter().fold(f32::MIN, f32::max)));
            for cx in x0..=x1 {
                for cy in y0..=y1 {
                    grid.cells.entry((cx, cy)).or_default().push(index);
                }
            }
            grid.triangles.push(t);
        }
        grid
    }

    /// The highest floor under (x, y) at or below `z`: its height and its upward normal
    pub fn highest_below(&self, x: f32, y: f32, z: f32) -> Option<(f32, [f32; 3])> {
        let mut best: Option<(f32, [f32; 3])> = None;
        for &i in self.cells.get(&(cell_of(x), cell_of(y)))? {
            let t = self.triangles[i as usize];
            let [a, b, c] = t;
            let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
            if det.abs() < f32::EPSILON {
                continue;
            }
            let l1 = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / det;
            let l2 = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / det;
            let l3 = 1.0 - l1 - l2;
            if l1 < 0.0 || l2 < 0.0 || l3 < 0.0 {
                continue;
            }
            let h = l1 * a[2] + l2 * b[2] + l3 * c[2];
            if h <= z && best.is_none_or(|(top, _)| h > top) {
                let mut n = normal_of(t);
                if n[2] < 0.0 {
                    n = n.map(|v| -v);
                }
                best = Some((h, n));
            }
        }
        best
    }
}

/// How far above Pos the floor search starts, in metres: only rounding slack. The viewer counts every upward-facing
/// surface as floor (the set of floor objects is open in the notes), so a one-metre start would land on desk tops.
const FLOOR_SLACK: f32 = 0.05;

/// Where a Grounded object stands: the highest floor under Pos (from Pos plus the slack above), else the drop from
/// 10000, else 0; then the object's Height is added. Without Grounded, Pos is as written. (The level-by-level floor lookup
/// is not done: the viewer does not read the level's floor levels.)
pub fn placed_z(object: &MissionObject, floor: &FloorGrid) -> f32 {
    if !object.grounded {
        return object.pos[2];
    }
    let [x, y, z] = object.pos;
    let ground = floor
        .highest_below(x, y, z + FLOOR_SLACK)
        .or_else(|| floor.highest_below(x, y, 10000.0))
        .map_or(0.0, |hit| hit.0);
    ground + object.height
}

/// A foliage point's text: the density and the (model, weight) pairs
#[derive(Clone, Debug, PartialEq)]
pub struct FoliageSetup {
    pub density: i32,
    pub models: Vec<(String, f32)>,
}

impl FoliageSetup {
    /// How many plants: density 0, 1 and 2 give 400, 1200 and 2000; below 0 gives 0 and 3 or more gives 2
    pub fn count(&self) -> usize {
        match self.density.clamp(0, 2) {
            0 => 400,
            1 => 1200,
            _ => 2000,
        }
    }
}

/// The first "foliagesetup(N)(model)(weight)..." in a level file's bytes
pub fn find_foliage_setup(bytes: &[u8]) -> Option<FoliageSetup> {
    const KEY: &[u8] = b"foliagesetup";
    let at = bytes.windows(KEY.len()).position(|w| w.eq_ignore_ascii_case(KEY))? + KEY.len();
    let mut groups = Vec::new();
    let mut i = at;
    while bytes.get(i) == Some(&b'(') {
        let close = bytes[i..].iter().position(|&b| b == b')')? + i;
        groups.push(String::from_utf8_lossy(&bytes[i + 1..close]).into_owned());
        i = close + 1;
    }
    let density = groups.first()?.trim().parse().ok()?;
    let models: Vec<(String, f32)> = groups[1..]
        .chunks_exact(2)
        .filter_map(|pair| Some((pair[0].clone(), pair[1].trim().parse().ok()?)))
        .collect();
    (!models.is_empty()).then_some(FoliageSetup { density, models })
}

/// Radius of the disc of plants round the camera
pub const RADIUS: f32 = 17.5;
/// Plants are fully opaque inside this distance and fade out to nothing at RADIUS
pub const FADE_START: f32 = 14.5;

/// A plant's alpha (0 to 1) at a horizontal distance from the camera
pub fn fade(distance: f32) -> f32 {
    if distance <= FADE_START { 1.0 } else { (1.0 - (distance - FADE_START) / (RADIUS - FADE_START)).max(0.0) }
}

/// The viewer's own random generator (the original's is not seeded per run either; this one is seeded from the clock)
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    fn next_u64(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A number in [lo, hi)
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next_u64() >> 40) as f32 / (1u64 << 24) as f32)
    }
}

/// One plant: where it stands, the ground normal it stands on, its turn about that normal and which model it is
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plant {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub yaw: f32,
    pub model: usize,
}

/// The plants round the camera
pub struct Foliage {
    weights: Vec<f32>,
    pub plants: Vec<Option<Plant>>,
    last: Option<[f32; 3]>,
    rng: Rng,
}

impl Foliage {
    pub fn new(count: usize, weights: Vec<f32>, seed: u64) -> Self {
        Self { weights, plants: vec![None; count], last: None, rng: Rng::new(seed) }
    }

    fn pick(&mut self) -> usize {
        let total: f32 = self.weights.iter().sum();
        let mut roll = self.rng.range(0.0, total.max(f32::MIN_POSITIVE));
        for (i, w) in self.weights.iter().enumerate() {
            if roll < *w {
                return i;
            }
            roll -= w;
        }
        self.weights.len().saturating_sub(1)
    }

    /// Drops a new plant onto the ground at (x, y); empty where there is no floor
    fn plant_at(&mut self, x: f32, y: f32, floor: &FloorGrid) -> Option<Plant> {
        let (z, normal) = floor.highest_below(x, y, 10000.0)?;
        let yaw = self.rng.range(0.0, std::f32::consts::TAU);
        Some(Plant { position: [x, y, z], normal, yaw, model: self.pick() })
    }

    /// Moves the plants for this frame's camera position and view direction (horizontal, Z up)
    pub fn update(&mut self, view: [f32; 3], look: [f32; 2], floor: &FloorGrid) {
        let moved = self.last.map(|l| [view[0] - l[0], view[1] - l[1]]);
        let travelled = moved.map_or(0.0, |m| m[0].hypot(m[1]));
        self.last = Some(view);
        let mut plants = std::mem::take(&mut self.plants);
        if moved.is_none() || travelled > RADIUS {
            for slot in &mut plants {
                loop {
                    let x = self.rng.range(-RADIUS, RADIUS);
                    let y = self.rng.range(-RADIUS, RADIUS);
                    if x * x + y * y <= RADIUS * RADIUS {
                        *slot = self.plant_at(view[0] + x, view[1] + y, floor);
                        break;
                    }
                }
            }
        } else if let Some(m) = moved {
            let heading = if travelled > 0.0 { m[1].atan2(m[0]) } else { look[1].atan2(look[0]) };
            let half = std::f32::consts::FRAC_PI_2;
            for slot in &mut plants {
                let outside = slot.is_none_or(|p| (p.position[0] - view[0]).hypot(p.position[1] - view[1]) > RADIUS);
                if outside {
                    let angle = heading + self.rng.range(-half, half);
                    let distance = self.rng.range(RADIUS - travelled, RADIUS);
                    *slot = self.plant_at(view[0] + distance * angle.cos(), view[1] + distance * angle.sin(), floor);
                }
            }
        }
        self.plants = plants;
    }

    /// The plants to draw, farthest first: only those in front of the view, with their fade alpha
    pub fn visible(&self, view: [f32; 3], look: [f32; 2]) -> Vec<(Plant, f32)> {
        let mut out: Vec<(f32, Plant)> = self
            .plants
            .iter()
            .flatten()
            .filter_map(|p| {
                let (dx, dy) = (p.position[0] - view[0], p.position[1] - view[1]);
                (dx * look[0] + dy * look[1] >= 0.0).then(|| (dx.hypot(dy), *p))
            })
            .collect();
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        out.into_iter().map(|(d, p)| (p, fade(d))).collect()
    }
}

/// A plant's local point in the level: turned by its yaw about Z, then stood on its normal, then moved to its place
pub fn plant_point(plant: &Plant, local: [f32; 3]) -> [f32; 3] {
    let (s, c) = plant.yaw.sin_cos();
    let v = [local[0] * c - local[1] * s, local[0] * s + local[1] * c, local[2]];
    let n = plant.normal;
    // Rodrigues turn of +Z onto the normal
    let axis = [-n[1], n[0], 0.0];
    let sin = axis[0].hypot(axis[1]);
    let v = if sin < 1e-6 {
        v
    } else {
        let k = axis.map(|a| a / sin);
        let cos = n[2];
        let cross = [k[1] * v[2] - k[2] * v[1], k[2] * v[0] - k[0] * v[2], k[0] * v[1] - k[1] * v[0]];
        let dot = k[0] * v[0] + k[1] * v[1] + k[2] * v[2];
        std::array::from_fn(|i| v[i] * cos + cross[i] * sin + k[i] * dot * (1.0 - cos))
    };
    std::array::from_fn(|i| v[i] + plant.position[i])
}

/// One drawn corner of a model part
#[derive(Clone, Copy, Debug)]
pub struct Corner {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub colour: [f32; 3],
}

/// A model part flattened to a triangle list, with its texture index into the model's texture names
pub struct FlatPart {
    pub texture: Option<usize>,
    pub corners: Vec<Corner>,
}

/// The parts of a model as triangle lists (vertex colour from the model when it has one, else white)
pub fn flatten(model: &Map4) -> Vec<FlatPart> {
    let mut out = Vec::new();
    for object in &model.objects {
        for part in &object.parts {
            let mut corners = Vec::new();
            for (face, points) in part.faces.iter().enumerate() {
                for (corner, &point) in points.iter().enumerate() {
                    let Some(&position) = object.vertices.get(usize::from(point)) else { continue };
                    let index = part.texture_faces.get(face).map(|t| usize::from(t[corner]));
                    let uv = index.and_then(|i| part.uvs.get(i)).copied().unwrap_or([0.0; 2]);
                    let colour = index
                        .and_then(|i| part.colours.get(i))
                        .map_or([1.0; 3], |c| [c[0], c[1], c[2]]);
                    corners.push(Corner { position, uv, colour });
                }
            }
            if !corners.is_empty() {
                out.push(FlatPart { texture: part.texture, corners });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIS: &str = "<Mission>\n\t<Object IgorId = \"369\" Name = \"Security\" File = \"mobj_computer_securityrd.pob\" Pos = \"24.09;-22.00;-0.50;\" Facing = \"6.28\" Height = \"0.95\" Grounded = \"1\" ObjectKind = \"1\"/>\n\t<Object File = \"box.pob\" Pos = \"1;2;3;\"/>\n</Mission>";

    #[test]
    fn mission_objects_read_file_pos_facing_height_and_grounded() {
        let objects = mission_objects(MIS);
        assert_eq!(objects.len(), 2);
        assert_eq!(
            objects[0],
            MissionObject {
                file: "mobj_computer_securityrd.pob".into(),
                pos: [24.09, -22.0, -0.5],
                facing: 6.28,
                height: 0.95,
                grounded: true
            }
        );
        assert!(!objects[1].grounded);
        assert_eq!(objects[1].pos, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn facing_zero_keeps_plus_x_and_a_quarter_turn_points_it_at_plus_y() {
        let at = |f: f32| {
            let r = facing_rotation(f);
            [r[0][0], r[0][1]]
        };
        assert_eq!(at(0.0), [1.0, 0.0]);
        let q = at(std::f32::consts::FRAC_PI_2);
        assert!(q[0].abs() < 1e-6 && (q[1] - 1.0).abs() < 1e-6);
    }

    fn floor_at(z: f32) -> [[[f32; 3]; 3]; 1] {
        [[[-100.0, -100.0, z], [100.0, -100.0, z], [0.0, 100.0, z]]]
    }

    #[test]
    fn grounded_goes_to_the_highest_floor_under_pos_then_adds_height() {
        let tris = floor_at(0.0).into_iter().chain(floor_at(5.0)).chain(floor_at(5.5)).chain(floor_at(20.0));
        let grid = FloorGrid::new(tris);
        let mut o = MissionObject { file: "a".into(), pos: [0.0, 0.0, 5.0], facing: 0.0, height: 0.5, grounded: true };
        assert_eq!(placed_z(&o, &grid), 5.5);
        o.grounded = false;
        assert_eq!(placed_z(&o, &grid), 5.0);
    }

    #[test]
    fn grounded_with_nothing_below_drops_from_above_and_with_no_floor_goes_to_zero() {
        let grid = FloorGrid::new(floor_at(20.0));
        let o = MissionObject { file: "a".into(), pos: [0.0, 0.0, 6.0], facing: 0.0, height: 0.5, grounded: true };
        assert_eq!(placed_z(&o, &grid), 20.5);
        let o = MissionObject { pos: [500.0, 0.0, 6.0], ..o };
        assert_eq!(placed_z(&o, &grid), 0.5);
    }

    #[test]
    fn foliage_setup_gives_the_density_models_and_plant_counts() {
        let s = find_foliage_setup(b"xx\0foliagesetup(2)(m02_groundcover.qob)(1)\0yy").unwrap();
        assert_eq!(s.density, 2);
        assert_eq!(s.models, [("m02_groundcover.qob".to_owned(), 1.0)]);
        assert_eq!(s.count(), 2000);
        let count = |density| FoliageSetup { density, models: vec![] }.count();
        assert_eq!([count(-1), count(0), count(1), count(2), count(3)], [400, 400, 1200, 2000, 2000]);
        assert!(find_foliage_setup(b"none").is_none());
    }

    #[test]
    fn plants_fade_from_14_5_to_nothing_at_17_5() {
        assert_eq!(fade(10.0), 1.0);
        assert_eq!(fade(14.5), 1.0);
        assert!((fade(16.0) - 0.5).abs() < 1e-6);
        assert_eq!(fade(17.5), 0.0);
        assert_eq!(fade(30.0), 0.0);
    }

    #[test]
    fn foliage_fills_a_disc_round_the_camera_and_refills_the_edge_ahead_when_it_moves() {
        let grid = FloorGrid::new(floor_at(1.0));
        let mut f = Foliage::new(400, vec![1.0], 7);
        f.update([0.0, 0.0, 2.0], [1.0, 0.0], &grid);
        assert_eq!(f.plants.iter().flatten().count(), 400);
        assert!(f.plants.iter().flatten().all(|p| p.position[0].hypot(p.position[1]) <= RADIUS && (p.position[2] - 1.0).abs() < 1e-4));
        // Walk 10 m along +X: every plant is again inside the disc, and some stand in the new band ahead
        f.update([10.0, 0.0, 2.0], [1.0, 0.0], &grid);
        let inside = |p: &Plant| (p.position[0] - 10.0).hypot(p.position[1]) <= RADIUS;
        assert!(f.plants.iter().flatten().all(inside));
        assert!(f.plants.iter().flatten().any(|p| p.position[0] > 10.0 + 10.0));
    }

    #[test]
    fn foliage_with_no_floor_has_no_plants() {
        let mut f = Foliage::new(10, vec![1.0], 1);
        f.update([0.0; 3], [1.0, 0.0], &FloorGrid::new([]));
        assert_eq!(f.plants.iter().flatten().count(), 0);
    }

    #[test]
    fn only_plants_in_front_are_drawn_farthest_first() {
        let p = |x: f32| Plant { position: [x, 0.0, 0.0], normal: [0.0, 0.0, 1.0], yaw: 0.0, model: 0 };
        let mut f = Foliage::new(3, vec![1.0], 1);
        f.plants = vec![Some(p(2.0)), Some(p(-3.0)), Some(p(9.0))];
        let seen: Vec<f32> = f.visible([0.0; 3], [1.0, 0.0]).iter().map(|(p, _)| p.position[0]).collect();
        assert_eq!(seen, [9.0, 2.0]);
    }

    #[test]
    fn a_plant_stands_on_its_normal() {
        let plant = Plant { position: [1.0, 2.0, 3.0], normal: [1.0, 0.0, 0.0], yaw: 0.0, model: 0 };
        let top = plant_point(&plant, [0.0, 0.0, 1.0]);
        assert!((top[0] - 2.0).abs() < 1e-5 && (top[1] - 2.0).abs() < 1e-5 && (top[2] - 3.0).abs() < 1e-5);
    }
}
