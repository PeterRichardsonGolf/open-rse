//! Drawing the shell's draw lists (`rogue_reborn::shell::Draw`) with GL: the 640x480 grid scaled
//! by a whole multiple where it fits, centred, with bars round it, as the retail game pillarboxes
//! its shell; the game's bitmaps as textures (the colour key clear) and its fonts tinted. Any
//! caller with the game's art and tables can draw a list this way, with or without a shell.
//!
//! A list is first resolved to quads in framebuffer pixels (`quads`, which needs no GL), then
//! drawn: the tests check the very quads that are drawn.

use std::collections::HashMap;
use std::rc::Rc;

use rogue_reborn::rsb;
use rogue_reborn::shell::assets::Assets;
use rogue_reborn::shell::tables::Tables;
use rogue_reborn::shell::{Draw, GRID, Shell};
use rogue_reborn::ui::font::Font;

use crate::movie_player::Shown;
use crate::opengl::*;

/// Where the grid goes in a framebuffer: its scale and its top left
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub scale: f32,
    pub offset: [f32; 2],
}

impl Fit {
    /// The original's panel along the bottom of the screen in a mission, in its units: as wide
    /// as the grid, and this tall
    pub const PANEL_UNITS: [f32; 2] = rogue_reborn::strip::layout::PANEL_UNITS;

    /// The largest whole multiple of the grid that fits, or the largest fraction under 1
    pub fn of(framebuffer: [i32; 2]) -> Fit {
        let (w, h) = (framebuffer[0] as f32, framebuffer[1] as f32);
        let fit = (w / GRID[0]).min(h / GRID[1]);
        let scale = if fit >= 1.0 { fit.floor() } else { fit.max(1e-3) };
        Fit { scale, offset: [((w - GRID[0] * scale) / 2.0).floor(), ((h - GRID[1] * scale) / 2.0).floor()] }
    }

    /// The grid as the original's windows over a game come out on this display: the original
    /// draws them one pixel a unit in its own video mode (`mode`, its VIDEO RESOLUTION), and the
    /// screen shows that mode at its own size, so a unit is the display's size over the mode's
    /// (the smaller of the two ratios, as a screen keeps a mode's shape)
    pub fn for_mode(framebuffer: [i32; 2], mode: [u32; 2]) -> Fit {
        let (w, h) = (framebuffer[0] as f32, framebuffer[1] as f32);
        let scale = rogue_reborn::strip::layout::mode_unit(framebuffer, mode);
        Fit { scale, offset: [((w - GRID[0] * scale) / 2.0).floor(), ((h - GRID[1] * scale) / 2.0).floor()] }
    }

    /// The panel along the bottom in a mission: at the unit of `for_mode`, centred across the
    /// framebuffer and resting on its bottom edge; the panel's top left is grid point 0, 0
    pub fn panel(framebuffer: [i32; 2], mode: [u32; 2]) -> Fit {
        let scale = Fit::for_mode(framebuffer, mode).scale;
        let (w, h) = (framebuffer[0] as f32, framebuffer[1] as f32);
        Fit { scale, offset: [((w - Fit::PANEL_UNITS[0] * scale) / 2.0).floor(), (h - Fit::PANEL_UNITS[1] * scale).floor()] }
    }

    /// The same, but at the framebuffer's left edge: where the small map stands when the view takes
    /// the whole window
    pub fn panel_at_left(framebuffer: [i32; 2], mode: [u32; 2]) -> Fit {
        let fit = Fit::panel(framebuffer, mode);
        Fit { offset: [0.0, fit.offset[1]], ..fit }
    }

    /// The grid as the original puts a screen of its own size on a bigger display: a pixel a unit,
    /// centred (the loading screen is drawn so, not stretched); a display smaller than the grid
    /// shrinks it to fit
    pub fn unstretched(framebuffer: [i32; 2]) -> Fit {
        let (w, h) = (framebuffer[0] as f32, framebuffer[1] as f32);
        let scale = (w / GRID[0]).min(h / GRID[1]).min(1.0).max(1e-3);
        Fit { scale, offset: [((w - GRID[0] * scale) / 2.0).floor(), ((h - GRID[1] * scale) / 2.0).floor()] }
    }

    /// A fit at this scale that puts grid point `origin_grid` at framebuffer pixel `origin_px`
    #[allow(dead_code)]
    pub fn at(scale: f32, origin_px: [f32; 2], origin_grid: [f32; 2]) -> Fit {
        Fit { scale, offset: [origin_px[0] - origin_grid[0] * scale, origin_px[1] - origin_grid[1] * scale] }
    }

    /// The grid point under a window point (the window's units may differ from its pixels)
    pub fn grid_point(&self, cursor: [f64; 2], window: [i32; 2], framebuffer: [i32; 2]) -> [f32; 2] {
        let px = |i: usize| cursor[i] as f32 * framebuffer[i] as f32 / window[i].max(1) as f32;
        [(px(0) - self.offset[0]) / self.scale, (px(1) - self.offset[1]) / self.scale]
    }

    /// The framebuffer pixel of a grid point
    pub fn pixel(&self, p: [f32; 2]) -> [f32; 2] {
        [self.offset[0] + p[0] * self.scale, self.offset[1] + p[1] * self.scale]
    }

    /// A rectangle of the grid (x, y, w, h) in framebuffer pixels
    pub fn rect(&self, r: [f32; 4]) -> [f32; 4] {
        let [x, y] = self.pixel([r[0], r[1]]);
        [x, y, r[2] * self.scale, r[3] * self.scale]
    }
}

/// What a draw list comes to in framebuffer pixels (y down from the top left), in draw order
#[derive(Clone, Debug, PartialEq)]
pub enum Quad {
    /// A rectangle (x, y, w, h), flat or showing a part of a texture (left, top, right, bottom,
    /// 0 to 1 across it), in a colour whose alpha is the draw's times the opacity then
    Rect { tex: Option<Tex>, rect: [f32; 4], uv: [f32; 4], colour: [f32; 4] },
    /// A line from a to b, this wide, its ends square (half its width past each end)
    Line { a: [f32; 2], b: [f32; 2], width: f32, colour: [f32; 4] },
    /// GL's scissor from here on: x, y from the framebuffer's bottom edge, w, h; None: off
    Scissor(Option<[i32; 4]>),
    /// Textured triangles (`Draw::Tris`), each corner in framebuffer pixels and its u, v
    Tris { texture: String, tris: Vec<[[f32; 4]; 3]>, alpha: f32 },
    /// The PLAN map's 3D view (`Draw::Level3d`) in this GL viewport (x, y from the bottom edge, w, h)
    Level3d { viewport: [i32; 4], matrix: [f32; 16], rooms: Vec<String>, objects: Vec<rogue_reborn::shell::plan_map::PlanObject> },
    /// The game's copied frame (`Draw::Game`) in this rectangle
    Game { rect: [f32; 4] },
}

/// A texture a quad shows: a bitmap's or a font's, by name
#[derive(Clone, Debug, PartialEq)]
pub enum Tex {
    Bitmap(String),
    Font(String),
}

/// What a draw list's art is: a bitmap's size (all its frames), a font
pub trait Art {
    fn bitmap_size(&mut self, name: &str) -> Option<[u32; 2]>;
    fn font(&mut self, name: &str) -> Option<Rc<Font>>;
}

/// The game's art and tables (found through the mod-aware data path), which a draw list is
/// drawn with: a shell's own, or any caller's
#[derive(Clone, Copy)]
pub struct ArtSource<'a> {
    pub assets: &'a Assets,
    #[allow(dead_code)]
    pub tables: &'a Tables,
}

impl<'a> ArtSource<'a> {
    /// A shell's own art and tables
    pub fn of(shell: &'a Shell) -> ArtSource<'a> {
        ArtSource { assets: &shell.assets, tables: &shell.tables }
    }
}

impl Art for ArtSource<'_> {
    fn bitmap_size(&mut self, name: &str) -> Option<[u32; 2]> {
        self.assets.bitmap_size(name).map(|(w, h)| [w, h])
    }

    fn font(&mut self, name: &str) -> Option<Rc<Font>> {
        self.assets.font(name).filter(|f| !f.is_dots())
    }
}

