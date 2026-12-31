//! The PLAN tab's 3D view drawn: the level's faces in plain colours into a picture of the map's
//! size, its edges found in a second pass, and that picture put into the map's box. The picture is
//! made again only when what it shows changes. What it cannot do here it says (`PlanGl::failed`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui_glow::ShaderVersion;
use eframe::glow::{self, HasContext};

use super::plan_mesh::{Mesh, Tops, BLOCK, PIECE, WALL};
use super::plan_view::LOOK_NEAR;
use crate::shell::plan_map;

/// The picture is drawn this many times as large and brought down, which smooths the edges
const SMOOTH: i32 = 2;

/// What the faces are, as the shader is told
const PLAIN: f32 = 0.0;
const DOOR: f32 = 1.0;
const WALL_TOP: f32 = 2.0;
const PIECE_TOP: f32 = 3.0;
const BLOCK_TOP: f32 = 4.0;
const BLOCK_SIDE: f32 = 5.0;
const STAIR: f32 = 6.0;
/// Floats a vertex: place, normal, picture place, kind
const STRIDE: usize = 9;

/// What the holes of a material's picture are: its size and its alpha, a byte a pixel
#[derive(Clone, Debug)]
pub struct Holes {
    pub width: u32,
    pub height: u32,
    pub alpha: Vec<u8>,
}

/// The level as the view draws it
#[derive(Debug, Default)]
pub struct Model {
    pub mesh: Mesh,
    /// The materials with holes, by their place in the level's list
    pub holes: HashMap<u32, Holes>,
}

/// One floor's own parts
#[derive(Clone, Debug, Default)]
pub struct Floor {
    pub height: f32,
    pub tops: Tops,
    /// Which faces belong to a stair that starts here (`plan_mesh::stairs`)
    pub stairs: Vec<bool>,
}

/// The colours, sRGB as the tokens give them
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    pub floor: [u8; 3],
    pub ground: [u8; 3],
    pub body: [u8; 3],
    pub text: [u8; 3],
    pub empty_edge: [u8; 3],
    pub menu_edge: [u8; 3],
    pub selected: [u8; 3],
    pub raised: [u8; 3],
    pub edge: [u8; 3],
}

/// One picture asked for
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub eye: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    /// The tangent of half the camera's height of view
    pub half: f32,
    /// The shown floor: its place and height
    pub floor: usize,
    pub height: f32,
    /// What is over this is left out
    pub cut: f32,
    /// How much of their height the walls have (while the view tilts in)
    pub rise: f32,
    /// From a man's eyes: the whole level with its ceilings
    pub look: bool,
    /// The floors' area, (x, z, x, z)
    pub house: [f32; 4],
    pub colours: Colours,
}

/// What the page shares with the paint
#[derive(Default)]
pub struct PlanGl {
    failed: AtomicBool,
    drawn: Mutex<Option<Drawn>>,
}

impl PlanGl {
    /// Whether this computer cannot draw the view
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::SeqCst)
    }

    /// Paint `shot` of `model` into the box (x, y from the bottom, width, height in pixels of the
    /// window), back on the framebuffer `onto` after
    pub fn paint(&self, gl: &Arc<glow::Context>, model: &Arc<Model>, floors: &[Arc<Floor>], shot: Shot, at: [i32; 4], onto: Option<glow::Framebuffer>) {
        if self.failed() || at[2] <= 0 || at[3] <= 0 {
            return;
        }
        let Ok(mut held) = self.drawn.lock() else { return };
        // SAFETY: the context is this thread's, given by the painter whose callback this is
        unsafe {
            let same = held.as_ref().is_some_and(|d| Arc::ptr_eq(&d.model, model));
            if !same {
                *held = None;
                match Drawn::new(gl.clone(), model.clone()) {
                    Ok(d) => *held = Some(d),
                    Err(e) => return self.give_up(gl, onto, &e),
                }
            }
            let Some(drawn) = held.as_mut() else { return };
            let scissor = gl.is_enabled(glow::SCISSOR_TEST);
            gl.disable(glow::SCISSOR_TEST);
            let made = drawn.make(floors, shot, [at[2], at[3]]);
            if let Err(e) = made {
                *held = None;
                return self.give_up(gl, onto, &e);
            }
            if scissor {
                gl.enable(glow::SCISSOR_TEST);
            }
            drawn.put(at, onto);
        }
    }

    unsafe fn give_up(&self, gl: &glow::Context, onto: Option<glow::Framebuffer>, why: &str) {
        eprintln!("rrlaunch: the 3D view cannot be drawn: {why}");
        self.failed.store(true, Ordering::SeqCst);
        unsafe { gl.bind_framebuffer(glow::FRAMEBUFFER, onto) };
    }
}

