//! What a bullet leaves behind on a wall: the hole, and the debris thrown out.
//!
//! The original game stuck a small sprite on the surface. `key_alpha` makes
//! those sprites usable (they are stored on a flat background color). The
//! "realistic" option instead draws a hole for the surface that was hit, with
//! splinters from wood, sparks off metal and dust and chips from plaster.

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn add(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn mul(a: V3, s: f32) -> V3 { [a[0] * s, a[1] * s, a[2] * s] }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-9 { mul(a, 1.0 / l) } else { [0.0, 1.0, 0.0] }
}

/// What a surface is made of, which decides the hole and the debris
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    /// Plaster, stone, brick, tile: anything hard and brittle
    Concrete,
    Wood,
    Metal,
    /// Dirt, grass, sand, snow
    Earth,
    Glass,
    /// Fabric and the like: marks but no debris
    Soft,
    /// The soot a blast leaves. Never what a material classifies as.
    Scorch,
    /// Ours (the `fx_extras` setting): the stain a hit on a body leaves on a wall behind it; the
    /// original lays its wound on the body (see `wound`). Never what a material classifies as.
    Wound,
}

impl Surface {
    /// Guess the surface from a MAP material's file name, e.g. "wood_edge_horiz.bmp"
    pub fn classify(material: &str) -> Surface {
        let m = material.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
        if has(&["glass"]) {
            Surface::Glass
        } else if has(&["wood", "plywood", "plnk", "plank", "crate", "wod", "beam", "panel_ornate", "wood_"]) {
            Surface::Wood
        } else if has(&["metal", "steal", "steel", "rust", "chain", "ibeam", "brass", "gold", "stainless", "hvac", "turbine", "cylander", "alum", "fuselage"]) {
            Surface::Metal
        } else if has(&["grass", "dirt", "mud", "sand", "snow_ground", "gravel", "clay", "ground"]) {
            Surface::Earth
        } else if has(&["carpet", "rug", "pillow", "sack", "burlap", "bed_", "seat", "curtain", "mummy", "cushion", "fabric"]) {
            Surface::Soft
        } else {
            Surface::Concrete
        }
    }

    /// How big the hole's picture is, in map units (about a centimeter each)
    pub fn decal_size(self, realistic: bool) -> f32 {
        match (self, realistic) {
            (Surface::Wood, true) => 20.0,
            (Surface::Wood, false) => 12.0,
            (Surface::Metal, true) => 11.0,
            (_, true) => 16.0,
            (_, false) => 10.0,
        }
    }
}

/// Make a sprite's flat background transparent. The sprite is `w` by `h` RGBA
/// pixels; the background color is taken from its corners, and a pixel becomes
/// more opaque the further its color is from that.
pub fn key_alpha(rgba: &mut [u8], w: usize, h: usize) {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return;
    }
    let at = |x: usize, y: usize| [rgba[(y * w + x) * 4], rgba[(y * w + x) * 4 + 1], rgba[(y * w + x) * 4 + 2]];
    let corners = [at(0, 0), at(w - 1, 0), at(0, h - 1), at(w - 1, h - 1)];
    let key: Vec<f32> = (0..3).map(|c| corners.iter().map(|p| p[c] as f32).sum::<f32>() / 4.0).collect();
    for px in rgba.chunks_exact_mut(4).take(w * h) {
        let d = (0..3).map(|c| (px[c] as f32 - key[c]).abs()).fold(0.0, f32::max);
        px[3] = (((d - 10.0) / 45.0).clamp(0.0, 1.0) * 255.0) as u8;
    }
}

// ---- The original's bullet holes -----------------------------------

/// How many holes the original keeps: its registry value BulletNumber , 240 in the shipped registry. The holes are a ring: the 241st replaces the 1st
/// (the index steps as `index = (index + 1) % count`).
pub const BULLET_NUMBER: usize = 240;

/// The ring's size for a `bullet_holes` setting (the original's BulletNumber, 0 to 400): the number
/// itself, at least 1 (what the original does with a ring of 0 is not read)
pub fn hole_ring_size(setting: f32) -> usize {
    if setting.is_finite() { (setting as usize).max(1) } else { BULLET_NUMBER }
}

/// How far off the surface the original sets a hole: `pos + 2 * normal` (the
/// single-hole case)
pub const ORIGINAL_LIFT: f32 = 2.0;

/// The picture a surface gets from the original's table (the texture is picked from
/// the material code, from five loaded)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoleArt {
    /// bullet_hole_simple_1: material codes -1, 0, 1, 4, 10
    Simple,
    /// sp_wood_hit_1: code 2
    Wood,
    /// sp_metal_hit_1: codes 3, 11, 12
    Metal,
    /// bullet_hit_safeglass: codes 17, 18, 21
    Glass,
}

impl HoleArt {
    /// The texture's file stem in data/texture
    pub fn stem(self) -> &'static str {
        match self {
            HoleArt::Simple => "Bullet_hole_simple_1",
            HoleArt::Wood => "SP_wood_hit_1",
            HoleArt::Metal => "SP_Metal_hit_1",
            HoleArt::Glass => "TGAbullet_hit_safeglass",
        }
    }

    /// The surface the decal is filed under (the texture's key)
    pub fn surface(self) -> Surface {
        match self {
            HoleArt::Simple => Surface::Concrete,
            HoleArt::Wood => Surface::Wood,
            HoleArt::Metal => Surface::Metal,
            HoleArt::Glass => Surface::Glass,
        }
    }
}

impl Surface {
    /// The material code the original would see for this surface . Plaster and
    /// stone are code 0, wood 2, metal 3, glass 0x11 (read). Earth, soft stuff and soot have no code
    /// known here: assumed to get none, as the table gives no hole to a code it does not list.
    pub fn original_code(self) -> Option<i32> {
        match self {
            Surface::Concrete => Some(0),
            Surface::Wood => Some(2),
            Surface::Metal => Some(3),
            Surface::Glass => Some(0x11),
            Surface::Earth | Surface::Soft | Surface::Scorch | Surface::Wound => None,
        }
    }

    /// The picture the original sticks on this surface, by its table; None for no hole
    pub fn original_hole(self) -> Option<HoleArt> {
        self.original_code().and_then(hole_for_code)
    }
}

/// Which hole the original picks for a material code; None for a code with no
/// picture (no hole)
pub fn hole_for_code(code: i32) -> Option<HoleArt> {
    match code {
        -1 | 0 | 1 | 4 | 10 => Some(HoleArt::Simple),
        2 => Some(HoleArt::Wood),
        3 | 0xb | 0xc => Some(HoleArt::Metal),
        0x11 | 0x12 | 0x15 => Some(HoleArt::Glass),
        _ => None,
    }
}

/// The side of the original's hole, in map units: its picture is a square of corners (+-1, +-1)
/// and the node is scaled by 4, so 8 units across.
pub const ORIGINAL_HOLE_SIZE: f32 = 8.0;

/// How far from the hit each hole of a pair sits, along the pair's axis, either side
pub const PAIR_OFFSET: f32 = 5.0;

/// The turn of a pair's axis about the surface normal, in radians: any angle in [0, pi), picked
/// from the event's seed so every machine turns it the same
pub fn pair_angle(seed: u64) -> f32 {
    ((seed >> 20) & 0xFFFF) as f32 / 65536.0 * std::f32::consts::PI
}

/// The holes one bullet leaves where it struck the level at `point`, on a surface facing `normal`,
/// with the picture `art`: one hole, its middle on the hit (where the crosshair was), lying flat
/// on the surface and `ORIGINAL_LIFT` off it.
///
/// The original can also lay a hole as a pair (see `Decal::original_pair`), but which hits get a
/// pair is not known, so a bullet hit never does here: two holes beside the hit and none on it
/// looked like two shots that missed the crosshair.
pub fn holes_of_hit(point: V3, normal: V3, art: HoleArt) -> Vec<Decal> {
    vec![Decal::original(point, normal, art)]
}

/// The side of the wound stain a hit leaves on the level (ours, `fx_extras`), in map units: the
/// wound picture's size on a body
pub const WOUND_SIZE: f32 = 2.0 * crate::wound::WOUND_RADIUS;

/// Scorch marks keep to what the holes' ring leaves of the decal list (ours: the original's
/// pool is for bullet holes only)
pub const SCORCH_MAX: usize = 60;


/// Wound stains keep to their own count, so they never push holes out
pub const WOUND_MAX: usize = 60;

/// Add a bullet hole to the decals: holes keep their own ring of `cap`, the oldest hole replaced
/// first, whatever scorch marks lie between
pub fn push_hole_ring(decals: &mut Vec<Decal>, hole: Decal, cap: usize) {
    decals.push(hole);
    while decals.iter().filter(|d| d.is_hole()).count() > cap.max(1) {
        if let Some(i) = decals.iter().position(|d| d.is_hole()) {
            decals.remove(i);
        }
    }
}

/// Add a wound stain: past `WOUND_MAX` the oldest stain goes, never a hole
pub fn push_wound(decals: &mut Vec<Decal>, stain: Decal) {
    decals.push(stain);
    while decals.iter().filter(|d| d.surface == Surface::Wound).count() > WOUND_MAX {
        if let Some(i) = decals.iter().position(|d| d.surface == Surface::Wound) {
            decals.remove(i);
        }
    }
}

/// Add a scorch mark: past `SCORCH_MAX` the oldest scorch mark goes, never a hole
pub fn push_scorch(decals: &mut Vec<Decal>, mark: Decal) {
    decals.push(mark);
    while decals.iter().filter(|d| d.surface == Surface::Scorch).count() > SCORCH_MAX {
        if let Some(i) = decals.iter().position(|d| d.surface == Surface::Scorch) {
            decals.remove(i);
        }
    }
}

/// The original's ring of holes: new ones go in at the end and, past `BULLET_NUMBER`, the
/// oldest is replaced
pub fn push_ring<T>(ring: &mut Vec<T>, item: T, cap: usize) {
    ring.push(item);
    while ring.len() > cap.max(1) {
        ring.remove(0);
    }
}

// ---- A hole on a wall ----------------------------------------------------------

/// A hole stuck to a surface
#[derive(Clone, Copy, Debug)]
pub struct Decal {
    pub pos: V3,
    pub normal: V3,
    /// A direction along the surface that the picture's "up" lines up with
    pub up: V3,
    pub size: f32,
    pub surface: Surface,
    /// Which of the surface's pictures it uses
    pub variant: usize,
    /// The door it is stuck to, with where it sits in the door's own space (position, normal, up)
    mount: Option<(usize, [V3; 3])>,
    /// Which cells of a `COVER_CELLS` by `COVER_CELLS` grid over its square it is drawn in (see
    /// `laid_on`), row by row from the bottom; all of it when none is given
    cover: Option<[u64; COVER_WORDS]>,
}

impl Decal {
    /// Whether this is a bullet hole, not a scorch mark or a wound stain
    pub fn is_hole(&self) -> bool {
        !matches!(self.surface, Surface::Scorch | Surface::Wound)
    }

    /// The door this hole is in, when it is in one
    pub fn door(&self) -> Option<usize> {
        self.mount.map(|(d, _)| d)
    }

    /// Stick the decal to door number `index`, which is `open` of the way now: it moves with the leaf
    pub fn on_door(mut self, index: usize, door: &crate::door::Door, open: f32) -> Decal {
        let at = door.unplace(self.pos, open);
        let dir = |d: V3| {
            let p = door.unplace(add(self.pos, d), open);
            sub(p, at)
        };
        self.mount = Some((index, [at, dir(self.normal), dir(self.up)]));
        self
    }

    /// Put the decal where its door has it, with the door `open` of the way
    pub fn follow(&mut self, door: &crate::door::Door, open: f32) {
        let Some((_, [pos, normal, up])) = self.mount else { return };
        let o = door.place([0.0; 3], open);
        let dir = |d: V3| norm(sub(door.place(d, open), o));
        self.pos = door.place(pos, open);
        self.normal = dir(normal);
        self.up = dir(up);
    }

    /// Place a decal where a bullet struck: `normal` faces out of the surface and
    /// `roll` (0..1) turns the picture about it. Wood grain is kept running
    /// up the wall, whatever the roll.
    pub fn new(pos: V3, normal: V3, surface: Surface, realistic: bool, variant: usize, roll: f32) -> Decal {
        let n = norm(normal);
        let world_up = if n[1].abs() > 0.95 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let mut up = norm(sub(world_up, mul(n, dot(world_up, n))));
        let angle = if surface == Surface::Wood { (roll - 0.5) * 0.3 } else { roll * std::f32::consts::TAU };
        let side = cross(n, up);
        up = add(mul(up, angle.cos()), mul(side, angle.sin()));
        // Sit just off the surface so it is not lost in it
        Decal { pos: add(pos, mul(n, 0.5)), normal: n, up, size: surface.decal_size(realistic), surface, variant, mount: None, cover: None }
    }

    /// A hole as the original lays it: `ORIGINAL_LIFT` off the surface, picture upright (no roll:
    /// the original's rotation is the shortest turn onto the normal), one size
    pub fn original(pos: V3, normal: V3, art: HoleArt) -> Decal {
        let n = norm(normal);
        let mut d = Decal::new(pos, n, art.surface(), false, 0, 0.5);
        d.pos = add(pos, mul(n, ORIGINAL_LIFT));
        d.size = ORIGINAL_HOLE_SIZE;
        // up is world-up projected on the surface (Decal::new with roll 0.5 on a non-wood surface turns it half way round)
        let world_up = if n[1].abs() > 0.95 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        d.up = norm(sub(world_up, mul(n, dot(world_up, n))));
        d
    }

