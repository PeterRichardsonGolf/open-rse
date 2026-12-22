//! Draws what the kit's gadgets put on the screen: night vision's green, the heartbeat sensor's
//! panel, and under the modern HUD the scope's and the binoculars' round view; and in the world, the
//! charges put down and the mission's objects, with their own models. With the HUD in the original's
//! style the scope and the binoculars draw nothing here: their view is the reticle of the item in
//! hand, from `reticules.txt` (the HUD draws it).

use std::cell::RefCell;
use std::collections::HashMap;

use rogue_reborn::gadget::{self, GadgetView, Gadgets};
use rogue_reborn::mso::{self, MsoObject};
use rogue_reborn::reticle;
use rogue_reborn::sim::Sim;

use crate::opengl::*;

const GL_DST_COLOR: u32 = 0x0306;

/// The marker colour of the sniper's reticle, from `reticules.txt` ("sniper sight", 153 0 0), and
/// how long its marker is
fn sniper_style() -> ([f32; 3], f32) {
    // Read again when the reticle set changes
    static STYLE: std::sync::Mutex<Option<(u64, ([f32; 3], f32))>> = std::sync::Mutex::new(None);
    let now = rogue_reborn::gamedata::changes();
    let mut kept = STYLE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, style)) = *kept {
        if at == now {
            return style;
        }
    }
    let found = reticle::read(std::path::Path::new("data/kit/reticules.txt")).ok()
        .and_then(|all| reticle::find(&all, "sniper sight").map(|r| (r.marker_color, r.marker_length, r.name.clone())));
    let style = match found {
        Some((c, len, name)) if name == "sniper sight" => ([c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0], len),
        _ => ([0.6, 0.0, 0.0], 16.0),
    };
    *kept = Some((now, style));
    style
}

fn quad(x: f32, y: f32, w: f32, h: f32) {
    unsafe {
        glBegin(GL_QUADS);
        glVertex3f(x, y, 0.0);
        glVertex3f(x + w, y, 0.0);
        glVertex3f(x + w, y + h, 0.0);
        glVertex3f(x, y + h, 0.0);
        glEnd();
    }
}

fn disc(cx: f32, cy: f32, r: f32) {
    unsafe {
        glBegin(GL_TRIANGLE_FAN);
        glVertex3f(cx, cy, 0.0);
        for i in 0..=24 {
            let a = i as f32 / 24.0 * std::f32::consts::TAU;
            glVertex3f(cx + a.cos() * r, cy + a.sin() * r, 0.0);
        }
        glEnd();
    }
}

fn ring(cx: f32, cy: f32, r: f32) {
    unsafe {
        glBegin(GL_LINE_LOOP);
        for i in 0..48 {
            let a = i as f32 / 48.0 * std::f32::consts::TAU;
            glVertex3f(cx + a.cos() * r, cy + a.sin() * r, 0.0);
        }
        glEnd();
    }
}

/// Black everywhere outside the circle of radius `r` about (`cx`, `cy`)
fn black_outside(cx: f32, cy: f32, r: f32, far: f32) {
    unsafe {
        glColor4f(0.0, 0.0, 0.0, 1.0);
        glBegin(GL_TRIANGLE_STRIP);
        for i in 0..=64 {
            let a = i as f32 / 64.0 * std::f32::consts::TAU;
            let (s, c) = a.sin_cos();
            glVertex3f(cx + c * r, cy + s * r, 0.0);
            glVertex3f(cx + c * far, cy + s * far, 0.0);
        }
        glEnd();
    }
}

fn start_2d(w: i32, h: i32) {
    unsafe {
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        ortho_2d(0.0, w.max(1) as f32, h.max(1) as f32, 0.0);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        glDisable(GL_DEPTH_TEST);
        glDisable(GL_CULL_FACE);
        glDisable(GL_TEXTURE_2D);
        glEnable(GL_BLEND);
    }
}

fn end_2d() {
    unsafe {
        glDisable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glColor4f(1.0, 1.0, 1.0, 1.0);
        glEnable(GL_DEPTH_TEST);
    }
}

/// Night vision: the 3D view is multiplied by the colour filter, which leaves its green channel
/// (the level is drawn fullbright and unfogged before this, in the world pass). Nothing else: the
/// original's picture has no grain, no corners and no lift.
fn night(w: f32, h: f32, progress: f32) {
    let t = gadget::night_tint(progress);
    unsafe {
        glBlendFunc(GL_DST_COLOR, GL_ZERO);
        glColor4f(t[0], t[1], t[2], 1.0);
        quad(0.0, 0.0, w, h);
    }
}