/// A buffer of vertices
struct Batch {
    array: glow::VertexArray,
    buffer: glow::Buffer,
    count: i32,
}

/// A batch of faces with holes: its material's picture
struct Holed {
    batch: Batch,
    picture: glow::Texture,
}

struct FloorParts {
    stairs: Batch,
    tops: Batch,
    shade: glow::Texture,
    origin: [f32; 2],
    span: [f32; 2],
}

struct Target {
    size: [i32; 2],
    /// The faces' pass: colour, normal and depth, and the depth test's own
    faces: glow::Framebuffer,
    colour: glow::Texture,
    place: glow::Texture,
    depth: glow::Renderbuffer,
    /// The finished picture
    done: glow::Framebuffer,
    picture: glow::Texture,
}

struct Drawn {
    gl: Arc<glow::Context>,
    model: Arc<Model>,
    faces: glow::Program,
    edges: glow::Program,
    empty: glow::VertexArray,
    solid: Batch,
    /// Plants without holes
    plants: Vec<Batch>,
    holed: Vec<(bool, Holed)>,
    floors: HashMap<usize, FloorParts>,
    target: Option<Target>,
    /// What the finished picture shows
    shows: Option<Shot>,
}

const FACES_VERTEX: &str = r"
in vec3 a_place; in vec3 a_normal; in vec2 a_uv; in float a_kind;
uniform mat4 u_view; uniform float u_height; uniform float u_rise;
out vec3 v_place; out vec3 v_normal; out vec2 v_uv; out float v_kind;
void main() {
    v_place = a_place; v_normal = a_normal; v_uv = a_uv; v_kind = a_kind;
    vec3 p = a_place;
    p.y = u_height + (p.y - u_height) * u_rise;
    gl_Position = u_view * vec4(p, 1.0);
}";