    /// The original's pair of holes: each `ORIGINAL_LIFT` off the surface and `PAIR_OFFSET`
    /// either side of the hit along an axis lying in the surface, which is turned about the normal
    /// by `angle` (see `pair_angle`). Pictures upright, one size. Which hits the original lays as
    /// a pair is not known, so no bullet hit uses it (see `holes_of_hit`).
    pub fn original_pair(pos: V3, normal: V3, art: HoleArt, angle: f32) -> [Decal; 2] {
        let n = norm(normal);
        let one = Decal::original(pos, n, art);
        let base = norm(cross(n, if n[1].abs() > 0.95 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] }));
        let axis = add(mul(base, angle.cos()), mul(cross(n, base), angle.sin()));
        let at = |sign: f32| Decal { pos: add(one.pos, mul(axis, PAIR_OFFSET * sign)), ..one };
        [at(1.0), at(-1.0)]
    }

    /// A wound stain lying on a surface where a body was hit: `WOUND_SIZE` across, picture upright
    pub fn wound(pos: V3, normal: V3) -> Decal {
        let n = norm(normal);
        let mut d = Decal::new(pos, n, Surface::Wound, false, 0, 0.5);
        d.size = WOUND_SIZE;
        let world_up = if n[1].abs() > 0.95 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        d.up = norm(sub(world_up, mul(n, dot(world_up, n))));
        d
    }

    /// The soot a blast leaves on a surface, `size` across
    pub fn scorch(pos: V3, normal: V3, size: f32, variant: usize, roll: f32) -> Decal {
        Decal { size, ..Decal::new(pos, normal, Surface::Scorch, true, variant, roll) }
    }

    /// The decal cut to the surface it lies on: only where that surface goes on under it, and
    /// where nothing solid stands between there and its middle. So a scorch mark at the foot of
    /// a wall stops at the wall and does not show past it, on the far side of a thin wall or in
    /// the air over the ground outside. `reach(origin, unit direction, longest)` is how far a ray
    /// goes before it meets the level, if it meets it.
    pub fn laid_on(mut self, reach: &dyn Fn(V3, V3, f32) -> Option<f32>) -> Decal {
        let n = self.normal;
        let side = norm(cross(self.up, n));
        // Each cell is tried a little off the surface: the surface must be there under its
        // middle, about as far down as it is under the decal's, and the way from over the decal's
        // middle to over each of its corners must be open, so no cell reaches into a wall
        let lift = COVER_LIFT;
        let middle = add(self.pos, mul(n, lift));
        // A point over the square, `s` and `t` from 0 to 1 across it
        let over = |s: f32, t: f32| add(add(middle, mul(side, (s - 0.5) * self.size)), mul(self.up, (t - 0.5) * self.size));
        let step = 1.0 / COVER_CELLS as f32;
        let corners = COVER_CELLS + 1;
        let open: Vec<bool> = (0..corners * corners).map(|k| {
            let way = sub(over((k % corners) as f32 * step, (k / corners) as f32 * step), middle);
            let apart = dot(way, way).sqrt();
            apart < 1e-3 || reach(middle, mul(way, 1.0 / apart), apart).is_none()
        }).collect();
        let mut cover = [0u64; COVER_WORDS];
        for row in 0..COVER_CELLS {
            for col in 0..COVER_CELLS {
                let all_open = [(row, col), (row, col + 1), (row + 1, col), (row + 1, col + 1)].iter().all(|&(r, c)| open[r * corners + c]);
                if all_open && reach(over((col as f32 + 0.5) * step, (row as f32 + 0.5) * step), mul(n, -1.0), 2.0 * lift).is_some() {
                    let k = row * COVER_CELLS + col;
                    cover[k / 64] |= 1 << (k % 64);
                }
            }
        }
        self.cover = Some(cover);
        self
    }

    /// The parts of the decal to draw, each as four corners in the order `corners` gives them and
    /// their texture coordinates: the whole square, or the strips of it that `laid_on` kept
    pub fn each_piece(&self, mut piece: impl FnMut([V3; 4], [[f32; 2]; 4])) {
        let Some(cover) = self.cover else {
            piece(self.corners(), [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
            return;
        };
        let side = norm(cross(self.up, self.normal));
        // A point of the square, from (0, 0) at the bottom left to (1, 1) at the top right
        let at = |s: f32, t: f32| add(add(self.pos, mul(side, (s - 0.5) * self.size)), mul(self.up, (t - 0.5) * self.size));
        let kept = |row: usize, col: usize| cover[(row * COVER_CELLS + col) / 64] & (1 << ((row * COVER_CELLS + col) % 64)) != 0;
        let cell = 1.0 / COVER_CELLS as f32;
        // Each row's runs of kept cells, one strip each
        for row in 0..COVER_CELLS {
            let mut col = 0;
            while col < COVER_CELLS {
                if !kept(row, col) {
                    col += 1;
                    continue;
                }
                let first = col;
                while col < COVER_CELLS && kept(row, col) {
                    col += 1;
                }
                let (s0, s1, t0, t1) = (first as f32 * cell, col as f32 * cell, row as f32 * cell, (row + 1) as f32 * cell);
                piece([at(s0, t0), at(s1, t0), at(s1, t1), at(s0, t1)], [[s0, 1.0 - t0], [s1, 1.0 - t0], [s1, 1.0 - t1], [s0, 1.0 - t1]]);
            }
        }
    }

    /// The four corners, counter-clockwise seen from the front, starting bottom-left,
    /// with texture coordinates (0,0), (1,0), (1,1), (0,1)
    pub fn corners(&self) -> [V3; 4] {
        let side = norm(cross(self.up, self.normal));
        let (r, u) = (mul(side, self.size / 2.0), mul(self.up, self.size / 2.0));
        [sub(sub(self.pos, r), u), sub(add(self.pos, r), u), add(add(self.pos, r), u), add(sub(self.pos, r), u)]
    }
}

// ---- Drawing a hole --------------------------------------------------------------

/// Side of the generated pictures, in pixels
pub const TEXTURE_SIZE: usize = 64;

fn hash(seed: u64, x: i32, y: i32) -> f32 {
    let mut h = seed ^ ((x as u64).wrapping_mul(0x9E3779B97F4A7C15)) ^ ((y as u64).wrapping_mul(0xC2B2AE3D27D4EB4F));
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51AFD7ED558CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CEB9FE1A85EC53);
    h ^= h >> 33;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth value noise, 0..1
fn noise(seed: u64, x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (smooth(x - ix as f32), smooth(y - iy as f32));
    let a = hash(seed, ix, iy) * (1.0 - fx) + hash(seed, ix + 1, iy) * fx;
    let b = hash(seed, ix, iy + 1) * (1.0 - fx) + hash(seed, ix + 1, iy + 1) * fx;
    a * (1.0 - fy) + b * fy
}

fn fbm(seed: u64, x: f32, y: f32) -> f32 {
    noise(seed, x, y) * 0.55 + noise(seed ^ 0x55, x * 2.1, y * 2.1) * 0.3 + noise(seed ^ 0xAA, x * 4.3, y * 4.3) * 0.15
}

struct Rng(u64);

impl Rng {
    /// Start from any seed, however small: it is scrambled so the first numbers are not
    fn new(seed: u64) -> Rng {
        let mut z = seed.wrapping_add(0x9E3779B97F4A7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        Rng((z ^ (z >> 31)) | 1)
    }

    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + self.next() * (hi - lo)
    }
}

/// A square picture, built up by laying shapes over each other
struct Canvas {
    px: Vec<[f32; 4]>,
}

impl Canvas {
    fn new() -> Canvas {
        Canvas { px: vec![[0.0; 4]; TEXTURE_SIZE * TEXTURE_SIZE] }
    }

    /// Lay a shape over the picture: `f(x, y)` gives the color and opacity at each
    /// pixel, with the middle of the picture at (0, 0)
    fn lay(&mut self, f: impl Fn(f32, f32) -> ([f32; 3], f32)) {
        let c = TEXTURE_SIZE as f32 / 2.0;
        for y in 0..TEXTURE_SIZE {
            for x in 0..TEXTURE_SIZE {
                let (col, a) = f(x as f32 + 0.5 - c, y as f32 + 0.5 - c);
                let a = a.clamp(0.0, 1.0);
                if a <= 0.0 {
                    continue;
                }
                let d = &mut self.px[y * TEXTURE_SIZE + x];
                let out = a + d[3] * (1.0 - a);
                for k in 0..3 {
                    d[k] = (col[k] * a + d[k] * d[3] * (1.0 - a)) / out;
                }
                d[3] = out;
            }
        }
    }

    fn into_rgba(self) -> Vec<u8> {
        self.px.iter().flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)).collect()
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Distance from a point to the segment `a`-`b`, and how far along it the closest point is (0..1)
fn segment(px: f32, py: f32, a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = (dx * dx + dy * dy).max(1e-6);
    let t = (((px - a[0]) * dx + (py - a[1]) * dy) / l2).clamp(0.0, 1.0);
    let (cx, cy) = (a[0] + dx * t, a[1] + dy * t);
    (((px - cx).powi(2) + (py - cy).powi(2)).sqrt(), t)
}

/// A hole that is bright where it is eaten out of plaster, stone or dirt: a
/// black hole in a crater of pale dust, with cracks running away from it and
/// chips scattered about. `tint` is the color of the dust.
fn crater(seed: u64, tint: [f32; 3]) -> Vec<u8> {
    let mut rng = Rng::new(seed);
    let mut cv = Canvas::new();
    let irregular = move |s: u64, x: f32, y: f32, amount: f32| {
        // How far out this direction reaches, 1 +/- amount
        let a = y.atan2(x);
        1.0 + (noise(s, 4.0 + a.cos() * 2.2, 4.0 + a.sin() * 2.2) - 0.5) * 2.0 * amount
    };
    let (r_hole, r_crater, r_soot) = (rng.range(3.0, 3.8), rng.range(9.0, 12.0), rng.range(24.0, 29.0));

    // Soot and scuffing round about
    cv.lay(|x, y| {
        let r = (x * x + y * y).sqrt() / irregular(seed ^ 1, x, y, 0.35);
        ([0.1, 0.1, 0.1], 0.3 * (1.0 - smooth(r / r_soot)) * (0.5 + fbm(seed ^ 2, x * 0.2, y * 0.2)))
    });
    // The crater, pale where the surface has flaked off
    cv.lay(|x, y| {
        let r = (x * x + y * y).sqrt() / irregular(seed ^ 3, x, y, 0.4);
        let inside = 1.0 - smooth((r - r_crater * 0.8) / (r_crater * 0.25));
        let shade = fbm(seed ^ 4, x * 0.35, y * 0.35);
        // Darker at the edge, where the lip casts a shadow
        let lip = smooth((r - r_crater * 0.55) / (r_crater * 0.45));
        (mix(mix(tint, mul(tint, 0.6), shade), mul(tint, 0.4), lip * 0.6), inside * 0.95)
    });
    // Cracks
    for _ in 0..(5 + (rng.next() * 4.0) as usize) {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let (from, len) = (r_crater * 0.6, rng.range(r_crater * 1.1, r_crater * 2.4));
        let start = [a.cos() * from, a.sin() * from];
        let bend = rng.range(-0.25, 0.25);
        let end = [(a + bend).cos() * (from + len), (a + bend).sin() * (from + len)];
        cv.lay(move |x, y| {
            let (d, t) = segment(x, y, start, end);
            ([0.15, 0.14, 0.13], 0.7 * (1.0 - smooth(d / (1.1 - 0.6 * t))) * (1.0 - t * 0.6))
        });
    }
    // Chips lying round the hole
    for _ in 0..14 {
        let (a, r) = (rng.range(0.0, std::f32::consts::TAU), rng.range(r_crater * 0.9, r_soot * 0.9));
        let (cx, cy, cr) = (a.cos() * r, a.sin() * r, rng.range(0.7, 1.7));
        cv.lay(move |x, y| (mul(tint, 1.05), 0.8 * (1.0 - smooth(((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / cr))));
    }
    // The hole itself, black in the middle with a ragged edge
    cv.lay(|x, y| {
        let r = (x * x + y * y).sqrt() / irregular(seed ^ 5, x, y, 0.3);
        let d = 1.0 - smooth((r - r_hole * 0.7) / (r_hole * 0.5));
        let depth = 1.0 - smooth(r / r_hole);
        ([0.02 + 0.08 * (1.0 - depth), 0.02 + 0.08 * (1.0 - depth), 0.02 + 0.07 * (1.0 - depth)], d)
    });
    cv.into_rgba()
}

/// A hole in wood: the grain runs up the picture, and the wood tears along it,
/// leaving long pale splinters standing out of a dark ragged crater.
fn wood_hole(seed: u64) -> Vec<u8> {
    let mut rng = Rng::new(seed);
    let mut cv = Canvas::new();
    let r_hole = rng.range(2.8, 3.5);
    // The torn crater, longer along the grain
    let (ax, ay) = (rng.range(6.0, 8.0), rng.range(12.0, 17.0));
    cv.lay(|x, y| {
        let wob = 1.0 + (noise(seed ^ 1, x * 0.3 + 9.0, y * 0.3 + 9.0) - 0.5) * 0.7;
        let r = ((x / ax).powi(2) + (y / ay).powi(2)).sqrt() / wob;
        let streak = noise(seed ^ 2, x * 1.4, y * 0.12); // fibers running along the grain
        (mix([0.2, 0.11, 0.05], [0.42, 0.26, 0.12], streak), 0.9 * (1.0 - smooth((r - 0.6) / 0.4)))
    });
    // Splinters, mostly lying along the grain, some torn out to the side
    for _ in 0..(14 + (rng.next() * 8.0) as usize) {
        let along = rng.next() < 0.75;
        let mut a = if along {
            std::f32::consts::FRAC_PI_2 + rng.range(-0.3, 0.3) + if rng.next() < 0.5 { std::f32::consts::PI } else { 0.0 }
        } else {
            rng.range(0.0, std::f32::consts::TAU)
        };
        let len = if along { rng.range(10.0, 29.0) } else { rng.range(5.0, 13.0) };
        let width = rng.range(1.2, 2.8);
        let from = rng.range(1.0, 5.0);
        a += 0.0;
        let start = [a.cos() * from, a.sin() * from];
        let bend = rng.range(-0.18, 0.18);
        let end = [start[0] + (a + bend).cos() * len, start[1] + (a + bend).sin() * len];
        let pale = mix([0.86, 0.68, 0.42], [0.74, 0.54, 0.3], rng.next());
        cv.lay(move |x, y| {
            let (d, t) = segment(x, y, start, end);
            let w = width * (1.0 - t * 0.92);
            if d > w {
                return (pale, 0.0);
            }
            // The edges are darker, the flat of the splinter pale
            let edge = smooth((d / w - 0.55) / 0.45);
            (mix(pale, [0.4, 0.25, 0.12], edge * 0.8), 0.95 * (1.0 - smooth((d - w * 0.85) / (w * 0.15 + 0.01))))
        });
    }
    // The hole, a little longer along the grain
    cv.lay(|x, y| {
        let r = ((x / r_hole).powi(2) + (y / (r_hole * 1.25)).powi(2)).sqrt()
            / (1.0 + (noise(seed ^ 3, x * 0.5 + 3.0, y * 0.5 + 3.0) - 0.5) * 0.5);
        let depth = 1.0 - smooth(r);
        ([0.03 + 0.1 * (1.0 - depth), 0.02 + 0.06 * (1.0 - depth), 0.01 + 0.03 * (1.0 - depth)], 1.0 - smooth((r - 0.8) / 0.3))
    });
    cv.into_rgba()
}

/// A hole punched through sheet metal: a black hole with its edge turned in as
/// petals, a bright burnished lip, and paint scuffed back to bare steel.
fn metal_hole(seed: u64) -> Vec<u8> {
    let mut rng = Rng::new(seed);
    let mut cv = Canvas::new();
    let r0 = rng.range(2.6, 3.3);
    let petals = 6 + (rng.next() * 3.0) as i32;
    let phase = rng.range(0.0, std::f32::consts::TAU);
    let r_scuff = rng.range(15.0, 20.0);
    // Paint scuffed off to bare metal, streaked outward
    cv.lay(|x, y| {
        let a = y.atan2(x);
        let r = (x * x + y * y).sqrt();
        let reach = r_scuff * (0.6 + 0.7 * noise(seed ^ 1, 3.0 + a.cos() * 3.0 + a * 2.0, 3.0 + a.sin() * 3.0));
        let streak = 0.6 + 0.6 * noise(seed ^ 2, a * 9.0, 1.0);
        (mix([0.5, 0.53, 0.58], [0.72, 0.75, 0.8], noise(seed ^ 3, x * 0.4, y * 0.4)), 0.45 * (1.0 - smooth(r / reach)) * streak)
    });
    // The petals of metal pushed in round the hole
    cv.lay(|x, y| {
        let a = y.atan2(x);
        let r = (x * x + y * y).sqrt();
        let reach = r0 * (1.9 + 0.7 * noise(seed ^ 4, a * 3.0 + 5.0, 2.0));
        let lit = 0.5 + 0.5 * (a * petals as f32 + phase).sin();
        (mix([0.4, 0.42, 0.46], [0.8, 0.82, 0.87], lit), 0.9 * (1.0 - smooth((r - reach) / 1.2)))
    });
    // A bright lip
    cv.lay(move |x, y| {
        let r = (x * x + y * y).sqrt();
        let lip = 1.0 - smooth(((r - r0 * 1.15).abs()) / (r0 * 0.28));
        ([0.95, 0.96, 0.98], 0.65 * lip)
    });
    // Scratches where the bullet dragged the paint
    for _ in 0..(3 + (rng.next() * 3.0) as usize) {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let (from, len) = (r0 * 1.6, rng.range(7.0, 16.0));
        let (start, end) = ([a.cos() * from, a.sin() * from], [a.cos() * (from + len), a.sin() * (from + len)]);
        cv.lay(move |x, y| {
            let (d, t) = segment(x, y, start, end);
            ([0.95, 0.96, 0.98], 0.55 * (1.0 - smooth(d / 0.8)) * (1.0 - t))
        });
    }
    // The hole
    cv.lay(move |x, y| {
        let a = y.atan2(x);
        let r = (x * x + y * y).sqrt() / (1.0 + (noise(seed ^ 5, 4.0 + a.cos() * 2.0, 4.0 + a.sin() * 2.0) - 0.5) * 0.35);
        ([0.015, 0.015, 0.02], 1.0 - smooth((r - r0 * 0.8) / (r0 * 0.3)))
    });
    cv.into_rgba()
}

/// Soot thrown out from a blast: dark and thick in the middle, with ragged, streaky edges
fn scorch(seed: u64) -> Vec<u8> {
    let mut cv = Canvas::new();
    let r_max = TEXTURE_SIZE as f32 * 0.47;
    cv.lay(|x, y| {
        let a = y.atan2(x);
        let r = (x * x + y * y).sqrt();
        let reach = r_max * (0.55 + 0.45 * noise(seed ^ 1, 3.0 + a.cos() * 2.5, 3.0 + a.sin() * 2.5));
        let streak = (0.75 + 0.5 * noise(seed ^ 2, a * 7.0, 1.0)).min(1.1);
        let grain = fbm(seed ^ 3, x * 0.22, y * 0.22);
        ([0.05, 0.045, 0.04], 0.85 * (1.0 - smooth(r / (reach * streak))) * (0.55 + 0.6 * grain))
    });
    cv.into_rgba()
}

/// The picture of a hole in `surface`, `TEXTURE_SIZE` pixels square, RGBA. `seed` makes each one different.
pub fn hole_texture(surface: Surface, seed: u64) -> Vec<u8> {
    match surface {
        Surface::Wood => wood_hole(seed),
        Surface::Metal => metal_hole(seed),
        Surface::Earth => crater(seed, [0.42, 0.33, 0.22]),
        Surface::Soft => crater(seed, [0.45, 0.44, 0.42]),
        Surface::Concrete | Surface::Glass => crater(seed, [0.80, 0.78, 0.72]),
        Surface::Scorch => scorch(seed),
        // The wound stain is the game's own picture; this stands in if it is missing
        Surface::Wound => crater(seed, [0.35, 0.02, 0.02]),
    }
}

// ---- Debris ------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A thin sliver of wood
    Splinter,
    /// A hot streak of metal
    Spark,
    /// A small hard fragment
    Chip,
    /// One of the hundreds of burning fragments a grenade throws: white-hot, cooling to red
    Flare,
    /// What a fragment becomes once it has cooled: a dull red point that fades
    Ember,
    /// A drop of blood thrown from a hit, drawn with the game's blood_droplet_1 picture
    Droplet,
}

/// The blood a hit throws: how many drops, by the class of the hit (class 1 is a bullet, which
/// is the only one used here; 2 and 3 are the original's other classes, none for any other)
pub fn droplet_count(class: u8) -> usize {
    match class {
        1 => 5,
        2 | 3 => 11,
        _ => 0,
    }
}

/// Half the angle of the cone the drops fly in, in radians (pi / 8)
pub const DROPLET_CONE: f32 = std::f32::consts::FRAC_PI_8;
/// The speed the drops are thrown at, units a second, give or take a fifth
pub const DROPLET_SPEED: f32 = 150.0;
/// How big a drop is, across, and how far each drop's size strays from that, as a share of it
/// either way
pub const DROPLET_SIZE: f32 = 2.0;
pub const DROPLET_SPREAD: f32 = 0.4;
/// How long the drops of a hit last: all of them go together
pub const DROPLET_SECONDS: f32 = 0.9;
/// The colour of a drop: (80, 0, 0) of 255
pub const DROPLET_COLOR: [f32; 3] = [80.0 / 255.0, 0.0, 0.0];

#[derive(Clone, Debug)]
pub struct Particle {
    pub kind: Kind,
    pub pos: V3,
    /// Where it was before the last update
    pub prev: V3,
    vel: V3,
    pub age: f32,
    pub life: f32,
    pub color: [f32; 3],
    /// How long the piece is, for drawing it as a streak
    pub len: f32,
    gravity: f32,
}

impl Particle {
    /// The tail of the streak: where the particle was a moment ago
    pub fn tail(&self) -> V3 {
        if self.kind == Kind::Flare {
            return self.prev;
        }
        let v = norm(self.vel);
        let l = match self.kind {
            Kind::Spark => (dot(self.vel, self.vel).sqrt() * 0.025).clamp(0.5, self.len),
            Kind::Flare => (dot(self.vel, self.vel).sqrt() * 0.03).clamp(0.5, self.len),
            _ => self.len,
        };
        sub(self.pos, mul(v, l))
    }

    /// 1 when new, fading to 0
    pub fn alpha(&self) -> f32 {
        let t = (self.age / self.life).clamp(0.0, 1.0);
        match self.kind {
            // A fragment is as bright as it gets until it is gone
            Kind::Flare => 1.0 - 0.5 * t,
            // A drop keeps its colour, as the original's bits do
            Kind::Droplet => 1.0,
            _ => 1.0 - t,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PuffKind {
    Dust,
    /// The flash of a spark: the original's spark_center sprite
    Flash,
    /// A grenade's fireball, one frame of the original's three (simple_blast_01, _02, _03: 0, 1, 2)
    Fireball(u8),
    /// The original's smoke sprite, grenade_smoke_1
    Smoke,
    /// A flashbang's burst: the original's flashbang_01 sprite
    Burst,
    /// The puffs round a flashbang's burst: the original's flashbang_02 sprite
    BurstCloud,
    /// A smoke grenade's cloud (the option `smoke_cloud`): swells at once, holds, thins at the end
    Cloud,
    /// A black bit an emitter throws: the original's partcle_black000 picture
    Black,
    /// A flare an emitter throws: the original's flare_center_01 picture
    FlareBit,
    /// The breaching charge's blast, the original's breachBlast2 model (drawn as a model, not a sprite)
    BreachModel,
}

impl PuffKind {
    /// The game's picture this is drawn with, as its file is named under data/texture (without
    /// the extension). Empty for the model.
    pub fn texture(&self) -> &'static str {
        match self {
            PuffKind::Dust => "TGAdirt_cloud",
            PuffKind::Flash => "TGAspark_center",
            PuffKind::Fireball(0) => "TGAsimple_blast_01",
            PuffKind::Fireball(1) => "TGAsimple_blast_02",
            PuffKind::Fireball(_) => "TGAsimple_blast_03",
            PuffKind::Smoke | PuffKind::Cloud => "TGAgrenade_smoke_1",
            PuffKind::Burst => "TGAflashbang_01",
            PuffKind::BurstCloud => "TGAflashbang_02",
            PuffKind::Black => "partcle_black000",
            PuffKind::FlareBit => "TGAflare_center_01",
            PuffKind::BreachModel => "",
        }
    }

    /// Every kind drawn with a picture
    pub const PICTURED: [PuffKind; 11] = [PuffKind::Dust, PuffKind::Flash, PuffKind::Fireball(0), PuffKind::Fireball(1), PuffKind::Fireball(2),
        PuffKind::Smoke, PuffKind::Burst, PuffKind::BurstCloud, PuffKind::Cloud, PuffKind::Black, PuffKind::FlareBit];
}

/// How one of the original's sprites lives: it keeps its colour and opacity, grows or shrinks at a
/// steady rate, and moves by its own rule (see `Effects::update`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule {
    /// How opaque it is, all its life (unless it fades)
    pub opacity: f32,
    /// It fades evenly from `opacity` to nothing over its life (the original sets the opacity of
    /// a flashbang's puffs each frame this way)
    pub fade: bool,
    /// Size gained a second (less than none shrinks it, never below nothing)
    pub grow: f32,
    /// Share of its speed it loses a second
    pub drag: f32,
    /// How hard it is pulled down, units a second squared
    pub gravity: f32,
    /// How fast it rises besides, units a second
    pub rise: f32,
    /// A smoke trail's sprite flies along its trail's curve instead
    pub trail: Option<Trail>,
    /// The colour and opacity it goes to, evenly from its own colour and `opacity`, over its life
    /// (a trail's sprite: over its trail's time), as the original's draw sets a sprite's colour
    /// each frame by blending two
    pub to: Option<[f32; 4]>,
}

impl Default for Rule {
    fn default() -> Self {
        Rule { opacity: 1.0, fade: false, grow: 0.0, drag: 0.0, gravity: 0.0, rise: 0.0, trail: None, to: None }
    }
}

/// Where a sprite of a grenade's smoke trail is: at trail time `t` (the sprite's own start `t0`
/// plus its age, no further than `SMOKE_TRAIL_SECONDS`) it is at `from + vel t + gravity t^2 / 2`,
/// and `(SMOKE_TRAIL_SECONDS - t) * 30 + 30` wide, times the blast's scale
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trail {
    pub from: V3,
    pub vel: V3,
    pub t0: f32,
    pub scale: f32,
}

impl Trail {
    fn time(&self, age: f32) -> f32 {
        (self.t0 + age.max(0.0)).min(SMOKE_TRAIL_SECONDS)
    }

    fn at(&self, age: f32) -> V3 {
        let t = self.time(age);
        add(add(self.from, mul(self.vel, t)), [0.0, 0.5 * SMOKE_TRAIL_GRAVITY * t * t, 0.0])
    }

    fn width(&self, age: f32) -> f32 {
        ((SMOKE_TRAIL_SECONDS - self.time(age)) * 30.0 + 30.0) * self.scale
    }
}

/// A soft cloud that swells and fades, or one of the original's sprites (`rule`)
#[derive(Clone, Debug, PartialEq)]
pub struct Puff {
    pub kind: PuffKind,
    pub pos: V3,
    vel: V3,
    /// Seconds since it showed; below nothing it has not shown yet
    pub age: f32,
    pub life: f32,
    pub size: (f32, f32),
    pub color: [f32; 3],
    /// For a ring: the direction it faces (the surface's normal). Other puffs face the camera.
    /// For the breaching charge's model: the way the charge faces.
    pub axis: Option<V3>,
    /// The original's sprites follow their own rule; ours (none) slow down, swell and fade
    pub rule: Option<Rule>,
}

impl Puff {
    /// One of the original's sprites: at `pos`, showing in `delay` seconds for `life` seconds,
    /// `size` across to begin with
    pub fn original(kind: PuffKind, pos: V3, vel: V3, delay: f32, life: f32, size: f32, color: [f32; 3], rule: Rule) -> Puff {
        Puff { kind, pos, vel, age: -delay, life, size: (size, size), color, axis: None, rule: Some(rule) }
    }

    /// Whether it shows yet
    pub fn shown(&self) -> bool {
        self.age >= 0.0
    }

    /// Its colour and opacity now
    pub fn rgba(&self) -> [f32; 4] {
        let [r, g, b] = self.color;
        if let Some((rule, to)) = self.rule.and_then(|rule| Some((rule, rule.to?))) {
            if !self.shown() {
                return [r, g, b, 0.0];
            }
            let t = match rule.trail {
                Some(trail) => trail.time(self.age) / SMOKE_TRAIL_SECONDS,
                None => (self.age / self.life).clamp(0.0, 1.0),
            };
            let from = [r, g, b, rule.opacity];
            return std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t);
        }
        [r, g, b, self.alpha()]
    }

    pub fn alpha(&self) -> f32 {
        if let Some(rule) = self.rule {
            if !self.shown() {
                return 0.0;
            }
            if rule.to.is_some() {
                return self.rgba()[3];
            }
            return if rule.fade { rule.opacity * (1.0 - self.age / self.life).clamp(0.0, 1.0) } else { rule.opacity };
        }
        if self.kind == PuffKind::Cloud {
            return ((self.life - self.age) / CLOUD_THIN).clamp(0.0, 1.0);
        }
        (1.0 - self.age / self.life).clamp(0.0, 1.0)
    }

    /// Current size, growing from the first to the second
    pub fn current_size(&self) -> f32 {
        if let Some(rule) = self.rule {
            if let Some(trail) = rule.trail {
                return trail.width(self.age);
            }
            return (self.size.0 + rule.grow * self.age.max(0.0)).max(0.0);
        }
        if self.kind == PuffKind::Cloud {
            return self.size.0 + (self.size.1 - self.size.0) * (self.age / crate::grenade::SMOKE_SWELL).clamp(0.0, 1.0);
        }
        self.size.0 + (self.size.1 - self.size.0) * (self.age / self.life).clamp(0.0, 1.0)
    }
}

/// Everything in the air from bullet impacts
#[derive(Clone, Debug, Default)]
pub struct Effects {
    pub particles: Vec<Particle>,
    pub puffs: Vec<Puff>,
}

/// Seconds a smoke cloud takes to thin away at the end of its life
const CLOUD_THIN: f32 = 4.0;
/// How many puffs make a smoke cloud
const CLOUD_PUFFS: usize = 18;

// The original's grenade effect, as its object lays it out and runs it. It goes in phases: the
// first 0.1 s, then 0.2 s more, then 3 s more; things start at the phase changes.

/// The first phase of a grenade's effect, seconds: the trails, the cloud and the black bits
/// start when it ends, and the light patch goes
pub const FRAG_FIRST: f32 = 0.1;
/// The second phase: the rising smoke starts when it ends
pub const FRAG_SECOND: f32 = 0.2;
/// The fireball: a flip book of three pictures, shown this long each, 100 wide at scale 1 and
/// growing 100 a second, drifting up off a surface at 200 a second (the original's numbers; the
/// drift's direction is (-10..10, 30, -10..10), made one long, though that it is made one long is
/// not settled)
pub const FIREBALL_FRAMES: [f32; 3] = [0.1, 0.1, 1.5];
pub const FIREBALL_SIZE: f32 = 100.0;
pub const FIREBALL_GROW: f32 = 100.0;
pub const FIREBALL_DRIFT: f32 = 200.0;
/// The colour and opacity the fireball's last picture starts at and fades to over its 1.5 s (the
/// first two stay white and whole): the original's draw blends two colours by the time left
pub const FIREBALL_LAST: ([f32; 4], [f32; 4]) = ([0.8, 0.8, 0.8, 0.7], [0.8, 0.8, 0.8, 0.0]);
/// The smoke trails: four trails of six sprites, spread over the first `SMOKE_TRAIL_SECONDS` of
/// the trail, 300 units out a second, pulled down at 80 units a second squared; each sprite runs
/// on along the trail until the trail's two seconds are up, and then they all go
pub const SMOKE_TRAILS: usize = 4;
pub const SMOKE_TRAIL_STEPS: usize = 6;
pub const SMOKE_TRAIL_SECONDS: f32 = 2.0;
pub const SMOKE_TRAIL_SPEED: f32 = 300.0;
pub const SMOKE_TRAIL_GRAVITY: f32 = -80.0;
/// A trail sprite's colour and opacity at the trail's start and at its end: white, from 0.7 to clear.
/// Not settled: the opacity it ends at is a value the game never sets that we found, so it is
/// taken as none (clear).
pub const SMOKE_TRAIL_LOOK: ([f32; 4], [f32; 4]) = ([1.0, 1.0, 1.0, 0.7], [1.0, 1.0, 1.0, 0.0]);
/// The cloud the blast leaves: two columns of two sprites, 160 wide at scale 1 and half their
/// width up, drifting out at 15 a second that halves as it goes, growing 30 a second, for 12 s.
/// The later sprites of a column are smaller and slower; by how much is not settled (here half).
pub const FRAG_CLOUD_COLUMNS: usize = 2;
pub const FRAG_CLOUD_PER_COLUMN: usize = 2;
pub const FRAG_CLOUD_SIZE: f32 = 160.0;
pub const FRAG_CLOUD_SPEED: f32 = 15.0;
pub const FRAG_CLOUD_SECONDS: f32 = 12.0;
/// The cloud's colour and opacity at the start and at the end of its 12 s: from white at 0.6 to a
/// clear light grey, never a solid ball
pub const FRAG_CLOUD_LOOK: ([f32; 4], [f32; 4]) = ([1.0, 1.0, 1.0, 0.6], [0.8, 0.8, 0.8, 0.0]);
/// The smoke rising off a surface: four grey sprites, 75 wide, rising 150 a second and growing
/// 30 a second, each for 3 s, one after another over those 3 s (how far apart they start is not
/// settled: here evenly, 0.75 s)
pub const FRAG_RISING: usize = 4;
pub const FRAG_RISING_SIZE: f32 = 75.0;
pub const FRAG_RISING_SPEED: f32 = 150.0;
pub const FRAG_RISING_SECONDS: f32 = 3.0;
/// The rising smoke's colour and opacity at the start and at the end of its 3 s: grey and whole, to
/// a clear dark grey
pub const FRAG_RISING_LOOK: ([f32; 4], [f32; 4]) = ([0.7, 0.7, 0.7, 1.0], [0.1, 0.1, 0.1, 0.0]);
/// The black bits: five directions of two, within 0.4 pi of the surface's normal, at 1000 a
/// second give or take a fifth, 4 across at scale 1, all gone 1.75 s after they start
pub const FRAG_BITS: (usize, usize) = (5, 2);
pub const FRAG_BITS_CONE: f32 = 0.4 * std::f32::consts::PI;
pub const FRAG_BITS_SPEED: f32 = 1000.0;
pub const FRAG_BITS_SIZE: f32 = 4.0;
pub const FRAG_BITS_SECONDS: f32 = 1.75;
/// What pulls an emitter's bits down, units a second squared
pub const BITS_GRAVITY: f32 = 980.0;

/// A flashbang's effect: the burst and the light patch for its first 0.066 s; then three
/// flashbang_02 puffs that shrink 100 a second and fade from whole to nothing for 0.167 s; then
/// those puffs turn to grey smoke that flies off at 300 a second for 1 s
pub const FLASH_FIRST: f32 = 0.066;
pub const FLASH_SECOND: f32 = 0.167;
pub const FLASH_SMOKE_SECONDS: f32 = 1.0;
/// The burst sprite: 250 wide, 82.5 units out along the surface's normal
pub const BURST_SIZE: f32 = 250.0;
pub const BURST_OUT: f32 = 250.0 * 0.33;
/// The puffs round it: how many, how big (48 to 160) and how far each strays: 5 to either side
/// and 0 to 15 up
pub const BURST_PUFFS: usize = 3;
pub const BURST_PUFF_SIZE: (f32, f32) = (48.0, 160.0);
/// The flares a flashbang throws from 30 units above where it went off: thirty directions of
/// three, within pi / 6 of the normal, at 1000 a second, 4 across, white, for 0.75 s (that they
/// leave along the surface's normal is not settled)
pub const FLASH_BITS: (usize, usize) = (30, 3);
pub const FLASH_BITS_CONE: f32 = std::f32::consts::PI / 6.0;

/// The breaching charge's model, from data/model
pub const BREACH_MODEL: &str = "breachBlast2.qob";
/// The breaching charge's phases: the model and the light patch alone for 0.066 s; then the bits
/// and the smoke start, and the model stretches and fades for 0.167 s. The model goes when that
/// stretch ends: when the original takes it away is not settled.
pub const BREACH_FIRST: f32 = 0.066;
pub const BREACH_SECOND: f32 = 0.167;
/// Its emitters: four, at these places in the charge's frame (across, up, out), each throwing
/// five bits within 2 pi / 7 of the way the charge faces, 6 across; a coin picks black bits at
/// 1000 a second for 0.7 s or flares at 1500 a second for 0.35 s. Which way the charge faces is
/// not settled: here, out of the surface it was put on.
pub const BREACH_EMITTERS: [V3; 4] = [[0.0, 0.0, 0.0], [-50.0, 0.0, 0.0], [0.0, -100.0, 0.0], [50.0, 0.0, 0.0]];
pub const BREACH_BITS: usize = 5;
pub const BREACH_BITS_CONE: f32 = 2.0 * std::f32::consts::PI / 7.0;
/// Its smoke: six sprites, 50 wide and growing 20 a second, thrown within pi / 8 of the way it
/// faces at 280 to 380 a second, losing 1.2 of their speed a second and rising 20 a second, for 8 s
pub const BREACH_SMOKE: usize = 6;
pub const BREACH_SMOKE_SECONDS: f32 = 8.0;

/// The light patch (the original's FX_spotlight picture) a blast lays on what is around it: its
/// size, and how long it lies there. The size is the original's number; that it is half the
/// patch's side (as the size of its other decals is) is not settled.
pub fn spotlight(kind: crate::sim::BlastKind, scale: f32) -> (f32, f32) {
    use crate::sim::BlastKind;
    match kind {
        BlastKind::Frag | BlastKind::Fuel => (500.0 * scale, FRAG_FIRST),
        BlastKind::Flash => (1500.0, FLASH_FIRST),
        BlastKind::Breach => (500.0, BREACH_FIRST),
    }
}

/// How many cells a side of the grid that cuts a decal to its surface has (`Decal::laid_on`)
pub const COVER_CELLS: usize = 64;
const COVER_WORDS: usize = COVER_CELLS * COVER_CELLS / 64;
/// How far off the surface `Decal::laid_on` tries each cell from: a step down to a surface
/// farther than twice this under a cell (the ground outside a raised floor) ends the decal there
const COVER_LIFT: f32 = 8.0;

/// The side of a blast's scorch mark: twice the original's 70, reading that as half the side as
/// the size of its other decals is. Not settled: it may be the whole side.
pub const SCORCH_SIZE: f32 = 140.0;

/// A direction within `max` radians of `dir`, picked as the original's emitters pick one: the
/// straight-out direction turned about a random axis across it by an angle from `min` to `max`
fn in_cone(rng: &mut Rng, dir: V3, min: f32, max: f32) -> V3 {
    let d = norm(dir);
    let (u, v) = tangents(d);
    let axis = norm(add(mul(u, rng.range(-1.0, 1.0)), mul(v, rng.range(-1.0, 1.0))));
    let angle = rng.range(min, max);
    // The direction turned about `axis` by `angle`: it leans off `dir` toward axis x dir
    add(mul(d, angle.cos()), mul(cross(axis, d), angle.sin()))
}

/// The bits an emitter throws: `dirs` directions of `per` bits each from `at`, within `cone` of
/// `dir`, at `speed` give or take a fifth, `size` across, `color`; it starts in `delay` seconds
/// and all its bits go `life` seconds after that. The second and later bits of a direction start
/// 0.01 s after the one before.
#[allow(clippy::too_many_arguments)]
fn emit(rng: &mut Rng, kind: PuffKind, at: V3, dir: V3, (dirs, per): (usize, usize), cone: f32, speed: f32, size: f32, color: [f32; 3], delay: f32, life: f32) -> Vec<Puff> {
    let rule = Rule { gravity: BITS_GRAVITY, ..Rule::default() };
    let mut out = Vec::new();
    for _ in 0..dirs {
        let d = in_cone(rng, dir, 0.0, cone);
        for k in 0..per {
            let lag = 0.01 * k as f32;
            let v = mul(d, speed * rng.range(0.8, 1.2));
            out.push(Puff::original(kind, at, v, delay + lag, life - lag, size, color, rule));
        }
    }
    out
}

/// The original's breaching charge going off at `at`, facing `dir`: its model, the bits of its
/// four emitters and its smoke. `seed` is from the sim, so every machine draws the same.
pub fn breach_effect(at: V3, dir: V3, seed: u64) -> Vec<Puff> {
    let mut rng = Rng::new(seed);
    let out_dir = norm(dir);
    // The charge's frame: across, up and out
    let up0 = if out_dir[1].abs() > 0.95 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] };
    let across = norm(cross(up0, out_dir));
    let up = cross(out_dir, across);
    let place = |o: V3| add(at, add(add(mul(across, o[0]), mul(up, o[1])), mul(out_dir, o[2])));
    // The model shows until its stretch ends (not settled, see `BREACH_SECOND`)
    let mut puffs = vec![Puff { kind: PuffKind::BreachModel, pos: at, vel: [0.0; 3], age: 0.0, life: BREACH_FIRST + BREACH_SECOND, size: (1.0, 1.0), color: [1.0; 3], axis: Some(out_dir), rule: Some(Rule::default()) }];
    for offset in BREACH_EMITTERS {
        let (kind, speed, life) = if rng.next() < 0.5 { (PuffKind::Black, 1000.0, 0.7) } else { (PuffKind::FlareBit, 1500.0, 0.35) };
        puffs.extend(emit(&mut rng, kind, place(offset), out_dir, (BREACH_BITS, 1), BREACH_BITS_CONE, speed, 6.0, [0.0; 3], BREACH_FIRST, life));
    }
    let rule = Rule { grow: 20.0, drag: 1.2, rise: 20.0, ..Rule::default() };
    for _ in 0..BREACH_SMOKE {
        let d = in_cone(&mut rng, out_dir, 0.0, std::f32::consts::PI / 8.0);
        let v = mul(d, rng.range(280.0, 380.0));
        puffs.push(Puff::original(PuffKind::Smoke, at, v, BREACH_FIRST, BREACH_SMOKE_SECONDS, 50.0, [1.0; 3], rule));
    }
    puffs
}

