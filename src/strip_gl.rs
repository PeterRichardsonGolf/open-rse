//! The original's strip in the game: the game's art, fonts and tables read once through the
//! mod-aware data path (and again when the game's files change, as a language does), and the
//! strip's draws (`rogue_reborn::strip`) drawn along the bottom of the display through the shell's
//! renderer.

use std::collections::HashMap;
use std::path::Path;

use rogue_reborn::datapath::DataPath;
use rogue_reborn::hud_modern::IconKey;
use rogue_reborn::shell::assets::Assets;
use rogue_reborn::shell::Draw;
use rogue_reborn::shell::tables::Tables;
use rogue_reborn::strip::layout::Piece;
use rogue_reborn::strip::trace::{self, HeartTrace, Span};
use rogue_reborn::strip::plate_text::{self, PlateLines};
use rogue_reborn::strip::{self, Flashes, StripFacts};

use crate::shell_gl::{ArtSource, Fit, ShellGl};

/// What is read: the game's art and tables, the renderer for them, and the picture files each
/// item names (read from its file once)
struct Loaded {
    dp: DataPath,
    assets: Assets,
    tables: Tables,
    gl: ShellGl,
    read_at: u64,
    pictures: HashMap<IconKey, (Option<String>, Option<String>)>,
    /// The heart traces' pictures as columns, by how a member is
    traces: [Vec<Span>; 4],
}

#[derive(Default)]
pub struct StripGl {
    loaded: Option<Loaded>,
    flashes: Flashes,
    /// Each row's heart trace on the member page, with whose it is
    traces: Vec<(usize, HeartTrace)>,
    /// What the strip drawn over the view is drawn on before its pieces go on the screen
    surface: Option<Surface>,
}

/// An off-screen picture to draw on: its framebuffer, its texture and its size
#[derive(Clone, Copy)]
struct Surface {
    fbo: u32,
    tex: u32,
    size: [i32; 2],
    /// What brings it down to the screen (`average_program`); none where the driver has no shaders
    program: Option<u32>,
}

impl Surface {
    /// None where the driver cannot draw into a texture
    fn new(size: [i32; 2]) -> Option<Surface> {
        if !gl::GenFramebuffers::is_loaded() {
            return None;
        }
        let mut s = Surface { fbo: 0, tex: 0, size, program: crate::shell_gl::average_program() };
        // Read pixel by pixel by the averaging; smoothed where there is none, so that no line drops out
        let filter = if s.program.is_some() { gl::NEAREST } else { gl::LINEAR };
        unsafe {
            gl::GenTextures(1, &mut s.tex);
            gl::BindTexture(gl::TEXTURE_2D, s.tex);
            gl::TexImage2D(gl::TEXTURE_2D, 0, gl::RGB8 as i32, size[0], size[1], 0, gl::RGB, gl::UNSIGNED_BYTE, std::ptr::null());
            for (name, value) in [(gl::TEXTURE_MIN_FILTER, filter), (gl::TEXTURE_MAG_FILTER, filter), (gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE), (gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE)] {
                gl::TexParameteri(gl::TEXTURE_2D, name, value as i32);
            }
            gl::GenFramebuffers(1, &mut s.fbo);
            gl::BindFramebuffer(gl::FRAMEBUFFER, s.fbo);
            gl::FramebufferTexture2D(gl::FRAMEBUFFER, gl::COLOR_ATTACHMENT0, gl::TEXTURE_2D, s.tex, 0);
            let whole = gl::CheckFramebufferStatus(gl::FRAMEBUFFER) == gl::FRAMEBUFFER_COMPLETE;
            gl::BindFramebuffer(gl::FRAMEBUFFER, 0);
            if !whole {
                s.release();
                return None;
            }
        }
        Some(s)
    }