const FACES_FRAGMENT: &str = r"
in vec3 v_place; in vec3 v_normal; in vec2 v_uv; in float v_kind;
uniform vec3 u_eye, u_right, u_forward;
uniform float u_height, u_cut, u_look, u_holes;
uniform vec4 u_house, u_shade_at;
uniform vec3 u_floor, u_ground, u_body, u_text, u_empty, u_menu, u_selected, u_raised;
uniform sampler2D u_picture; uniform sampler2D u_shade;
void main() {
    int kind = int(v_kind + 0.5);
    float y = v_place.y;
    if (u_look < 0.5 && kind != 6 && y > u_cut + 0.5) discard;
    if (u_holes > 0.5 && texture(u_picture, v_uv).r < 0.5) discard;
    vec3 n = normalize(v_normal);
    if (dot(n, v_place - u_eye) > 0.0) n = -n;
    vec3 flat_on = normalize(vec3(u_forward.x, 0.0, u_forward.z) + vec3(0.0, 0.0, 0.000001));
    vec3 light = normalize(u_right * -0.55 + vec3(0.0, u_look > 0.5 ? 0.45 : 0.55, 0.0) - flat_on * 0.75);
    float t = clamp(dot(n, light), 0.0, 1.0);
    float h = u_look > 0.5 ? 0.88 : clamp((y - u_height) / (u_cut - u_height), 0.0, 1.0);
    vec3 dark = u_empty * 0.62;
    vec3 col = dark + (u_body - dark) * t * (0.62 + 0.38 * h);
    bool up = n.y > 0.7;
    bool inside = v_place.x > u_house.x - 8.0 && v_place.x < u_house.z + 16.0 && v_place.z > u_house.y - 8.0 && v_place.z < u_house.w + 8.0;
    vec3 floor_colour = mix(u_floor, vec3(60.0, 120.0, 140.0) / 255.0, 0.16);
    vec3 outside = mix(u_floor, u_ground, 0.35);
    float sort_of = 0.0;
    if (u_look > 0.5) {
        if (up) col = floor_colour;
        if (up && y > u_eye.y - 136.0 && kind != 6) col = mix(u_menu, u_body, 0.15);
        if (up && kind == 6) col = mix(u_menu, u_body, 0.6);
        if (n.y < -0.7) col = u_raised;
        if (kind == 1 && abs(n.y) <= 0.7) col = u_selected * 1.25;
        if (kind == 1) sort_of = 1.0;
        float far = clamp((length(v_place - u_eye) - 400.0) / 3500.0, 0.0, 0.6);
        col = mix(col, u_ground, far);
    } else {
        bool level = up && abs(y - u_height) < 14.0;
        bool below = up && y < u_height - 14.0 && kind != 6;
        if (up && !level && !below) col = mix(u_menu, u_body, 0.15);
        if (level) col = inside ? floor_colour : outside;
        if (below) col = outside;
        if (kind == 1) { col = u_selected * 1.25; sort_of = 1.0; }
        if (kind == 2) { col = u_text; sort_of = 2.0; }
        if (kind == 3) { col = mix(u_menu, u_body, 0.45); sort_of = 2.0; }
        if (kind == 4) { col = u_selected * 1.12; sort_of = 2.0; }
        if (kind == 5) col = u_raised * 0.8;
        if (level || below) {
            vec2 at = (v_place.xz - u_shade_at.xy) / u_shade_at.zw;
            col *= 1.0 - 0.75 * texture(u_shade, at).r;
        }
        if (!inside && !level && !below) col = mix(col, u_ground, 0.58);
        if (y < u_height - 40.0 && kind != 2 && !below) col = mix(col, u_ground, clamp((u_height - 40.0 - y) / 300.0, 0.0, 1.0) * 0.55);
    }
    out_colour = vec4(col, sort_of / 8.0);
    out_place = vec4(n, dot(v_place - u_eye, u_forward));
}";

const WHOLE_VERTEX: &str = r"
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}";

const EDGES_FRAGMENT: &str = r"
uniform sampler2D u_colour; uniform sampler2D u_place;
uniform vec3 u_right, u_up, u_forward, u_edge;
uniform float u_half, u_near, u_look;
uniform vec2 u_size;
uniform int u_smooth;
vec3 at(ivec2 p, float z) {
    vec2 ndc = (vec2(p) + 0.5) / u_size * 2.0 - 1.0;
    return (u_forward + u_right * ndc.x * u_half * u_size.x / u_size.y + u_up * ndc.y * u_half) * z;
}
float differ(ivec2 p, vec4 na, vec4 ca, ivec2 step_by) {
    ivec2 q = p + step_by;
    if (q.x < 0 || q.y < 0 || q.x >= int(u_size.x) || q.y >= int(u_size.y)) return 0.0;
    vec4 nb = texelFetch(u_place, q, 0);
    vec4 cb = texelFetch(u_colour, q, 0);
    bool none_a = na.w > 9000000.0, none_b = nb.w > 9000000.0;
    if (none_a && none_b) return 0.0;
    if (none_a || none_b) return 1.0;
    vec3 d = at(p, na.w) - at(q, nb.w);
    float gap = u_look > 0.5 ? 4.0 : 5.0;
    bool edge = dot(na.xyz, nb.xyz) < 0.86 || (abs(dot(d, na.xyz)) > gap && abs(dot(d, nb.xyz)) > gap) || abs(ca.a - cb.a) > 0.05;
    return edge ? 1.0 : 0.0;
}
void main() {
    ivec2 base = ivec2(gl_FragCoord.xy) * u_smooth;
    vec3 sum = vec3(0.0);
    for (int j = 0; j < u_smooth; j++) for (int i = 0; i < u_smooth; i++) {
        ivec2 p = base + ivec2(i, j);
        vec4 n = texelFetch(u_place, p, 0);
        vec4 c = texelFetch(u_colour, p, 0);
        float e = max(max(differ(p, n, c, ivec2(1, 0)), differ(p, n, c, ivec2(-1, 0))), max(differ(p, n, c, ivec2(0, 1)), differ(p, n, c, ivec2(0, -1))));
        float fade = u_look > 0.5 ? clamp(1.0 - (n.w - 300.0) / 5000.0, 0.3, 0.92) : 0.92 * clamp(1.0 - (n.w - u_near) / 6000.0, 0.35, 1.0);
        sum += mix(c.rgb, u_edge, e * fade);
    }
    out_colour = vec4(sum / float(u_smooth * u_smooth), 1.0);
}";