/// The units a midpoint circle of this radius (to the nearest whole unit) lights, as offsets
/// from its centre, each once, top row first
pub fn circle_points(radius: f32) -> Vec<[i32; 2]> {
    let r = radius.round().max(0.0) as i32;
    let (mut x, mut y, mut err) = (r, 0, 1 - r);
    let mut points = Vec::new();
    while x >= y {
        for (a, b) in [(x, y), (y, x), (-y, x), (-x, y), (-x, -y), (-y, -x), (y, -x), (x, -y)] {
            points.push([a, b]);
        }
        y += 1;
        if err < 0 {
            err += 2 * y + 1;
        } else {
            x -= 1;
            err += 2 * (y - x) + 1;
        }
    }
    points.sort_by_key(|p| (p[1], p[0]));
    points.dedup();
    points
}

/// The fragment shader that brings a drawn picture down (or up) to the screen: each screen pixel is
/// the mean of what of the picture it covers, taken at four by four points. A pixel that covers one
/// of the picture's alone keeps its colour, so whole multiples stay sharp, and between them no line
/// or stroke drops out.
const AVERAGE: &str = "#version 120
uniform sampler2D picture;
uniform vec2 pixel;
void main() {
    vec3 sum = vec3(0.0);
    for (int j = 0; j < 4; j++) {
        for (int i = 0; i < 4; i++) {
            vec2 at = (vec2(float(i), float(j)) + 0.5) / 4.0 - 0.5;
            sum += texture2D(picture, gl_TexCoord[0].st + at * pixel).rgb;
        }
    }
    gl_FragColor = vec4(sum / 16.0, gl_Color.a);
}
";

/// The program of `AVERAGE`; None where the driver has no shaders or will not take it
pub fn average_program() -> Option<u32> {
    if !gl::CreateShader::is_loaded() {
        return None;
    }
    unsafe {
        let shader = gl::CreateShader(gl::FRAGMENT_SHADER);
        let (source, length) = (AVERAGE.as_ptr().cast::<gl::types::GLchar>(), AVERAGE.len() as i32);
        gl::ShaderSource(shader, 1, &source, &length);
        gl::CompileShader(shader);
        let program = gl::CreateProgram();
        gl::AttachShader(program, shader);
        gl::LinkProgram(program);
        gl::DeleteShader(shader);
        let mut linked = 0;
        gl::GetProgramiv(program, gl::LINK_STATUS, &mut linked);
        if linked == 0 {
            eprintln!("strip: no averaging shader, the picture is smoothed");
            gl::DeleteProgram(program);
            return None;
        }
        Some(program)
    }
}

/// Parts of a picture onto the screen: each a rectangle of framebuffer pixels (x, y, w, h; y
/// down) and the part of the texture it shows, all this solid, through `program` where there is one
pub fn draw_picture(tex: u32, program: Option<u32>, parts: &[([f32; 4], [f32; 4])], solid: f32, framebuffer: [i32; 2]) {
    unsafe {
        glViewport(0, 0, framebuffer[0], framebuffer[1]);
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        ortho_2d(0.0, framebuffer[0].max(1) as f32, framebuffer[1].max(1) as f32, 0.0);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        glDisable(GL_DEPTH_TEST);
        glDisable(GL_CULL_FACE);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
    }
    // The picture is on the first texture unit, which the program reads
    let pixel = program.map(|program| unsafe {
        gl::UseProgram(program);
        gl::GetUniformLocation(program, c"pixel".as_ptr())
    });
    for (rect, uv) in parts {
        if let Some(pixel) = pixel {
            // How much of the texture one screen pixel covers
            unsafe { gl::Uniform2f(pixel, (uv[2] - uv[0]) / rect[2].max(1.0), (uv[3] - uv[1]) / rect[3].max(1.0)) };
        }
        quad(Some(tex), *rect, *uv, [1.0, 1.0, 1.0, solid]);
    }
    if pixel.is_some() {
        unsafe { gl::UseProgram(0) };
    }
}

/// A rectangle of the grid as GL's scissor: in framebuffer pixels, from the bottom edge up
pub fn scissor(fit: Fit, framebuffer: [i32; 2], r: [f32; 4]) -> [i32; 4] {
    let [x, y, w, h] = fit.rect(r);
    let (left, top, right, bottom) = (x.round(), y.round(), (x + w).round(), (y + h).round());
    [left as i32, (framebuffer[1] as f32 - bottom) as i32, (right - left).max(0.0) as i32, (bottom - top).max(0.0) as i32]
}

/// Quads kept inside a frame's scissor (GL's pixels), when there is one: it is set first, a clip
/// is cut to it, and a clip's end goes back to it
pub fn within(list: Vec<Quad>, frame: Option<[i32; 4]>) -> Vec<Quad> {
    let Some(frame) = frame else { return list };
    let cut = |[x, y, w, h]: [i32; 4]| {
        let (left, bottom) = (x.max(frame[0]), y.max(frame[1]));
        let (right, top) = ((x + w).min(frame[0] + frame[2]), (y + h).min(frame[1] + frame[3]));
        [left, bottom, (right - left).max(0), (top - bottom).max(0)]
    };
    std::iter::once(Quad::Scissor(Some(frame))).chain(list.into_iter().map(|q| match q {
        Quad::Scissor(r) => Quad::Scissor(Some(r.map_or(frame, cut))),
        q => q,
    })).collect()
}

/// A draw list in framebuffer pixels, with the art's sizes and fonts: what is drawn, in order
pub fn quads(draws: &[Draw], fit: Fit, framebuffer: [i32; 2], art: &mut dyn Art) -> Vec<Quad> {
    let mut out = Vec::new();
    let mut opacity = 1.0f32;
    let flat = |r: [f32; 4], colour: [f32; 4]| Quad::Rect { tex: None, rect: fit.rect(r), uv: [0.0; 4], colour };
    for d in draws {
        match d {
            Draw::Bitmap { name, frame, frames, x, y, src, size, alpha } => {
                let Some([tw, th]) = art.bitmap_size(name).filter(|[w, h]| *w > 0 && *h > 0) else { continue };
                let (tw, th) = (tw as f32, th as f32);
                let fh = th / (*frames).max(1) as f32;
                let [sx, sy, sw, sh] = src.unwrap_or([0.0, 0.0, tw, fh]);
                let top = *frame as f32 * fh + sy;
                let [dw, dh] = size.unwrap_or([sw, sh]);
                let uv = [sx / tw, top / th, (sx + sw) / tw, (top + sh) / th];
                out.push(Quad::Rect { tex: Some(Tex::Bitmap(name.clone())), rect: fit.rect([*x, *y, dw, dh]), uv, colour: [1.0, 1.0, 1.0, alpha * opacity] });
            }
            Draw::Text { .. } | Draw::Named { .. } => {
                let (font, gap, text, x, y, unit, colour) = match d {
                    Draw::Text { font, gap, text, x, y, colour } => (font, *gap, text, *x, *y, 1.0, colour),
                    Draw::Named { font, text, x, y, unit, colour } => (font, None, text, *x, *y, *unit, colour),
                    _ => continue,
                };
                let Some(f) = art.font(font) else { continue };
                let c = with_alpha(rgb(*colour), opacity);
                let [cw, ch] = [f.cell[0] as f32, f.cell[1] as f32];
                let total = (f.coverage.len() / f.cell[0].max(1)) as f32;
                let mut pen = x;
                for (cell, left, width, _) in f.layout(text) {
                    if width > 0 && cell > 0 {
                        let uv = [left as f32 / cw, cell as f32 * ch / total, (left + width) as f32 / cw, (cell as f32 + 1.0) * ch / total];
                        out.push(Quad::Rect { tex: Some(Tex::Font(font.clone())), rect: fit.rect([pen, y, width as f32 * unit, ch * unit]), uv, colour: c });
                    }
                    // Each glyph is as wide as its ink (a space as its cell's line), then the gap
                    pen += (width as f32 + gap.unwrap_or(f.kerning) as f32) * unit;
                }
            }
            Draw::Fill { rect, colour } => out.push(flat(*rect, with_alpha(rgb(*colour), opacity))),
            Draw::Shade { rect, alpha } => out.push(flat(*rect, [0.0, 0.0, 0.0, alpha * opacity])),
            Draw::Outline { rect, colour } => {
                let [x, y, w, h] = *rect;
                for r in [[x, y, w, 1.0], [x, y + h - 1.0, w, 1.0], [x, y, 1.0, h], [x + w - 1.0, y, 1.0, h]] {
                    out.push(flat(r, with_alpha(rgb(*colour), opacity)));
                }
            }
            // Through the middles of the units at its ends
            Draw::Line { a, b, colour } => out.push(Quad::Line {
                a: fit.pixel([a[0] + 0.5, a[1] + 0.5]),
                b: fit.pixel([b[0] + 0.5, b[1] + 0.5]),
                width: fit.scale,
                colour: with_alpha(rgb(*colour), opacity),
            }),
            Draw::Tris { texture, tris } => out.push(Quad::Tris {
                texture: texture.clone(),
                tris: tris.iter().map(|t| t.map(|[x, y, u, v]| {
                    let [px, py] = fit.pixel([x, y]);
                    [px, py, u, v]
                })).collect(),
                alpha: opacity,
            }),
            Draw::Circle { centre, radius, colour } => {
                for [dx, dy] in circle_points(*radius) {
                    out.push(flat([centre[0] + dx as f32, centre[1] + dy as f32, 1.0, 1.0], with_alpha(rgb(*colour), opacity)));
                }
            }
            Draw::Clip(r) => out.push(Quad::Scissor(r.map(|r| scissor(fit, framebuffer, r)))),
            Draw::Level3d { rect, matrix, rooms, objects } => out.push(Quad::Level3d { viewport: scissor(fit, framebuffer, *rect), matrix: *matrix, rooms: rooms.clone(), objects: objects.clone() }),
            Draw::Opacity(a) => opacity = a.clamp(0.0, 1.0),
            Draw::Game { rect } => out.push(Quad::Game { rect: fit.rect(*rect) }),
        }
    }
    out
}