/// How far the breaching charge's model is through its stretch and fade at `age`: its length
/// along the way it faces (growing 8 a second to 2) and its opacity (losing 2 a second). That it
/// starts at a length and opacity of 1 is not settled.
pub fn breach_model_look(age: f32) -> (f32, f32) {
    let t = (age - BREACH_FIRST).clamp(0.0, BREACH_SECOND);
    ((1.0 + 8.0 * t).min(2.0), (1.0 - 2.0 * t).max(0.0))
}

/// How many burning fragments a grenade throws
pub const FLARES: usize = 1500;
/// How fast they go, slowest to fastest (around 200 feet per second), and how far they glow before they are gone
const FLARE_SPEED: (f32, f32) = (5000.0, 7200.0);
const FLARE_RANGE: (f32, f32) = (180.0, 330.0);
const FLARE_HOT: [f32; 3] = [1.0, 0.95, 0.75];
const FLARE_COOL: [f32; 3] = [0.9, 0.18, 0.04];
const EMBER_COOL: [f32; 3] = [0.3, 0.04, 0.0];
/// How many embers a blast throws, fewest to most
const EMBERS: (usize, usize) = (8, 24);
/// How fast an ember leaves, slowest to fastest
const EMBER_SPEED: (f32, f32) = (500.0, 1800.0);
const EMBER_GRAVITY: f32 = 980.0;