unsafe fn program(gl: &glow::Context, vertex: &str, fragment: &str, outputs: &[&str]) -> Result<glow::Program, String> {
    let version = match ShaderVersion::get(gl) {
        ShaderVersion::Gl140 => "#version 140\n",
        ShaderVersion::Es300 => "#version 300 es\nprecision highp float;\nprecision highp int;\n",
        other => return Err(format!("the graphics driver is too old ({other:?})")),
    };
    let es = version.contains("es");
    let declared: String = outputs.iter().enumerate().map(|(k, o)| if es { format!("layout(location = {k}) out vec4 {o};\n") } else { format!("out vec4 {o};\n") }).collect();
    unsafe {
        let made = gl.create_program()?;
        let mut parts = Vec::new();
        for (kind, text) in [(glow::VERTEX_SHADER, format!("{version}{vertex}")), (glow::FRAGMENT_SHADER, format!("{version}{declared}{fragment}"))] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, &text);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader));
            }
            gl.attach_shader(made, shader);
            parts.push(shader);
        }
        for (k, name) in ["a_place", "a_normal", "a_uv", "a_kind"].iter().enumerate() {
            gl.bind_attrib_location(made, k as u32, name);
        }
        if !es {
            for (k, name) in outputs.iter().enumerate() {
                gl.bind_frag_data_location(made, k as u32, name);
            }
        }
        gl.link_program(made);
        for shader in parts {
            gl.detach_shader(made, shader);
            gl.delete_shader(shader);
        }
        if !gl.get_program_link_status(made) {
            return Err(gl.get_program_info_log(made));
        }
        Ok(made)
    }
}

unsafe fn batch(gl: &glow::Context, vertices: &[f32]) -> Result<Batch, String> {
    unsafe {
        let array = gl.create_vertex_array()?;
        let buffer = gl.create_buffer()?;
        gl.bind_vertex_array(Some(array));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
        let bytes: Vec<u8> = vertices.iter().flat_map(|v| v.to_ne_bytes()).collect();
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
        for (k, (size, from)) in [(3, 0), (3, 3), (2, 6), (1, 8)].into_iter().enumerate() {
            gl.enable_vertex_attrib_array(k as u32);
            gl.vertex_attrib_pointer_f32(k as u32, size, glow::FLOAT, false, (STRIDE * 4) as i32, from * 4);
        }
        gl.bind_vertex_array(None);
        Ok(Batch { array, buffer, count: (vertices.len() / STRIDE) as i32 })
    }
}

