//! Free-fly rendering of later RSE maps with base textures and baked lighting.

use std::{
    collections::HashMap,
    ffi::c_void,
    path::{Path, PathBuf},
    time::Instant,
};

use anyhow::{Context, Result, ensure};
use glfw::{Action, Context as _, CursorMode, Key, WindowEvent};
use rogue_reborn::{
    gamedata,
    pad::{Btn, MapperCfg, PadOut, PadState, math::shape_stick},
    rsb,
    rse::{
        env::{self, Env, Fog},
        map4::{self, Instance4, Map4},
        props::{self, FloorGrid, Foliage},
    },
};

use crate::{
    args::{Args, DarkmapBlend},
    camera::{Camera, apply_camera},
    capture, debug, hud, input,
    opengl::*,
    pad_input::PadInput,
    render::window,
};

/// The original camera's horizontal field of view, a quarter turn halved (pi / 4)
const HORIZONTAL_FOV: f32 = std::f32::consts::FRAC_PI_4;
const NEAR_METRES: f32 = 0.1;
/// The camera's far plane until the level's .env sets one, in metres
const DEFAULT_FAR: f32 = 1000.0;
/// The .env reader's FarPlane before it reads the file, kept when the file has no FarPlane tag
const ENV_DEFAULT_FAR: f32 = 100.0;
/// Viewer choice: how high above the ground the start view's eye is, in metres
const START_EYE_METRES: f32 = 1.7;
const METRES_PER_SECOND: f32 = 10.0;
const BOOST: f32 = 5.0;
const DEGREES_PER_PIXEL: f32 = 0.12;
const MAX_FLY_STEP_SECONDS: f32 = 0.1;
/// The sky cube is 3 metres each way from the camera; anything past its corners (about 5.2) is enough
const SKY_FAR: f32 = 50.0;

fn resolve(path: &Path) -> Option<PathBuf> {
    // Use absolute paths so the engine's resolver checks this install directly.
    gamedata::resolve_from(&[], &std::path::absolute(path).ok()?)
}

pub(crate) fn texture_dirs(install: &Path, map: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(relative) = map.strip_prefix(install) {
        let mut parts = relative.components();
        if let (Some(mods), Some(name)) = (parts.next(), parts.next()) {
            if mods.as_os_str().eq_ignore_ascii_case("Mods") {
                dirs.push(install.join(mods).join(name).join("Textures"));
            }
        }
    }
    dirs.extend(map.parent().map(Path::to_owned));
    dirs.push(install.join("Data/Textures"));
    dirs
}

fn texture_basename(name: &str) -> Option<&str> {
    Path::new(name.rsplit(['\\', '/']).next()?)
        .file_name()?
        .to_str()
}

pub(crate) fn find_texture(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    let name = texture_basename(name)?;
    dirs.iter()
        .find_map(|dir| resolve(&dir.join(name)).filter(|path| path.is_file()))
}

#[repr(C)]
struct Vertex {
    position: [f32; 3],
    uv: [f32; 2],
    darkmap_uv: [f32; 2],
}

struct Batch {
    texture: Option<usize>,
    /// The second layer's texture: the part's darkmap, or its detail texture when it has no darkmap
    darkmap: Option<usize>,
    /// The second layer is a detail texture (a plain 1x modulate whatever the darkmap blend is)
    detail: bool,
    vertices: Vec<Vertex>,
}

fn camera_space([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, z, -y]
}

fn draw_data(map: &Map4, blend: DarkmapBlend) -> Result<Vec<Batch>> {
    let mut batches: Vec<Batch> = Vec::new();
    let mut batch_of = HashMap::new();
    for (object, placement) in map.placed() {
        for part in &object.parts {
            if part.faces.is_empty() {
                continue;
            }
            // Layer k uses UV set k: the darkmap (set 0) under the base (set 1), or the base (set 0) under the
            // detail texture (set 1). A part with no second UV set has no second layer.
            let (second, detail) = match (part.darkmap, part.detail_texture) {
                (Some(darkmap), _) => ((!matches!(blend, DarkmapBlend::Off)).then_some(darkmap), false),
                (None, Some(detail)) if !part.darkmap_uvs.is_empty() => (Some(detail), true),
                _ => (None, false),
            };
            let darkmap = part.texture.and(second);
            let batch = *batch_of.entry((part.texture, darkmap, detail)).or_insert_with(|| {
                batches.push(Batch {
                    texture: part.texture,
                    darkmap,
                    detail,
                    vertices: Vec::new(),
                });
                batches.len() - 1
            });
            let vertices = &mut batches[batch].vertices;
            for (face, points) in part.faces.iter().enumerate() {
                for (corner, &point) in points.iter().enumerate() {
                    let &position = object.vertices.get(usize::from(point)).with_context(|| {
                        format!("{}: face {face} has no vertex {point}", object.name)
                    })?;
                    let uv_index = part
                        .texture_faces
                        .get(face)
                        .map(|indices| usize::from(indices[corner]));
                    let uv = match part.texture {
                        Some(_) => *uv_index
                            .and_then(|index| part.uvs.get(index))
                            .with_context(|| {
                                format!(
                                    "{}: face {face} has no base UV for corner {corner}",
                                    object.name
                                )
                            })?,
                        None => [0.0; 2],
                    };
                    let darkmap_uv = match darkmap {
                        Some(_) => *uv_index
                            .and_then(|index| part.darkmap_uvs.get(index))
                            .with_context(|| {
                                format!(
                                    "{}: face {face} has no darkmap UV for corner {corner}",
                                    object.name
                                )
                            })?,
                        None => [0.0; 2],
                    };
                    let position = placement.map_or(position, |at| at.apply(position));
                    vertices.push(Vertex {
                        position: camera_space(position),
                        uv,
                        darkmap_uv,
                    });
                }
            }
        }
    }
    Ok(batches)
}

const GL_GEQUAL: u32 = 0x0206;

/// How a texture's pixels combine with what is behind them
#[derive(Clone, Copy, Debug, PartialEq)]
enum TexMode {
    Solid,
    /// Pixels whose alpha is at least this are kept, the rest dropped
    Test(f32),
    Blend { source: u32, destination: u32 },
}

/// The drawing mode a picture's properties ask for. The blend functions follow the notes' open readings: only
/// source 1 and destination 1 mean "one", every other pair is source alpha over inverse source alpha.
fn texture_mode(props: Option<&rsb::TexProps>) -> TexMode {
    let Some(p) = props else { return TexMode::Solid };
    if p.alpha_test {
        TexMode::Test(f32::from(p.reference) / 255.0)
    } else if p.alpha_blend {
        TexMode::Blend {
            source: if p.source_blend == 1 { GL_ONE } else { GL_SRC_ALPHA },
            destination: if p.destination_blend == 1 { GL_ONE } else { GL_ONE_MINUS_SRC_ALPHA },
        }
    } else {
        TexMode::Solid
    }
}

/// Indices of the batches in drawing order: solid and tested ones, then the blended ones
fn draw_order(modes: &[TexMode]) -> Vec<usize> {
    let blended = |i: &usize| matches!(modes[*i], TexMode::Blend { .. });
    let (blended_ids, others): (Vec<usize>, Vec<usize>) = (0..modes.len()).partition(blended);
    others.into_iter().chain(blended_ids).collect()
}

fn load_texture(dirs: &[PathBuf], name: &str) -> Result<(u32, TexMode)> {
    let path = find_texture(dirs, name).context("file not found")?;
    let (image, _) = rsb::parse(&path, std::fs::read(&path)?)?;
    let id = upload_rgba_to_gl(image.width, image.height, &image.to_rgba8())
        .context("empty or invalid texture")?;
    Ok((id, texture_mode(image.props.as_ref())))
}