struct Texture {
    id: u32,
    size: [u32; 2],
}

/// Precomputed lighting and draw tables for the PLAN map's 3D level, built once per level and gamma
struct ShellLevel {
    map: std::sync::Arc<dyn rogue_reborn::level::Level>,
    map_num: String,
    gamma_bits: u32,
    baked: rogue_reborn::lighting::Baked,
    sprite_blends: Vec<Option<bool>>,
    coplanar_layers: Vec<rogue_reborn::coplanar::Layers>,
    doors: Vec<rogue_reborn::door::Door>,
    door_leaf: Vec<bool>,
    see_through_doors: Vec<bool>,
    panes: Vec<rogue_reborn::glass::Pane>,
    pane_objects: Vec<bool>,
}

/// The 3D world gamma currently configured on the shell (`use_action_gamma` off gives identity 1.0)
fn level_gamma(shell: &Shell) -> f32 {
    let on = !matches!(shell.cvars.get("use_action_gamma"), Some(rogue_reborn::shell::Cvar::Bool(false)));
    let set = match shell.cvars.get("gamma") {
        Some(rogue_reborn::shell::Cvar::Float { value, .. }) => *value,
        _ => rogue_reborn::lighting::DEFAULT_GAMMA,
    };
    rogue_reborn::lighting::gamma_in_force(None, on, set)
}

pub struct ShellGl {
    /// The PLAN map's level and its precomputed lighting/draw tables, for its 3D view
    level: Option<Rc<ShellLevel>>,
    /// The level's textures, by file name
    level_textures: HashMap<String, Option<u32>>,
    bitmaps: HashMap<String, Option<Texture>>,
    fonts: FontTextures<u32>,
    key: [u8; 3],
    /// The movie's picture on the card, and which one it is
    movie: Option<(u32, (u32, u64))>,
    /// The game's frame as it was before the menus (`copy_game`), and its size
    game: Option<(u32, [i32; 2])>,
}

/// The shell's fonts as textures, each kept with the very font it was made from. The shell lays
/// its text out with the font `Assets::font` gives, which is read again when the game's files
/// change (a new language swaps the font file), so a texture is made again whenever that font is
/// a new one: the text is drawn with the font it was measured with.
struct FontTextures<T> {
    entries: HashMap<String, (Rc<Font>, Option<T>)>,
}

impl<T> Default for FontTextures<T> {
    fn default() -> Self {
        FontTextures { entries: HashMap::new() }
    }
}

impl<T: Copy> FontTextures<T> {
    /// The texture for `font` (the shell's font of that name now, None when it has none), made
    /// with `upload` when it is new; a texture made from an older font is given to `free`
    fn get(&mut self, name: &str, font: Option<Rc<Font>>, upload: impl FnOnce(&Font) -> Option<T>, mut free: impl FnMut(T)) -> Option<(T, Rc<Font>)> {
        let current = self.entries.get(name).is_some_and(|(f, _)| font.as_ref().is_some_and(|n| Rc::ptr_eq(f, n)));
        if !current {
            if let Some((_, Some(old))) = self.entries.remove(name) {
                free(old);
            }
            let font = font?;
            let tex = upload(&font);
            self.entries.insert(name.to_string(), (font, tex));
        }
        let (f, tex) = self.entries.get(name)?;
        Some(((*tex)?, f.clone()))
    }
}

fn upload(w: u32, h: u32, rgba: &[u8]) -> Option<u32> {
    let id = upload_rgba_to_gl(w, h, rgba)?;
    unsafe {
        // The grid is drawn at a whole multiple: each pixel a square, as the original's
        glBindTexture(GL_TEXTURE_2D, id);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST as i32);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST as i32);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as i32);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as i32);
    }
    Some(id)
}

impl ShellGl {
    /// The movie's picture at its place (`Shell::movie_rect`), the rest of the display black
    pub fn draw_movie(&mut self, shell: &Shell, frame: Option<Shown>, framebuffer: [i32; 2]) {
        unsafe {
            glViewport(0, 0, framebuffer[0], framebuffer[1]);
            glDisable(GL_SCISSOR_TEST);
            glClearColor(0.0, 0.0, 0.0, 1.0);
            glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
        }
        let Some(frame) = frame else { return };
        if self.movie.is_none_or(|(_, key)| key != frame.key) {
            self.drop_movie();
            let (w, h) = frame.size;
            self.movie = upload_rgba_to_gl(w as u32, h as u32, frame.rgba).map(|id| (id, frame.key));
        }
        let Some((id, _)) = self.movie else { return };
        unsafe {
            glDisable(GL_FOG);
            glDisable(GL_ALPHA_TEST);
            glDisable(GL_BLEND);
            glDisable(GL_DEPTH_TEST);
            glDisable(GL_CULL_FACE);
            glPolygonMode(GL_FRONT_AND_BACK, GL_FILL);
            glMatrixMode(GL_PROJECTION);
            glLoadIdentity();
            ortho_2d(0.0, framebuffer[0].max(1) as f32, framebuffer[1].max(1) as f32, 0.0);
            glMatrixMode(GL_MODELVIEW);
            glLoadIdentity();
        }
        quad(Some(id), shell.movie_rect(frame.size, framebuffer), [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
        unsafe {
            glDisable(GL_TEXTURE_2D);
        }
    }

    fn drop_movie(&mut self) {
        if let Some((id, _)) = self.movie.take() {
            unsafe { glDeleteTextures(1, &id) };
        }
    }

    /// Frees every texture this made: call before dropping it
    pub fn release(&mut self) {
        self.drop_movie();
        if let Some((id, _)) = self.game.take() {
            unsafe { glDeleteTextures(1, &id) };
        }
        self.clear_level_textures();
        for t in self.bitmaps.drain().filter_map(|(_, t)| t) {
            unsafe { glDeleteTextures(1, &t.id) };
        }
        for (_, (_, id)) in self.fonts.entries.drain() {
            if let Some(id) = id {
                unsafe { glDeleteTextures(1, &id) };
            }
        }
    }

    /// Copies the frame drawn so far, for `Draw::Game`: a copy of it, not a second drawing
    pub fn copy_game(&mut self, framebuffer: [i32; 2]) {
        let [w, h] = framebuffer.map(|v| v.max(1));
        let id = match self.game {
            Some((id, _)) => id,
            None => {
                let mut id = 0;
                unsafe {
                    glGenTextures(1, &mut id);
                    glBindTexture(GL_TEXTURE_2D, id);
                    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR as i32);
                    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR as i32);
                }
                id
            }
        };
        unsafe {
            glBindTexture(GL_TEXTURE_2D, id);
            glCopyTexImage2D(GL_TEXTURE_2D, 0, GL_RGB, 0, 0, w, h, 0);
        }
        self.game = Some((id, [w, h]));
    }