/// A picture of one byte a pixel
unsafe fn grey(gl: &glow::Context, width: u32, height: u32, bytes: &[u8], wrap: u32) -> Result<glow::Texture, String> {
    unsafe {
        let t = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::R8 as i32, width as i32, height as i32, 0, glow::RED, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(bytes)));
        for (k, v) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, wrap), (glow::TEXTURE_WRAP_T, wrap)] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
        }
        Ok(t)
    }
}

/// The vertices of a face, of the kind given
fn push_face(out: &mut Vec<f32>, p: &[[f32; 3]; 3], n: [f32; 3], uv: &[[f32; 2]; 3], kind: f32) {
    for k in 0..3 {
        out.extend_from_slice(&[p[k][0], p[k][1], p[k][2], n[0], n[1], n[2], uv[k][0], uv[k][1], kind]);
    }
}

/// A flat quad a, b, c, d
fn push_quad(out: &mut Vec<f32>, [a, b, c, d]: [[f32; 3]; 4], n: [f32; 3], kind: f32) {
    push_face(out, &[a, b, c], n, &[[0.0; 2]; 3], kind);
    push_face(out, &[a, c, d], n, &[[0.0; 2]; 3], kind);
}

/// The vertices of a floor's wall tops at the cut, and its blocks' tops and sides
fn top_vertices(f: &Floor, cut: f32) -> Vec<f32> {
    let mut out = Vec::new();
    for (class, kind) in [(WALL, WALL_TOP), (PIECE, PIECE_TOP), (BLOCK, BLOCK_TOP)] {
        for a in f.tops.rects(class) {
            let at = |x: f32, z: f32| [x, cut, z];
            push_quad(&mut out, [at(a.lo[0], a.lo[1]), at(a.hi[0], a.lo[1]), at(a.hi[0], a.hi[1]), at(a.lo[0], a.hi[1])], [0.0, 1.0, 0.0], kind);
        }
    }
    for [a, b] in f.tops.block_edges() {
        let n = [b[1] - a[1], 0.0, a[0] - b[0]];
        let long = n[0].hypot(n[2]).max(f32::EPSILON);
        push_quad(&mut out, [[a[0], f.height, a[1]], [b[0], f.height, b[1]], [b[0], cut, b[1]], [a[0], cut, a[1]]], [n[0] / long, 0.0, n[2] / long], BLOCK_SIDE);
    }
    out
}

/// The matrix (column major) of a camera: GL clip space with the near plane at `near`
pub fn matrix(shot: &Shot, aspect: f32, near: f32, far: f32) -> [f32; 16] {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (a, b) = ((far + near) / (far - near), -2.0 * far * near / (far - near));
    let row = |r: [f32; 3], k: f32, add: f32| [r[0] * k, r[1] * k, r[2] * k, -dot(r, shot.eye) * k + add];
    let rows = [row(shot.right, 1.0 / (shot.half * aspect), 0.0), row(shot.up, 1.0 / shot.half, 0.0), row(shot.forward, a, b), row(shot.forward, 1.0, 0.0)];
    std::array::from_fn(|i| rows[i % 4][i / 4])
}

/// The level's faces by what draws them: whether a plant's, and the picture whose holes they have
fn sorted(model: &Model) -> std::collections::BTreeMap<(bool, Option<u32>), Vec<f32>> {
    let mut out = std::collections::BTreeMap::<(bool, Option<u32>), Vec<f32>>::new();
    for f in &model.mesh.faces {
        let kind = if f.door { DOOR } else { PLAIN };
        let picture = Some(f.material).filter(|m| f.see_through && model.holes.contains_key(m));
        push_face(out.entry((f.plant, picture)).or_default(), &f.p, f.n, &f.uv, kind);
    }
    out
}