struct Draw {
    buffer: u32,
    count: i32,
    mode: TexMode,
    texture: Option<u32>,
    darkmap: Option<u32>,
    detail: bool,
}

impl Draw {
    fn upload(batch: &Batch, texture: Option<u32>, mode: TexMode, darkmap: Option<u32>) -> Result<Self> {
        let count =
            i32::try_from(batch.vertices.len()).context("too many vertices in a texture batch")?;
        let size = isize::try_from(std::mem::size_of_val(batch.vertices.as_slice()))?;
        let mut buffer = 0;
        unsafe {
            gl::GenBuffers(1, &mut buffer);
            gl::BindBuffer(gl::ARRAY_BUFFER, buffer);
            gl::BufferData(
                gl::ARRAY_BUFFER,
                size,
                batch.vertices.as_ptr().cast(),
                gl::STATIC_DRAW,
            );
        }
        Ok(Self {
            buffer,
            count,
            mode,
            texture,
            darkmap,
            detail: batch.detail,
        })
    }
}

fn upload(batches: &[Batch], names: &[String], dirs: &[PathBuf]) -> Result<Vec<Draw>> {
    let mut loaded = HashMap::new();
    let mut texture_at = |index: Option<usize>| -> Result<Option<(u32, TexMode)>> {
        let Some(index) = index else { return Ok(None) };
        let name = names
            .get(index)
            .with_context(|| format!("no texture at index {index}"))?;
        let key = texture_basename(name).unwrap_or(name).to_ascii_lowercase();
        Ok(*loaded
            .entry(key)
            .or_insert_with(|| match load_texture(dirs, name) {
                Ok(texture) => Some(texture),
                Err(error) => {
                    eprintln!("later map texture {name}: {error:#}");
                    None
                }
            }))
    };
    batches
        .iter()
        .map(|batch| {
            let texture = texture_at(batch.texture)?;
            let darkmap = texture_at(texture.and(batch.darkmap))?.map(|(id, _)| id);
            let mode = texture.map_or(TexMode::Solid, |(_, mode)| mode);
            Draw::upload(batch, texture.map(|(id, _)| id), mode, darkmap)
        })
        .collect()
}

/// The free-fly camera's first place (a viewer choice, not the original's): in the middle of the level's ground
/// footprint at eye height above the ground there (the lowest surface under that point, or the
/// level's lowest point if none), looking level along the longer side. The fogged overview it replaces sits
/// outside the fog's far distance, so a level starts all fog.
fn start_view(batches: &[Batch]) -> Result<Camera> {
    let points = || batches.iter().flat_map(|batch| batch.vertices.iter().map(|vertex| vertex.position));
    let first = points().next().context("later map has no triangles")?;
    let (mut low, mut high) = (first, first);
    for point in points() {
        for i in 0..3 {
            low[i] = low[i].min(point[i]);
            high[i] = high[i].max(point[i]);
        }
    }
    let (x, z) = (low[0].midpoint(high[0]), low[2].midpoint(high[2]));
    let mut ground = low[1];
    let mut found = false;
    for triangle in batches.iter().flat_map(|batch| batch.vertices.chunks_exact(3)) {
        let [a, b, c] = [triangle[0].position, triangle[1].position, triangle[2].position];
        // Barycentric test of the point (x, z) in the triangle's footprint
        let det = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
        if det.abs() < f32::EPSILON {
            continue;
        }
        let l1 = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / det;
        let l2 = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / det;
        let l3 = 1.0 - l1 - l2;
        if l1 < 0.0 || l2 < 0.0 || l3 < 0.0 {
            continue;
        }
        let y = l1 * a[1] + l2 * b[1] + l3 * c[1];
        if !found || y < ground {
            ground = y;
            found = true;
        }
    }
    // Forward is (-sin yaw, 0, -cos yaw): yaw 270 looks along +x, yaw 180 along +z
    let yaw = if high[0] - low[0] >= high[2] - low[2] { 270.0 } else { 180.0 };
    Ok(Camera { position: [x, ground + START_EYE_METRES, z], yaw, pitch: 0.0 })
}

fn fly(window: &glfw::Window, camera: &mut Camera, seconds: f32) {
    let down = |key| window.get_key(key) == Action::Press;
    let axis = |positive, negative| (i32::from(down(positive)) - i32::from(down(negative))) as f32;
    let (forward, right, up) = (
        axis(Key::W, Key::S),
        axis(Key::D, Key::A),
        axis(Key::Space, Key::LeftControl),
    );
    let speed = if down(Key::LeftShift) {
        METRES_PER_SECOND * BOOST
    } else {
        METRES_PER_SECOND
    };
    let along = camera.get_forward();
    let across = camera.get_right();
    for (i, position) in camera.position.iter_mut().enumerate() {
        *position += (forward * along[i] + right * across[i]) * speed * seconds;
    }
    camera.position[1] += up * speed * seconds;
}

/// What the pad asks of the free-fly camera for one frame.
#[derive(Debug, Default, PartialEq)]
struct PadMotion {
    forward: f32,
    right: f32,
    up: f32,
    boost: bool,
    quit: bool,
}

/// Left stick moves (through the pad code's own dead zone and walk curve), the bumpers go up and
/// down, a left stick click or the left trigger goes faster, Back quits (B is too easy to hit by
/// accident in a viewer).
fn pad_motion(state: &PadState, cfg: &MapperCfg) -> PadMotion {
    let (x, y) = shape_stick(state.lx, state.ly, cfg.move_dead_zone, cfg.walk_exponent);
    let held = |button: Btn| state.buttons & button.bit() != 0;
    PadMotion {
        // The stick's y grows downward.
        forward: -y,
        right: x,
        up: f32::from(u8::from(held(Btn::RShoulder))) - f32::from(u8::from(held(Btn::LShoulder))),
        boost: held(Btn::LStick) || state.lt > cfg.trigger_on,
        quit: held(Btn::Back),
    }
}

/// Moves the camera by the pad's motion and the speed it is given; the speed is held in metres
/// per second.
fn fly_with(camera: &mut Camera, motion: &PadMotion, speed: f32, seconds: f32) {
    let speed = if motion.boost { speed * BOOST } else { speed };
    let along = camera.get_forward();
    let across = camera.get_right();
    for (i, position) in camera.position.iter_mut().enumerate() {
        *position += (motion.forward * along[i] + motion.right * across[i]) * speed * seconds;
    }
    camera.position[1] += motion.up * speed * seconds;
}

pub(crate) type ClientActiveTexture = unsafe extern "system" fn(u32);

pub(crate) fn darkmap_unit(window: &mut glfw::Window) -> Result<ClientActiveTexture> {
    let address = window.get_proc_address("glClientActiveTexture");
    ensure!(
        !address.is_null(),
        "OpenGL client multitexturing is unavailable"
    );
    // GLFW returns the compatibility entry point with its OpenGL calling convention.
    let client_active = unsafe { std::mem::transmute::<_, ClientActiveTexture>(address) };
    unsafe {
        gl::ActiveTexture(gl::TEXTURE1);
        glTexEnvi(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, GL_COMBINE as i32);
        glTexEnvi(GL_TEXTURE_ENV, GL_COMBINE_RGB, GL_MODULATE as i32);
        // Preserve the base alpha. Only RGB carries baked lighting.
        glTexEnvi(GL_TEXTURE_ENV, GL_COMBINE_ALPHA, gl::REPLACE as i32);
        glTexEnvi(GL_TEXTURE_ENV, GL_SOURCE0_ALPHA, GL_PREVIOUS as i32);
        gl::ActiveTexture(gl::TEXTURE0);
    }
    Ok(client_active)
}