    fn release(&self) {
        unsafe {
            gl::DeleteFramebuffers(1, &self.fbo);
            gl::DeleteTextures(1, &self.tex);
            if let Some(program) = self.program {
                gl::DeleteProgram(program);
            }
        }
    }
}

/// The part of the drawn strip a piece shows, as a texture's left, top, right and bottom: the
/// texture's rows run from the bottom up
fn piece_uv(piece: &Piece) -> [f32; 4] {
    let across = Fit::PANEL_UNITS[0];
    [piece.from as f32 / across, 1.0, (piece.from + piece.width) as f32 / across, 0.0]
}

impl Loaded {
    fn open() -> Loaded {
        let dp = DataPath::current();
        let tables = Tables::load(&dp);
        let assets = Assets::new(dp.clone());
        let traces = trace::ART.map(|name| assets.bitmap_path(name).and_then(|p| trace::read_spans(&p)).unwrap_or_default());
        Loaded { gl: ShellGl::for_art(&tables), assets, dp, tables, read_at: rogue_reborn::gamedata::changes(), pictures: HashMap::new(), traces }
    }

    /// The picture's file and the slot icon's file the item's own file names
    fn pictures(&mut self, key: &IconKey) -> (Option<String>, Option<String>) {
        if let Some(p) = self.pictures.get(key) {
            return p.clone();
        }
        let text = match key {
            IconKey::Gun(file) => self.dp.find_in(&["kit"], file, "wpn").and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()),
            IconKey::Grenade(name) | IconKey::Item(name) => self.dp.roots.iter().filter_map(|r| rogue_reborn::util::find_path(r, "kit")).find_map(|kit| strip::item_file(&kit, name)),
        };
        let names = text.map(|t| strip::pictures_in(&t)).unwrap_or_default();
        self.pictures.insert(key.clone(), names.clone());
        names
    }
}

impl StripGl {
    /// The game's files chosen again since they were read (a language): they are read afresh
    fn refresh(&mut self) {
        if self.loaded.as_ref().is_some_and(|l| l.read_at != rogue_reborn::gamedata::changes()) {
            if let Some(mut old) = self.loaded.take() {
                old.gl.release();
            }
        }
    }

    /// Turns the drawing to a black picture of the panel at `n` pixels a unit, for the strip over
    /// the view: its size and where the panel goes on it. None where there can be none, and the
    /// drawing stays on the screen. `end_over` puts its pieces on the screen.
    pub fn begin_over(&mut self, n: u32) -> Option<([i32; 2], Fit)> {
        let size = Fit::PANEL_UNITS.map(|v| v as i32 * n as i32);
        if self.surface.is_none_or(|s| s.size != size) {
            if let Some(old) = self.surface.take() {
                old.release();
            }
            self.surface = Surface::new(size);
        }
        let surface = self.surface?;
        let mut clear = [0.0f32; 4];
        unsafe {
            gl::GetFloatv(gl::COLOR_CLEAR_VALUE, clear.as_mut_ptr());
            gl::BindFramebuffer(gl::FRAMEBUFFER, surface.fbo);
            gl::Disable(gl::SCISSOR_TEST);
            gl::ClearColor(0.0, 0.0, 0.0, 1.0);
            gl::Clear(gl::COLOR_BUFFER_BIT);
            gl::ClearColor(clear[0], clear[1], clear[2], clear[3]);
        }
        Some((size, Fit::at(n as f32, [0.0, 0.0], [0.0, 0.0])))
    }

    /// Back to the screen, and each piece of what was drawn since `begin_over` is put in its place, this solid
    pub fn end_over(&mut self, pieces: &[Piece], solid: f32, framebuffer: [i32; 2]) {
        unsafe { gl::BindFramebuffer(gl::FRAMEBUFFER, 0) };
        let Some(surface) = self.surface else { return };
        let quads: Vec<([f32; 4], [f32; 4])> = pieces.iter().map(|p| (p.to.map(|v| v as f32), piece_uv(p))).collect();
        crate::shell_gl::draw_picture(surface.tex, surface.program, &quads, solid, framebuffer);
    }