/// The scope's or the binoculars' round view, with the reticle
fn scope(w: f32, h: f32, magnification: f32, binoculars: bool) {
    let (cx, cy) = (w / 2.0, h / 2.0);
    let r = h * if binoculars { 0.5 } else { 0.46 };
    let (color, marker) = sniper_style();
    unsafe {
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        black_outside(cx, cy, r, w.max(h) * 2.0);
        // The reticle: a thin cross to the edge with a gap about the middle, the marker's colour
        glColor4f(color[0].max(0.35), color[1], color[2], 0.9);
        let scale = h / 600.0;
        let gap = 24.0 * scale;
        for (dx, dy) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let (x0, y0, x1, y1) = (cx + dx * gap, cy + dy * gap, cx + dx * r, cy + dy * r);
            glBegin(GL_QUADS);
            let t = 0.6 * scale.max(1.0);
            glVertex3f(x0 - dy.abs() * t, y0 - dx.abs() * t, 0.0);
            glVertex3f(x1 - dy.abs() * t, y1 - dx.abs() * t, 0.0);
            glVertex3f(x1 + dy.abs() * t, y1 + dx.abs() * t, 0.0);
            glVertex3f(x0 + dy.abs() * t, y0 + dx.abs() * t, 0.0);
            glEnd();
        }
        // The marker ticks across the arms, and the centre ring
        for k in 1..=4 {
            let d = gap + k as f32 * marker * scale * 2.0;
            quad(cx + d, cy - 3.0 * scale, 1.0, 6.0 * scale);
            quad(cx - d, cy - 3.0 * scale, 1.0, 6.0 * scale);
            quad(cx - 3.0 * scale, cy + d, 6.0 * scale, 1.0);
            quad(cx - 3.0 * scale, cy - d, 6.0 * scale, 1.0);
        }
        glLineWidth(1.0);
        ring(cx, cy, gap);
        let _ = magnification;
    }
}

/// The heartbeat sensor's panel: a round screen, the player at its middle and facing up, a red
/// blip for each terrorist and a green one for each hostage in range. Ours: where the original
/// shows what its sensor finds is not known yet, so this stays until it is.
fn sensor(w: f32, h: f32, blips: &[gadget::Blip], time: f32) {
    let scale = h / 600.0;
    let (r, cx, cy) = (68.0 * scale, w - 92.0 * scale, h * 0.68);
    unsafe {
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glColor4f(0.0, 0.08, 0.02, 0.6);
        disc(cx, cy, r);
        glLineWidth(1.5);
        glColor4f(0.2, 0.9, 0.3, 0.9);
        ring(cx, cy, r);
        glColor4f(0.2, 0.9, 0.3, 0.4);
        ring(cx, cy, r * 0.5);
        glBegin(GL_LINES);
        glVertex3f(cx - r, cy, 0.0);
        glVertex3f(cx + r, cy, 0.0);
        glVertex3f(cx, cy - r, 0.0);
        glVertex3f(cx, cy + r, 0.0);
        glEnd();
        // The player, a small white wedge
        glColor4f(1.0, 1.0, 1.0, 1.0);
        glBegin(GL_TRIANGLES);
        glVertex3f(cx, cy - 5.0 * scale, 0.0);
        glVertex3f(cx - 3.5 * scale, cy + 4.0 * scale, 0.0);
        glVertex3f(cx + 3.5 * scale, cy + 4.0 * scale, 0.0);
        glEnd();
        // A heartbeat swells and shrinks with the pulse
        let beat = 1.0 + 0.35 * (time * 7.0).sin().max(0.0);
        for b in blips {
            let k = r / gadget::SENSOR_RANGE;
            let (x, y) = (cx + b.right * k, cy - b.ahead * k);
            let c = if b.hostile { [1.0, 0.15, 0.1] } else { [0.4, 1.0, 0.5] };
            glColor4f(c[0], c[1], c[2], 0.35);
            disc(x, y, 7.0 * scale * beat);
            glColor4f(c[0], c[1], c[2], 1.0);
            disc(x, y, 3.5 * scale);
        }
    }
}