/// The vertical field of view (degrees) that gives the original's horizontal one at this aspect
fn vertical_fov(aspect: f32) -> f32 {
    (2.0 * ((HORIZONTAL_FOV / 2.0).tan() / aspect).atan()).to_degrees()
}

/// The camera's far plane: the level's FarPlane, 100 when its .env has none; 1000 with no .env
pub(crate) fn far_plane(env: Option<&Env>) -> f32 {
    env.map_or(DEFAULT_FAR, |e| e.far_plane.unwrap_or(ENV_DEFAULT_FAR))
}

/// The fog colour (the file's bytes are 0 to 255), black without fog
pub(crate) fn fog_colour(fog: Option<&Fog>) -> [f32; 3] {
    fog.map_or([0.0; 3], |f| f.colour.map(|c| f32::from(c) / 255.0))
}

/// A sky model names its pictures as bitmaps; the install stores them as RSB files of the same name
pub(crate) fn sky_picture(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, extension)) if extension.eq_ignore_ascii_case("rsb") => name.to_owned(),
        Some((stem, _)) => format!("{stem}.rsb"),
        None => format!("{name}.rsb"),
    }
}

/// The sky box's draws (a small cube drawn around the camera), None if the level names no sky or it is missing
fn load_sky(env: &Env, install: &Path, map: &Path, dirs: &[PathBuf]) -> Option<Vec<Draw>> {
    let name = env.skybox.as_deref()?;
    let Some(path) = env::find_file(&env::model_dirs(install, map), name) else {
        eprintln!("later map sky {name}: file not found");
        return None;
    };
    let model = match map4::read_pob(&path) {
        Ok(model) => model,
        Err(error) => {
            eprintln!("later map sky {name}: {error:#}");
            return None;
        }
    };
    let batches = draw_data(&model, DarkmapBlend::Off).ok()?;
    let names: Vec<String> = model.textures.iter().map(|n| sky_picture(n)).collect();
    let sky = upload(&batches, &names, dirs).ok()?;
    clamp_sky_textures(&sky);
    Some(sky)
}

/// How the sky's pictures wrap: the sky panels each show one whole picture, so a sample at a panel's border must
/// not read the picture's opposite edge (a thin light line where two panels meet). Level faces keep repeat.
const SKY_WRAP: u32 = GL_CLAMP_TO_EDGE;

fn clamp_sky_textures(sky: &[Draw]) {
    for texture in sky.iter().filter_map(|draw| draw.texture) {
        unsafe {
            glBindTexture(GL_TEXTURE_2D, texture);
            glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, SKY_WRAP as i32);
            glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, SKY_WRAP as i32);
        }
    }
}

/// Draws the sky around the camera: turned with the view, never moved, no fog, nothing written to the depth buffer
fn render_sky(sky: &[Draw], camera: &Camera, aspect: f32) {
    unsafe {
        glMatrixMode(GL_PROJECTION);
        glu_perspective(vertical_fov(aspect), aspect, NEAR_METRES, SKY_FAR);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        apply_camera(&Camera { position: [0.0; 3], ..*camera });
        glDisable(GL_FOG);
        glDepthMask(0);
        glDisable(GL_DEPTH_TEST);
        glEnableClientState(GL_VERTEX_ARRAY);
        glEnableClientState(GL_TEXTURE_COORD_ARRAY);
        for draw in sky {
            if let Some(texture) = draw.texture {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, texture);
                glColor3f(1.0, 1.0, 1.0);
            } else {
                glDisable(GL_TEXTURE_2D);
            }
            gl::BindBuffer(gl::ARRAY_BUFFER, draw.buffer);
            let stride = std::mem::size_of::<Vertex>() as i32;
            glVertexPointer(3, GL_FLOAT, stride, std::ptr::null());
            glTexCoordPointer(2, GL_FLOAT, stride, std::mem::offset_of!(Vertex, uv) as *const c_void);
            glDrawArrays(GL_TRIANGLES, 0, draw.count);
        }
        glDisableClientState(GL_TEXTURE_COORD_ARRAY);
        glDisableClientState(GL_VERTEX_ARRAY);
        gl::BindBuffer(gl::ARRAY_BUFFER, 0);
        glEnable(GL_DEPTH_TEST);
        glDepthMask(1);
    }
}

/// A vertex program that sends the eye distance of each vertex as the fog coordinate, so the fixed pipeline's linear fog
/// runs on radial distance (the original's level fog is linear on radial distance, not on depth). Everything else is the
/// fixed pipeline.
const RADIAL_FOG_VERTEX: &str = "#version 120
void main() {
    vec4 eye = gl_ModelViewMatrix * gl_Vertex;
    gl_Position = gl_ProjectionMatrix * eye;
    gl_TexCoord[0] = gl_MultiTexCoord0;
    gl_TexCoord[1] = gl_MultiTexCoord1;
    gl_FrontColor = gl_Color;
    gl_FogFragCoord = length(eye.xyz);
}
";
const GL_FOG_COORD_SRC: u32 = 0x8450;
const GL_FOG_COORD: u32 = 0x8451;
const GL_FRAGMENT_DEPTH: u32 = 0x8452;

/// The radial-fog vertex program, or None (with a message) when the driver refuses it; fog is then planar depth
fn radial_fog_program() -> Option<u32> {
    unsafe {
        let shader = gl::CreateShader(gl::VERTEX_SHADER);
        let source = std::ffi::CString::new(RADIAL_FOG_VERTEX).ok()?;
        gl::ShaderSource(shader, 1, &source.as_ptr(), std::ptr::null());
        gl::CompileShader(shader);
        let program = gl::CreateProgram();
        gl::AttachShader(program, shader);
        gl::LinkProgram(program);
        let mut linked = 0;
        gl::GetProgramiv(program, gl::LINK_STATUS, &mut linked);
        gl::DeleteShader(shader);
        if linked == 0 {
            eprintln!("later map: radial fog program did not link; fog is on depth");
            gl::DeleteProgram(program);
            return None;
        }
        Some(program)
    }
}

/// Sets linear fog in the file's colour (on the program's radial distance when there is one), or turns fog off
fn set_fog(fog: Option<&Fog>, radial: Option<u32>) {
    unsafe {
        match fog {
            Some(f) => {
                let [r, g, b] = fog_colour(Some(f));
                glFogi(GL_FOG_MODE, GL_LINEAR_FOG as i32);
                glFogf(GL_FOG_START, f.near);
                glFogf(GL_FOG_END, f.far);
                glFogfv(GL_FOG_COLOR, [r, g, b, 1.0].as_ptr());
                glFogi(GL_FOG_COORD_SRC, if radial.is_some() { GL_FOG_COORD } else { GL_FRAGMENT_DEPTH } as i32);
                glEnable(GL_FOG);
            }
            None => glDisable(GL_FOG),
        }
    }
}