impl Drawn {
    unsafe fn new(gl: Arc<glow::Context>, model: Arc<Model>) -> Result<Drawn, String> {
        unsafe {
            let faces = program(&gl, FACES_VERTEX, FACES_FRAGMENT, &["out_colour", "out_place"])?;
            let edges = program(&gl, WHOLE_VERTEX, EDGES_FRAGMENT, &["out_colour"])?;
            let empty = gl.create_vertex_array()?;
            let (mut solid, mut holed, mut plants) = (None, Vec::new(), Vec::new());
            for ((plant, picture), v) in sorted(&model) {
                match picture.and_then(|m| model.holes.get(&m)) {
                    Some(h) => holed.push((plant, Holed { batch: batch(&gl, &v)?, picture: grey(&gl, h.width, h.height, &h.alpha, glow::REPEAT)? })),
                    None if plant => plants.push(batch(&gl, &v)?),
                    None => solid = Some(batch(&gl, &v)?),
                }
            }
            let solid = match solid {
                Some(b) => b,
                None => batch(&gl, &[])?,
            };
            Ok(Drawn { gl, model, faces, edges, empty, solid, plants, holed, floors: HashMap::new(), target: None, shows: None })
        }
    }

    unsafe fn floor(&mut self, place: usize, floor: &Floor, cut: f32) -> Result<(), String> {
        if self.floors.contains_key(&place) {
            return Ok(());
        }
        let mut stairs = Vec::new();
        for (f, _) in self.model.mesh.faces.iter().zip(&floor.stairs).filter(|(_, s)| **s) {
            // Only what the cut would take away is drawn again, whole
            if f.p.iter().any(|p| p[1] > cut) {
                push_face(&mut stairs, &f.p, f.n, &f.uv, STAIR);
            }
        }
        let t = &floor.tops;
        unsafe {
            let shade = if t.shade.is_empty() { grey(&self.gl, 1, 1, &[0], glow::CLAMP_TO_EDGE)? } else { grey(&self.gl, t.across as u32, t.down as u32, &t.shade, glow::CLAMP_TO_EDGE)? };
            let parts = FloorParts {
                stairs: batch(&self.gl, &stairs)?,
                tops: batch(&self.gl, &top_vertices(floor, cut))?,
                shade,
                origin: t.origin,
                span: [(t.across as f32 * t.cell).max(1.0), (t.down as f32 * t.cell).max(1.0)],
            };
            self.floors.insert(place, parts);
        }
        Ok(())
    }