/// Draws the gadgets' screen effects over the frame, under the HUD's text. `time` is the game's clock.
/// Under the modern HUD (`modern`) a scope or the binoculars draw the round view they always have;
/// with the classic HUD the HUD's reticle is their view. Only a gun whose sight is a scope
/// (`scope`: its reticle is the sniper one) or the binoculars, and only seen through the man's own
/// eyes (`own_eyes`): a rifle's or a submachine gun's sight that zooms a little keeps its own reticle.
pub fn draw_screen(w: i32, h: i32, view: &GadgetView, time: f32, modern: bool, panel: bool, scope_sight: bool, own_eyes: bool) {
    let (fw, fh) = (w as f32, h as f32);
    let round = modern && own_eyes && view.magnification > 1.0 && (view.binoculars || scope_sight);
    // The heartbeat sensor's panel is ours, shown as the `sensor_panel` setting says; the original
    // shows what its sensor finds on its map, so with its HUD a sensor in hand has only its reticle
    let finds = view.sensor.as_ref().filter(|_| panel);
    if !view.night && !round && finds.is_none() {
        return;
    }
    start_2d(w, h);
    if view.night {
        night(fw, fh, view.night_fade);
    }
    if round {
        scope(fw, fh, view.magnification, view.binoculars);
    }
    if let Some(blips) = finds {
        sensor(fw, fh, blips, time);
    }
    end_2d();
}

/// The whole 3D view multiplied by a colour: a wound's red, or the darkening of a fallen operative's
/// view (see death_view.rs). Drawn under the HUD, which it leaves as it is.
pub fn draw_filter(w: i32, h: i32, color: [f32; 3]) {
    start_2d(w, h);
    unsafe {
        glBlendFunc(GL_DST_COLOR, GL_ZERO);
        glColor4f(color[0], color[1], color[2], 1.0);
    }
    quad(0.0, 0.0, w as f32, h as f32);
    end_2d();
}

/// Where a charge was put down: which way it faces on the ground, and the face it went on
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seat {
    pub facing: [f32; 3],
    pub normal: [f32; 3],
    /// A breaching charge, flat on a door
    pub on_door: bool,
}

/// A model the world shows for the gadgets: a charge put down, or one of the mission's objects
#[derive(Clone, Debug, PartialEq)]
pub struct WorldModel {
    /// Its file in `data/model`; none when there is nothing to draw it with (no model named, or
    /// its object file missing or unreadable): a box then
    pub file: Option<String>,
    pub pos: [f32; 3],
    /// How a charge sits; none for a mission object
    pub seat: Option<Seat>,
    /// How a mission object is turned: its record's quaternion (x, y, z, w). CL08's second jet and
    /// its Cessnas face the other way unturned.
    pub turn: [f32; 4],
}

/// The column-major matrix that turns by the unit quaternion `q` (x, y, z, w) and then moves to `pos`
pub fn turned_matrix(pos: [f32; 3], q: [f32; 4]) -> [f32; 16] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let [x, y, z, w] = if n > 1e-6 { q.map(|v| v / n) } else { [0.0, 0.0, 0.0, 1.0] };
    [
        1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w), 0.0,
        2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w), 0.0,
        2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y), 0.0,
        pos[0], pos[1], pos[2], 1.0,
    ]
}

/// The models of the charges put down (the model each one's item file names) and of the mission's
/// objects (the model their `.mso` gives before the objective is done, and the one after), with
/// `mso` reading an object's file by its name. An object whose model is "none" is left out.
pub fn world_models(g: &Gadgets, mso: &dyn Fn(&str) -> Option<MsoObject>) -> Vec<WorldModel> {
    let charges = g.placed.iter().map(|c| WorldModel {
        file: c.model.clone(),
        pos: c.pos,
        seat: Some(Seat { facing: c.facing, normal: c.normal, on_door: c.door.is_some() }),
        turn: [0.0, 0.0, 0.0, 1.0],
    });
    let objects = g.objects.iter().filter_map(|o| {
        let Some(m) = mso(&o.model) else { return Some(WorldModel { file: None, pos: o.pos, seat: None, turn: o.turn }) };
        // "none": nothing is drawn (a bugged phone's model after)
        let file = m.model(o.done);
        (!file.is_empty() && !file.eq_ignore_ascii_case("none")).then(|| WorldModel { file: Some(file.to_string()), pos: o.pos, seat: None, turn: o.turn })
    });
    charges.chain(objects).collect()
}

/// One material's faces of a model: its texture, and each corner's place and texture place
struct Part {
    texture: Option<u32>,
    verts: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
}

/// A model ready to draw, with the box its corners fill
struct Drawn {
    parts: Vec<Part>,
    lo: [f32; 3],
    hi: [f32; 3],
}

thread_local! {
    /// By level and file: a model's textures may be the level's own
    static MODELS: RefCell<HashMap<(String, String), Option<Drawn>>> = RefCell::new(HashMap::new());
    static OBJECTS: RefCell<HashMap<String, Option<MsoObject>>> = RefCell::new(HashMap::new());
}