fn render(
    draws: &[Draw],
    camera: &Camera,
    aspect: f32,
    far: f32,
    client_active: Option<ClientActiveTexture>,
    darkmap_scale: i32,
    atmosphere: Option<(&[Draw], Option<&Fog>)>,
    radial_fog: Option<u32>,
) {
    unsafe {
        if let Some((_, fog)) = atmosphere {
            let [r, g, b] = fog_colour(fog);
            glClearColor(r, g, b, 1.0);
        }
        glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    }
    if let Some((sky, fog)) = atmosphere {
        render_sky(sky, camera, aspect);
        set_fog(fog, radial_fog);
    } else {
        unsafe { glDisable(GL_FOG) };
    }
    unsafe {
        gl::UseProgram(radial_fog.filter(|_| atmosphere.is_some_and(|(_, fog)| fog.is_some())).unwrap_or(0));
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        glu_perspective(vertical_fov(aspect), aspect, NEAR_METRES, far);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        apply_camera(camera);
        glEnableClientState(GL_VERTEX_ARRAY);
        glEnableClientState(GL_TEXTURE_COORD_ARRAY);
        let modes: Vec<TexMode> = draws.iter().map(|draw| draw.mode).collect();
        for &index in &draw_order(&modes) {
            let draw = &draws[index];
            match draw.mode {
                TexMode::Solid => {}
                TexMode::Test(reference) => {
                    glEnable(GL_ALPHA_TEST);
                    glAlphaFunc(GL_GEQUAL, reference);
                }
                TexMode::Blend { source, destination } => {
                    glEnable(GL_BLEND);
                    glBlendFunc(source, destination);
                    glDepthMask(0);
                }
            }
            if let Some(texture) = draw.texture {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, texture);
                glColor3f(1.0, 1.0, 1.0);
            } else {
                glDisable(GL_TEXTURE_2D);
                glColor3f(0.5, 0.5, 0.5);
            }
            gl::BindBuffer(gl::ARRAY_BUFFER, draw.buffer);
            let stride = std::mem::size_of::<Vertex>() as i32;
            glVertexPointer(3, GL_FLOAT, stride, std::ptr::null());
            glTexCoordPointer(
                2,
                GL_FLOAT,
                stride,
                std::mem::offset_of!(Vertex, uv) as *const c_void,
            );
            if let Some(client_active) = client_active {
                gl::ActiveTexture(gl::TEXTURE1);
                client_active(gl::TEXTURE1);
                glTexEnvi(GL_TEXTURE_ENV, GL_RGB_SCALE, if draw.detail { 1 } else { darkmap_scale });
                if let Some(darkmap) = draw.darkmap {
                    glEnable(GL_TEXTURE_2D);
                    glBindTexture(GL_TEXTURE_2D, darkmap);
                    glEnableClientState(GL_TEXTURE_COORD_ARRAY);
                    glTexCoordPointer(
                        2,
                        GL_FLOAT,
                        stride,
                        std::mem::offset_of!(Vertex, darkmap_uv) as *const c_void,
                    );
                } else {
                    glDisable(GL_TEXTURE_2D);
                    glDisableClientState(GL_TEXTURE_COORD_ARRAY);
                }
                client_active(gl::TEXTURE0);
                gl::ActiveTexture(gl::TEXTURE0);
            }
            glDrawArrays(GL_TRIANGLES, 0, draw.count);
            match draw.mode {
                TexMode::Solid => {}
                TexMode::Test(_) => glDisable(GL_ALPHA_TEST),
                TexMode::Blend { .. } => {
                    glDisable(GL_BLEND);
                    glDepthMask(1);
                }
            }
        }
        if let Some(client_active) = client_active {
            gl::ActiveTexture(gl::TEXTURE1);
            glDisable(GL_TEXTURE_2D);
            client_active(gl::TEXTURE1);
            glDisableClientState(GL_TEXTURE_COORD_ARRAY);
            client_active(gl::TEXTURE0);
            gl::ActiveTexture(gl::TEXTURE0);
        }
        glDisableClientState(GL_TEXTURE_COORD_ARRAY);
        glDisableClientState(GL_VERTEX_ARRAY);
        gl::BindBuffer(gl::ARRAY_BUFFER, 0);
        gl::UseProgram(0);
    }
}

/// One corner of a plant as drawn: place in view space, picture UV, colour with the fade alpha
#[repr(C)]
#[derive(Clone, Copy)]
struct PlantVertex {
    position: [f32; 3],
    uv: [f32; 2],
    colour: [f32; 4],
}

/// A foliage model's parts, ready to draw: each part's texture and its triangle corners
struct PlantModel {
    parts: Vec<(Option<(u32, TexMode)>, Vec<props::Corner>)>,
}

/// The plants round the camera: their models and the field that moves them
struct FoliageView {
    models: Vec<PlantModel>,
    field: Foliage,
}

/// Z-up level space from view space
fn level_space([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, -z, y]
}

/// The camera's horizontal look direction in level space
fn level_look(camera: &Camera) -> [f32; 2] {
    let yaw = camera.yaw.to_radians();
    [-yaw.sin(), yaw.cos()]
}

/// Moves the plants for this frame
fn update_foliage(view: &mut FoliageView, camera: &Camera, floor: &FloorGrid) {
    view.field.update(level_space(camera.position), level_look(camera), floor);
}

/// Draws the plants with the fog on, alpha-blended with the fade, nearest last
fn render_foliage(view: &FoliageView, camera: &Camera, radial_fog: Option<u32>) {
    let eye = level_space(camera.position);
    let look = level_look(camera);
    let mut groups: Vec<(Option<(u32, TexMode)>, Vec<PlantVertex>)> = Vec::new();
    for (plant, alpha) in view.field.visible(eye, look) {
        let Some(model) = view.models.get(plant.model) else { continue };
        for (texture, corners) in &model.parts {
            let at = groups.iter().position(|(t, _)| t.map(|t| t.0) == texture.map(|t| t.0));
            let at = at.unwrap_or_else(|| {
                groups.push((*texture, Vec::new()));
                groups.len() - 1
            });
            groups[at].1.extend(corners.iter().map(|c| PlantVertex {
                position: camera_space(props::plant_point(&plant, c.position)),
                uv: c.uv,
                colour: [c.colour[0], c.colour[1], c.colour[2], alpha],
            }));
        }
    }
    unsafe {
        gl::UseProgram(radial_fog.unwrap_or(0));
        glEnableClientState(GL_VERTEX_ARRAY);
        glEnableClientState(GL_TEXTURE_COORD_ARRAY);
        glEnableClientState(GL_COLOR_ARRAY);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glDepthMask(0);
        gl::BindBuffer(gl::ARRAY_BUFFER, 0);
        for (texture, vertices) in &groups {
            if let Some((id, mode)) = texture {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, *id);
                if let TexMode::Test(reference) = mode {
                    glEnable(GL_ALPHA_TEST);
                    glAlphaFunc(GL_GEQUAL, *reference);
                }
            } else {
                glDisable(GL_TEXTURE_2D);
            }
            let stride = std::mem::size_of::<PlantVertex>() as i32;
            let base = vertices.as_ptr().cast::<u8>();
            glVertexPointer(3, GL_FLOAT, stride, base.cast());
            glTexCoordPointer(2, GL_FLOAT, stride, base.wrapping_add(std::mem::offset_of!(PlantVertex, uv)).cast());
            glColorPointer(4, GL_FLOAT, stride, base.wrapping_add(std::mem::offset_of!(PlantVertex, colour)).cast());
            glDrawArrays(GL_TRIANGLES, 0, vertices.len() as i32);
            glDisable(GL_ALPHA_TEST);
        }
        glDisableClientState(GL_COLOR_ARRAY);
        glDisableClientState(GL_TEXTURE_COORD_ARRAY);
        glDisableClientState(GL_VERTEX_ARRAY);
        glDisable(GL_BLEND);
        glDepthMask(1);
        gl::UseProgram(0);
    }
}

