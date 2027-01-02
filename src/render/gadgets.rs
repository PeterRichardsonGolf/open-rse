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
use rogue_reborn::vehicle::Pose;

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

pub use rogue_reborn::gadget::{Seat, turned_matrix};

/// How a charge's model is turned and moved from its own space to its place, as a column-major
/// matrix. All ours: how the original turns and seats a placed charge is not known. A breaching
/// charge's sheet (its face along its z) is turned flat onto the door's face. Any other charge stands
/// with its up on the face it went on (upright on a floor, flat against a wall), its front the way it
/// was put down. A model whose own origin is outside the box its corners fill (the claymore's is a
/// third of a metre off) is seated by that box instead: its middle and its foot at the place.
pub use rogue_reborn::gadget::seat_matrix;

/// A model the world shows for the gadgets: a charge put down, or one of the mission's objects
#[derive(Clone, Debug, PartialEq)]
pub struct WorldModel {
    /// Its file in `data/model`; none when there is nothing to draw it with (no model named, or
    /// its object file missing or unreadable): a box then
    pub file: Option<String>,
    pub pos: [f32; 3],
    /// The model that stays when `file` does not load: a done object's model from before
    pub old: Option<String>,
    /// How a charge sits; none for a mission object
    pub seat: Option<Seat>,
    /// What it is lit as where it is placed: a remote device or a mission object; none for a charge
    pub lit: Option<Thing>,
    /// How a mission object is turned: its record's quaternion (x, y, z, w). CL08's second jet and
    /// its Cessnas face the other way unturned.
    pub turn: [f32; 4],
}

/// The models of the charges and remote devices put down (the model each one's item file names) and of the mission's
/// objects (the model their `.mso` gives before the objective is done, and the one after), with
/// `mso` reading an object's file by its name. An object with no model to show ("none") is left out.
pub fn world_models(g: &Gadgets, mso: &dyn Fn(&str) -> Option<MsoObject>) -> Vec<WorldModel> {
    let charges = g.placed.iter().map(|c| WorldModel {
        file: c.model.clone(),
        pos: c.pos,
        old: None,
        seat: Some(Seat { facing: c.facing, normal: c.normal, on_door: c.door.is_some() }),
        lit: None,
        turn: [0.0, 0.0, 0.0, 1.0],
    });
    let pucks = g.pucks.iter().filter(|p| p.model.is_some()).map(|p| WorldModel { file: p.model.clone(), pos: p.pos, old: None, seat: None, lit: Some(Thing::Device { by: p.by, made: p.made.to_bits() }), turn: p.turn() });
    let objects = g.objects.iter().enumerate().filter_map(|(i, o)| {
        if o.wear.gone {
            return None;
        }
        let lit = Some(Thing::Object(i));
        let Some(m) = mso(&o.model) else { return Some(WorldModel { file: None, pos: o.pos, old: None, seat: None, lit, turn: o.turn }) };
        // "none": nothing is drawn (a bugged phone's model after)
        let shown = |file: &str| !file.is_empty() && !file.eq_ignore_ascii_case("none");
        // A model after of "none" leaves the old one standing
        let before = m.model(false);
        let file = Some(m.model(o.done)).filter(|f| shown(f)).unwrap_or(before);
        shown(file).then(|| WorldModel { file: Some(file.to_string()), pos: o.pos, old: o.done.then(|| before.to_string()), seat: None, lit, turn: o.turn })
    });
    charges.chain(pucks).chain(objects).collect()
}

/// One material's faces of a model: its texture, and each corner's place and texture place
struct Part {
    texture: Option<u32>,
    verts: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    /// The colour the model's file gives each corner
    colors: Vec<[f32; 3]>,
}

/// A model ready to draw, with the box its corners fill
struct Drawn {
    parts: Vec<Part>,
    lo: [f32; 3],
    hi: [f32; 3],
}