/// The model `file` as drawn, each material with its own texture, looked for and keyed as the level's
/// own materials are (the level's map folder `map_num` first, then `data/texture`: the minefield's
/// mines wear the level's grass). None, and said so, when it is not there, does not read, or does
/// not read whole (a face's corner outside its vertices or texture corners: a layout the reader does
/// not know yet). Read once a level: the caller keeps it.
fn load_model(file: &str, map_num: &str) -> Option<Drawn> {
    let Some(path) = rogue_reborn::util::find_named(std::path::Path::new("data/model"), file) else {
        eprintln!("{file}: not drawn, a box in its place: no such model");
        return None;
    };
    let model = match rogue_reborn::map::read_model(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{file}: not drawn, a box in its place: {e:#}");
            return None;
        }
    };
    let whole = model.geometries.objects.iter().all(|o| o.object_datas.iter().all(|d| {
        d.faces.face_indices.iter().all(|f| [f.0, f.1, f.2].iter().all(|&i| (i as usize) < o.vertices.len()))
            && d.faces.texture_indices.iter().all(|f| [f.0, f.1, f.2].iter().all(|&i| (i as usize) < d.texture_vertices.uv_coords.len()))
    }));
    if !whole {
        eprintln!("{file}: not drawn, a box in its place: its model does not read whole");
        return None;
    }
    let mut by_material: std::collections::BTreeMap<u32, (Vec<[f32; 3]>, Vec<[f32; 2]>)> = std::collections::BTreeMap::new();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for object in &model.geometries.objects {
        for od in &object.object_datas {
            let (verts, uvs) = by_material.entry(od.material).or_default();
            for (f, t) in od.faces.face_indices.iter().zip(&od.faces.texture_indices) {
                for (i, k) in [(f.0, t.0), (f.1, t.1), (f.2, t.2)] {
                    let v = &object.vertices[i as usize];
                    for (a, x) in [v.x, v.y, v.z].into_iter().enumerate() {
                        lo[a] = lo[a].min(x);
                        hi[a] = hi[a].max(x);
                    }
                    verts.push([v.x, v.y, v.z]);
                    let uv = &od.texture_vertices.uv_coords[k as usize];
                    uvs.push([uv.u, uv.v]);
                }
            }
        }
    }
    if lo[0] > hi[0] {
        eprintln!("{file}: not drawn, a box in its place: its model has no faces");
        return None;
    }
    // With the texture properties' colour keys (the breaching charge's black is clear)
    let mut cache = HashMap::new();
    let parts: Vec<Part> = by_material.into_iter().map(|(m, (verts, uvs))| {
        let texture = crate::textures::ensure_texture(&model.materials, m as usize, map_num, &mut cache);
        Part { texture, verts, uvs }
    }).collect();
    eprintln!("loaded {file} ({} parts, textures {})", parts.len(), if parts.iter().all(|p| p.texture.is_some()) { "ok" } else { "missing" });
    Some(Drawn { parts, lo, hi })
}

/// The least light a charge or object on the ground is drawn in, the same floor a grenade in the
/// air and a casing have: a small model in a dim place came out black (its textures are dark and
/// the characters' light there is a sixth of full)
pub fn placed_light(tint: [f32; 3]) -> [f32; 3] {
    tint.map(|c| c.max(crate::render::characters::FLIGHT_LIGHT_MIN))
}

/// Draws `d` placed by the column-major matrix `m`, in the colour `light`
fn draw_lit(d: &Drawn, m: &[f32; 16], textured: bool, light: [f32; 3]) {
    unsafe {
        glPushMatrix();
        glMultMatrixf(m.as_ptr());
        for p in &d.parts {
            match (textured, p.texture) {
                (true, Some(t)) => {
                    glEnable(GL_TEXTURE_2D);
                    glBindTexture(GL_TEXTURE_2D, t);
                }
                _ => glDisable(GL_TEXTURE_2D),
            }
            glColor4f(light[0], light[1], light[2], 1.0);
            glBegin(GL_TRIANGLES);
            for (v, uv) in p.verts.iter().zip(&p.uvs) {
                glTexCoord2f(uv[0], uv[1]);
                glVertex3f(v[0], v[1], v[2]);
            }
            glEnd();
        }
        glPopMatrix();
    }
}