    /// Draws the strip over the frame, the panel placed by `fit`
    pub fn draw(&mut self, mut facts: StripFacts, now: f32, framebuffer: [i32; 2], fit: Fit) {
        self.refresh();
        self.flashes.update(now, &mut facts.teams);
        let l = self.loaded.get_or_insert_with(Loaded::open);
        facts.name_art(|key| l.pictures(key));
        let now_ms = (now * 1000.0) as u32;
        // A row's trace sweeps on while its member stays in it; a new member starts a new one
        self.traces.truncate(facts.page.rows.len());
        for (k, row) in facts.page.rows.iter_mut().enumerate() {
            match self.traces.get_mut(k) {
                Some((slot, t)) if *slot == row.slot => t.update(now_ms, row.state, &l.traces),
                Some(entry) => *entry = (row.slot, HeartTrace::bind(row.state, now_ms)),
                None => self.traces.push((row.slot, HeartTrace::bind(row.state, now_ms))),
            }
            row.trace = Some(self.traces[k].1.clone());
        }
        let draws = strip::panel_draws(&facts, &l.tables, &l.assets, now_ms);
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &draws, framebuffer, fit);
    }

    /// Draws the counter in the corner of a view that takes the whole window, at the panel's unit
    /// The pointer's arrow, its tip at this framebuffer point, at `unit` pixels a unit
    pub fn draw_pointer(&mut self, at: [f32; 2], seconds: f32, framebuffer: [i32; 2], unit: f32) {
        use rogue_reborn::shell::{CURSOR, CURSOR_FPS};
        self.refresh();
        let l = self.loaded.get_or_insert_with(Loaded::open);
        let frame = (seconds * CURSOR_FPS) as u32 % CURSOR.1;
        let draws = [strip::frame_at(CURSOR.0, CURSOR.1, frame, (at[0] / unit).floor(), (at[1] / unit).floor())];
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &draws, framebuffer, Fit::at(unit, [0.0, 0.0], [0.0, 0.0]));
    }

    pub fn draw_corner(&mut self, facts: &StripFacts, framebuffer: [i32; 2], mode: [u32; 2]) {
        self.refresh();
        let l = self.loaded.get_or_insert_with(Loaded::open);
        let unit = Fit::panel(framebuffer, mode).scale;
        let draws = strip::corner_draws(facts.item.as_ref(), facts.page.team, &l.tables, &l.assets, framebuffer.map(|v| v as f32 / unit));
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &draws, framebuffer, Fit::at(unit, [0.0, 0.0], [0.0, 0.0]));
    }

    /// Draws a replay's clock at the top right of the display, `seconds` of the record in, at the panel's unit
    pub fn draw_clock(&mut self, seconds: f32, framebuffer: [i32; 2], mode: [u32; 2]) {
        self.refresh();
        let l = self.loaded.get_or_insert_with(Loaded::open);
        let unit = Fit::panel(framebuffer, mode).scale;
        let draws = strip::clock_draws(seconds, &l.tables, &l.assets, framebuffer[0] as f32 / unit);
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &draws, framebuffer, Fit::at(unit, [0.0, 0.0], [0.0, 0.0]));
    }

    /// Draws "Waiting to start..." in the middle of the view `view`, at the panel's unit
    pub fn draw_waiting(&mut self, view: [i32; 4], framebuffer: [i32; 2], mode: [u32; 2]) {
        self.refresh();
        let l = self.loaded.get_or_insert_with(Loaded::open);
        // The modern HUD keeps no video mode: the menus' grid then
        let unit = if mode == [0, 0] { Fit::of(framebuffer) } else { Fit::panel(framebuffer, mode) }.scale;
        let draws = strip::waiting_draws(&l.tables, &l.assets, [view[2], view[3]].map(|v| v as f32 / unit));
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &draws, framebuffer, Fit::at(unit, [view[0] as f32, view[1] as f32], [0.0, 0.0]));
    }

    /// Draws the plate texts up at `now` (seconds of real time) at the top left of the view `view`, in the units of the
    /// original's mode, wrapped to the view's width
    pub fn draw_plate_text(&mut self, said: &mut PlateLines, now: f64, view: [i32; 4], framebuffer: [i32; 2], mode: [u32; 2]) {
        self.refresh();
        let l = self.loaded.get_or_insert_with(Loaded::open);
        let unit = Fit::panel(framebuffer, mode).scale;
        let width = view[2] as f32 / unit - plate_text::MARGIN;
        let lines = said.lines(now, |t| rogue_reborn::loading::wrap(&l.assets, plate_text::FONT, t, width));
        let draws = plate_text::draws(&lines, &l.tables.colours);
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &draws, framebuffer, Fit::at(unit, [view[0] as f32, view[1] as f32], [0.0, 0.0]));
    }

    /// Draws the mission notice's two lines at the top middle of the view `view`, in the units of the original's mode
    pub fn draw_notice(&mut self, words: &[String; 2], view: [i32; 4], framebuffer: [i32; 2], mode: [u32; 2]) {
        self.refresh();
        let l = self.loaded.get_or_insert_with(Loaded::open);
        let unit = Fit::panel(framebuffer, mode).scale;
        let draws = rogue_reborn::notice::draws(words, &l.tables.colours, &l.assets, view[2] as f32 / unit);
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &draws, framebuffer, Fit::at(unit, [view[0] as f32, view[1] as f32], [0.0, 0.0]));
    }

    /// Draws a list made with the game's tables (`draws`), in the framebuffer's own pixels: the
    /// map windows, whose sizes are the screen's
    pub fn draw_screen(&mut self, draws: impl FnOnce(&Tables) -> Vec<Draw>, framebuffer: [i32; 2]) {
        self.refresh();
        let l = self.loaded.get_or_insert_with(Loaded::open);
        let list = draws(&l.tables);
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &list, framebuffer, Fit::at(1.0, [0.0, 0.0], [0.0, 0.0]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A piece shows its own columns of the drawn panel, the drawing's top at the piece's top
    #[test]
    fn a_piece_shows_its_columns_the_right_way_up() {
        let piece = Piece { from: 160, width: 320, to: [0, 0, 320, 122] };
        assert_eq!(piece_uv(&piece), [0.25, 1.0, 0.75, 0.0]);
    }

    // The panel is centred across the display and rests on its bottom edge, at the unit of the
    // original's mode, whatever shape the display is
    #[test]
    fn the_strip_is_centred_and_rests_on_the_bottom_at_any_width() {
        for size in [[2560, 1080], [1280, 1024], [3840, 2160], [1920, 1080]] {
            let fit = Fit::panel(size, size.map(|v| v as u32));
            let [x, y] = fit.pixel([0.0, 0.0]);
            assert_eq!(fit.scale, 1.0, "{size:?}: one pixel a unit in the mode's own size");
            assert_eq!(x, ((size[0] - 640) / 2) as f32, "{size:?}");
            assert_eq!(y, (size[1] - 122) as f32, "{size:?}");
            let [_, bottom] = fit.pixel([0.0, 122.0]);
            assert_eq!(bottom, size[1] as f32);
        }
        // With the view on the whole window the small map is at the left edge, as high as it was
        assert_eq!(Fit::panel_at_left([1920, 1080], [1920, 1080]).pixel([0.0, 0.0]), [0.0, 958.0]);
        // On a bigger display than the mode the units grow whole with it
        let fit = Fit::panel([3840, 2160], [1920, 1080u32]);
        assert_eq!(fit.scale, 2.0);
        assert_eq!(fit.pixel([0.0, 122.0])[1], 2160.0);
    }
}