    unsafe fn resize(&mut self, size: [i32; 2]) -> Result<(), String> {
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return Ok(());
        }
        unsafe {
            if let Some(t) = self.target.take() {
                self.drop_target(&t);
            }
            self.shows = None;
            let gl = &self.gl;
            let big = [size[0] * SMOOTH, size[1] * SMOOTH];
            let texture = |internal: u32, format: u32, kind: u32, size: [i32; 2]| -> Result<glow::Texture, String> {
                let t = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, internal as i32, size[0], size[1], 0, format, kind, glow::PixelUnpackData::Slice(None));
                for k in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, k, glow::NEAREST as i32);
                }
                Ok(t)
            };
            let colour = texture(glow::RGBA8, glow::RGBA, glow::UNSIGNED_BYTE, big)?;
            let place = texture(glow::RGBA32F, glow::RGBA, glow::FLOAT, big)?;
            let picture = texture(glow::RGBA8, glow::RGBA, glow::UNSIGNED_BYTE, size)?;
            let depth = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, big[0], big[1]);
            let faces = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(faces));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(colour), 0);
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT1, glow::TEXTURE_2D, Some(place), 0);
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::RENDERBUFFER, Some(depth));
            gl.draw_buffers(&[glow::COLOR_ATTACHMENT0, glow::COLOR_ATTACHMENT1]);
            let complete = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
            let done = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(done));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(picture), 0);
            let complete = complete && gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
            self.target = Some(Target { size, faces, colour, place, depth, done, picture });
            if complete { Ok(()) } else { Err("its picture cannot be made".to_string()) }
        }
    }

    /// Make the picture of `shot`, unless it is already there
    unsafe fn make(&mut self, floors: &[Arc<Floor>], shot: Shot, size: [i32; 2]) -> Result<(), String> {
        unsafe {
            self.resize(size)?;
            if self.shows == Some(shot) {
                return Ok(());
            }
            let began = std::time::Instant::now();
            let Some(floor) = floors.get(shot.floor) else { return Ok(()) };
            self.floor(shot.floor, floor, shot.cut)?;
            let gl = self.gl.clone();
            let (Some(target), Some(parts)) = (self.target.as_ref(), self.floors.get(&shot.floor)) else { return Ok(()) };
            let big = [size[0] * SMOOTH, size[1] * SMOOTH];
            let aspect = size[0] as f32 / size[1] as f32;
            let c = shot.colours;
            let rgb = |v: [u8; 3]| v.map(|k| f32::from(k) / 255.0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.faces));
            gl.viewport(0, 0, big[0], big[1]);
            gl.disable(glow::BLEND);
            gl.disable(glow::CULL_FACE);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.depth_mask(true);
            gl.color_mask(true, true, true, true);
            let g = rgb(c.ground);
            gl.clear_buffer_f32_slice(glow::COLOR, 0, &[g[0], g[1], g[2], 0.0]);
            gl.clear_buffer_f32_slice(glow::COLOR, 1, &[0.0, 0.0, 0.0, 1.0e7]);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.use_program(Some(self.faces));
            let at = |n: &str| gl.get_uniform_location(self.faces, n);
            let v3 = |n: &str, v: [f32; 3]| gl.uniform_3_f32(at(n).as_ref(), v[0], v[1], v[2]);
            let f1 = |n: &str, v: f32| gl.uniform_1_f32(at(n).as_ref(), v);
            let near = if shot.look { LOOK_NEAR } else { plan_map::NEAR };
            gl.uniform_matrix_4_f32_slice(at("u_view").as_ref(), false, &matrix(&shot, aspect, near, 60000.0));
            v3("u_eye", shot.eye);
            v3("u_right", shot.right);
            v3("u_forward", shot.forward);
            f1("u_height", shot.height);
            f1("u_cut", shot.cut);
            f1("u_rise", shot.rise);
            f1("u_look", if shot.look { 1.0 } else { 0.0 });
            f1("u_holes", 0.0);
            gl.uniform_4_f32(at("u_house").as_ref(), shot.house[0], shot.house[1], shot.house[2], shot.house[3]);
            gl.uniform_4_f32(at("u_shade_at").as_ref(), parts.origin[0], parts.origin[1], parts.span[0], parts.span[1]);
            for (n, v) in [("u_floor", c.floor), ("u_ground", c.ground), ("u_body", c.body), ("u_text", c.text), ("u_empty", c.empty_edge), ("u_menu", c.menu_edge), ("u_selected", c.selected), ("u_raised", c.raised)] {
                v3(n, rgb(v));
            }
            gl.uniform_1_i32(at("u_picture").as_ref(), 0);
            gl.uniform_1_i32(at("u_shade").as_ref(), 1);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(parts.shade));
            gl.active_texture(glow::TEXTURE0);
            let draw = |b: &Batch| {
                if b.count > 0 {
                    gl.bind_vertex_array(Some(b.array));
                    gl.draw_arrays(glow::TRIANGLES, 0, b.count);
                }
            };
            draw(&self.solid);
            // Plants are for the man who looks; the view from above leaves them out
            if shot.look {
                self.plants.iter().for_each(&draw);
            }
            if !shot.look {
                draw(&parts.stairs);
                draw(&parts.tops);
            }
            f1("u_holes", 1.0);
            for (_, h) in self.holed.iter().filter(|(plant, _)| shot.look || !plant) {
                gl.bind_texture(glow::TEXTURE_2D, Some(h.picture));
                draw(&h.batch);
            }

            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.done));
            gl.viewport(0, 0, size[0], size[1]);
            gl.disable(glow::DEPTH_TEST);
            gl.use_program(Some(self.edges));
            let at = |n: &str| gl.get_uniform_location(self.edges, n);
            let v3 = |n: &str, v: [f32; 3]| gl.uniform_3_f32(at(n).as_ref(), v[0], v[1], v[2]);
            v3("u_right", shot.right);
            v3("u_up", shot.up);
            v3("u_forward", shot.forward);
            v3("u_edge", rgb(c.edge));
            gl.uniform_1_f32(at("u_half").as_ref(), shot.half);
            gl.uniform_1_f32(at("u_look").as_ref(), if shot.look { 1.0 } else { 0.0 });
            // The edges are fainter the farther they are than the spot looked at
            let down = (-shot.forward[1]).max(0.1);
            gl.uniform_1_f32(at("u_near").as_ref(), ((shot.eye[1] - shot.height) / down * 0.7).max(0.0));
            gl.uniform_2_f32(at("u_size").as_ref(), big[0] as f32, big[1] as f32);
            gl.uniform_1_i32(at("u_smooth").as_ref(), SMOOTH);
            gl.uniform_1_i32(at("u_colour").as_ref(), 0);
            gl.uniform_1_i32(at("u_place").as_ref(), 1);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(target.place));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(target.colour));
            gl.bind_vertex_array(Some(self.empty));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            if std::env::var_os("RR_PLAN3D_TIMING").is_some() {
                gl.finish();
                eprintln!("MEASURE 3D view drawn {}x{} in {:.1} ms", size[0], size[1], began.elapsed().as_secs_f64() * 1000.0);
            }
            self.shows = Some(shot);
        }
        Ok(())
    }

    /// The finished picture into its box
    unsafe fn put(&self, at: [i32; 4], onto: Option<glow::Framebuffer>) {
        let Some(t) = &self.target else { return };
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(glow::FRAMEBUFFER, onto);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(t.done));
            gl.blit_framebuffer(0, 0, t.size[0], t.size[1], at[0], at[1], at[0] + at[2], at[1] + at[3], glow::COLOR_BUFFER_BIT, glow::NEAREST);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, onto);
        }
    }

    unsafe fn drop_target(&self, t: &Target) {
        unsafe {
            let gl = &self.gl;
            gl.delete_framebuffer(t.faces);
            gl.delete_framebuffer(t.done);
            gl.delete_texture(t.colour);
            gl.delete_texture(t.place);
            gl.delete_texture(t.picture);
            gl.delete_renderbuffer(t.depth);
        }
    }
}