/// A mission object's file read from `path` (none when it was not found), said so when it is
/// missing or does not read
fn read_object(name: &str, path: Option<std::path::PathBuf>) -> Option<MsoObject> {
    let Some(path) = path else {
        eprintln!("{name}: no such object file; a box in its place");
        return None;
    };
    let bytes = std::fs::read(&path).inspect_err(|e| eprintln!("{}: {e}; a box in its place", path.display())).ok()?;
    mso::read(&bytes).inspect_err(|e| eprintln!("{}: {e}; a box in its place", path.display())).ok()
}

/// Drops the models and object files kept when the game's files have changed since (a mod
/// switched, a campaign picked, a language or reticle set chosen), so the next draw reads them again
fn forget_stale() {
    forget_stale_at(rogue_reborn::gamedata::changes());
}

fn forget_stale_at(now: u64) {
    thread_local! {
        static READ_AT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
    if READ_AT.replace(now) != now {
        MODELS.with(|c| c.borrow_mut().clear());
        OBJECTS.with(|c| c.borrow_mut().clear());
    }
}

/// A mission object's file from `data/actor`, read once while the game's files stay as they are
fn object_file(name: &str) -> Option<MsoObject> {
    forget_stale();
    OBJECTS.with(|c| c.borrow_mut().entry(name.to_ascii_lowercase()).or_insert_with(|| read_object(name, mso::find(name))).clone())
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-4).then(|| v.map(|x| x / l))
}

/// How a charge's model is turned and moved from its own space to its place, as a column-major
/// matrix. All ours: how the original turns and seats a placed charge is not known. A breaching
/// charge's sheet (its face along its z) is turned flat onto the door's face. Any other charge stands
/// with its up on the face it went on (upright on a floor, flat against a wall), its front the way it
/// was put down. A model whose own origin is outside the box its corners fill (the claymore's is a
/// third of a metre off) is seated by that box instead: its middle and its foot at the place.
pub fn seat_matrix(pos: [f32; 3], seat: &Seat, lo: [f32; 3], hi: [f32; 3]) -> [f32; 16] {
    let world_up = [0.0, 1.0, 0.0];
    let (x, y, z) = if seat.on_door {
        let z = unit([seat.normal[0], 0.0, seat.normal[2]]).unwrap_or([0.0, 0.0, 1.0]);
        let x = unit(cross(world_up, z)).unwrap_or([1.0, 0.0, 0.0]);
        (x, cross(z, x), z)
    } else {
        let y = unit(seat.normal).unwrap_or(world_up);
        // The front along the face: the way it was put down, or, on a wall, straight up the wall
        let f = seat.facing;
        let along = |v: [f32; 3]| { let d = v[0] * y[0] + v[1] * y[1] + v[2] * y[2]; [v[0] - d * y[0], v[1] - d * y[1], v[2] - d * y[2]] };
        let z = unit(along(f)).or_else(|| unit(along(world_up))).unwrap_or([0.0, 0.0, 1.0]);
        (cross(y, z), y, z)
    };
    let outside = (0..3).any(|a| lo[a] > 0.0 || hi[a] < 0.0);
    let anchor = if outside { [(lo[0] + hi[0]) / 2.0, lo[1], (lo[2] + hi[2]) / 2.0] } else { [0.0; 3] };
    let t: [f32; 3] = std::array::from_fn(|i| pos[i] - (x[i] * anchor[0] + y[i] * anchor[1] + z[i] * anchor[2]));
    [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, t[0], t[1], t[2], 1.0]
}

fn cube(c: [f32; 3], half: f32) {
    unsafe {
        glBegin(GL_QUADS);
        for (axis, sign) in [(0, 1.0f32), (0, -1.0), (1, 1.0), (1, -1.0), (2, 1.0), (2, -1.0)] {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            for (u, v) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let mut p = c;
                p[axis] += sign * half;
                p[a] += u * half;
                p[b] += v * half;
                glVertex3f(p[0], p[1], p[2]);
            }
        }
        glEnd();
    }
}