/// The level's floor as a triangle grid in level space, from the level's drawn batches
fn floor_grid(batches: &[Batch]) -> FloorGrid {
    FloorGrid::new(batches.iter().flat_map(|batch| {
        batch.vertices.chunks_exact(3).map(|t| std::array::from_fn(|i| level_space(t[i].position)))
    }))
}

/// A mission's placed objects as drawable models: each model's parts at its objects' places
fn mission_draws(
    mission: &Path,
    install: &Path,
    map_path: &Path,
    dirs: &[PathBuf],
    floor: &FloorGrid,
    blend: DarkmapBlend,
) -> Result<Vec<Draw>> {
    let text = std::fs::read(mission).with_context(|| format!("reading {}", mission.display()))?;
    let objects = props::mission_objects(&String::from_utf8_lossy(&text));
    let model_dirs = env::model_dirs(install, map_path);
    let mut draws = Vec::new();
    for object in &objects {
        let Some(path) = env::find_file(&model_dirs, &object.file) else {
            eprintln!("later map object {}: file not found", object.file);
            continue;
        };
        let mut model = match map4::read_model(&path) {
            Ok(model) => model,
            Err(error) => {
                eprintln!("later map object {}: {error:#}", object.file);
                continue;
            }
        };
        let at = Instance4 {
            object: 0,
            rotation: props::facing_rotation(object.facing),
            position: [object.pos[0], object.pos[1], props::placed_z(object, floor)],
        };
        model.instances = (0..model.objects.len()).map(|object| Instance4 { object, ..at }).collect();
        let batches = draw_data(&model, blend)?;
        eprintln!(
            "later mission object {} at {:?}, {} triangles",
            object.file,
            at.position,
            batches.iter().map(|b| b.vertices.len() / 3).sum::<usize>()
        );
        draws.extend(upload(&batches, &model.textures, dirs)?);
    }
    Ok(draws)
}

/// The level's foliage, when its map names a foliage point whose models are found. The plants' places come from the
/// viewer's own random generator (the original's is not seeded per run either), seeded from the clock.
fn foliage_view(map_path: &Path, install: &Path, dirs: &[PathBuf]) -> Option<FoliageView> {
    let setup = props::find_foliage_setup(&std::fs::read(map_path).ok()?)?;
    let model_dirs = env::model_dirs(install, map_path);
    let mut models = Vec::new();
    let mut weights = Vec::new();
    for (name, weight) in &setup.models {
        let Some(path) = env::find_file(&model_dirs, name) else {
            eprintln!("later map foliage {name}: file not found");
            continue;
        };
        let model = match map4::read_model(&path) {
            Ok(model) => model,
            Err(error) => {
                eprintln!("later map foliage {name}: {error:#}");
                continue;
            }
        };
        let mut loaded = HashMap::new();
        let parts = props::flatten(&model)
            .into_iter()
            .map(|part| {
                let texture = part.texture.and_then(|index| model.textures.get(index)).and_then(|name| {
                    *loaded.entry(name.clone()).or_insert_with(|| load_texture(dirs, name).ok())
                });
                (texture, part.corners)
            })
            .collect();
        models.push(PlantModel { parts });
        weights.push(*weight);
    }
    if models.is_empty() {
        return None;
    }
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    Some(FoliageView { models, field: Foliage::new(setup.count(), weights, seed) })
}

/// The saved line in the classic HUD's message place (the kill feed's), as the game says it
fn draw_saved_line(line: &str, width: i32, height: i32) {
    unsafe {
        gl::UseProgram(0);
        glDisable(GL_FOG);
        glDisable(GL_TEXTURE_2D);
    }
    let layout = rogue_reborn::hud_layout::HudLayout::new(width as f32, height as f32, 1.0);
    hud::draw_hud(width, height, &layout, &[], "", false, 0.0, 0.0, &[(line.to_string(), [0.95, 0.95, 0.95])], None, None, true, [0, 0, width, height], [0.0, 0.0]);
    unsafe { glEnable(GL_DEPTH_TEST) };
}

/// What the viewer's F2 notes: where it is and what it draws
struct ViewDump<'a> {
    install: &'a Path,
    map: &'a Path,
    /// The camera as the viewer holds it (y up, z toward the viewer)
    camera: &'a Camera,
    env: bool,
    fog: bool,
    sky: bool,
    mission: Option<&'a Path>,
    foliage: bool,
    detail_draws: usize,
    draws: usize,
    darkmap_blend: &'a str,
    radial_fog: bool,
    build: &'a str,
    args: &'a str,
}

/// The camera's place in the map's own coordinates (what `--view-fixed` takes): the inverse of `camera_space`
fn map_space([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, -z, y]
}

/// The text beside the viewer's F2 picture
fn dump_text(d: &ViewDump) -> String {
    let on = |b: bool| if b { "on" } else { "off" };
    let [x, y, z] = map_space(d.camera.position);
    let (yaw, pitch) = (d.camera.yaw, d.camera.pitch);
    let mut t = String::new();
    t.push_str(&format!("game folder: {}\n", d.install.display()));
    t.push_str(&format!("map: {}\n", d.map.display()));
    t.push_str(&format!("mission: {}\n", d.mission.map_or("none".to_string(), |m| m.display().to_string())));
    t.push_str(&format!("args: {}\n", d.args));
    t.push_str(&format!("mode: later-map viewer, free fly\n"));
    t.push_str(&format!(
        "toggles: env={} fog={} sky={} objects={} foliage={} darkmap_blend={} radial_fog={}\n",
        on(d.env), on(d.fog), on(d.sky), on(d.mission.is_some()), on(d.foliage), d.darkmap_blend, on(d.radial_fog)
    ));
    t.push_str(&format!("draws: {} ({} with a detail layer)\n\n", d.draws, d.detail_draws));
    t.push_str(&format!("camera (map space): {x:.2}, {y:.2}, {z:.2}\n"));
    t.push_str(&format!("yaw {yaw:.1}, pitch {pitch:.1}\n\n"));
    t.push_str(&format!(
        "reproduce: --later-game {} --later-map {} --view-fixed {x:.2},{y:.2},{z:.2},{yaw:.1},{pitch:.1}\n",
        d.install.display(), d.map.display()
    ));
    t.push_str(&format!("build: {}\n", d.build));
    t
}