    fn clear_level_textures(&mut self) {
        for id in self.level_textures.drain().filter_map(|(_, id)| id) {
            unsafe { glDeleteTextures(1, &id) };
        }
    }

    pub fn new(shell: &Shell) -> ShellGl {
        ShellGl::for_art(&shell.tables)
    }

    /// A renderer for the art these tables go with (their colour key makes the bitmaps' clear
    /// pixels), shell or none
    pub fn for_art(tables: &Tables) -> ShellGl {
        ShellGl { game: None, movie: None, level: None, level_textures: HashMap::new(), bitmaps: HashMap::new(), fonts: FontTextures::default(), key: tables.transparent() }
    }

    fn bitmap(&mut self, assets: &Assets, name: &str) -> Option<u32> {
        if !self.bitmaps.contains_key(name) {
            let tex = assets.bitmap_path(name).and_then(|p| match rsb::read(&p) {
                Ok(r) => upload(r.width, r.height, &r.to_rgba8_keyed_solid(self.key)).map(|id| Texture { id, size: [r.width, r.height] }),
                Err(e) => {
                    eprintln!("shell: {}: {e:#}", p.display());
                    None
                }
            });
            if tex.is_none() {
                eprintln!("shell: no bitmap {name}");
            }
            self.bitmaps.insert(name.to_string(), tex);
        }
        self.bitmaps.get(name).and_then(Option::as_ref).filter(|t| t.size[0] > 0 && t.size[1] > 0).map(|t| t.id)
    }