/// In the world (map space, with the world's matrices set): the charges and mines put down and the
/// mission's objects, each with its own model in the colour `light` gives at its place, or a red box
/// where there is none to draw. Ours: `light` is the characters' light where it stands; how the
/// original lights these models is not known. Under the modern HUD
/// (`modern`), while a kit is in hand, a marker on each object it can work on: ours, so not in the
/// original's style (how the original shows them is not known).
pub fn draw_world(sim: &Sim, me: usize, map_num: &str, textured: bool, modern: bool, light: &dyn Fn([f32; 3]) -> [f32; 3]) {
    let g = &sim.gadgets;
    let kit = g.loadout_of(me).and_then(|l| l.kind());
    let show_objects = modern && matches!(kit, Some(rogue_reborn::equipment::ItemKind::DemolitionsKit | rogue_reborn::equipment::ItemKind::ElectronicsKit));
    if g.placed.is_empty() && g.objects.is_empty() {
        return;
    }
    let mut boxes = Vec::new();
    forget_stale();
    for m in world_models(g, &object_file) {
        let drawn = m.file.as_ref().is_some_and(|file| MODELS.with(|c| {
            let mut cache = c.borrow_mut();
            let key = (map_num.to_string(), file.to_ascii_lowercase());
            let Some(d) = cache.entry(key).or_insert_with(|| load_model(file, map_num)) else { return false };
            unsafe {
                // Cut out where a texture's colour key makes it clear, as the level's opaque faces are
                glEnable(GL_ALPHA_TEST);
                glAlphaFunc(GL_GREATER, 0.5);
                let at = match &m.seat {
                    Some(seat) => seat_matrix(m.pos, seat, d.lo, d.hi),
                    None => turned_matrix(m.pos, m.turn),
                };
                draw_lit(d, &at, textured, placed_light(light(m.pos)));
                glDisable(GL_ALPHA_TEST);
            }
            true
        }));
        if !drawn {
            boxes.push(m.pos);
        }
    }
    unsafe {
        glDisable(GL_TEXTURE_2D);
        // Nothing to draw it with (no model named, or its file missing or unreadable): a box, as before
        glColor3f(0.85, 0.1, 0.05);
        for at in boxes {
            cube(at, 4.0);
        }
        if show_objects {
            for o in &g.objects {
                let ours = o.needs() == kit;
                match (o.done, ours) {
                    (true, _) => glColor3f(0.2, 0.9, 0.3),
                    (false, true) => glColor3f(1.0, 0.6, 0.1),
                    (false, false) => glColor3f(0.45, 0.45, 0.45),
                }
                cube(o.pos, 6.0);
            }
        }
        glColor3f(1.0, 1.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::equipment::ChargeKind;
    use rogue_reborn::gadget::{MissionObject, Placed};

    #[test]
    fn the_models_and_objects_kept_are_read_again_only_when_the_epoch_moves() {
        forget_stale_at(10);
        OBJECTS.with(|c| c.borrow_mut().insert("kept".into(), None));
        forget_stale_at(10);
        assert!(OBJECTS.with(|c| c.borrow().contains_key("kept")), "the same epoch: kept");
        forget_stale_at(11);
        assert!(OBJECTS.with(|c| c.borrow().is_empty()), "a new epoch: read again");
    }

    fn object(file: &str, done: bool) -> MissionObject {
        MissionObject { action: "Disarm Bomb".into(), name: "Mine1".into(), model: file.into(), pos: [1.0, 2.0, 3.0], turn: [0.0, 0.0, 0.0, 1.0], linked: vec![], done, minimum: None, skill: Some(rogue_reborn::mission::MsoSkill::Demolitions), active: true, done_sound: None }
    }

    fn mso_file(before: &str, after: &str) -> MsoObject {
        let text = format!("\"Disarm Bomb\"\n{before}\n{after}\n\"none\"\n\"cylinder\"\n\"medium\"\n\"large explosion\"\n\"demolitions\"\n8.0\n\"none.wav\"\n\"a.wav\"\n\"none.wav\"\n\"BOMB.wav\"\n0\n");
        mso::read(text.as_bytes()).unwrap()
    }

    fn placed(kind: ChargeKind, model: Option<&str>, door: Option<usize>) -> Placed {
        Placed { kind, pos: [10.0, 0.0, 5.0], facing: [0.0, 0.0, -1.0], normal: [0.0, 1.0, 0.0], door, by: 0, record: "r".into(), model: model.map(str::to_string) }
    }

    #[test]
    fn placed_charge_uses_its_model() {
        let mut g = Gadgets::default();
        g.placed.push(placed(ChargeKind::Breaching, Some("breach_charge.qob"), Some(0)));
        g.placed.push(placed(ChargeKind::C4, None, None));
        g.objects.push(object("landmine.mso", false));
        g.objects.push(object("switch.mso", true));
        g.objects.push(object("missing.mso", false));
        g.objects.push(object("phone_bugged.mso", true));
        let files = |name: &str| match name {
            "landmine.mso" => Some(mso_file("landmine.rob", "landmine.rob")),
            "switch.mso" => Some(mso_file("switch_up.rob", "switch_down.rob")),
            "phone_bugged.mso" => Some(mso_file("phoneoffice.rob", "none")),
            _ => None,
        };
        let models = world_models(&g, &files);
        let got: Vec<(Option<&str>, bool)> = models.iter().map(|m| (m.file.as_deref(), m.seat.is_some())).collect();
        assert_eq!(got, vec![
            (Some("breach_charge.qob"), true),
            (None, true),
            (Some("landmine.rob"), false),
            (Some("switch_down.rob"), false),
            (None, false),
        ], "a charge with no model and an object with no file are boxes; a model after of none is nothing; a done object shows its model after");
        let door = world_models(&g, &files)[0].seat.unwrap();
        assert!(door.on_door);
    }

    #[test]
    fn a_missing_or_unreadable_object_file_is_none_and_said_so() {
        assert_eq!(read_object("gone.mso", None), None);
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.mso");
        std::fs::write(&bad, "\"Disarm Bomb\"\nc4.rob\n").unwrap();
        assert_eq!(read_object("bad.mso", Some(bad)), None, "it ends early");
        assert_eq!(read_object("dir.mso", Some(dir.path().to_path_buf())), None, "a folder does not read");
        let good = dir.path().join("good.mso");
        std::fs::write(&good, "\"Switch\"\nup.rob\ndown.rob\n\"none\"\n\"box\"\n\"none\"\n\"none\"\n\"electronics\"\n1.0\n\"a\"\n\"b\"\n\"c\"\n\"d\"\n0\n").unwrap();
        assert_eq!(read_object("good.mso", Some(good)).map(|o| o.model_before), Some("up.rob".to_string()));
    }

    #[test]
    fn a_dim_place_does_not_draw_a_gadget_black() {
        let dim = placed_light([0.16, 0.16, 0.2]);
        assert!(dim.iter().all(|&c| c >= 0.85), "{dim:?}");
        assert_eq!(placed_light([1.0, 0.9, 1.0]), [1.0, 0.9, 1.0], "a bright place keeps its light");
    }

    #[test]
    fn a_missing_model_is_none_for_a_box() {
        assert!(load_model("no_such_model_here.qob", "m00").is_none());
    }

    // CL08's jets: the second one's record turns it half round about the up axis, so its nose
    // (the model's +z) points down -z; the first's turns it 7 degrees; no turn leaves it as it is
    #[test]
    fn a_mission_object_is_turned_as_its_record_says() {
        let half = turned_matrix([10.0, 20.0, 30.0], [0.0, 0.999978, 0.0, 0.00654486]);
        let nose = apply(&half, [0.0, 0.0, 100.0]);
        assert!((nose[2] - (30.0 - 100.0)).abs() < 0.1 && (nose[1] - 20.0).abs() < 1e-3 && (nose[0] - 10.0).abs() < 2.0, "{nose:?}");
        let small = turned_matrix([0.0; 3], [0.0, 0.0621373, 0.0, 0.998068]);
        let nose = apply(&small, [0.0, 0.0, 100.0]);
        let degrees = nose[0].atan2(nose[2]).to_degrees();
        assert!((degrees.abs() - 7.13).abs() < 0.1 && nose[1].abs() < 1e-3, "{nose:?} turned {degrees}");
        assert!(near(apply(&turned_matrix([1.0, 2.0, 3.0], [0.0, 0.0, 0.0, 1.0]), [4.0, 5.0, 6.0]), [5.0, 7.0, 9.0]));
    }

    fn apply(m: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| m[i] * p[0] + m[4 + i] * p[1] + m[8 + i] * p[2] + m[12 + i])
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
    }

    #[test]
    fn a_charge_sits_flat_on_its_face_and_a_model_with_its_origin_outside_is_seated_by_its_box() {
        let at = [100.0, 50.0, 200.0];
        // On a floor, upright, front the way it was put down
        let floor = Seat { facing: [1.0, 0.0, 0.0], normal: [0.0, 1.0, 0.0], on_door: false };
        let m = seat_matrix(at, &floor, [-5.0, 0.0, -5.0], [5.0, 10.0, 5.0]);
        assert!(near(apply(&m, [0.0, 10.0, 0.0]), [100.0, 60.0, 200.0]), "its top is up");
        assert!(near(apply(&m, [0.0, 0.0, 1.0]), [101.0, 50.0, 200.0]), "its front is the facing");
        // On a wall facing -z: its foot against the wall, its top out of it
        let wall = Seat { facing: [0.0, 0.0, 1.0], normal: [0.0, 0.0, -1.0], on_door: false };
        let m = seat_matrix(at, &wall, [-5.0, 0.0, -5.0], [5.0, 10.0, 5.0]);
        assert!(near(apply(&m, [0.0, 10.0, 0.0]), [100.0, 50.0, 190.0]));
        // A breaching charge's sheet lies on the door, its face along the door's
        let door = Seat { facing: [0.0, 0.0, 1.0], normal: [1.0, 0.0, 0.0], on_door: true };
        let m = seat_matrix(at, &door, [-35.0, -50.0, 0.0], [35.0, 50.0, 0.0]);
        assert!(near(apply(&m, [0.0, 0.0, 1.0]), [101.0, 50.0, 200.0]), "its face along the door's");
        assert!(near(apply(&m, [0.0, 50.0, 0.0]), [100.0, 100.0, 200.0]), "upright on the door");
        // The claymore's corners are a third of a metre in front of its origin: seated by its box
        let m = seat_matrix(at, &floor, [-18.0, -0.2, -40.0], [18.0, 18.0, -34.0]);
        assert!(near(apply(&m, [0.0, -0.2, -37.0]), at), "its foot's middle is where it was put");
    }

    // Every charge's model (named by the kit's item files) and the models of the mission objects
    // the gadget cards show find every material's texture, in the data alone and with a reticle
    // set over it: Black Ops's own set has a texture folder, which hid data/texture, and these
    // were drawn untextured (a flat colour) with it chosen.
    #[test]
    fn the_gadget_models_find_every_texture_under_a_reticle_set() {
        use rogue_reborn::equipment::{parse_item, ItemKind};
        use std::path::{Path, PathBuf};
        if !Path::new("data/kit").is_dir() {
            return;
        }
        let set = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(set.path().join("texture")).unwrap();
        std::fs::write(set.path().join("texture").join("reticuleCenter.rsb"), b"").unwrap();
        let layers = [set.path().to_path_buf(), PathBuf::from("data")];
        let charges: Vec<String> = rogue_reborn::gamedata::list("data/kit").iter()
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().starts_with("ex_")))
            .filter_map(|p| parse_item(&String::from_utf8_lossy(&std::fs::read(p).ok()?)))
            .filter(|d| matches!(d.kind, ItemKind::Charge(_)))
            .filter_map(|d| d.model)
            .collect();
        for wanted in ["breach_charge.qob", "c4.rob", "claymore.qob", "proximity_mine.qob"] {
            assert!(charges.iter().any(|m| m.eq_ignore_ascii_case(wanted)), "{wanted} among the charges' models {charges:?}");
        }
        let objects = [("rm10", "keyboard_objectv01.rob"), ("rm10", "c4.rob"), ("rm10", "securityconsl_sm01.rob"), ("rm13", "landmine.rob")];
        let models = charges.iter().map(|m| ("rm05", m.as_str())).chain(objects);
        for (level, file) in models {
            let path = rogue_reborn::util::find_named(Path::new("data/model"), file).unwrap_or_else(|| panic!("{file}: no model"));
            let model = rogue_reborn::map::read_model(&path).unwrap_or_else(|e| panic!("{file}: {e:#}"));
            assert!(!model.materials.materials.is_empty(), "{file} has materials");
            for material in &model.materials.materials {
                for over in [None, Some(&layers[..])] {
                    let found = crate::textures::resolve_texture_over(over, Path::new("data"), level, &material.filename)
                        .unwrap_or_else(|| panic!("{file}: {} not found{}", material.filename, if over.is_some() { " under a reticle set" } else { "" }));
                    let tex = rogue_reborn::rsb::read(&found).unwrap_or_else(|e| panic!("{}: {e:#}", found.display()));
                    assert!(tex.width > 0 && tex.height > 0, "{}", found.display());
                }
            }
        }
    }

    #[test]
    fn the_charges_models_read() {
        // Every charge and mine model the game's files name reads
        for file in ["breach_charge.qob", "c4.rob", "claymore.qob", "proximity_mine.qob", "landmine.rob"] {
            let Some(path) = rogue_reborn::util::find_named(std::path::Path::new("data/model"), file) else { continue };
            let m = rogue_reborn::map::read_model(&path).unwrap_or_else(|e| panic!("{file}: {e:#}"));
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for v in m.geometries.objects.iter().flat_map(|o| &o.vertices) {
                for (a, x) in [v.x, v.y, v.z].into_iter().enumerate() {
                    lo[a] = lo[a].min(x);
                    hi[a] = hi[a].max(x);
                }
            }
            assert!(lo[0] <= hi[0], "{file} has vertices");
            eprintln!("{file}: {lo:?} .. {hi:?}");
        }
    }
}