pub fn run(args: &Args) -> Result<()> {
    let path_arg = |path: &Option<PathBuf>, flag: &str| {
        path.as_ref()
            .filter(|path| !path.as_os_str().is_empty())
            .cloned()
            .with_context(|| {
                format!("{flag} requires a path; use --later-game and --later-map together")
            })
    };
    let install_arg = path_arg(&args.later_game, "--later-game")?;
    let map_arg = path_arg(&args.later_map, "--later-map")?;
    let install = resolve(&install_arg)
        .filter(|dir| dir.is_dir())
        .with_context(|| format!("later game install not found: {}", install_arg.display()))?;
    let map_path = resolve(&map_arg)
        .or_else(|| resolve(&install.join(&map_arg)))
        .with_context(|| format!("later map not found: {}", map_arg.display()))?;
    let map = map4::read(&map_path).with_context(|| format!("reading {}", map_path.display()))?;
    let env = (!args.later_env_off)
        .then(|| env::find(&map_path))
        .flatten()
        .and_then(|path| match std::fs::read(&path) {
            Ok(bytes) => Some(env::parse(&String::from_utf8_lossy(&bytes))),
            Err(error) => {
                eprintln!("later map env {}: {error}", path.display());
                None
            }
        });
    let batches = draw_data(&map, args.darkmap_blend)?;

    let (mut glfw, mut window, events) = window::open(args);
    let dirs = texture_dirs(&install, &map_path);
    let mut draws = upload(&batches, &map.textures, &dirs)?;
    let floor = floor_grid(&batches);
    if let Some(mission) = args.later_mission.as_ref().and_then(|path| resolve(path)) {
        draws.extend(mission_draws(&mission, &install, &map_path, &dirs, &floor, args.darkmap_blend)?);
    } else if let Some(path) = &args.later_mission {
        eprintln!("later mission not found: {}", path.display());
    }
    let mut foliage = foliage_view(&map_path, &install, &dirs);
    let sky = env.as_ref().map(|env| load_sky(env, &install, &map_path, &dirs).unwrap_or_default());
    let client_active = draws
        .iter()
        .any(|draw| draw.darkmap.is_some())
        .then(|| darkmap_unit(&mut window))
        .transpose()?;
    let start = if args.view_fixed.is_none() { Some(start_view(&batches)?) } else { None };
    drop(batches);
    let framebuffer_aspect = |window: &glfw::Window| {
        let (w, h) = window.get_framebuffer_size();
        w.max(1) as f32 / h.max(1) as f32
    };
    let mut camera = match args.view_fixed {
        Some([x, y, z, yaw, pitch]) => {
            ensure!(
                [x, y, z, yaw, pitch].iter().all(|v| v.is_finite()),
                "--view-fixed needs finite coordinates and angles"
            );
            Camera {
                position: camera_space([x, y, z]),
                yaw,
                pitch,
            }
        }
        None => start.context("no start view")?,
    };
    let moving = args.view_fixed.is_none() && args.screenshot.is_none();
    if moving {
        window.set_cursor_mode(CursorMode::Disabled);
    }
    unsafe { glPolygonMode(GL_FRONT_AND_BACK, GL_FILL) };

    let radial_fog = radial_fog_program();
    let mut pad = if moving { PadInput::on() } else { PadInput::default() };
    let mut cursor = None;
    let mut previous = Instant::now();
    let started = previous;
    let mut dump_wanted = args.dump;
    let mut said: Option<(String, f32)> = None;
    let argv = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let mission_path = args.later_mission.as_ref().and_then(|path| resolve(path));
    let blend_name = match args.darkmap_blend {
        DarkmapBlend::Off => "off",
        DarkmapBlend::One => "1x",
        DarkmapBlend::Two => "2x",
    };
    while !window.should_close() {
        glfw.poll_events();
        for (_, event) in glfw::flush_messages(&events) {
            match event {
                WindowEvent::Key(Key::Escape, _, Action::Press, _) => window.set_should_close(true),
                WindowEvent::Key(Key::F2, _, Action::Press, _) => dump_wanted = true,
                WindowEvent::Focus(_) => cursor = None,
                WindowEvent::CursorPos(x, y) if moving => {
                    if let Some((last_x, last_y)) = cursor.replace((x, y)) {
                        input::look(
                            &mut camera,
                            (x - last_x) as f32,
                            (y - last_y) as f32,
                            DEGREES_PER_PIXEL,
                            rogue_reborn::sim::FREE_LOOK_LIMIT,
                        );
                    }
                }
                _ => {}
            }
        }
        let now = Instant::now();
        if moving {
            let seconds = now
                .duration_since(previous)
                .as_secs_f32()
                .min(MAX_FLY_STEP_SECONDS);
            fly(&window, &mut camera, seconds);
            let turns = pad.poll(false);
            for turn in turns {
                if let PadOut::Look(dx, dy) = turn {
                    input::look(&mut camera, dx, dy, DEGREES_PER_PIXEL, rogue_reborn::sim::FREE_LOOK_LIMIT);
                }
            }
            if let Some(state) = pad.state() {
                let motion = pad_motion(state, pad.cfg());
                if motion.quit {
                    window.set_should_close(true);
                }
                fly_with(&mut camera, &motion, METRES_PER_SECOND, seconds);
            }
        }
        previous = now;
        let (width, height) = window.get_framebuffer_size();
        if width <= 0 || height <= 0 {
            continue;
        }
        window::set_window([width, height]);
        let far = far_plane(env.as_ref());
        let fog = env.as_ref().map(Env::fog_or_default);
        let atmosphere = fog.as_ref().zip(sky.as_deref()).map(|(fog, sky)| (sky, Some(fog)));
        render(
            &draws,
            &camera,
            framebuffer_aspect(&window),
            far,
            client_active,
            if matches!(args.darkmap_blend, DarkmapBlend::Two) { 2 } else { 1 },
            atmosphere,
            radial_fog,
        );
        if let Some(foliage) = foliage.as_mut() {
            update_foliage(foliage, &camera, &floor);
            render_foliage(foliage, &camera, radial_fog.filter(|_| fog.is_some()));
        }
        let now_seconds = started.elapsed().as_secs_f32();
        if std::mem::take(&mut dump_wanted) {
            let rgb = read_framebuffer(width, height);
            let text = dump_text(&ViewDump {
                install: &install,
                map: &map_path,
                camera: &camera,
                env: env.is_some(),
                fog: fog.is_some(),
                sky: sky.as_ref().is_some_and(|s| !s.is_empty()),
                mission: mission_path.as_deref(),
                foliage: foliage.is_some(),
                detail_draws: draws.iter().filter(|d| d.detail).count(),
                draws: draws.len(),
                darkmap_blend: blend_name,
                radial_fog: radial_fog.is_some(),
                build: option_env!("GIT_HASH").unwrap_or("unknown"),
                args: &argv,
            });
            match debug::write_dump_files(&text, &rgb, width as u32, height as u32, None) {
                Ok(stem) => {
                    println!("wrote {stem}.png and {stem}.txt");
                    said = Some(debug::dump_said(&stem, now_seconds));
                }
                Err(error) => eprintln!("debug dump failed: {error:#}"),
            }
        }
        if let Some(line) = debug::dump_line_shown(&said, now_seconds) {
            draw_saved_line(line, width, height);
        }
        if let Some(path) = &args.screenshot {
            return capture::save_screenshot(&window, path).context("failed to write screenshot");
        }
        if args.dump && said.is_some() {
            return Ok(());
        }
        window.swap_buffers();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::rse::map4::{Instance4, Map4, Object4, Part4};

    fn props(blend: bool, test: bool, source: u32, destination: u32, reference: u8) -> rsb::TexProps {
        rsb::TexProps {
            alpha_blend: blend,
            alpha_test: test,
            source_blend: source,
            destination_blend: destination,
            reference,
            ..Default::default()
        }
    }

    #[test]
    fn later_view_draws_an_alpha_tested_leaf_with_a_test_and_blended_glass_with_a_blend() {
        assert_eq!(texture_mode(None), TexMode::Solid);
        assert_eq!(texture_mode(Some(&props(false, false, 2, 3, 0))), TexMode::Solid);
        assert_eq!(texture_mode(Some(&props(false, true, 2, 3, 128))), TexMode::Test(128.0 / 255.0));
        assert_eq!(texture_mode(Some(&props(true, false, 2, 3, 0))), TexMode::Blend { source: GL_SRC_ALPHA, destination: GL_ONE_MINUS_SRC_ALPHA });
        // Adding blends and the unset 0/0 pair
        assert_eq!(texture_mode(Some(&props(true, false, 2, 1, 0))), TexMode::Blend { source: GL_SRC_ALPHA, destination: GL_ONE });
        assert_eq!(texture_mode(Some(&props(true, false, 1, 1, 0))), TexMode::Blend { source: GL_ONE, destination: GL_ONE });
        assert_eq!(texture_mode(Some(&props(true, false, 0, 0, 0))), TexMode::Blend { source: GL_SRC_ALPHA, destination: GL_ONE_MINUS_SRC_ALPHA });
        // A test wins over a blend flag left on
        assert_eq!(texture_mode(Some(&props(true, true, 2, 3, 50))), TexMode::Test(50.0 / 255.0));
    }

    #[test]
    fn later_view_draws_blended_batches_after_the_others() {
        let blend = TexMode::Blend { source: GL_SRC_ALPHA, destination: GL_ONE_MINUS_SRC_ALPHA };
        let modes = [blend, TexMode::Solid, TexMode::Test(0.5), blend];
        let order: Vec<usize> = draw_order(&modes);
        assert_eq!(order, [1, 2, 0, 3]);
    }

    #[test]
    fn later_view_finds_textures_in_mod_map_and_data_regardless_of_case() {
        let install = tempfile::tempdir().unwrap();
        let root = install.path();
        let map = root.join("mOdS/OrigMiss/mAp/Training/Training.Map");
        let roots = [
            root.join("mOdS/OrigMiss/tExTuReS"),
            map.parent().unwrap().to_owned(),
            root.join("dAtA/TeXtUrEs"),
        ];
        for (dir, name) in roots.iter().zip(["MoD.rSb", "MaP.rSb", "DaTa.rSb"]) {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(name), []).unwrap();
            std::fs::write(dir.join("Shared.RSB"), []).unwrap();
        }
        let dirs = texture_dirs(root, &map);
        for (dir, (requested, found)) in roots.iter().zip([
            ("mod.RSB", "MoD.rSb"),
            ("MAP.rsb", "MaP.rSb"),
            ("data.rsb", "DaTa.rSb"),
        ]) {
            assert_eq!(find_texture(&dirs, requested), Some(dir.join(found)));
        }
        assert_eq!(
            find_texture(&dirs, "shared.rsb"),
            Some(roots[0].join("Shared.RSB"))
        );
        assert_eq!(find_texture(&dirs, "missing.rsb"), None);
    }

    #[test]
    fn later_view_expands_both_uv_sets_with_the_face_uv_indices() {
        let map = Map4 {
            textures: vec!["base.rsb".into(), "detail.rsb".into(), "darkmap.rsb".into()],
            objects: vec![Object4 {
                name: "quad".into(),
                vertices: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 2.]],
                parts: vec![Part4 {
                    texture: Some(0),
                    detail_texture: Some(1),
                    darkmap: Some(2),
                    faces: vec![[0, 1, 2], [0, 2, 3]],
                    texture_faces: vec![[2, 1, 0], [3, 0, 1]],
                    uvs: vec![[0., 0.], [1., 0.], [1., 1.], [0., 0.5]],
                    darkmap_uvs: vec![[0.25, 0.25], [0.5, 0.25], [0.5, 0.5], [0.25, 0.5]],
                    colours: vec![],
                    planes: vec![],
                }],
            }],
            instances: vec![],
        };
        let batches = draw_data(&map, DarkmapBlend::Two).unwrap();
        assert_eq!(batches.len(), 1);
        let batch = &batches[0];
        assert_eq!(batch.texture, Some(0));
        assert_eq!(batch.darkmap, Some(2));
        assert_eq!(batch.vertices.len(), 6);
        assert_eq!(batch.vertices[0].position, batch.vertices[3].position);
        assert_eq!(batch.vertices[5].position, [0., 2., -1.]);
        let uvs: Vec<_> = batch.vertices.iter().map(|vertex| vertex.uv).collect();
        assert_eq!(
            uvs,
            [[1., 1.], [1., 0.], [0., 0.], [0., 0.5], [0., 0.], [1., 0.]]
        );
        let darkmap_uvs: Vec<_> = batch
            .vertices
            .iter()
            .map(|vertex| vertex.darkmap_uv)
            .collect();
        assert_eq!(
            darkmap_uvs,
            [
                [0.5, 0.5],
                [0.5, 0.25],
                [0.25, 0.25],
                [0.25, 0.5],
                [0.25, 0.25],
                [0.5, 0.25]
            ]
        );
        assert_eq!(draw_data(&map, DarkmapBlend::Off).unwrap()[0].darkmap, None);
    }

    fn flat_batch(triangles: &[[[f32; 3]; 3]]) -> Batch {
        let vertices = triangles
            .iter()
            .flatten()
            .map(|&position| Vertex { position, uv: [0.0; 2], darkmap_uv: [0.0; 2] })
            .collect();
        Batch { texture: None, darkmap: None, detail: false, vertices }
    }

    #[test]
    fn later_view_starts_at_eye_height_above_the_ground_in_the_middle_looking_along_the_longer_side() {
        // Ground (y 2) over x -10..10, z -2..2 in camera space, and a roof (y 6) over the same ground
        let floor = |y| [[[-10., y, -2.], [10., y, -2.], [10., y, 2.]], [[-10., y, -2.], [10., y, 2.], [-10., y, 2.]]];
        let batch = flat_batch(&[floor(6.0), floor(2.0)].concat());
        let camera = start_view(&[batch]).unwrap();
        assert_eq!(camera.position, [0.0, 2.0 + START_EYE_METRES, 0.0]);
        // Looking along +x
        let forward = camera.get_forward();
        assert!((forward[0] - 1.0).abs() < 1e-5 && forward[1].abs() < 1e-5 && forward[2].abs() < 1e-5, "{forward:?}");
        // A level longer in z looks along +z; a level with no surface under its middle uses its lowest point
        let tall = flat_batch(&[[[0., 1., 0.], [1., 1., 0.], [0., 1., 20.]]]);
        let camera = start_view(&[tall]).unwrap();
        assert_eq!(camera.position[1], 1.0 + START_EYE_METRES);
        let forward = camera.get_forward();
        assert!((forward[2] - 1.0).abs() < 1e-5, "{forward:?}");
        assert!(start_view(&[]).is_err());
    }

    #[test]
    fn later_view_a_detail_texture_is_the_second_layer_of_a_part_with_no_darkmap() {
        let part = |darkmap, detail_texture| Part4 {
            texture: Some(0),
            detail_texture,
            darkmap,
            faces: vec![[0, 1, 2]],
            texture_faces: vec![[0, 1, 2]],
            uvs: vec![[0.; 2], [1.; 2], [2.; 2]],
            darkmap_uvs: vec![[5.; 2], [6.; 2], [7.; 2]],
            colours: vec![],
            planes: vec![],
        };
        let level = |part| Map4 {
            textures: vec!["a".into(), "b".into(), "c".into()],
            objects: vec![Object4 { name: "o".into(), vertices: vec![[0.; 3], [1., 0., 0.], [0., 1., 0.]], parts: vec![part] }],
            instances: vec![],
        };
        let batches = draw_data(&level(part(None, Some(1))), DarkmapBlend::Two).unwrap();
        assert_eq!((batches[0].darkmap, batches[0].detail), (Some(1), true));
        assert_eq!(batches[0].vertices[1].darkmap_uv, [6.; 2]);
        // darkmap off leaves the detail layer alone
        assert_eq!(draw_data(&level(part(None, Some(1))), DarkmapBlend::Off).unwrap()[0].darkmap, Some(1));
        // a darkmap wins; no second UV set means no second layer
        assert_eq!(draw_data(&level(part(Some(2), Some(1))), DarkmapBlend::One).unwrap()[0].darkmap, Some(2));
        let mut single = part(None, Some(1));
        single.darkmap_uvs.clear();
        assert_eq!(draw_data(&level(single), DarkmapBlend::One).unwrap()[0].darkmap, None);
    }

    #[test]
    fn later_view_places_objects_by_their_entries() {
        let at = |x| Instance4 { object: 0, rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]], position: [x, 0., 0.] };
        let map = Map4 {
            textures: vec!["a".into()],
            objects: vec![Object4 {
                name: "glass".into(),
                vertices: vec![[0.; 3], [1., 0., 0.], [0., 1., 0.]],
                parts: vec![Part4 {
                    texture: None,
                    detail_texture: None,
                    darkmap: None,
                    faces: vec![[0, 1, 2]],
                    texture_faces: vec![],
                    uvs: vec![],
                    darkmap_uvs: vec![],
                    colours: vec![],
                    planes: vec![],
                }],
            }],
            instances: vec![at(10.), at(20.)],
        };
        let batches = draw_data(&map, DarkmapBlend::One).unwrap();
        let xs: Vec<f32> = batches[0].vertices.iter().map(|v| v.position[0]).collect();
        assert_eq!(xs, [10., 11., 10., 20., 21., 20.]);
    }

    fn pad(f: impl FnOnce(&mut PadState)) -> PadMotion {
        let mut state = PadState::default();
        f(&mut state);
        pad_motion(&state, &MapperCfg::default())
    }

    #[test]
    fn later_view_pad_at_rest_asks_for_nothing() {
        assert_eq!(pad(|_| {}), PadMotion::default());
        // Inside the pad code's dead zone.
        let inside = MapperCfg::default().move_dead_zone * 0.9;
        assert_eq!(pad(|s| s.lx = inside), PadMotion::default());
    }

    #[test]
    fn later_view_pad_left_stick_moves_forward_back_and_sideways() {
        let up = pad(|s| s.ly = -1.0);
        assert!((up.forward - 1.0).abs() < 1e-5 && up.right == 0.0);
        let back = pad(|s| s.ly = 1.0);
        assert!((back.forward + 1.0).abs() < 1e-5);
        let right = pad(|s| s.lx = 1.0);
        assert!((right.right - 1.0).abs() < 1e-5 && right.forward == 0.0);
    }

    #[test]
    fn later_view_pad_buttons_go_up_down_faster_and_quit() {
        assert_eq!(pad(|s| s.buttons = Btn::RShoulder.bit()).up, 1.0);
        assert_eq!(pad(|s| s.buttons = Btn::LShoulder.bit()).up, -1.0);
        assert_eq!(pad(|s| s.buttons = Btn::LShoulder.bit() | Btn::RShoulder.bit()).up, 0.0);
        assert!(pad(|s| s.buttons = Btn::LStick.bit()).boost);
        assert!(pad(|s| s.lt = 1.0).boost);
        assert!(!pad(|s| s.lt = 0.1).boost);
        assert!(!pad(|s| s.buttons = Btn::East.bit()).quit);
        assert!(pad(|s| s.buttons = Btn::Back.bit()).quit);
        assert!(!pad(|s| s.buttons = Btn::South.bit()).quit);
    }

    #[test]
    fn later_view_pad_motion_moves_the_camera_along_its_view() {
        let mut camera = Camera { position: [0.0; 3], yaw: 0.0, pitch: 0.0 };
        let forward = camera.get_forward();
        let motion = PadMotion { forward: 1.0, up: 1.0, boost: true, ..PadMotion::default() };
        fly_with(&mut camera, &motion, 2.0, 0.5);
        let step = 2.0 * BOOST * 0.5;
        assert!((camera.position[0] - forward[0] * step).abs() < 1e-4);
        assert!((camera.position[2] - forward[2] * step).abs() < 1e-4);
        assert!((camera.position[1] - (forward[1] * step + step)).abs() < 1e-4);
    }

    fn env_with(far_plane: Option<f32>, fog: Option<Fog>) -> Env {
        Env { far_plane, fog, ..Env::default() }
    }

    #[test]
    fn later_view_sky_pictures_clamp_at_their_edges_and_are_not_repeated() {
        assert_eq!(SKY_WRAP, GL_CLAMP_TO_EDGE);
        assert_ne!(SKY_WRAP, GL_REPEAT);
    }

    fn dump_of<'a>(camera: &'a Camera) -> ViewDump<'a> {
        ViewDump {
            install: Path::new("/games/gr"),
            map: Path::new("/games/gr/maps/mp_castle.map"),
            camera,
            env: true,
            fog: true,
            sky: true,
            mission: None,
            foliage: false,
            detail_draws: 2,
            draws: 9,
            darkmap_blend: "1x",
            radial_fog: true,
            build: "abc123",
            args: "--later-game /games/gr --later-map maps/mp_castle.map",
        }
    }

    #[test]
    fn later_view_dump_text_holds_folder_map_camera_toggles_and_build() {
        let camera = Camera { position: [1.0, 2.0, -3.0], yaw: 270.0, pitch: -10.0 };
        let text = dump_text(&dump_of(&camera));
        assert!(text.contains("game folder: /games/gr\n"));
        assert!(text.contains("map: /games/gr/maps/mp_castle.map\n"));
        // The camera's z is the map's -y and its y is the map's z
        assert!(text.contains("camera (map space): 1.00, 3.00, 2.00\n"));
        assert!(text.contains("yaw 270.0, pitch -10.0\n"));
        assert!(text.contains("toggles: env=on fog=on sky=on objects=off foliage=off darkmap_blend=1x radial_fog=on\n"));
        assert!(text.contains("--view-fixed 1.00,3.00,2.00,270.0,-10.0\n"));
        assert!(text.contains("build: abc123\n"));
    }

    #[test]
    fn later_view_map_space_undoes_camera_space() {
        let p = [4.0, -7.5, 12.25];
        assert_eq!(map_space(camera_space(p)), p);
    }

    #[test]
    fn later_view_far_plane_is_the_env_far_plane_100_without_the_tag_and_1000_without_an_env() {
        assert_eq!(far_plane(Some(&env_with(Some(120.0), None))), 120.0);
        assert_eq!(far_plane(Some(&env_with(None, None))), 100.0);
        assert_eq!(far_plane(None), 1000.0);
    }

    #[test]
    fn later_view_horizontal_field_of_view_is_a_quarter_pi_halved() {
        // At aspect 1 the vertical and horizontal fields are the same 45 degrees
        assert!((vertical_fov(1.0) - 45.0).abs() < 1e-4);
        assert!(vertical_fov(16.0 / 9.0) < 45.0);
    }

    #[test]
    fn later_view_fog_colour_is_the_files_bytes_over_255() {
        let fog = Fog { near: 100.0, far: 120.0, colour: [255, 0, 51], layer_range: 90.0, layer_height: 15.0 };
        assert_eq!(fog_colour(Some(&fog)), [1.0, 0.0, 0.2]);
        assert_eq!(fog_colour(None), [0.0; 3]);
    }

    #[test]
    fn later_view_sky_pictures_are_named_in_the_model_as_bitmaps_and_stored_as_rsb() {
        assert_eq!(sky_picture("m01_tv_skybox_fr.bmp"), "m01_tv_skybox_fr.rsb");
        assert_eq!(sky_picture("M05_prison_skybox_UP.RSB"), "M05_prison_skybox_UP.RSB");
        assert_eq!(sky_picture("plain"), "plain.rsb");
    }
}