    /// A texture of the game's texture folder, by name, keyed as the bitmaps are
    fn texture(&mut self, assets: &Assets, name: &str) -> Option<u32> {
        let key = format!("texture/{name}");
        if !self.bitmaps.contains_key(&key) {
            let tex = assets.dp.find_in(&["texture"], name, "rsb").and_then(|p| match rsb::read(&p) {
                Ok(r) => upload(r.width, r.height, &r.to_rgba8_keyed_solid(self.key)).map(|id| {
                    unsafe {
                        // Model textures wrap across the image (e.g. icon UVs in [-1, 0])
                        glBindTexture(GL_TEXTURE_2D, id);
                        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_REPEAT as i32);
                        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_REPEAT as i32);
                    }
                    Texture { id, size: [r.width, r.height] }
                }),
                Err(e) => {
                    eprintln!("shell: {}: {e:#}", p.display());
                    None
                }
            });
            if tex.is_none() {
                eprintln!("shell: no texture {name}");
            }
            self.bitmaps.insert(key.clone(), tex);
        }
        self.bitmaps.get(&key).and_then(Option::as_ref).map(|t| t.id)
    }

    fn font(&mut self, assets: &Assets, name: &str) -> Option<u32> {
        let font = assets.font(name).filter(|f| !f.is_dots());
        self.fonts.get(name, font, |f| {
            let rgba: Vec<u8> = f.coverage.iter().flat_map(|&c| [255, 255, 255, c]).collect();
            let rows = f.coverage.len() / f.cell[0];
            upload(f.cell[0] as u32, rows as u32, &rgba)
        }, |id| unsafe { glDeleteTextures(1, &id) }).map(|(id, _)| id)
    }

    /// The frame: bars, then the grid's draws
    pub fn draw(&mut self, shell: &Shell, draws: &[Draw], framebuffer: [i32; 2]) {
        self.take_level(shell);
        self.draw_in(ArtSource::of(shell), draws, framebuffer, Fit::of(framebuffer), true);
    }

    /// Over the game's frame (the quick menu) with the grid placed by `fit`: nothing cleared, and
    /// the draws may reach past the grid to the whole display (its backdrop)
    pub fn draw_over(&mut self, shell: &Shell, draws: &[Draw], framebuffer: [i32; 2], fit: Fit) {
        self.take_level(shell);
        self.draw_in(ArtSource::of(shell), draws, framebuffer, fit, false);
    }

    /// A whole frame with any caller's art and tables: cleared to black, the grid centred in `fit`,
    /// nothing drawn outside it
    pub fn draw_screen(&mut self, art: ArtSource, draws: &[Draw], framebuffer: [i32; 2], fit: Fit) {
        self.draw_in(art, draws, framebuffer, fit, true);
    }

    /// Over the game's frame, as `draw_over`, with any caller's art and tables
    pub fn draw_art(&mut self, art: ArtSource, draws: &[Draw], framebuffer: [i32; 2], fit: Fit) {
        self.draw_in(art, draws, framebuffer, fit, false);
    }

    /// Keeps the PLAN map's level, baking its lighting and draw tables once per level and gamma
    fn take_level(&mut self, shell: &Shell) {
        let gamma = level_gamma(shell);
        let gamma_bits = gamma.to_bits();
        let now = shell.plan_map.as_ref().and_then(|m| m.level.clone().map(|l| (l, m.map_num.clone())));
        let same = match (&self.level, &now) {
            (Some(a), Some((b, _))) => std::ptr::addr_eq(std::sync::Arc::as_ptr(&a.map), std::sync::Arc::as_ptr(b)) && a.gamma_bits == gamma_bits,
            (None, None) => true,
            _ => false,
        };
        if !same {
            let new_map = match (&self.level, &now) {
                (Some(a), Some((b, _))) => !std::ptr::addr_eq(std::sync::Arc::as_ptr(&a.map), std::sync::Arc::as_ptr(b)),
                _ => true,
            };
            if new_map {
                self.clear_level_textures();
            }
            self.level = now.map(|(map, map_num)| {
                let file = map.source().map.with_extension("dmp");
                let dmp = rogue_reborn::gamedata::resolve(&file)
                    .or_else(|| rogue_reborn::util::find_named(file.parent()?, file.file_name()?.to_str()?))
                    .and_then(|p| rogue_reborn::dmp::read(&p).inspect_err(|e| eprintln!("shell: {}: {e:#}", p.display())).ok())
                    .unwrap_or_else(rogue_reborn::dmp::Dmp::none);
                let baked = rogue_reborn::lighting::Lighting::new(dmp, rogue_reborn::lighting::gamma_table(gamma)).bake(map.as_ref());
                let sprite_blends = map.drawn().materials.materials.iter().map(|m| crate::render::level::sprite_blend(m, &map_num)).collect();
                let coplanar_layers = map.drawn().objects.iter().map(rogue_reborn::coplanar::layers).collect();
                let doors = rogue_reborn::door::doors(&*map);
                let door_leaf = (0..map.drawn().objects.len()).map(|i| doors.iter().any(|d| d.model_index == i)).collect();
                let see_through_doors = doors.iter().map(|d| {
                    map.drawn().objects[d.model_index].object_datas.iter()
                        .any(|od| map.drawn().materials.materials.get(od.material as usize).is_some_and(|m| crate::textures::alpha_blended(&m.filename)))
                }).collect();
                let panes = rogue_reborn::glass::panes(&*map);
                let pane_objects = (0..map.drawn().objects.len()).map(|i| panes.iter().any(|g| g.object == i)).collect();
                Rc::new(ShellLevel { map, map_num, gamma_bits, baked, sprite_blends, coplanar_layers, doors, door_leaf, see_through_doors, panes, pane_objects })
            });
        }
    }

    /// The 3D view: each named room's geometry, sub-objects, closed doors and panes, baked-lit and
    /// textured with two-pass soft sprites and coplanar layering, through `matrix` in `viewport`
    fn draw_level(&mut self, viewport: [i32; 4], matrix: &[f32; 16], rooms: &[String], objects: &[rogue_reborn::shell::plan_map::PlanObject]) {
        let Some(sl) = self.level.clone() else { return };
        let level = &sl.map;
        let room_nums: Vec<u32> = rooms.iter().filter_map(|r| r.parse::<u32>().ok()).collect();
        let object_shown = |o: &rogue_reborn::map::Object| {
            rooms.iter().any(|r| r.eq_ignore_ascii_case(&o.name))
                || rogue_reborn::map::object_room(&o.name).is_some_and(|n| room_nums.contains(&n))
        };
        let shown_doors: Vec<usize> = sl.doors.iter().enumerate()
            .filter(|(_, d)| d.rooms.iter().any(|r| room_nums.contains(r)) || rogue_reborn::map::object_room(&d.name).is_some_and(|n| room_nums.contains(&n)))
            .map(|(i, _)| i)
            .collect();
        let items: Vec<(usize, Option<usize>)> = level.drawn().objects.iter().enumerate()
            .filter(|(i, o)| !sl.pane_objects[*i] && !sl.door_leaf[*i] && object_shown(o))
            .map(|(i, _)| (i, None))
            .chain(shown_doors.iter().filter(|&&d| !sl.see_through_doors[d]).map(|&d| (sl.doors[d].model_index, Some(d))))
            .collect();
        unsafe {
            glViewport(viewport[0], viewport[1], viewport[2], viewport[3]);
            glMatrixMode(GL_PROJECTION);
            glLoadIdentity();
            glMultMatrixf(matrix.as_ptr());
            glMatrixMode(GL_MODELVIEW);
            glLoadIdentity();
            glClear(GL_DEPTH_BUFFER_BIT);
            glEnable(GL_DEPTH_TEST);
            glDepthFunc(GL_LEQUAL);
            glEnable(GL_TEXTURE_2D);
            // Opaque and cut-out faces first, then soft sprites blended over them
            for pass in 0..2 {
                for &(object_index, door) in &items {
                    let object = &level.drawn().objects[object_index];
                    if let Some(d) = door {
                        glPushMatrix();
                        glMultMatrixf(sl.doors[d].matrix(0.0).as_ptr());
                    }
                    let layers = &sl.coplanar_layers[object_index];
                    for (od_index, od) in object.object_datas.iter().enumerate() {
                        let mat_index = od.material as usize;
                        let blend = sl.sprite_blends.get(mat_index).copied().flatten();
                        if blend.is_some() != (pass == 1) {
                            continue;
                        }
                        let Some(tex) = crate::textures::ensure_texture(&level.drawn().materials, mat_index, &sl.map_num, &mut self.level_textures) else { continue };
                        let count = od.faces.face_indices.len().min(od.faces.texture_indices.len());
                        if count == 0 {
                            continue;
                        }
                        match blend {
                            Some(_) => {
                                glEnable(GL_ALPHA_TEST);
                                glAlphaFunc(GL_GREATER, crate::render::world::BLEND_ALPHA);
                                glEnable(GL_BLEND);
                                glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
                                glDepthMask(0);
                            }
                            None => {
                                glDepthMask(1);
                                glDisable(GL_BLEND);
                                glEnable(GL_ALPHA_TEST);
                                glAlphaFunc(GL_GREATER, 0.5);
                            }
                        }
                        // Only faces turned to the eye (wound as the game's world view draws them),
                        // so room ceilings are culled from above
                        if level.drawn().materials.materials.get(mat_index).is_some_and(|m| m.two_sided) {
                            glDisable(GL_CULL_FACE);
                        } else {
                            glEnable(GL_CULL_FACE);
                            glCullFace(GL_BACK);
                            glFrontFace(GL_CW);
                        }
                        glBindTexture(GL_TEXTURE_2D, tex);
                        let shades = crate::render::level::face_shades(Some(&sl.baked), true, door, object_index, od_index);
                        if shades.is_none() {
                            glColor3f(1.0, 1.0, 1.0);
                        }
                        for layer in 0..=layers.max {
                            if !layers.per_face[od_index][..count].contains(&layer) {
                                continue;
                            }
                            let offset = f32::from(layer) + if blend.is_some() { 2.0 } else { 0.0 };
                            if offset > 0.0 {
                                glEnable(GL_POLYGON_OFFSET_FILL);
                                glPolygonOffset(-offset, -offset);
                            } else {
                                glDisable(GL_POLYGON_OFFSET_FILL);
                            }
                            glBegin(GL_TRIANGLES);
                            for i in 0..count {
                                if layers.per_face[od_index][i] != layer {
                                    continue;
                                }
                                let (i0, i1, i2) = od.faces.face_indices[i];
                                let (t0, t1, t2) = od.faces.texture_indices[i];
                                let corners = [(i0, t0), (i1, t1), (i2, t2)].map(|(vi, ti)| object.vertices.get(vi as usize).zip(od.texture_vertices.uv_coords.get(ti as usize)));
                                if corners.iter().any(Option::is_none) {
                                    continue;
                                }
                                let c = shades.and_then(|s| s.get(i));
                                for (k, (p, uv)) in corners.into_iter().flatten().enumerate() {
                                    if let Some(c) = c {
                                        glColor3f(c[k][0], c[k][1], c[k][2]);
                                    }
                                    glTexCoord2f(uv.u, uv.v);
                                    glVertex3f(p.x, p.y, p.z);
                                }
                            }
                            glEnd();
                        }
                        glDisable(GL_POLYGON_OFFSET_FILL);
                    }
                    if door.is_some() {
                        glPopMatrix();
                    }
                }
            }
            // Glass panes belonging to shown rooms
            glDisable(GL_CULL_FACE);
            glDisable(GL_ALPHA_TEST);
            glDepthMask(0);
            for pane in sl.panes.iter().filter(|p| rogue_reborn::map::object_room(&p.name).is_some_and(|n| room_nums.contains(&n))) {
                // Every pane is listed where it stands, a door's with the door shut, as the doors are drawn here
                crate::render::draw::draw_glass(&level.drawn().materials, pane.material, &sl.map_num, &mut self.level_textures, true, pane.opacity, pane.tris.iter().map(|t| (t.p, t.uv)));
            }
            // See-through door leaves (e.g. alpha-blended paper doors): solid frame first, then blended
            let see_through: Vec<usize> = shown_doors.into_iter().filter(|&d| sl.see_through_doors[d]).collect();
            if !see_through.is_empty() {
                glEnable(GL_TEXTURE_2D);
                glEnable(GL_ALPHA_TEST);
                for solid in [true, false] {
                    if solid {
                        glDisable(GL_BLEND);
                        glDepthMask(1);
                        glAlphaFunc(GL_GREATER, crate::render::world::SOLID_ALPHA);
                    } else {
                        glEnable(GL_BLEND);
                        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
                        glDepthMask(0);
                        glAlphaFunc(GL_LEQUAL, crate::render::world::SOLID_ALPHA);
                    }
                    for &d in &see_through {
                        let object = &level.drawn().objects[sl.doors[d].model_index];
                        glPushMatrix();
                        glMultMatrixf(sl.doors[d].matrix(0.0).as_ptr());
                        for (od_index, od) in object.object_datas.iter().enumerate() {
                            let mat_index = od.material as usize;
                            let Some(tex) = crate::textures::ensure_texture(&level.drawn().materials, mat_index, &sl.map_num, &mut self.level_textures) else { continue };
                            glBindTexture(GL_TEXTURE_2D, tex);
                            if level.drawn().materials.materials.get(mat_index).is_some_and(|m| m.two_sided) {
                                glDisable(GL_CULL_FACE);
                            } else {
                                glEnable(GL_CULL_FACE);
                                glCullFace(GL_BACK);
                                glFrontFace(GL_CW);
                            }
                            let shades = sl.baked.doors.get(d).and_then(|b| b.get(od_index));
                            if shades.is_none() {
                                glColor3f(1.0, 1.0, 1.0);
                            }
                            let count = od.faces.face_indices.len().min(od.faces.texture_indices.len());
                            glBegin(GL_TRIANGLES);
                            for i in 0..count {
                                let (i0, i1, i2) = od.faces.face_indices[i];
                                let (t0, t1, t2) = od.faces.texture_indices[i];
                                let corners = [(i0, t0), (i1, t1), (i2, t2)].map(|(vi, ti)| object.vertices.get(vi as usize).zip(od.texture_vertices.uv_coords.get(ti as usize)));
                                if corners.iter().any(Option::is_none) {
                                    continue;
                                }
                                let c = shades.and_then(|s| s.get(i));
                                for (k, (p, uv)) in corners.into_iter().flatten().enumerate() {
                                    if let Some(c) = c {
                                        glColor3f(c[k][0], c[k][1], c[k][2]);
                                    }
                                    glTexCoord2f(uv.u, uv.v);
                                    glVertex3f(p.x, p.y, p.z);
                                }
                            }
                            glEnd();
                        }
                        glPopMatrix();
                    }
                }
            }
            glDisable(GL_POLYGON_OFFSET_FILL);
            glDisable(GL_CULL_FACE);
            glFrontFace(GL_CCW);
            // The selected waypoint's mission object, among the rooms
            glDisable(GL_BLEND);
            glDepthMask(1);
            for o in objects {
                if let Some(file) = &o.model {
                    crate::render::gadgets::draw_plan_object(file, &sl.map_num, o.at, o.turn);
                }
            }
            glDisable(GL_DEPTH_TEST);
            glDisable(GL_ALPHA_TEST);
            glDisable(GL_BLEND);
            glDepthMask(1);
            glDisable(GL_TEXTURE_2D);
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    fn draw_in(&mut self, mut art: ArtSource, draws: &[Draw], framebuffer: [i32; 2], fit: Fit, shell_frame: bool) {
        // Nothing of the shell is drawn outside the grid
        let frame = shell_frame.then(|| scissor(fit, framebuffer, [0.0, 0.0, GRID[0], GRID[1]]));
        let list = within(quads(draws, fit, framebuffer, &mut art), frame);
        unsafe {
            glViewport(0, 0, framebuffer[0], framebuffer[1]);
            if shell_frame {
                glClearColor(0.0, 0.0, 0.0, 1.0);
                glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
            } else {
                // What the world's drawing may have left on
                glDisable(GL_FOG);
                glDisable(GL_ALPHA_TEST);
            }
            glMatrixMode(GL_PROJECTION);
            glLoadIdentity();
            ortho_2d(0.0, framebuffer[0].max(1) as f32, framebuffer[1].max(1) as f32, 0.0);
            glMatrixMode(GL_MODELVIEW);
            glLoadIdentity();
            glDisable(GL_DEPTH_TEST);
            glDisable(GL_CULL_FACE);
            glPolygonMode(GL_FRONT_AND_BACK, GL_FILL);
            glEnable(GL_BLEND);
            glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        }
        // The texture of the quad before, looked up once for a run of quads (a line of text's glyphs)
        let mut last: Option<(&Tex, Option<u32>)> = None;
        for q in &list {
            match q {
                Quad::Rect { tex, rect, uv, colour } => {
                    let id = match tex {
                        None => None,
                        Some(t) => {
                            let id = match last {
                                Some((before, id)) if before == t => id,
                                _ => match t {
                                    Tex::Bitmap(name) => self.bitmap(art.assets, name),
                                    Tex::Font(name) => self.font(art.assets, name),
                                },
                            };
                            last = Some((t, id));
                            match id {
                                Some(id) => Some(id),
                                None => continue,
                            }
                        }
                    };
                    quad(id, *rect, *uv, *colour);
                }
                Quad::Line { a, b, width, colour } => line(*a, *b, *width, *colour),
                Quad::Tris { texture, tris, alpha } => {
                    let Some(id) = self.texture(art.assets, texture) else { continue };
                    unsafe {
                        glEnable(GL_TEXTURE_2D);
                        glBindTexture(GL_TEXTURE_2D, id);
                        glColor4f(1.0, 1.0, 1.0, *alpha);
                        glBegin(GL_TRIANGLES);
                        for t in tris {
                            for [x, y, u, v] in t {
                                glTexCoord2f(*u, *v);
                                glVertex3f(*x, *y, 0.0);
                            }
                        }
                        glEnd();
                    }
                    last = None;
                }
                Quad::Scissor(Some([x, y, w, h])) => unsafe {
                    glEnable(GL_SCISSOR_TEST);
                    glScissor(*x, *y, *w, *h);
                },
                Quad::Scissor(None) => unsafe { glDisable(GL_SCISSOR_TEST) },
                Quad::Game { rect } => {
                    if let Some((id, [w, h])) = self.game {
                        // The whole frame, its shape kept, in the middle; GL's rows run from the bottom
                        let scale = (rect[2] / w as f32).min(rect[3] / h as f32);
                        let (dw, dh) = (w as f32 * scale, h as f32 * scale);
                        quad(Some(id), [rect[0] + (rect[2] - dw) / 2.0, rect[1] + (rect[3] - dh) / 2.0, dw, dh], [0.0, 1.0, 1.0, 0.0], [1.0; 4]);
                        last = None;
                    }
                }
                Quad::Level3d { viewport, matrix, rooms, objects } => {
                    self.draw_level(*viewport, matrix, rooms, objects);
                    unsafe {
                        glViewport(0, 0, framebuffer[0], framebuffer[1]);
                        glMatrixMode(GL_PROJECTION);
                        glLoadIdentity();
                        ortho_2d(0.0, framebuffer[0].max(1) as f32, framebuffer[1].max(1) as f32, 0.0);
                        glMatrixMode(GL_MODELVIEW);
                        glLoadIdentity();
                        glEnable(GL_BLEND);
                        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
                    }
                    last = None;
                }
            }
        }
        unsafe {
            glDisable(GL_SCISSOR_TEST);
            glDisable(GL_BLEND);
            glDisable(GL_TEXTURE_2D);
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }
}

fn rgb(c: [u8; 3]) -> [f32; 4] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]
}