use crate::render::assets::push_corners;
use crate::render::draw::file_shade;
use rogue_reborn::lighting::{Lighting, PlacedKey, Thing};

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
    let mut by_material: std::collections::BTreeMap<u32, (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<[f32; 3]>, Vec<[f32; 3]>)> = std::collections::BTreeMap::new();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for object in &model.geometries.objects {
        for od in &object.object_datas {
            let (verts, uvs, colors, normals) = by_material.entry(od.material).or_default();
            let first = verts.len();
            push_corners(&object.vertices, od, verts, uvs, colors);
            for (face, t) in od.faces.texture_indices.iter().enumerate().take(od.faces.face_indices.len()) {
                for k in [t.0, t.1, t.2] {
                    // The corner's own normal, or the face's where it has none
                    let n = od.texture_vertices.normals.get(k as usize).map(|n| [n.x, n.y, n.z]).filter(|n| n.iter().any(|&c| c != 0.0));
                    normals.push(n.or_else(|| od.faces.normals.get(face).map(|n| [n.x, n.y, n.z])).unwrap_or_default());
                }
            }
            for v in &verts[first..] {
                for a in 0..3 {
                    lo[a] = lo[a].min(v[a]);
                    hi[a] = hi[a].max(v[a]);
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
    let parts: Vec<Part> = by_material.into_iter().map(|(m, (verts, uvs, colors, normals))| {
        let texture = crate::textures::ensure_texture(&model.materials, m as usize, map_num, &mut cache);
        Part { texture, verts, normals, uvs, colors }
    }).collect();
    eprintln!("loaded {file} ({} parts, textures {})", parts.len(), if parts.iter().all(|p| p.texture.is_some()) { "ok" } else { "missing" });
    Some(Drawn { parts, lo, hi })
}

/// The least light a vehicle is drawn in: a small
/// model in a dim place came out black (its textures are dark and the characters' light there is a
/// sixth of full)
pub fn placed_light(tint: [f32; 3]) -> [f32; 3] {
    tint.map(|c| c.max(crate::render::characters::FLIGHT_LIGHT_MIN))
}

/// Each corner of `d` as placed by the column-major matrix `m`: where it is and which way it faces
fn placed_corners(d: &Drawn, m: &[f32; 16]) -> Vec<([f32; 3], [f32; 3])> {
    d.parts.iter().flat_map(|p| p.verts.iter().zip(&p.normals)).map(|(v, n)| {
        let turn = |v: &[f32; 3]| -> [f32; 3] { std::array::from_fn(|k| m[k] * v[0] + m[4 + k] * v[1] + m[8 + k] * v[2]) };
        let p = turn(v);
        (std::array::from_fn(|k| p[k] + m[12 + k]), turn(n))
    }).collect()
}

/// The colour of each corner of `d` placed by `m`. `room` is given for a thing lit where it is placed (a remote
/// device or a mission object): the ambient and its own room's lights, its file's colour not used. Any other model
/// takes no light and shows its file's colours. In night vision both show their textures alone
fn model_colors(d: &Drawn, m: &[f32; 16], lighting: Option<&Lighting>, room: Option<Option<u32>>, night: bool) -> Vec<[f32; 3]> {
    match (lighting, room) {
        (Some(l), Some(room)) if !night => l.placed_colors(room, &placed_corners(d, m)),
        (_, Some(_)) => vec![[1.0; 3]; d.parts.iter().map(|p| p.verts.len()).sum()],
        (_, None) => {
            let shade = file_shade(lighting, night);
            d.parts.iter().flat_map(|p| &p.colors).map(|&c| shade(c)).collect()
        }
    }
}

/// Draws `d` placed by the column-major matrix `m`, each corner in the next colour of `colors`
fn draw_model(d: &Drawn, m: &[f32; 16], textured: bool, colors: &mut dyn Iterator<Item = [f32; 3]>) {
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
            glBegin(GL_TRIANGLES);
            for (v, uv) in p.verts.iter().zip(&p.uvs) {
                let c = colors.next().unwrap_or([1.0; 3]);
                glColor4f(c[0], c[1], c[2], 1.0);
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

/// A mission object on the planning map's 3D view: its model at its place and turn, in its textures' own colours
/// (with the matrices and the depth test set)
pub fn draw_plan_object(file: &str, map_num: &str, at: [f32; 3], turn: [f32; 4]) {
    forget_stale();
    MODELS.with(|c| {
        let mut cache = c.borrow_mut();
        let key = (map_num.to_string(), file.to_ascii_lowercase());
        let Some(d) = cache.entry(key).or_insert_with(|| load_model(file, map_num)) else { return };
        unsafe {
            glEnable(GL_ALPHA_TEST);
            glAlphaFunc(GL_GREATER, 0.5);
            draw_model(d, &turned_matrix(at, turn), true, &mut std::iter::repeat([1.0; 3]));
            glDisable(GL_ALPHA_TEST);
        }
    });
}

/// The pieces of destroyed doors, each with its own model, where the sim has them
/// The column-major matrix of a vehicle's part: rolled by `spin` about its own axle, turned `turn`
/// radians about the upright, put at `at` in the vehicle, which stands as `pose`
fn vehicle_part(pose: &Pose, at: [f32; 3], turn: f32, spin: f32) -> [f32; 16] {
    let own = Pose { at: [0.0; 3], yaw: turn, up: [0.0, 1.0, 0.0] };
    let (sin, cos) = spin.sin_cos();
    let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, cos, sin], [0.0, -sin, cos]].map(|axis| pose.turn(own.turn(axis)));
    let p = pose.world(at);
    [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, p[0], p[1], p[2], 1.0]
}

/// The mission's vehicles in the world, each with its wheels and unbroken panes, from their own models
pub fn draw_vehicles(sim: &Sim, map_num: &str, textured: bool, light: &dyn Fn([f32; 3]) -> [f32; 3]) {
    if sim.cars.is_empty() {
        return;
    }
    forget_stale();
    for car in &sim.cars {
        let spec = &car.def.spec;
        let body = std::iter::once((car.body_model(), vehicle_part(&car.pose, [0.0; 3], 0.0, 0.0)));
        let wheels = spec.wheels.iter().enumerate().map(|(k, w)| (car.wheel_model(k), vehicle_part(&car.pose, w.at, w.turn.to_radians(), car.wheel)));
        let panes = spec.glass.iter().zip(&car.broken).filter(|(_, broken)| !**broken).map(|(g, _)| (g.model.as_str(), vehicle_part(&car.pose, g.at, g.turn.to_radians(), 0.0)));
        let tint = placed_light(light(car.pose.at));
        for (model, matrix) in body.chain(wheels).chain(panes) {
            MODELS.with(|c| {
                let mut cache = c.borrow_mut();
                let key = (map_num.to_string(), model.to_ascii_lowercase());
                let Some(d) = cache.entry(key).or_insert_with(|| load_model(model, map_num)) else { return };
                unsafe {
                    glEnable(GL_ALPHA_TEST);
                    glAlphaFunc(GL_GREATER, 0.5);
                    draw_model(d, &matrix, textured, &mut std::iter::repeat(tint));
                    glDisable(GL_ALPHA_TEST);
                }
            });
        }
    }
    unsafe {
        glDisable(GL_TEXTURE_2D);
    }
}

pub fn draw_debris(sim: &Sim, map_num: &str, textured: bool, detail: usize, lighting: Option<&Lighting>, night: bool) {
    if sim.debris.is_empty() {
        return;
    }
    forget_stale();
    for p in sim.debris.iter().filter(|p| p.shown(detail)) {
        MODELS.with(|c| {
            let mut cache = c.borrow_mut();
            let key = (map_num.to_string(), p.model.to_ascii_lowercase());
            let Some(d) = cache.entry(key).or_insert_with(|| load_model(&p.model, map_num)) else { return };
            unsafe {
                glEnable(GL_ALPHA_TEST);
                glAlphaFunc(GL_GREATER, 0.5);
                let matrix = p.matrix();
                draw_model(d, &matrix, textured, &mut model_colors(d, &matrix, lighting, None, night).into_iter());
                glDisable(GL_ALPHA_TEST);
            }
        });
    }
    unsafe {
        glDisable(GL_TEXTURE_2D);
    }
}

/// In the world (map space, with the world's matrices set): the charges and mines put down and the
/// mission's objects, each with its own model, or a red box where there is none to draw. The remote
/// devices and mission objects are lit once by the lights of the room `room_of` finds at their place
/// (and a mission object again when its model changes); the charges and mines take no light.
/// No marker is drawn over an object.
pub fn draw_world(sim: &Sim, map_num: &str, textured: bool, lighting: Option<&Lighting>, night: bool, room_of: &dyn Fn([f32; 3]) -> Option<u32>) {
    let g = &sim.gadgets;
    if g.placed.is_empty() && g.pucks.is_empty() && g.objects.is_empty() {
        if let Some(l) = lighting {
            l.keep_placed(|_| false);
        }
        return;
    }
    let mut boxes = Vec::new();
    forget_stale();
    let models = world_models(g, &object_file);
    if let Some(l) = lighting {
        l.keep_placed(|key| models.iter().any(|m| m.lit == Some(key.thing)));
    }
    for m in models {
        let draw = |file: &str| MODELS.with(|c| {
            let mut cache = c.borrow_mut();
            let key = (map_num.to_string(), file.to_ascii_lowercase());
            let Some(d) = cache.entry(key).or_insert_with(|| load_model(file, map_num)) else { return false };
            let at = match &m.seat {
                Some(seat) => seat_matrix(m.pos, seat, d.lo, d.hi),
                None => turned_matrix(m.pos, m.turn),
            };
            unsafe {
                // Cut out where a texture's colour key makes it clear, as the level's opaque faces are
                glEnable(GL_ALPHA_TEST);
                glAlphaFunc(GL_GREATER, 0.5);
                let colors = match (m.lit, lighting) {
                    (Some(thing), Some(l)) if !night => {
                        let key = PlacedKey { thing, file: file.to_string() };
                        l.placed_once(&key, || model_colors(d, &at, lighting, Some(room_of(m.pos)), night))
                    }
                    _ => model_colors(d, &at, lighting, m.lit.map(|_| None), night).into(),
                };
                draw_model(d, &at, textured, &mut colors.iter().copied());
                glDisable(GL_ALPHA_TEST);
            }
            true
        });
        if !m.file.as_deref().is_some_and(draw) && !m.old.as_deref().is_some_and(draw) {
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
        glColor3f(1.0, 1.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::equipment::ChargeKind;
    use rogue_reborn::gadget::{MissionObject, Placed};
    use rogue_reborn::dmp::{Dmp, Kind, Light};
    use rogue_reborn::lighting::gamma_table;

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
        MissionObject { action: "Disarm Bomb".into(), name: "Mine1".into(), model: file.into(), pos: [1.0, 2.0, 3.0], turn: [0.0, 0.0, 0.0, 1.0], linked: vec![], done, minimum: None, skill: Some(rogue_reborn::mission::MsoSkill::Demolitions), active: true, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None }
    }

    fn mso_file(before: &str, after: &str) -> MsoObject {
        let text = format!("\"Disarm Bomb\"\n{before}\n{after}\n\"none\"\n\"cylinder\"\n\"medium\"\n\"large explosion\"\n\"demolitions\"\n8.0\n\"none.wav\"\n\"a.wav\"\n\"none.wav\"\n\"BOMB.wav\"\n0\n");
        mso::read(text.as_bytes()).unwrap()
    }

    fn placed(kind: ChargeKind, model: Option<&str>, door: Option<usize>) -> Placed {
        Placed { kind, pos: [10.0, 0.0, 5.0], facing: [0.0, 0.0, -1.0], normal: [0.0, 1.0, 0.0], door, by: 0, record: "r".into(), model: model.map(str::to_string), leaf: None, id: 0, set_at: 0.0 }
    }

    #[test]
    fn a_vehicles_wheel_is_placed_with_its_body_and_rolls_about_its_axle() {
        let pose = Pose { at: [100.0, 0.0, 0.0], yaw: std::f32::consts::FRAC_PI_2, up: [0.0, 1.0, 0.0] };
        // A quarter turn on: facing +x, the wheel 50 ahead stands at x 150, and its top has rolled forward
        let m = vehicle_part(&pose, [0.0, 0.0, 50.0], 0.0, std::f32::consts::FRAC_PI_2);
        let near = |a: &[f32], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001);
        assert!(near(&m[12..15], [150.0, 0.0, 0.0]), "{m:?}");
        assert!(near(&m[4..7], [1.0, 0.0, 0.0]), "{m:?}");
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
        g.pucks.push(rogue_reborn::gadget::Puck { model: Some("hbpuck.sob".into()), ..rogue_reborn::gadget::Puck::sensor([0.0; 3], 0) });
        g.pucks.push(rogue_reborn::gadget::Puck::sensor([0.0; 3], 0));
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
            (Some("hbpuck.sob"), false),
            (Some("landmine.rob"), false),
            (Some("switch_down.rob"), false),
            (None, false),
            (Some("phoneoffice.rob"), false),
        ], "a charge with no model and an object with no file are boxes; a done object shows its model after, and keeps the old one when that is none");
        assert_eq!(models[4].old.as_deref(), Some("switch_up.rob"), "the old model stays when the new one does not load");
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
    fn a_dim_place_does_not_draw_a_piece_black() {
        let dim = placed_light([0.16, 0.16, 0.2]);
        assert!(dim.iter().all(|&c| c >= 0.85), "{dim:?}");
        assert_eq!(placed_light([1.0, 0.9, 1.0]), [1.0, 0.9, 1.0], "a bright place keeps its light");
    }

    /// A one-corner model in the files' half grey, facing up
    fn grey_model() -> Drawn {
        let part = Part { texture: None, verts: vec![[0.0; 3]], normals: vec![[0.0, 1.0, 0.0]], uvs: vec![[0.0; 2]], colors: vec![[0.5; 3]] };
        Drawn { parts: vec![part], lo: [0.0; 3], hi: [0.0; 3] }
    }

    /// Room 1 has a lamp over the things, room 2 none
    fn two_rooms() -> Lighting {
        let lamp = Light { room: "1".into(), name: "l".into(), kind: Kind::Point, direction: [0.0, -1.0, 0.0], position: [0.0, 100.0, 0.0], cone_degrees: 0.0, range: 400.0, diffuse: [0.8; 3], ambient: [0.0; 3] };
        Lighting::new(Dmp { ambient: [0.15; 3], lights: vec![lamp] }, gamma_table(0.9))
    }

    #[test]
    fn a_mine_is_its_files_grey_in_any_room_and_a_remote_device_takes_its_rooms_light() {
        let (d, lit) = (grey_model(), two_rooms());
        let at = turned_matrix([0.0; 3], [0.0, 0.0, 0.0, 1.0]);
        let color = |room: Option<u32>, is_lit: bool| model_colors(&d, &at, Some(&lit), is_lit.then_some(room), false)[0][0];
        let grey = 118.0 / 255.0;
        assert_eq!((color(Some(1), false), color(Some(2), false)), (grey, grey), "a mine or C4, lit room or dark");
        assert!(color(Some(2), true) < color(Some(1), true) - 0.3, "a sensor: {} {}", color(Some(2), true), color(Some(1), true));
        assert_eq!(model_colors(&d, &at, Some(&lit), Some(Some(1)), true)[0], [1.0; 3], "night vision: the texture alone");
        assert_eq!(model_colors(&d, &at, None, Some(Some(1)), false)[0], [1.0; 3], "no lights in the level");
    }

    #[test]
    fn pucks_and_mission_objects_are_lit_and_charges_are_not() {
        let mut g = Gadgets::default();
        g.placed.push(placed(ChargeKind::Claymore, Some("claymore.qob"), None));
        g.pucks.push(rogue_reborn::gadget::Puck { model: Some("hbpuck.sob".into()), ..rogue_reborn::gadget::Puck::sensor([0.0; 3], 0) });
        g.objects.push(object("switch.mso", false));
        let lit: Vec<bool> = world_models(&g, &|_| Some(mso_file("switch_up.rob", "switch_down.rob"))).iter().map(|m| m.lit.is_some()).collect();
        assert_eq!(lit, vec![false, true, true]);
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