impl Drop for Drawn {
    /// The page is dropped on the window's thread, whose context this is
    fn drop(&mut self) {
        // SAFETY: as above
        unsafe {
            if let Some(t) = self.target.take() {
                self.drop_target(&t);
            }
            let gl = &self.gl;
            let batches = std::iter::once(&self.solid).chain(&self.plants).chain(self.holed.iter().map(|h| &h.1.batch)).chain(self.floors.values().flat_map(|f| [&f.stairs, &f.tops]));
            for b in batches {
                gl.delete_vertex_array(b.array);
                gl.delete_buffer(b.buffer);
            }
            for t in self.holed.iter().map(|h| h.1.picture).chain(self.floors.values().map(|f| f.shade)) {
                gl.delete_texture(t);
            }
            gl.delete_vertex_array(self.empty);
            gl.delete_program(self.faces);
            gl.delete_program(self.edges);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plants_are_drawn_apart_from_the_rest() {
        let face = |plant: bool| crate::launcher::plan_mesh::Face { p: [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], n: [0.0, 1.0, 0.0], uv: [[0.0; 2]; 3], material: 3, door: false, see_through: false, plant };
        let out = sorted(&Model { mesh: crate::launcher::plan_mesh::Mesh::new(vec![face(false), face(true)]), holes: Default::default() });
        assert_eq!(out.keys().copied().collect::<Vec<_>>(), [(false, None), (true, None)]);
        assert_eq!(out[&(false, None)].len(), out[&(true, None)].len());
    }
}