fn with_alpha(c: [f32; 4], alpha: f32) -> [f32; 4] {
    [c[0], c[1], c[2], c[3] * alpha]
}

/// A rectangle in framebuffer pixels, with a part of a texture (left, top, right, bottom) or a
/// colour
fn quad(tex: Option<u32>, r: [f32; 4], uv: [f32; 4], colour: [f32; 4]) {
    let [x, y, w, h] = r;
    let [u0, v0, u1, v1] = uv;
    unsafe {
        match tex {
            Some(id) => {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, id);
            }
            None => glDisable(GL_TEXTURE_2D),
        }
        glColor4f(colour[0], colour[1], colour[2], colour[3]);
        glBegin(GL_QUADS);
        glTexCoord2f(u0, v0);
        glVertex3f(x, y, 0.0);
        glTexCoord2f(u1, v0);
        glVertex3f(x + w, y, 0.0);
        glTexCoord2f(u1, v1);
        glVertex3f(x + w, y + h, 0.0);
        glTexCoord2f(u0, v1);
        glVertex3f(x, y + h, 0.0);
        glEnd();
    }
}

/// A line in framebuffer pixels as a quad this wide, reaching half its width past each end
fn line(a: [f32; 2], b: [f32; 2], width: f32, colour: [f32; 4]) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    let (ux, uy) = if len > 0.0 { (dx / len, dy / len) } else { (1.0, 0.0) };
    let half = width / 2.0;
    let (from, to) = ([a[0] - ux * half, a[1] - uy * half], [b[0] + ux * half, b[1] + uy * half]);
    let (nx, ny) = (-uy * half, ux * half);
    unsafe {
        glDisable(GL_TEXTURE_2D);
        glColor4f(colour[0], colour[1], colour[2], colour[3]);
        glBegin(GL_QUADS);
        glVertex3f(from[0] + nx, from[1] + ny, 0.0);
        glVertex3f(to[0] + nx, to[1] + ny, 0.0);
        glVertex3f(to[0] - nx, to[1] - ny, 0.0);
        glVertex3f(from[0] - nx, from[1] - ny, 0.0);
        glEnd();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::datapath::DataPath;
    use rogue_reborn::shell::layout::Menus;

    #[test]
    fn the_grid_takes_a_whole_multiple_where_it_fits() {
        // 1920x1080: twice, 1280x960, in the middle
        assert_eq!(Fit::of([1920, 1080]), Fit { scale: 2.0, offset: [320.0, 60.0] });
        assert_eq!(Fit::of([2560, 1440]).scale, 3.0);
        assert_eq!(Fit::of([640, 480]), Fit { scale: 1.0, offset: [0.0, 0.0] });
        // Smaller than the grid: as large as fits
        assert_eq!(Fit::of([320, 240]).scale, 0.5);
        // Over a game the original's windows are one pixel a unit, centred
        // Over a game the original's windows are one pixel a unit of its own video mode, which the
        // screen then shows at its size: a 1920x1080 mode on a 1920x1080 display is one to one,
        // on a 3360x1890 one 1.75 times, a 1280x720 mode on 2560x1440 twice
        assert_eq!(Fit::for_mode([1920, 1080], [1920, 1080]), Fit { scale: 1.0, offset: [640.0, 300.0] });
        assert_eq!(Fit::for_mode([3360, 1890], [1920, 1080]).scale, 1.75);
        assert_eq!(Fit::for_mode([2560, 1440], [1280, 720]).scale, 2.0);
        assert_eq!(Fit::for_mode([1280, 720], [1920, 1080]).scale, 1280.0 / 1920.0);
        // A 4:3 mode on a wide display is as tall as the display (the sides left over)
        assert_eq!(Fit::for_mode([1920, 1080], [640, 480]).scale, 2.25);
        let f = Fit::of([1920, 1080]);
        assert_eq!(f.grid_point([320.0, 60.0], [1920, 1080], [1920, 1080]), [0.0, 0.0]);
        assert_eq!(f.grid_point([1280.0, 540.0], [1920, 1080], [1920, 1080]), [480.0, 240.0]);
    }

    #[test]
    fn a_fit_at_a_point_maps_that_point_there() {
        // Twice, the panel's top (grid 0, 358) at pixel 640, 958
        let f = Fit::at(2.0, [640.0, 958.0], [0.0, 358.0]);
        assert_eq!(f.scale, 2.0);
        assert_eq!(f.pixel([0.0, 358.0]), [640.0, 958.0]);
        assert_eq!(f.pixel([10.0, 360.0]), [660.0, 962.0]);
        // And back: a window of half the framebuffer's size (a high density display)
        assert_eq!(f.grid_point([320.0, 479.0], [960, 540], [1920, 1080]), [0.0, 358.0]);
        assert_eq!(f.grid_point([640.0, 958.0], [1920, 1080], [1920, 1080]), [0.0, 358.0]);
        assert_eq!(f.grid_point([700.0, 1000.0], [1920, 1080], [1920, 1080]), [30.0, 379.0]);
    }

    #[test]
    fn the_panel_fit_is_centred_at_any_width() {
        assert_eq!(Fit::PANEL_UNITS, [640.0, 122.0]);
        // (framebuffer, video mode, scale, top left of the panel)
        for (fb, mode, scale, top_left) in [
            ([2560, 1080], [1920, 1080], 1.0, [960.0, 958.0]),
            ([2560, 1080], [2560, 1080], 1.0, [960.0, 958.0]),
            ([1280, 1024], [640, 480], 2.0, [0.0, 780.0]),
            ([1280, 1024], [1280, 1024], 1.0, [320.0, 902.0]),
            ([3840, 2160], [1920, 1080], 2.0, [1280.0, 1916.0]),
            ([3840, 2160], [3840, 2160], 1.0, [1600.0, 2038.0]),
        ] {
            let f = Fit::panel(fb, mode);
            assert_eq!(f.scale, Fit::for_mode(fb, mode).scale, "{fb:?} {mode:?}: the unit of the windows over a game");
            assert_eq!(f.scale, scale, "{fb:?} {mode:?}");
            assert_eq!(f.pixel([0.0, 0.0]), top_left, "{fb:?} {mode:?}");
            // Centred across, and its bottom on the framebuffer's
            let [right, bottom] = f.pixel(Fit::PANEL_UNITS);
            assert_eq!(top_left[0], fb[0] as f32 - right, "{fb:?} {mode:?}: as much room left as right");
            assert_eq!(bottom, fb[1] as f32, "{fb:?} {mode:?}");
        }
    }

    /// Art for a test: bitmaps of known sizes, and one font of 4 x 3 cells whose glyphs are the
    /// cell's last three columns
    struct FakeArt {
        font: Rc<Font>,
    }

    impl FakeArt {
        fn new() -> FakeArt {
            let (w, h) = (4, 3);
            FakeArt { font: Rc::new(Font::from_pixels(&vec![255u8; w * h * 96 * 4], [w, h], 1)) }
        }
    }

    impl Art for FakeArt {
        fn bitmap_size(&mut self, name: &str) -> Option<[u32; 2]> {
            (name == "strip").then_some([16, 32])
        }

        fn font(&mut self, name: &str) -> Option<Rc<Font>> {
            (name == "F").then(|| self.font.clone())
        }
    }

    fn alphas(q: &[Quad]) -> Vec<f32> {
        q.iter().filter_map(|q| match q {
            Quad::Rect { colour, .. } | Quad::Line { colour, .. } => Some(colour[3]),
            Quad::Tris { alpha, .. } => Some(*alpha),
            Quad::Scissor(_) | Quad::Level3d { .. } | Quad::Game { .. } => None,
        }).collect()
    }

    #[test]
    fn a_line_a_circle_and_a_clip_resolve_to_the_expected_pixels() {
        let fit = Fit::at(2.0, [100.0, 50.0], [0.0, 0.0]);
        let red = [255, 0, 0];
        let draws = [
            Draw::Clip(Some([10.0, 20.0, 100.0, 50.0])),
            Draw::Line { a: [10.0, 20.0], b: [30.0, 20.0], colour: red },
            Draw::Circle { centre: [40.0, 40.0], radius: 2.0, colour: red },
            Draw::Clip(None),
        ];
        let q = quads(&draws, fit, [800, 600], &mut FakeArt::new());
        // The clip in GL's pixels: 120, 90 to 320, 190 from the top is 410 up from the bottom
        assert_eq!(q[0], Quad::Scissor(Some([120, 410, 200, 100])));
        // The line through the middles of its end units, as wide as a unit
        assert_eq!(q[1], Quad::Line { a: [121.0, 91.0], b: [161.0, 91.0], width: 2.0, colour: [1.0, 0.0, 0.0, 1.0] });
        // The circle: the twelve units a midpoint circle of radius 2 lights, each a unit square
        let mut want: Vec<[i32; 2]> = vec![[2, 0], [-2, 0], [0, 2], [0, -2], [2, 1], [2, -1], [-2, 1], [-2, -1], [1, 2], [-1, 2], [1, -2], [-1, -2]];
        want.sort_by_key(|p| (p[1], p[0]));
        assert_eq!(circle_points(2.0), want);
        let rects: Vec<[f32; 4]> = q[2..q.len() - 1].iter().map(|q| match q {
            Quad::Rect { tex: None, rect, colour, .. } => {
                assert_eq!(*colour, [1.0, 0.0, 0.0, 1.0]);
                *rect
            }
            other => panic!("not a flat unit: {other:?}"),
        }).collect();
        let expect: Vec<[f32; 4]> = want.iter().map(|[dx, dy]| [100.0 + (40 + dx) as f32 * 2.0, 50.0 + (40 + dy) as f32 * 2.0, 2.0, 2.0]).collect();
        assert_eq!(rects, expect);
        assert_eq!(q.last(), Some(&Quad::Scissor(None)));
        // A radius under half a unit is its centre alone; a larger one is round
        assert_eq!(circle_points(0.2), vec![[0, 0]]);
        for p in circle_points(30.0) {
            let d = ((p[0] * p[0] + p[1] * p[1]) as f32).sqrt();
            assert!((d - 30.0).abs() < 1.0, "{p:?} is {d} from the centre");
        }
    }

    #[test]
    fn a_clip_in_the_shells_frame_stays_inside_the_grid_and_ends_back_at_it() {
        let fit = Fit::of([1920, 1080]);
        let fb = [1920, 1080];
        let frame = scissor(fit, fb, [0.0, 0.0, GRID[0], GRID[1]]);
        assert_eq!(frame, [320, 60, 1280, 960]);
        let draws = [
            Draw::Fill { rect: [0.0, 0.0, 1.0, 1.0], colour: [1, 1, 1] },
            // Half off the grid's left edge, then ended
            Draw::Clip(Some([-100.0, 10.0, 200.0, 20.0])),
            Draw::Clip(None),
        ];
        let q = within(quads(&draws, fit, fb, &mut FakeArt::new()), Some(frame));
        assert_eq!(q[0], Quad::Scissor(Some(frame)), "the grid's scissor first");
        assert!(matches!(q[1], Quad::Rect { .. }));
        // The clip cut to the grid: from its left edge (320) to 320 + 100 * 2
        assert_eq!(q[2], Quad::Scissor(Some([320, 1080 - 60 - 60, 200, 40])));
        // The clip's end is the grid's scissor again, not none
        assert_eq!(q[3], Quad::Scissor(Some(frame)));
        // A clip wholly off the grid draws nothing
        let off = within(quads(&[Draw::Clip(Some([-300.0, 0.0, 10.0, 10.0]))], fit, fb, &mut FakeArt::new()), Some(frame));
        assert!(matches!(off[1], Quad::Scissor(Some([_, _, 0, _] | [_, _, _, 0]))), "{off:?}");
        // Over a game there is no frame: the quads are as they are
        let over = quads(&draws, fit, fb, &mut FakeArt::new());
        assert_eq!(within(over.clone(), None), over);
    }

    #[test]
    fn opacity_multiplies_every_draw_kind_until_changed() {
        let fit = Fit::at(1.0, [0.0, 0.0], [0.0, 0.0]);
        let c = [10, 20, 30];
        let kinds = |out: &mut Vec<Draw>| {
            out.push(Draw::Fill { rect: [0.0, 0.0, 4.0, 4.0], colour: c });
            out.push(Draw::Outline { rect: [0.0, 0.0, 4.0, 4.0], colour: c });
            out.push(Draw::Text { font: "F".into(), gap: None, text: "A".into(), x: 0.0, y: 0.0, colour: c });
            out.push(Draw::Bitmap { name: "strip".into(), frame: 1, frames: 2, x: 0.0, y: 0.0, src: None, size: None, alpha: 0.5 });
            out.push(Draw::Line { a: [0.0, 0.0], b: [3.0, 0.0], colour: c });
            out.push(Draw::Circle { centre: [5.0, 5.0], radius: 0.0, colour: c });
            out.push(Draw::Shade { rect: [0.0, 0.0, 4.0, 4.0], alpha: 0.8 });
        };
        // fill, 4 outline sides, a glyph, the bitmap (its own alpha 0.5), the line, the circle's
        // one unit, the shade (its own 0.8)
        let own = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 1.0, 1.0, 0.8];
        let mut draws = Vec::new();
        kinds(&mut draws);
        draws.push(Draw::Opacity(0.25));
        kinds(&mut draws);
        draws.push(Draw::Opacity(1.0));
        kinds(&mut draws);
        let a = alphas(&quads(&draws, fit, [640, 480], &mut FakeArt::new()));
        let want: Vec<f32> = own.iter().copied().chain(own.iter().map(|x| x * 0.25)).chain(own.iter().copied()).collect();
        assert_eq!(a, want);
        // The bitmap's second frame of two, as the shell draws it
        let q = quads(&draws[3..4], fit, [640, 480], &mut FakeArt::new());
        assert_eq!(q, [Quad::Rect { tex: Some(Tex::Bitmap("strip".into())), rect: [0.0, 0.0, 16.0, 16.0], uv: [0.0, 0.5, 1.0, 1.0], colour: [1.0, 1.0, 1.0, 0.5] }]);
    }

    /// A data folder with one bitmap, `strip` (only its header: the size is all a quad needs)
    fn art_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rr-shell-gl-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bitmaps = dir.join("data").join("bitmap");
        std::fs::create_dir_all(&bitmaps).unwrap();
        let mut head = Vec::new();
        for v in [1u32, 16, 32] {
            head.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(bitmaps.join("strip.rsb"), head).unwrap();
        dir
    }

    #[test]
    fn the_art_source_path_yields_the_same_quads_as_the_shell_path() {
        let dir = art_dir("same");
        let shell = Shell::new(Menus::parse("[screens.main_menu]\nshell_mode = 2\n").unwrap(), DataPath::plain(&dir));
        // The same art read again, with no shell
        let assets = Assets::new(DataPath::plain(&dir));
        let tables = Tables::load(&DataPath::plain(&dir));
        let draws = vec![
            Draw::Opacity(0.5),
            Draw::Bitmap { name: "strip".into(), frame: 0, frames: 2, x: 3.0, y: 4.0, src: None, size: None, alpha: 1.0 },
            Draw::Clip(Some([0.0, 0.0, 20.0, 20.0])),
            Draw::Fill { rect: [1.0, 2.0, 3.0, 4.0], colour: [1, 2, 3] },
            Draw::Line { a: [0.0, 0.0], b: [5.0, 5.0], colour: [4, 5, 6] },
            Draw::Tris { texture: "stair".into(), tris: vec![[[0.0, 0.0, 0.0, -1.0], [4.0, 0.0, 1.0, -1.0], [0.0, 4.0, 0.0, 0.0]]] },
            Draw::Circle { centre: [9.0, 9.0], radius: 3.0, colour: [7, 8, 9] },
            Draw::Bitmap { name: "missing".into(), frame: 0, frames: 1, x: 0.0, y: 0.0, src: None, size: None, alpha: 1.0 },
        ];
        let fit = Fit::panel([1920, 1080], [1280, 720]);
        let through_shell = quads(&draws, fit, [1920, 1080], &mut ArtSource::of(&shell));
        let through_art = quads(&draws, fit, [1920, 1080], &mut ArtSource { assets: &assets, tables: &tables });
        assert_eq!(through_shell, through_art);
        // The bitmap is there (a missing one is not), at the panel's place, half opaque
        assert_eq!(through_shell[0], Quad::Rect { tex: Some(Tex::Bitmap("strip".into())), rect: [fit.offset[0] + 4.5, fit.offset[1] + 6.0, 24.0, 24.0], uv: [0.0, 0.0, 1.0, 0.5], colour: [1.0, 1.0, 1.0, 0.5] });
        assert!(through_shell.iter().any(|q| matches!(q, Quad::Tris { alpha, .. } if *alpha == 0.5)));
        assert!(through_shell.iter().all(|q| !matches!(q, Quad::Rect { tex: Some(Tex::Bitmap(n)), .. } if n == "missing")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_font_the_shell_loads_anew_is_uploaded_anew() {
        // The shell measures its layout with the font `Assets::font` gives; after a language
        // change that is a new font, and the texture drawn must be made from it, the old freed
        let mut cache = FontTextures::default();
        let (english, french) = (Rc::new(Font::dots(8)), Rc::new(Font::dots(10)));
        let mut uploads = 0u32;
        let mut freed = Vec::new();
        let mut get = |cache: &mut FontTextures<u32>, f: Option<Rc<Font>>, freed: &mut Vec<u32>| {
            cache.get("IMPACT24_A", f, |_| {
                uploads += 1;
                Some(uploads)
            }, |id| freed.push(id))
        };
        let (id, f) = get(&mut cache, Some(english.clone()), &mut freed).unwrap();
        assert!(id == 1 && Rc::ptr_eq(&f, &english));
        // The same font again: no new upload
        assert_eq!(get(&mut cache, Some(english.clone()), &mut freed).unwrap().0, 1);
        // A new font under the same name: uploaded again, the old texture freed
        let (id, f) = get(&mut cache, Some(french.clone()), &mut freed).unwrap();
        assert!(id == 2 && Rc::ptr_eq(&f, &french));
        assert_eq!(freed, vec![1]);
        // The font gone: nothing drawn, its texture freed
        assert!(get(&mut cache, None, &mut freed).is_none());
        assert_eq!(freed, vec![1, 2]);
    }
}