/// Two unit vectors across `n`, at right angles to each other
fn tangents(n: V3) -> (V3, V3) {
    let a = if n[1].abs() > 0.95 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = norm(cross(a, n));
    (u, cross(n, u))
}

/// Chance a bullet striking metal throws sparks
pub const SPARK_CHANCE: f32 = 0.4;

impl Effects {
    /// Throw debris from a bullet hitting `surface` at `point`: ours, not the original's (the
    /// setting `fx_extras`). `normal` faces out of the surface and `dir` is the bullet's direction.
    /// Returns whether metal sparked (the hit's sound does not follow it: see `stp::bullet_hit_sound`).
    pub fn impact(&mut self, surface: Surface, point: V3, normal: V3, dir: V3, seed: u64) -> bool {
        let mut rng = Rng::new(seed);
        let n = norm(normal);
        let p = add(point, mul(n, 0.6));
        // A random direction along the surface
        let along = |rng: &mut Rng| {
            let r = norm([rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)]);
            norm(sub(r, mul(n, dot(r, n))))
        };
        // The bullet's direction bounced off the surface
        let bounce = norm(sub(dir, mul(n, 2.0 * dot(dir, n))));
        let mut sparked = false;
        match surface {
            Surface::Wood => {
                for _ in 0..(10 + (rng.next() * 9.0) as usize) {
                    let speed = rng.range(120.0, 420.0);
                    let v = add(add(mul(n, speed), mul(along(&mut rng), rng.range(0.0, 160.0))), mul(bounce, rng.range(0.0, 60.0)));
                    self.particles.push(Particle {
                        kind: Kind::Splinter,
                        pos: p,
                        prev: p,
                        vel: v,
                        age: 0.0,
                        life: rng.range(0.5, 1.1),
                        color: mix([0.88, 0.7, 0.45], [0.6, 0.42, 0.24], rng.next()),
                        len: rng.range(1.5, 5.5),
                        gravity: 980.0,
                    });
                }
                self.dust(&mut rng, p, n, [0.6, 0.48, 0.32], 2, 0.2);
            }
            Surface::Metal => {
                if rng.next() < SPARK_CHANCE {
                    sparked = true;
                    // Sparks keep most of the bullet's speed and carry on much the way it was
                    // going, skimming off the surface: a few fast streaks in a narrow fan, not a plume
                    let along_surface = norm(sub(dir, mul(n, dot(dir, n))));
                    let heading = norm(add(mul(bounce, 0.55), mul(along_surface, 0.45)));
                    for _ in 0..(2 + (rng.next() * 4.0) as usize) {
                        let speed = rng.range(900.0, 2600.0);
                        let fan = add(mul(along(&mut rng), rng.range(0.0, 0.16)), mul(n, rng.range(0.0, 0.12)));
                        let v = mul(norm(add(heading, fan)), speed);
                        self.particles.push(Particle {
                            kind: Kind::Spark,
                            pos: p,
                            prev: p,
                            vel: v,
                            age: 0.0,
                            life: rng.range(0.08, 0.28),
                            color: mix([1.0, 0.96, 0.8], [1.0, 0.6, 0.2], rng.next()),
                            len: rng.range(6.0, 16.0),
                            gravity: 500.0,
                        });
                    }
                    self.puffs.push(Puff { kind: PuffKind::Flash, pos: p, vel: [0.0; 3], age: 0.0, life: 0.04, size: (4.0, 7.0), color: [1.0, 0.9, 0.6], axis: None, rule: None });
                }
            }
            Surface::Concrete | Surface::Earth => {
                let dust = if surface == Surface::Earth { [0.45, 0.36, 0.25] } else { [0.72, 0.7, 0.66] };
                for _ in 0..(5 + (rng.next() * 5.0) as usize) {
                    let v = add(mul(n, rng.range(90.0, 320.0)), mul(along(&mut rng), rng.range(0.0, 200.0)));
                    self.particles.push(Particle {
                        kind: Kind::Chip,
                        pos: p,
                        prev: p,
                        vel: v,
                        age: 0.0,
                        life: rng.range(0.4, 0.9),
                        color: mix(dust, mul(dust, 0.6), rng.next()),
                        len: rng.range(0.6, 1.4),
                        gravity: 980.0,
                    });
                }
                self.dust(&mut rng, p, n, dust, 3, 0.35);
            }
            Surface::Glass | Surface::Soft | Surface::Scorch | Surface::Wound => {}
        }
        sparked
    }

    /// A grenade going off at `point` on a surface facing `normal`, `scale` times the stock size
    /// (1; the fueled blasts are 1.5 and 2): the original's effect (its fireball, smoke trails,
    /// cloud, rising smoke and black bits, see the constants above), then, with `extras`, what is
    /// ours: a wave of dust, the fragments, embers and glints of casing, and debris flung out.
    /// `on_surface` is false for a blast in mid-air, which has no ground to throw dust along.
    /// `reach` is how far a ray goes from an origin along a unit direction before it meets
    /// something solid (given the farthest to look), which stops the fragments at walls.
    #[allow(clippy::too_many_arguments)]
    pub fn explosion(&mut self, point: V3, normal: V3, seed: u64, on_surface: bool, extras: bool, scale: f32, reach: &dyn Fn(V3, V3, f32) -> Option<f32>) {
        let mut rng = Rng::new(seed);
        let n = norm(normal);
        let p = add(point, mul(n, 6.0));
        let along = |rng: &mut Rng| {
            let r = norm([rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)]);
            r
        };
        let puff = |kind, pos, vel, life, size, color, axis| Puff { kind, pos, vel, age: 0.0, life, size, color, axis, rule: None };
        let up = [0.0, 1.0, 0.0];
        let white = [1.0; 3];
        // The fireball: three pictures one after the other, growing, and off a surface drifting
        // mostly up (see `FIREBALL_DRIFT`)
        let drift = if on_surface { mul(norm([rng.range(-10.0, 10.0), 30.0, rng.range(-10.0, 10.0)]), FIREBALL_DRIFT) } else { [0.0; 3] };
        let mut start = 0.0;
        for (frame, seconds) in FIREBALL_FRAMES.into_iter().enumerate() {
            // The first two pictures stay white and whole; the last fades out (`FIREBALL_LAST`)
            let (color, rule) = if frame + 1 == FIREBALL_FRAMES.len() {
                let [r, g, b, a] = FIREBALL_LAST.0;
                ([r, g, b], Rule { grow: FIREBALL_GROW, opacity: a, to: Some(FIREBALL_LAST.1), ..Rule::default() })
            } else {
                (white, Rule { grow: FIREBALL_GROW, ..Rule::default() })
            };
            let size = FIREBALL_SIZE * scale + FIREBALL_GROW * start;
            self.puffs.push(Puff::original(PuffKind::Fireball(frame as u8), add(p, mul(drift, start)), drift, start, seconds, size, color, rule));
            start += seconds;
        }
        // The smoke trails, from the end of the first phase: each leaves the blast tilted off
        // straight up by 30 to 60 degrees (any way in mid-air), one trail to each quarter round,
        // and its sprites run on along it to the trail's end. The 30 to 60 degrees are the
        // original's numbers; that they tilt the trail off straight up is not settled.
        let (tu, tv) = tangents(up);
        for quarter in 0..SMOKE_TRAILS {
            let (su, sv) = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)][quarter % 4];
            let axis = norm(add(mul(tu, su * rng.range(0.0, 1.0)), mul(tv, sv * rng.range(0.0, 1.0))));
            let tilt = if on_surface { rng.range(30.0f32, 60.0).to_radians() } else { rng.range(-std::f32::consts::PI, std::f32::consts::PI) };
            let d = add(mul(up, tilt.cos()), mul(cross(axis, up), tilt.sin()));
            for step in 0..SMOKE_TRAIL_STEPS {
                let t0 = SMOKE_TRAIL_SECONDS * step as f32 / SMOKE_TRAIL_STEPS as f32;
                let trail = Trail { from: p, vel: mul(d, SMOKE_TRAIL_SPEED * scale), t0, scale };
                let rule = Rule { trail: Some(trail), opacity: SMOKE_TRAIL_LOOK.0[3], to: Some(SMOKE_TRAIL_LOOK.1), ..Rule::default() };
                // All of a blast's trail sprites go when its trails' time is up
                let [r, g, b, _] = SMOKE_TRAIL_LOOK.0;
                self.puffs.push(Puff::original(PuffKind::Smoke, trail.at(0.0), [0.0; 3], FRAG_FIRST, SMOKE_TRAIL_SECONDS, trail.width(0.0), [r, g, b], rule));
            }
        }
        // The cloud it leaves, from the end of the first phase: two columns, each drifting out
        // one of eight ways across the ground, the later sprites of a column smaller and slower
        // (by how much, and that the eight ways lie across the ground, are not settled)
        let cloud = Rule { grow: 30.0, drag: 0.5, opacity: FRAG_CLOUD_LOOK.0[3], to: Some(FRAG_CLOUD_LOOK.1), ..Rule::default() };
        let cloud_color = [FRAG_CLOUD_LOOK.0[0], FRAG_CLOUD_LOOK.0[1], FRAG_CLOUD_LOOK.0[2]];
        for _ in 0..FRAG_CLOUD_COLUMNS {
            let way = (rng.next() * 8.0) as usize % 8;
            let angle = way as f32 * std::f32::consts::FRAC_PI_4;
            let d = [angle.cos(), 0.0, angle.sin()];
            for k in 0..FRAG_CLOUD_PER_COLUMN {
                let f = 1.0 - k as f32 / FRAG_CLOUD_PER_COLUMN as f32;
                let at = add(p, [0.0, FRAG_CLOUD_SIZE * 0.5 * scale, 0.0]);
                self.puffs.push(Puff::original(PuffKind::Smoke, at, mul(d, FRAG_CLOUD_SPEED * f * scale), FRAG_FIRST, FRAG_CLOUD_SECONDS, FRAG_CLOUD_SIZE * f * scale, cloud_color, cloud));
            }
        }
        // Grey smoke rising off the surface, from the end of the second phase, one sprite after
        // another (their spacing is not settled, see `FRAG_RISING`)
        if on_surface {
            let rising = Rule { grow: 30.0, opacity: FRAG_RISING_LOOK.0[3], to: Some(FRAG_RISING_LOOK.1), ..Rule::default() };
            let [r, g, b, _] = FRAG_RISING_LOOK.0;
            for k in 0..FRAG_RISING {
                let delay = FRAG_FIRST + FRAG_SECOND + k as f32 * FRAG_RISING_SECONDS / FRAG_RISING as f32;
                self.puffs.push(Puff::original(PuffKind::Smoke, p, mul(up, FRAG_RISING_SPEED), delay, FRAG_RISING_SECONDS, FRAG_RISING_SIZE * scale, [r, g, b], rising));
            }
        }
        // The black bits, from the end of the first phase
        self.puffs.extend(emit(&mut rng, PuffKind::Black, p, n, FRAG_BITS, FRAG_BITS_CONE, FRAG_BITS_SPEED, FRAG_BITS_SIZE * scale, [0.0; 3], FRAG_FIRST, FRAG_BITS_SECONDS));
        // Everything below is ours, not the original's, and only with the `fx_extras` setting:
        // a wave of dust, the debris, the fragments, the embers and the glints of casing
        if !extras {
            return;
        }
        // A wave of dust along the surface
        for _ in 0..if on_surface { 30 } else { 0 } {
            let d = along(&mut rng);
            let flat = norm(sub(d, mul(n, dot(d, n))));
            let vel = add(mul(flat, rng.range(500.0, 1700.0)), mul(n, rng.range(20.0, 260.0)));
            self.puffs.push(puff(PuffKind::Dust, p, vel, rng.range(1.6, 3.2), (rng.range(80.0, 140.0), rng.range(340.0, 600.0)), mix([0.78, 0.75, 0.7], [0.55, 0.52, 0.48], rng.next()), None));
        }
        // Debris flung out, mostly low and fast
        for _ in 0..70 {
            let d = along(&mut rng);
            let v = add(mul(d, rng.range(400.0, 2200.0)), if on_surface { mul(n, rng.range(150.0, 900.0)) } else { [0.0; 3] });
            self.particles.push(Particle {
                kind: Kind::Chip,
                pos: p,
                prev: p,
                vel: v,
                age: 0.0,
                life: rng.range(0.6, 1.5),
                color: mix([0.7, 0.67, 0.62], [0.32, 0.3, 0.28], rng.next()),
                len: rng.range(0.8, 2.2),
                gravity: 980.0,
            });
        }
        // The shower: the casing, in a thousand pieces going every way at 200 feet per second. Each
        // glows white-hot for a few meters and is dark beyond that, or stops at a wall. They
        // cross that in a fraction of a second, so a frame shows each as a point
        // and the line it crossed since the last one.
        for _ in 0..FLARES {
            let mut d = along(&mut rng);
            if on_surface && dot(d, n) < 0.0 {
                d = sub(d, mul(n, 2.0 * dot(d, n)));
            }
            let fast = rng.next();
            let speed = FLARE_SPEED.0 + (FLARE_SPEED.1 - FLARE_SPEED.0) * fast;
            let range = rng.range(FLARE_RANGE.0, FLARE_RANGE.1);
            let dist = reach(p, d, range).map_or(range, |hit| hit - 1.0);
            if dist < 2.0 {
                continue;
            }
            self.particles.push(Particle {
                kind: Kind::Flare,
                pos: p,
                prev: p,
                vel: mul(d, speed),
                age: 0.0,
                life: dist / speed,
                color: FLARE_HOT,
                len: 0.0,
                gravity: 0.0,
            });
        }
        // A few embers that fly on a good way, fall, and cool and go out as they please. Each
        // flight is followed once here to find where it meets something, and ends there.
        for _ in 0..rng.range(EMBERS.0 as f32, EMBERS.1 as f32 + 1.0) as usize {
            let mut d = along(&mut rng);
            if on_surface && dot(d, n) < 0.0 {
                d = sub(d, mul(n, 2.0 * dot(d, n)));
            }
            let launch = mul(d, rng.range(EMBER_SPEED.0, EMBER_SPEED.1));
            let mut life = rng.range(0.5, 2.0);
            let (mut vel, mut at, mut t) = (launch, p, 0.0);
            while t < life {
                let h = (1.0 / 30.0f32).min(life - t);
                vel[1] -= EMBER_GRAVITY * h;
                let step = mul(vel, h);
                let travel = dot(step, step).sqrt();
                if let Some(hit) = reach(at, mul(step, 1.0 / travel), travel) {
                    life = t + h * hit / travel;
                    break;
                }
                at = add(at, step);
                t += h;
            }
            self.particles.push(Particle {
                kind: Kind::Ember,
                pos: p,
                prev: p,
                vel: launch,
                age: 0.0,
                life,
                color: FLARE_COOL,
                len: 0.0,
                gravity: EMBER_GRAVITY,
            });
        }
        // A few fast glints of casing
        for _ in 0..10 {
            let d = along(&mut rng);
            self.particles.push(Particle {
                kind: Kind::Spark,
                pos: p,
                prev: p,
                vel: mul(d, rng.range(1400.0, 3200.0)),
                age: 0.0,
                life: rng.range(0.08, 0.22),
                color: mix([1.0, 0.95, 0.8], [1.0, 0.7, 0.3], rng.next()),
                len: rng.range(8.0, 22.0),
                gravity: 400.0,
            });
        }
    }

    /// A flashbang going off at `point` on a surface facing `normal`, as the original's effect
    /// runs (see the constants above): the burst sprite (flashbang_01) 82.5 units off the surface;
    /// then three flashbang_02 puffs strewn about it that shrink, and then turn to grey smoke flying
    /// off; and the flares it throws
    pub fn flash_burst(&mut self, point: V3, normal: V3, seed: u64) {
        // (The flares' direction along `normal` is not settled, see `FLASH_BITS`)
        let mut rng = Rng::new(seed);
        let n = norm(normal);
        let at = add(point, mul(n, BURST_OUT));
        self.puffs.push(Puff::original(PuffKind::Burst, at, [0.0; 3], 0.0, FLASH_FIRST, BURST_SIZE, [1.0; 3], Rule::default()));
        for _ in 0..BURST_PUFFS {
            let off = [rng.range(-5.0, 5.0), rng.range(0.0, 15.0), rng.range(-5.0, 5.0)];
            let pos = add(at, off);
            let size = rng.range(BURST_PUFF_SIZE.0, BURST_PUFF_SIZE.1);
            self.puffs.push(Puff::original(PuffKind::BurstCloud, pos, [0.0; 3], FLASH_FIRST, FLASH_SECOND, size, [1.0; 3], Rule { fade: true, grow: -100.0, ..Rule::default() }));
            // What is left of it turns to smoke, three quarters as big, flying off from the blast
            let left = (size - 100.0 * FLASH_SECOND).max(0.0) * 0.75;
            let away = mul(norm(add(sub(pos, point), [0.0, 10.0, 0.0])), 300.0);
            self.puffs.push(Puff::original(PuffKind::Smoke, pos, away, FLASH_FIRST + FLASH_SECOND, FLASH_SMOKE_SECONDS, left, [0.5; 3], Rule { opacity: 0.5, ..Rule::default() }));
        }
        let from = add(point, [0.0, 30.0, 0.0]);
        self.puffs.extend(emit(&mut rng, PuffKind::FlareBit, from, n, FLASH_BITS, FLASH_BITS_CONE, 1000.0, 4.0, [1.0; 3], FLASH_FIRST, 0.75));
    }

    /// Throw the blood of a bullet hit at `point`: `droplet_count(class)` drops in a cone of
    /// `DROPLET_CONE` about `dir` (for a character, `wound::drop_heading`), each at `DROPLET_SPEED` give or
    /// take a fifth, `DROPLET_SIZE` across give or take `DROPLET_SPREAD`, falling as the original's
    /// emitters' bits fall, all gone at `DROPLET_SECONDS`. `seed` is from the sim, so every machine
    /// throws the same.
    pub fn blood_spray(&mut self, point: V3, dir: V3, class: u8, seed: u64) {
        let mut rng = Rng::new(seed);
        let d = norm(dir);
        let side = norm(cross(d, if d[1].abs() > 0.95 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] }));
        let other = cross(d, side);
        for _ in 0..droplet_count(class) {
            let (tilt, turn) = (rng.range(0.0, DROPLET_CONE), rng.range(0.0, std::f32::consts::TAU));
            let heading = add(mul(d, tilt.cos()), mul(add(mul(side, turn.cos()), mul(other, turn.sin())), tilt.sin()));
            let speed = DROPLET_SPEED * rng.range(0.8, 1.2);
            self.particles.push(Particle {
                kind: Kind::Droplet,
                pos: point,
                prev: point,
                vel: mul(heading, speed),
                age: 0.0,
                life: DROPLET_SECONDS,
                color: DROPLET_COLOR,
                // A drop's size, across
                len: DROPLET_SIZE * rng.range(1.0 - DROPLET_SPREAD, 1.0 + DROPLET_SPREAD),
                gravity: BITS_GRAVITY,
            });
        }
    }

    fn dust(&mut self, rng: &mut Rng, p: V3, n: V3, color: [f32; 3], count: usize, strength: f32) {
        for _ in 0..count {
            let drift = [rng.range(-12.0, 12.0), rng.range(0.0, 22.0), rng.range(-12.0, 12.0)];
            self.puffs.push(Puff {
                kind: PuffKind::Dust,
                pos: p,
                vel: add(mul(n, rng.range(15.0, 55.0)), drift),
                age: 0.0,
                life: rng.range(0.5, 1.0),
                size: (rng.range(2.0, 4.0), rng.range(9.0, 17.0)),
                color: mul(color, 1.0 + strength * 0.0),
                axis: None,
                rule: None,
            });
        }
    }

    /// A smoke grenade's cloud at `point`: puffs that spread out to fill about `grenade::SMOKE_RADIUS`
    /// around it and hold for `grenade::SMOKE_SECONDS`
    pub fn smoke_cloud(&mut self, point: V3, seed: u64) {
        let mut rng = Rng::new(seed);
        let r = crate::grenade::SMOKE_RADIUS;
        for _ in 0..CLOUD_PUFFS {
            let d = norm([rng.range(-1.0, 1.0), rng.range(-0.5, 0.6), rng.range(-1.0, 1.0)]);
            // Each puff settles about 2.5 times its first speed away, as the drag takes it
            let out = rng.range(0.1, 0.55) * r;
            let across = rng.range(r * 0.9, r * 1.3);
            self.puffs.push(Puff {
                kind: PuffKind::Cloud,
                pos: point,
                vel: mul(d, out * 2.5),
                age: 0.0,
                life: crate::grenade::SMOKE_SECONDS,
                size: (across * 0.3, across),
                color: mix([0.78, 0.78, 0.76], [0.9, 0.9, 0.88], rng.next()),
                axis: None,
                rule: None,
            });
        }
    }

    pub fn update(&mut self, dt: f32) {
        // A fragment that has run its distance is gone one update after the last it was shown
        self.particles.retain(|p| p.kind != Kind::Flare || p.age < p.life);
        for p in &mut self.particles {
            p.prev = p.pos;
            if p.kind == Kind::Flare {
                // Never past the end of its range, and burning down from white to red on the way
                let h = dt.min(p.life - p.age);
                p.age += h;
                p.pos = add(p.pos, mul(p.vel, h));
                p.color = mix(FLARE_HOT, FLARE_COOL, (p.age / p.life).clamp(0.0, 1.0));
                continue;
            }
            p.age += dt;
            p.vel[1] -= p.gravity * dt;
            p.pos = add(p.pos, mul(p.vel, dt));
            if p.kind == Kind::Ember {
                p.color = mix(FLARE_COOL, EMBER_COOL, (p.age / p.life).clamp(0.0, 1.0));
            }
        }
        self.particles.retain(|p| p.kind == Kind::Flare || p.age < p.life);
        for f in &mut self.puffs {
            let was = f.age;
            f.age += dt;
            let Some(rule) = f.rule else {
                f.pos = add(f.pos, mul(f.vel, dt));
                f.vel = mul(f.vel, (1.0 - 2.5 * dt).max(0.0));
                continue;
            };
            // Not shown yet, it stays where it starts
            let h = f.age - was.max(0.0);
            if h <= 0.0 {
                continue;
            }
            if let Some(trail) = rule.trail {
                f.pos = trail.at(f.age);
                continue;
            }
            f.vel[1] -= rule.gravity * h;
            f.vel = mul(f.vel, (1.0 - rule.drag * h).max(0.0));
            f.pos = add(f.pos, add(mul(f.vel, h), [0.0, rule.rise * h, 0.0]));
        }
        self.puffs.retain(|f| f.age < f.life);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_originals_table_picks_the_hole_by_material_code() {
        assert_eq!(hole_for_code(2), Some(HoleArt::Wood));
        for c in [3, 0xb, 0xc] {
            assert_eq!(hole_for_code(c), Some(HoleArt::Metal));
        }
        for c in [-1, 0, 1, 4, 10] {
            assert_eq!(hole_for_code(c), Some(HoleArt::Simple));
        }
        for c in [0x11, 0x12, 0x15] {
            assert_eq!(hole_for_code(c), Some(HoleArt::Glass));
        }
        assert_eq!(hole_for_code(5), None);
        assert_eq!(Surface::Wood.original_hole().unwrap().stem(), "SP_wood_hit_1");
        assert_eq!(Surface::Metal.original_hole().unwrap().stem(), "SP_Metal_hit_1");
        assert_eq!(Surface::Concrete.original_hole().unwrap().stem(), "Bullet_hole_simple_1");
        assert_eq!(Surface::Glass.original_hole().unwrap().surface(), Surface::Glass);
        // No code in the table, no hole
        for s in [Surface::Earth, Surface::Soft, Surface::Scorch] {
            assert_eq!(s.original_hole(), None);
        }
    }

    #[test]
    fn the_hole_ring_keeps_the_settings_count() {
        assert_eq!(hole_ring_size(240.0), BULLET_NUMBER);
        assert_eq!(hole_ring_size(400.0), 400);
        assert_eq!(hole_ring_size(0.0), 1, "a ring of none keeps one: the original's own ring of 0 is not read");
        assert_eq!(hole_ring_size(f32::NAN), BULLET_NUMBER);
        for size in [20.0, 240.0, 400.0] {
            let cap = hole_ring_size(size);
            let mut d = Vec::new();
            for i in 0..(cap + 7) {
                push_hole_ring(&mut d, Decal::original([0.0, 0.0, i as f32], [0.0, 0.0, 1.0], HoleArt::Wood), cap);
            }
            assert_eq!(d.len(), cap, "{size}");
            assert_eq!(d[d.len() - 1].pos[2] - d[0].pos[2], (cap - 1) as f32, "the oldest seven went first at {size}");
        }
    }

    #[test]
    fn holes_have_their_own_ring_and_scorch_marks_never_push_them_out() {
        let hole = |z: f32| Decal::original([0.0, 0.0, z], [0.0, 0.0, 1.0], HoleArt::Wood);
        let mut d = Vec::new();
        for i in 0..5 {
            push_hole_ring(&mut d, hole(i as f32), 3);
            push_scorch(&mut d, Decal::scorch([0.0; 3], [0.0, 0.0, 1.0], 100.0, 0, 0.0));
        }
        let holes: Vec<f32> = d.iter().filter(|x| x.surface != Surface::Scorch).map(|x| x.pos[2]).collect();
        assert_eq!(holes, vec![4.0, 5.0, 6.0]);
        for _ in 0..100 {
            push_scorch(&mut d, Decal::scorch([0.0; 3], [0.0, 0.0, 1.0], 100.0, 0, 0.0));
        }
        assert_eq!(d.iter().filter(|x| x.surface == Surface::Scorch).count(), SCORCH_MAX);
        assert_eq!(d.iter().filter(|x| x.surface != Surface::Scorch).count(), 3);
    }

    #[test]
    fn a_zero_normal_does_not_make_nan() {
        let d = Decal::original([1.0, 2.0, 3.0], [0.0; 3], HoleArt::Simple);
        assert!(d.pos.iter().chain(d.up.iter()).chain(d.normal.iter()).all(|v| v.is_finite()));
    }

    #[test]
    fn an_original_hole_sits_two_units_off_upright_and_unrolled() {
        let d = Decal::original([10.0, 20.0, 30.0], [0.0, 0.0, 1.0], HoleArt::Wood);
        assert!((d.pos[2] - 32.0).abs() < 1e-4);
        assert!(d.up[1] > 0.999, "{:?}", d.up);
        assert_eq!(d.size, ORIGINAL_HOLE_SIZE);
        // The same on every surface: no roll from a seed
        let m = Decal::original([10.0, 20.0, 30.0], [0.0, 0.0, 1.0], HoleArt::Metal);
        assert_eq!(m.up, d.up);
    }

    #[test]
    fn the_hole_is_8_units_across_a_scale_of_4_on_a_square_of_2() {
        assert_eq!(ORIGINAL_HOLE_SIZE, 8.0);
        let d = Decal::original([0.0; 3], [0.0, 0.0, 1.0], HoleArt::Simple);
        let c = d.corners();
        let side = ((c[1][0] - c[0][0]).powi(2) + (c[1][1] - c[0][1]).powi(2) + (c[1][2] - c[0][2]).powi(2)).sqrt();
        assert!((side - 8.0).abs() < 1e-4, "{side}");
    }

    #[test]
    fn a_pair_sits_2_off_the_surface_and_5_either_side_along_an_axis_in_it() {
        let n = [0.0, 0.0, 1.0];
        for angle in [0.0, 0.7, 1.9, 3.1] {
            let [a, b] = Decal::original_pair([10.0, 20.0, 30.0], n, HoleArt::Wood, angle);
            assert!((a.pos[2] - 32.0).abs() < 1e-4 && (b.pos[2] - 32.0).abs() < 1e-4);
            // The middle of the pair is the hit lifted by 2
            for k in 0..3 {
                assert!(((a.pos[k] + b.pos[k]) / 2.0 - [10.0, 20.0, 32.0][k]).abs() < 1e-4);
            }
            let d = [b.pos[0] - a.pos[0], b.pos[1] - a.pos[1], b.pos[2] - a.pos[2]];
            let apart = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            assert!((apart - 10.0).abs() < 1e-4, "{apart}");
            assert_eq!(a.size, 8.0);
        }
        // Angle 0 lies along the first axis, a quarter turn along the other
        let [a, b] = Decal::original_pair([0.0; 3], n, HoleArt::Wood, 0.0);
        assert!((a.pos[0] - b.pos[0]).abs() > 9.9 && (a.pos[1] - b.pos[1]).abs() < 1e-4);
        let [a, b] = Decal::original_pair([0.0; 3], n, HoleArt::Wood, std::f32::consts::FRAC_PI_2);
        assert!((a.pos[1] - b.pos[1]).abs() > 9.9 && (a.pos[0] - b.pos[0]).abs() < 1e-3);
        // On a floor the axis lies in the floor
        let [a, b] = Decal::original_pair([0.0; 3], [0.0, 1.0, 0.0], HoleArt::Wood, 1.0);
        assert!((a.pos[1] - b.pos[1]).abs() < 1e-4);
    }

    #[test]
    fn one_bullet_hit_leaves_one_hole_at_the_hit_flat_on_the_wall_facing_out() {
        let unit = |v: V3| norm(v);
        // A wall facing -x, struck straight on; a wall turned off the axes; a floor; a ceiling
        for (point, normal) in [
            ([21552.0, 32216.6, 28956.1], [-1.0, 0.0, 0.0]),
            ([100.0, 50.0, -40.0], unit([0.6, 0.3, -0.74])),
            ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([5.0, 300.0, 7.0], [0.0, -1.0, 0.0]),
        ] {
            for art in [HoleArt::Simple, HoleArt::Wood, HoleArt::Metal, HoleArt::Glass] {
                let holes = holes_of_hit(point, normal, art);
                assert_eq!(holes.len(), 1, "one bullet, one hole: {holes:?}");
                let h = holes[0];
                // It faces out of the surface
                assert!(dot(h.normal, normal) > 0.9999, "{:?} vs {normal:?}", h.normal);
                // Its middle is the hit, lifted off the surface along the normal: where the
                // crosshair was, not beside it
                let off = sub(h.pos, point);
                let along = dot(off, normal);
                assert!((along - ORIGINAL_LIFT).abs() < 1e-2, "{along}");
                let aside = sub(off, mul(normal, along));
                assert!(dot(aside, aside).sqrt() < 1e-2, "{aside:?}");
                // Its four corners lie in one plane parallel to the surface
                for c in h.corners() {
                    assert!((dot(sub(c, point), normal) - ORIGINAL_LIFT).abs() < 1e-2, "{c:?}");
                }
                assert_eq!(h.size, ORIGINAL_HOLE_SIZE);
                assert!(h.is_hole() && h.surface == art.surface());
            }
        }
    }

    #[test]
    fn the_pairs_angle_is_in_zero_to_pi_and_comes_from_the_seed_alone() {
        for seed in (0..2000u64).map(|i| i.wrapping_mul(0x9E3779B97F4A7C15)) {
            let a = pair_angle(seed);
            assert!((0.0..std::f32::consts::PI).contains(&a), "{a}");
            assert_eq!(a, pair_angle(seed));
        }
        assert_ne!(pair_angle(1 << 20), pair_angle(5 << 20));
    }

    #[test]
    fn a_hit_throws_5_drops_and_the_other_classes_11() {
        assert_eq!((droplet_count(1), droplet_count(2), droplet_count(3), droplet_count(0), droplet_count(4)), (5, 11, 11, 0, 0));
        let mut e = Effects::default();
        e.blood_spray([0.0; 3], [0.0, 0.0, 1.0], 1, 7);
        assert_eq!(e.particles.len(), 5);
        let mut e = Effects::default();
        e.blood_spray([0.0; 3], [0.0, 0.0, 1.0], 2, 7);
        assert_eq!(e.particles.len(), 11);
    }

    #[test]
    fn drops_fly_in_a_cone_of_pi_8_at_120_to_180_in_dark_red() {
        let dir = [0.0, 0.0, 1.0];
        for seed in 0..200u64 {
            let mut e = Effects::default();
            e.blood_spray([1.0, 2.0, 3.0], dir, 2, seed);
            for p in &e.particles {
                let speed = dot(p.vel, p.vel).sqrt();
                assert!((120.0 - 1e-2..=180.0 + 1e-2).contains(&speed), "{speed}");
                // 2 across, give or take two fifths; all gone at 0.9 s, none fading before
                assert!((1.2 - 1e-4..=2.8 + 1e-4).contains(&p.len), "{}", p.len);
                assert_eq!((p.life, p.alpha()), (0.9, 1.0));
                let tilt = (dot(p.vel, dir) / speed).acos();
                assert!(tilt <= DROPLET_CONE + 1e-4, "{tilt}");
                assert_eq!(p.color, [80.0 / 255.0, 0.0, 0.0]);
                assert_eq!(p.kind, Kind::Droplet);
                assert_eq!(p.pos, [1.0, 2.0, 3.0]);
            }
        }
        // The same seed throws the same drops
        let (mut a, mut b) = (Effects::default(), Effects::default());
        a.blood_spray([0.0; 3], dir, 1, 99);
        b.blood_spray([0.0; 3], dir, 1, 99);
        assert!(a.particles.iter().zip(&b.particles).all(|(x, y)| x.vel == y.vel));
        // Over many throws the speeds do spread across the range
        let (mut lo, mut hi) = (f32::MAX, 0.0f32);
        for seed in 0..200u64 {
            let mut e = Effects::default();
            e.blood_spray([0.0; 3], dir, 2, seed);
            for p in &e.particles {
                let v = dot(p.vel, p.vel).sqrt();
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        assert!(lo < 125.0 && hi > 175.0, "{lo} {hi}");
    }

    #[test]
    fn a_wound_stain_is_20_across_and_lies_on_its_own_ring() {
        let w = Decal::wound([0.0; 3], [0.0, 0.0, 1.0]);
        assert_eq!((w.size, w.surface), (20.0, Surface::Wound));
        assert_eq!(WOUND_SIZE, 20.0);
        assert!(!w.is_hole());
        // Wounds never push holes out, whatever their number
        let mut d = Vec::new();
        push_hole_ring(&mut d, Decal::original([0.0; 3], [0.0, 0.0, 1.0], HoleArt::Wood), 3);
        for _ in 0..(WOUND_MAX + 10) {
            push_wound(&mut d, w);
        }
        assert_eq!(d.iter().filter(|x| x.surface == Surface::Wound).count(), WOUND_MAX);
        assert_eq!(d.iter().filter(|x| x.is_hole()).count(), 1);
    }

    #[test]
    fn a_grenade_or_flashbang_leaves_soot_140_across() {
        assert_eq!(SCORCH_SIZE, 140.0);
        assert_eq!(Decal::scorch([0.0; 3], [0.0, 1.0, 0.0], SCORCH_SIZE, 0, 0.0).size, 140.0);
    }

    // The original's breaching charge: its model, four emitters of five bits, six smoke sprites
    #[test]
    fn breach_uses_breachblast_model() {
        assert_eq!(BREACH_MODEL, "breachBlast2.qob");
        let dir = [0.0, 0.0, 1.0];
        let puffs = breach_effect([100.0, 50.0, 0.0], dir, 11);
        let model: Vec<&Puff> = puffs.iter().filter(|p| p.kind == PuffKind::BreachModel).collect();
        assert_eq!(model.len(), 1);
        assert_eq!((model[0].pos, model[0].axis), ([100.0, 50.0, 0.0], Some(dir)));
        let smoke: Vec<&Puff> = puffs.iter().filter(|p| p.kind == PuffKind::Smoke).collect();
        assert_eq!(smoke.len(), 6);
        for s in &smoke {
            assert_eq!((s.size.0, s.life), (50.0, 8.0));
            assert!((s.age + 0.066).abs() < 1e-4, "starts with the charge's second phase");
            let speed = norm_len(s.vel);
            assert!((280.0 - 1e-2..=380.0 + 1e-2).contains(&speed), "{speed}");
            assert!((dot(s.vel, dir) / speed).acos() <= std::f32::consts::PI / 8.0 + 1e-4);
        }
        assert_eq!(PuffKind::Smoke.texture(), "TGAgrenade_smoke_1");
        // Each emitter throws black bits or flares, never both
        let bits: Vec<&Puff> = puffs.iter().filter(|p| matches!(p.kind, PuffKind::Black | PuffKind::FlareBit)).collect();
        assert_eq!(bits.len(), 20);
        for emitter in bits.chunks(5) {
            assert!(emitter.iter().all(|b| b.kind == emitter[0].kind));
            let (speed, life) = if emitter[0].kind == PuffKind::Black { (1000.0, 0.7) } else { (1500.0, 0.35) };
            for b in emitter {
                assert_eq!((b.size.0, b.color), (6.0, [0.0; 3]));
                assert!((b.life - life).abs() < 1e-5);
                let v = norm_len(b.vel);
                assert!((0.8 * speed - 1e-2..=1.2 * speed + 1e-2).contains(&v), "{v}");
                assert!((dot(b.vel, dir) / v).acos() <= 2.0 * std::f32::consts::PI / 7.0 + 1e-4);
            }
        }
        assert_eq!(PuffKind::FlareBit.texture(), "TGAflare_center_01");
        // The same seed, the same charge
        assert_eq!(breach_effect([0.0; 3], dir, 3), breach_effect([0.0; 3], dir, 3));
    }

    // The original's frag object throws ten black particles of partcle_black000
    #[test]
    fn frag_emitter_uses_black_particles() {
        assert_eq!(PuffKind::Black.texture(), "partcle_black000");
        let n = [0.0, 1.0, 0.0];
        for (seed, scale) in [(5u64, 1.0f32), (8, 2.0)] {
            let mut e = Effects::default();
            e.explosion([0.0; 3], n, seed, true, false, scale, &|_, _, _| None);
            let black: Vec<&Puff> = e.puffs.iter().filter(|p| p.kind == PuffKind::Black).collect();
            assert_eq!(black.len(), 10);
            for b in &black {
                assert_eq!((b.size.0, b.color), (4.0 * scale, [0.0; 3]));
                let v = norm_len(b.vel);
                assert!((800.0 - 1e-2..=1200.0 + 1e-2).contains(&v), "{v}");
                assert!((dot(b.vel, n) / v).acos() <= 0.4 * std::f32::consts::PI + 1e-4);
                // On at 0.1 s (the second of each pair 0.01 s later), all out 1.75 s after that
                assert!(b.age <= -0.1 + 1e-5 && b.age >= -0.11 - 1e-5, "{}", b.age);
                assert!((b.life - b.age - 1.85).abs() < 1e-4, "{} {}", b.life, b.age);
            }
        }
    }

    // FX_spotlight: 500 for a frag (times its scale), 1500 for a flashbang, 500 for a breach;
    // gone with the object's first phase
    #[test]
    fn spotlight_decal_sizes() {
        use crate::sim::BlastKind;
        assert_eq!(spotlight(BlastKind::Frag, 1.0), (500.0, 0.1));
        assert_eq!(spotlight(BlastKind::Fuel, 1.5), (750.0, 0.1));
        assert_eq!(spotlight(BlastKind::Fuel, 2.0), (1000.0, 0.1));
        assert_eq!(spotlight(BlastKind::Flash, 1.0), (1500.0, 0.066));
        assert_eq!(spotlight(BlastKind::Breach, 1.0), (500.0, 0.066));
    }

    #[test]
    fn the_ring_replaces_the_oldest_past_its_cap() {
        let mut ring = Vec::new();
        for i in 0..(BULLET_NUMBER + 5) {
            push_ring(&mut ring, i, BULLET_NUMBER);
        }
        assert_eq!(ring.len(), BULLET_NUMBER);
        assert_eq!(ring[0], 5);
        assert_eq!(*ring.last().unwrap(), BULLET_NUMBER + 4);
        assert_eq!(BULLET_NUMBER, 240);
    }

    #[test]
    fn surfaces_come_from_material_names() {
        for (name, want) in [
            ("wood_edge_horiz.bmp", Surface::Wood),
            ("Plywood_Tan.bmp", Surface::Wood),
            ("rusty_steal.bmp", Surface::Metal),
            ("metaloldgray.bmp", Surface::Metal),
            ("grass_clump.tga", Surface::Earth),
            ("wallmountglass01.bmp", Surface::Glass),
            ("carpet_blue.bmp", Surface::Soft),
            ("concrete.bmp", Surface::Concrete),
            ("cinderblock1.bmp", Surface::Concrete),
        ] {
            assert_eq!(Surface::classify(name), want, "{name}");
        }
    }

    #[test]
    fn a_sprites_flat_background_becomes_transparent() {
        let mut px = vec![150u8; 8 * 8 * 4];
        let mid = (4 * 8 + 4) * 4;
        px[mid..mid + 3].copy_from_slice(&[10, 10, 10]);
        key_alpha(&mut px, 8, 8);
        assert_eq!(px[3], 0);
        assert_eq!(px[mid + 3], 255);
    }

    #[test]
    fn a_hole_in_a_door_swings_with_it() {
        use crate::door::{Door, Motion};
        // A door hinged at the origin whose leaf runs along local +z, swinging a quarter turn
        let door = Door {
            name: "d".into(), model: "d".into(), model_index: 0, origin: [0.0, 0.0, 0.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Swing { angle: std::f32::consts::FRAC_PI_2 }, seconds: 0.5, open_sound: String::new(), close_sound: String::new(),
            portal: None, rooms: vec![], center_local: [0.0; 3], thin_axis: 2, ray_body: crate::door::RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
        };
        // Shot on its face at 80 along, 150 up, with the door shut: facing +x
        let mut d = Decal::new([0.0, 150.0, 80.0], [1.0, 0.0, 0.0], Surface::Wood, false, 0, 0.5).on_door(2, &door, 0.0);
        assert_eq!(d.door(), Some(2));
        let shut = d.pos;
        d.follow(&door, 0.0);
        assert!((0..3).all(|k| (d.pos[k] - shut[k]).abs() < 1e-3), "shut it stays: {:?} {shut:?}", d.pos);
        // Open, the leaf points along x, so the hole is out there, still lying on the leaf's face
        d.follow(&door, 1.0);
        assert!((d.pos[0] - 80.0).abs() < 0.6 && (d.pos[1] - 150.0).abs() < 1e-3 && d.pos[2].abs() < 0.6, "{:?}", d.pos);
        assert!(d.normal[2].abs() > 0.99 && d.normal[0].abs() < 1e-3, "faces along z now: {:?}", d.normal);
        // And back again
        d.follow(&door, 0.0);
        assert!((0..3).all(|k| (d.pos[k] - shut[k]).abs() < 1e-3));
        // A hole in the wall has no door to follow
        assert_eq!(Decal::new([0.0; 3], [1.0, 0.0, 0.0], Surface::Concrete, false, 0, 0.5).door(), None);
    }

    #[test]
    fn decals_lie_flat_on_the_wall() {
        // A wall facing +Z
        let d = Decal::new([100.0, 50.0, 20.0], [0.0, 0.0, 1.0], Surface::Concrete, false, 0, 0.3);
        let c = d.corners();
        for p in c {
            assert!((p[2] - 20.5).abs() < 1e-3, "off the plane: {p:?}");
        }
        let side = |a: V3, b: V3| dot(sub(a, b), sub(a, b)).sqrt();
        assert!((side(c[0], c[1]) - d.size).abs() < 1e-3 && (side(c[1], c[2]) - d.size).abs() < 1e-3);
        // Wood keeps its grain running up the wall
        let w = Decal::new([0.0; 3], [0.0, 0.0, 1.0], Surface::Wood, true, 0, 0.9);
        assert!(w.up[1] > 0.95, "{:?}", w.up);
    }

    #[test]
    fn every_hole_has_a_dark_middle_and_clear_corners() {
        for surface in [Surface::Concrete, Surface::Wood, Surface::Metal, Surface::Earth] {
            for seed in 1..6u64 {
                let px = hole_texture(surface, seed);
                assert_eq!(px.len(), TEXTURE_SIZE * TEXTURE_SIZE * 4);
                let at = |x: usize, y: usize| &px[(y * TEXTURE_SIZE + x) * 4..(y * TEXTURE_SIZE + x) * 4 + 4];
                let mid = at(TEXTURE_SIZE / 2, TEXTURE_SIZE / 2);
                assert!(mid[3] > 240 && mid[0] < 40 && mid[1] < 40, "{surface:?} {seed}: middle is {mid:?}");
                assert_eq!(at(0, 0)[3], 0, "{surface:?} {seed}: corner is not clear");
                assert_eq!(at(TEXTURE_SIZE - 1, TEXTURE_SIZE - 1)[3], 0);
                // A real mark, not just a speck
                let covered = px.chunks_exact(4).filter(|p| p[3] > 128).count();
                assert!(covered > 60, "{surface:?} {seed}: only {covered} pixels");
            }
        }
    }

    #[test]
    fn different_seeds_give_different_holes() {
        assert_ne!(hole_texture(Surface::Wood, 1), hole_texture(Surface::Wood, 2));
    }

    #[test]
    fn wood_splinters_metal_sometimes_sparks_and_plaster_gives_dust() {
        let (n, dir) = ([0.0, 0.0, 1.0], [0.0, 0.0, -1.0]);
        let mut wood = Effects::default();
        assert!(!wood.impact(Surface::Wood, [0.0; 3], n, dir, 5));
        assert!(wood.particles.iter().filter(|p| p.kind == Kind::Splinter).count() >= 10);

        let mut sparks = 0;
        for seed in 0..400 {
            let mut e = Effects::default();
            if e.impact(Surface::Metal, [0.0; 3], n, dir, seed * 7919 + 1) {
                sparks += 1;
                assert!(e.particles.iter().all(|p| p.kind == Kind::Spark) && e.particles.len() >= 2 && e.particles.len() <= 5);
                assert!(e.puffs.iter().any(|p| p.kind == PuffKind::Flash));
            } else {
                assert!(e.particles.is_empty());
            }
        }
        assert!((100..220).contains(&sparks), "{sparks} of 400 sparked");

        let mut plaster = Effects::default();
        plaster.impact(Surface::Concrete, [0.0; 3], n, dir, 9);
        assert!(plaster.particles.iter().all(|p| p.kind == Kind::Chip));
        assert!(plaster.puffs.iter().any(|p| p.kind == PuffKind::Dust));
        let mut none = Effects::default();
        none.impact(Surface::Glass, [0.0; 3], n, dir, 9);
        assert!(none.particles.is_empty() && none.puffs.is_empty());
    }

    #[test]
    fn debris_flies_out_of_the_wall_falls_and_dies() {
        let mut e = Effects::default();
        e.impact(Surface::Wood, [0.0, 100.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0], 3);
        // Thrown out of the wall, not into it
        assert!(e.particles.iter().all(|p| p.vel[2] > 0.0));
        for _ in 0..30 {
            e.update(1.0 / 60.0);
        }
        assert!(e.particles.iter().all(|p| p.pos[2] > 0.0 && p.pos[1] < 100.0));
        for _ in 0..120 {
            e.update(1.0 / 60.0);
        }
        assert!(e.particles.is_empty() && e.puffs.is_empty());
    }

    fn norm_len(a: V3) -> f32 { dot(a, a).sqrt() }

    // Bullet-fast pieces glow for a few meters at most, are shown at least once, and stop at a wall
    #[test]
    fn the_fragments_of_a_blast_go_fast_and_far_only_as_far_as_a_wall() {
        let flares = |e: &Effects| e.particles.iter().filter(|p| p.kind == Kind::Flare).count();
        let mut open = Effects::default();
        open.explosion([0.0; 3], [0.0, 1.0, 0.0], 5, false, true, 1.0, &|_, _, _| None);
        assert!(flares(&open) > 1000);
        open.update(1.0 / 60.0);
        for p in open.particles.iter().filter(|p| p.kind == Kind::Flare) {
            let from_blast = norm_len(sub(p.pos, [0.0, 6.0, 0.0]));
            assert!(from_blast <= FLARE_RANGE.1 + 1.0, "{from_blast}");
        }
        assert!(flares(&open) > 1000, "shown once before they go");
        for _ in 0..8 {
            open.update(1.0 / 60.0);
        }
        assert_eq!(flares(&open), 0, "gone within a few frames");
        let embers = open.particles.iter().filter(|p| p.kind == Kind::Ember).count();
        assert!(embers >= EMBERS.0 && embers <= EMBERS.1, "{embers}");
        for _ in 0..180 {
            open.update(1.0 / 60.0);
        }
        assert!(open.particles.iter().all(|p| p.kind != Kind::Ember), "embers fade out");

        let mut walled = Effects::default();
        walled.explosion([0.0; 3], [0.0, 1.0, 0.0], 5, false, true, 1.0, &|_, _, _| Some(50.0));
        walled.update(1.0 / 60.0);
        for p in walled.particles.iter().filter(|p| p.kind == Kind::Flare) {
            assert!(norm_len(sub(p.pos, [0.0, 6.0, 0.0])) < 50.0);
        }
        // An ember thrown at a floor 30 units down is out before it can fall through
        let floor = |o: V3, d: V3, far: f32| (d[1] < 0.0 && o[1] > 0.0).then(|| o[1] / -d[1]).filter(|&t| t <= far);
        let mut over_floor = Effects::default();
        over_floor.explosion([0.0, 24.0, 0.0], [0.0, 1.0, 0.0], 9, false, true, 1.0, &floor);
        for _ in 0..240 {
            over_floor.update(1.0 / 60.0);
            assert!(over_floor.particles.iter().filter(|p| p.kind == Kind::Ember).all(|p| p.pos[1] > -2.0));
        }
    }

    fn step(e: &mut Effects, seconds: f32) {
        for _ in 0..(seconds * 100.0).round() as usize {
            e.update(0.01);
        }
    }

    // The original's grenade object: a three-picture fireball, four trails of six smoke sprites
    // that run on along their curves, a cloud of four, four rising and ten black bits
    #[test]
    fn a_blast_has_the_originals_fireball_trails_cloud_and_smoke() {
        let mut e = Effects::default();
        e.explosion([0.0; 3], [0.0, 1.0, 0.0], 5, true, false, 1.0, &|_, _, _| None);
        assert!(e.particles.is_empty() && e.puffs.iter().all(|p| p.rule.is_some()), "by default only the original's sprites");
        let fire: Vec<&Puff> = e.puffs.iter().filter(|p| matches!(p.kind, PuffKind::Fireball(_))).collect();
        assert_eq!(fire.iter().map(|p| (p.kind, p.size.0, p.age, p.life)).collect::<Vec<_>>(),
            [(PuffKind::Fireball(0), 100.0, 0.0, 0.1), (PuffKind::Fireball(1), 110.0, -0.1, 0.1), (PuffKind::Fireball(2), 120.0, -0.2, 1.5)]);
        let trails: Vec<&Puff> = e.puffs.iter().filter(|p| p.rule.is_some_and(|r| r.trail.is_some())).collect();
        assert_eq!(trails.len(), 24);
        for trail in trails.chunks(6) {
            // From the blast, 90 wide, to 40 wide at five sixths of the trail's two seconds
            assert!(norm_len(sub(trail[0].pos, [0.0, 6.0, 0.0])) < 1e-3);
            assert!((trail[0].current_size() - 90.0).abs() < 1e-3 && (trail[5].current_size() - 40.0).abs() < 1e-3);
            // 30 to 60 degrees off straight up
            let out = sub(trail[1].pos, trail[0].pos);
            let tilt = ((out[1] + 0.5 * 80.0 / 9.0) / norm_len(add(out, [0.0, 0.5 * 80.0 / 9.0, 0.0]))).acos().to_degrees();
            assert!((29.5..=60.5).contains(&tilt), "{tilt}");
        }
        let cloud = e.puffs.iter().filter(|p| p.kind == PuffKind::Smoke && p.life == FRAG_CLOUD_SECONDS).count();
        let rising = e.puffs.iter().filter(|p| p.kind == PuffKind::Smoke && p.color == [0.7; 3]).count();
        assert_eq!((cloud, rising), (4, 4));
        // Half a second on, the first trail sprite has run 0.4 s of its trail; at 2.1 s they are all gone
        let first = trails[0].clone();
        step(&mut e, 0.5);
        let now = e.puffs.iter().find(|p| p.rule == first.rule).unwrap();
        assert!(norm_len(sub(now.pos, Trail { ..first.rule.unwrap().trail.unwrap() }.at(0.4))) < 1e-2);
        step(&mut e, 1.65);
        assert!(e.puffs.iter().all(|p| p.rule.is_none_or(|r| r.trail.is_none())));
        // The fireball's last picture goes at 1.7 s, the cloud at 12.1 s
        assert!(e.puffs.iter().all(|p| !matches!(p.kind, PuffKind::Fireball(_))));
        step(&mut e, 10.0);
        assert!(e.puffs.is_empty());
    }

    // The grenade's sprites change colour and opacity as the original's draw sets them each frame:
    // the fireball's first two pictures stay white and whole, its last goes from a light grey at 0.7
    // to clear; the trails from white at 0.7 to clear along their two seconds; the cloud from white
    // at 0.6 to a clear light grey over its 12 s; the rising smoke from grey and whole to a clear
    // dark grey over its 3 s. Nothing of it stays a solid white ball.
    #[test]
    fn a_blasts_sprites_fade_as_the_originals_draw_sets_them() {
        let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
        let mut e = Effects::default();
        e.explosion([0.0; 3], [0.0, 1.0, 0.0], 5, true, false, 1.0, &|_, _, _| None);
        let at = |p: &Puff, age: f32| {
            let mut p = p.clone();
            p.age = age;
            p.rgba()
        };
        let fire = |k: u8| e.puffs.iter().find(|p| p.kind == PuffKind::Fireball(k)).unwrap().clone();
        for k in [0, 1] {
            assert!(close(at(&fire(k), 0.0), [1.0; 4]) && close(at(&fire(k), 0.09), [1.0; 4]), "{k}");
        }
        assert!(close(at(&fire(2), 0.0), [0.8, 0.8, 0.8, 0.7]), "{:?}", at(&fire(2), 0.0));
        assert!(close(at(&fire(2), 0.75), [0.8, 0.8, 0.8, 0.35]), "{:?}", at(&fire(2), 0.75));
        assert!(at(&fire(2), 1.5)[3].abs() < 1e-3);
        // A trail's first sprite starts at the trail's start, its fourth half way along it
        let trails: Vec<Puff> = e.puffs.iter().filter(|p| p.rule.is_some_and(|r| r.trail.is_some())).cloned().collect();
        assert!(close(at(&trails[0], 0.0), [1.0, 1.0, 1.0, 0.7]), "{:?}", at(&trails[0], 0.0));
        assert!(close(at(&trails[3], 0.0), [1.0, 1.0, 1.0, 0.35]), "{:?}", at(&trails[3], 0.0));
        assert!(at(&trails[0], 2.0)[3].abs() < 1e-3);
        let cloud: Vec<Puff> = e.puffs.iter().filter(|p| p.kind == PuffKind::Smoke && p.life == FRAG_CLOUD_SECONDS).cloned().collect();
        assert_eq!(cloud.len(), 4);
        for c in &cloud {
            assert!(close(at(c, 0.0), [1.0, 1.0, 1.0, 0.6]), "{:?}", at(c, 0.0));
            assert!(close(at(c, 6.0), [0.9, 0.9, 0.9, 0.3]), "{:?}", at(c, 6.0));
            assert!(at(c, 12.0)[3].abs() < 1e-3);
        }
        let rising: Vec<Puff> = e.puffs.iter().filter(|p| p.kind == PuffKind::Smoke && p.life == FRAG_RISING_SECONDS && p.rule.is_some_and(|r| r.trail.is_none())).cloned().collect();
        assert_eq!(rising.len(), 4);
        for r in &rising {
            assert!(close(at(r, 0.0), [0.7, 0.7, 0.7, 1.0]), "{:?}", at(r, 0.0));
            assert!(close(at(r, 1.5), [0.4, 0.4, 0.4, 0.5]), "{:?}", at(r, 1.5));
        }
        // Not shown yet, nothing shows
        assert_eq!(at(&rising[3], -0.5)[3], 0.0);
    }

    // The flashbang: flashbang_01 82.5 out along the normal for 0.066 s, three flashbang_02 puffs
    // that shrink, then grey smoke, and ninety flares
    #[test]
    fn a_flashbang_bursts_with_the_originals_two_sprites() {
        let mut e = Effects::default();
        e.flash_burst([10.0, 0.0, 0.0], [0.0, 1.0, 0.0], 3);
        let burst: Vec<&Puff> = e.puffs.iter().filter(|p| p.kind == PuffKind::Burst).collect();
        assert_eq!(burst.len(), 1);
        assert!((burst[0].pos[1] - 82.5).abs() < 1e-3 && burst[0].pos[0] == 10.0 && burst[0].life == 0.066);
        let clouds: Vec<&Puff> = e.puffs.iter().filter(|p| p.kind == PuffKind::BurstCloud).collect();
        assert_eq!(clouds.len(), 3);
        for c in &clouds {
            let off = sub(c.pos, burst[0].pos);
            assert!(off[0].abs() <= 5.0 && off[2].abs() <= 5.0 && (0.0..=15.0).contains(&off[1]), "{off:?}");
            assert!((48.0..=160.0).contains(&c.size.0) && c.alpha() == 0.0);
        }
        // The puffs show whole and fade evenly to nothing over their 0.167 s, as the original
        // sets their opacity each frame
        let mut puff = clouds[0].clone();
        puff.age = 0.0;
        assert_eq!(puff.alpha(), 1.0);
        puff.age = FLASH_SECOND / 2.0;
        assert!((puff.alpha() - 0.5).abs() < 1e-4, "{}", puff.alpha());
        puff.age = FLASH_SECOND;
        assert!(puff.alpha().abs() < 1e-4);
        let smoke: Vec<&Puff> = e.puffs.iter().filter(|p| p.kind == PuffKind::Smoke).collect();
        assert_eq!(smoke.len(), 3);
        assert!(smoke.iter().all(|s| (s.age + 0.233).abs() < 1e-4 && s.rule.unwrap().opacity == 0.5 && s.color == [0.5; 3]));
        assert_eq!(e.puffs.iter().filter(|p| p.kind == PuffKind::FlareBit).count(), 90);
        // All of it is gone by 1.25 s
        step(&mut e, 1.25);
        assert!(e.puffs.is_empty());
    }

    /// The parts of `d` that are drawn, as the points of a fine grid over each
    fn drawn_points(d: &Decal) -> Vec<V3> {
        let mut out = Vec::new();
        d.each_piece(|c, _| {
            for i in 0..=8 {
                for j in 0..=8 {
                    let (s, t) = (i as f32 / 8.0, j as f32 / 8.0);
                    let bottom = add(c[0], mul(sub(c[1], c[0]), s));
                    let top = add(c[3], mul(sub(c[2], c[3]), s));
                    out.push(add(bottom, mul(sub(top, bottom), t)));
                }
            }
        });
        out
    }

    /// The area of a flat four-cornered piece
    fn area(c: [V3; 4]) -> f32 {
        let (a, b) = (cross(sub(c[1], c[0]), sub(c[2], c[0])), cross(sub(c[2], c[0]), sub(c[3], c[0])));
        (dot(a, a).sqrt() + dot(b, b).sqrt()) / 2.0
    }

    const CELL: f32 = SCORCH_SIZE / COVER_CELLS as f32;

    // A blast at the foot of a thin wall (10 units thick) on a floor that runs on under it, at the
    // same height on the other side: its scorch lies on this side's floor up to the wall, and none
    // of it reaches into the wall or past it
    #[test]
    fn a_scorch_at_the_foot_of_a_thin_wall_stops_at_the_wall() {
        let world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 1000.0, &[([0.0, 0.0, -500.0], [10.0, 300.0, 500.0])]);
        let reach = |o, d, m| world.raycast(o, d, m);
        for roll in [0.0, 0.13, 0.5, 0.77] {
            let mark = Decal::scorch([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], SCORCH_SIZE, 0, roll).laid_on(&reach);
            let points = drawn_points(&mark);
            let past = points.iter().map(|p| p[0]).fold(f32::MIN, f32::max);
            assert!(past <= 0.01, "roll {roll}: drawn to x {past}");
            // This side of it is covered, up to the wall and as far from it as the square goes
            let farthest = points.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
            assert!(farthest < -SCORCH_SIZE / 2.0 + CELL, "roll {roll}: from x {farthest}");
            assert!(past > -CELL * 2.0, "roll {roll}: not up to the wall, to x {past}");
        }
    }

    // The owner's report, made small: the trailer's floor (here a platform 80 high) ends at its
    // thin wall, and the ground outside is 80 lower. The scorch at the wall's foot inside stays
    // inside: none of it hangs out over the ground past the wall. One on the wall itself, a little
    // above the floor, has none of it below the floor nor past the wall's end.
    #[test]
    fn a_scorch_on_a_raised_floor_by_its_wall_does_not_hang_out_past_it() {
        let world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 1000.0, &[
            ([-600.0, 0.0, -500.0], [10.0, 80.0, 500.0]),
            ([0.0, 80.0, -500.0], [10.0, 340.0, 500.0]),
        ]);
        let reach = |o, d, m| world.raycast(o, d, m);
        let mark = Decal::scorch([-1.0, 80.0, 0.0], [0.0, 1.0, 0.0], SCORCH_SIZE, 0, 0.3).laid_on(&reach);
        let points = drawn_points(&mark);
        assert!(!points.is_empty());
        let past = points.iter().map(|p| p[0]).fold(f32::MIN, f32::max);
        assert!(past <= 0.01, "drawn to x {past}");
        let mark = Decal::scorch([0.0, 100.0, 440.0], [-1.0, 0.0, 0.0], SCORCH_SIZE, 0, 0.6).laid_on(&reach);
        let points = drawn_points(&mark);
        assert!(!points.is_empty());
        // Past the wall's end the cells go by the surface under their middles, so one reaches
        // past it by half a cell at most
        let stray = points.iter().find(|p| p[1] < 80.0 - 0.01 || p[2] > 500.0 + CELL * std::f32::consts::FRAC_1_SQRT_2);
        assert!(stray.is_none(), "{stray:?}");
    }

    // Out in the open the scorch is the whole square, its picture where the square's corners put it
    #[test]
    fn a_scorch_in_the_open_is_whole() {
        let world = crate::collision::CollisionWorld::flat_floor(0.0, 1000.0);
        let reach = |o, d, m| world.raycast(o, d, m);
        let mark = Decal::scorch([30.0, 0.0, -20.0], [0.0, 1.0, 0.0], SCORCH_SIZE, 0, 0.4).laid_on(&reach);
        let side = norm(cross(mark.up, mark.normal));
        let mut covered = 0.0;
        mark.each_piece(|c, uv| {
            covered += area(c);
            for (p, t) in c.iter().zip(uv) {
                let (s, v) = (dot(sub(*p, mark.pos), side) / SCORCH_SIZE + 0.5, dot(sub(*p, mark.pos), mark.up) / SCORCH_SIZE + 0.5);
                assert!((t[0] - s).abs() < 1e-3 && (t[1] - (1.0 - v)).abs() < 1e-3, "{t:?} at {s} {v}");
            }
        });
        assert!((covered - SCORCH_SIZE * SCORCH_SIZE).abs() < 1.0, "{covered}");
    }
}
