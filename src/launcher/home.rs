//! The launcher's HOME screen, laid out: the game's main menu art, its logo's letters and the
//! menu column, every rectangle from the window's size (no drawing here; the page draws these).
//!
//! The design is in units: `u` is the window height over 1080. The art is the install's own
//! mm_bg00 and mm_logo, read at run time; only their sizes come in here.

use super::draw::Ink;
use super::flow::{Entry, Screen};
use super::focus::{Action, Dir};
use super::input::binding;
use super::prompts::{Glyphs, Set};
use super::tokens::{ACCENT, BG, BODY, FOCUS, TEXT};
use super::ops_layout::{wide_box, R};
use eframe::egui::{self, Color32, Pos2, Rect};

/// The main menu's entries, in the game's order: CAMPAIGN MODE, CUSTOM MISSION, MULTIPLAYER,
/// TRAINING, OPTIONS, REPLAYS, CREDITS, QUIT
pub const ENTRIES: usize = 8;

/// Where the game draws mm_logo over mm_bg00, in the art's pixels
pub const LOGO_AT: [u32; 2] = [224, 0];

/// The operator's face in mm_bg00 (the base install's picture), in its pixels: left, top, width,
/// height. Cropping the art never cuts into it from the left.
pub const FACE: [u32; 4] = [87, 22, 175, 178];

/// The size of the base install's mm_bg00, the picture `FACE` was measured in
pub const BASE_ART: [u32; 2] = [640, 480];

/// A logo pixel is the logo's own when any channel differs from the art under it by more than this
const LOGO_DIFF: u8 = 40;
/// A gap in the logo's letters is filled when its sides are this near, in the logo's pixels
const LOGO_GAP: i32 = 2;

/// Every rectangle of HOME, in points
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// Where the art is drawn
    pub art: R,
    /// The part of the art drawn there, 0..1 of its size
    pub art_uv: Rect,
    /// On windows wider than the art: the art's right edge, faded to black
    pub fade: Option<R>,
    /// The logo's letters
    pub logo: R,
    /// The menu entries in order, each with its CONTINUE line when it has one
    pub entries: Vec<R>,
    /// The focused entry's plate, one per entry
    pub plates: Vec<R>,
    /// The CONTINUE lines under CAMPAIGN MODE and CUSTOM MISSION
    pub continue_lines: [Option<R>; 2],
    /// The foot strip across the window: version line, tooltip, prompts
    pub foot: R,
    /// The whole-pixel scale of the menu font
    pub k: u32,
}

/// The design's height: `u` is the window height over this
const DESIGN_H: f32 = 1080.0;
/// The art's top rows left off, in its pixels: down to the face's top, so the whole helmet shows
const TOP_CROP: f32 = 22.0;
/// On windows wider than the art, the part of its width that fades to black at its right edge
const FADE: f32 = 0.15;
/// The logo's letters: its pixels at this many u, this far from the box's right and down
const LOGO_SCALE: f32 = 1.7;
const LOGO_RIGHT: f32 = 48.0;
const LOGO_DOWN: f32 = 24.0;
/// The menu column: its left at this part of the box's width, the first entry this far down,
/// the next this far apart, and this much more after an entry with a CONTINUE line
const COLUMN_X: f32 = 0.615;
const FIRST: f32 = 400.0;
const STEP: f32 = 72.0;
const CONTINUE: f32 = 22.0;
/// The CONTINUE line's height (its Noto size) and its floor in pixels, and its gap under the entry's line
const LINE: f32 = 16.0;
const LINE_FLOOR: f32 = 12.0;
const LINE_GAP: f32 = 4.0;
/// The focused entry's plate: this wide, starting this far left of and above the entry
const PLATE_W: f32 = 560.0;
const PLATE_LEFT: f32 = 20.0;
const PLATE_UP: f32 = 10.0;
/// The foot strip's height
const FOOT: f32 = 52.0;
/// The menu font's whole-pixel scale steps once per this many rows of window height
const FONT_STEP: f32 = 540.0;

/// HOME's rectangles at a window `size`, for art and logo pictures `art_px` and `logo_px` pixels
/// big, with CONTINUE lines under CAMPAIGN MODE and CUSTOM MISSION as `continues` says, never
/// cropping the art into `face` (its pixels: left, top, width, height). `glyph_h` is the menu
/// font's line height at a scale of one, in points: a CONTINUE line sits under its entry's line.
/// `ppp` is the screen's pixels per point: the font's whole-pixel scale steps by the window's pixels.
///
/// The art is scaled to the window's height less its top rows and anchored left. A wider window
/// is black right of it, the art's right edge fading; a narrower one crops the art from the left,
/// at most up to the face's left edge. The logo and the menu column sit in `wide_box` (the window
/// up to 16:9, a centred 16:9 box on wider windows); the foot strip spans the window.
pub fn layout(size: [f32; 2], art_px: [u32; 2], logo_px: [u32; 2], continues: [bool; 2], face: [u32; 4], glyph_h: f32, ppp: f32) -> Layout {
    let [w, h] = size;
    let u = h / DESIGN_H;
    let k = ((h * ppp / FONT_STEP).floor() as u32).max(1);
    let [aw, ah] = [art_px[0] as f32, art_px[1] as f32];
    // A picture no taller than the rows cropped keeps them all
    let top = if ah > TOP_CROP { TOP_CROP } else { 0.0 };
    let s = h / (ah - top);
    let full = aw * s;
    let crop = (full - w).max(0.0).min(face[0] as f32 * s);
    let art = R::new(0.0, 0.0, (full - crop).min(w), h);
    let art_uv = Rect::from_min_max(Pos2::new(crop / full, top / ah), Pos2::new((crop + art.w) / full, 1.0));
    let fade = (w > full).then(|| R::new(art.right() - art.w * FADE, 0.0, art.w * FADE, h));

    let b = wide_box(size);
    let (lw, lh) = (logo_px[0] as f32 * LOGO_SCALE * u, logo_px[1] as f32 * LOGO_SCALE * u);
    let logo = R::new(b.right() - LOGO_RIGHT * u - lw, LOGO_DOWN * u, lw, lh);

    let x = b.x + COLUMN_X * b.w;
    let plate_x = x - PLATE_LEFT * u;
    let plate_w = (PLATE_W * u).min(w - plate_x);
    let (mut entries, mut plates, mut continue_lines) = (Vec::new(), Vec::new(), [None; 2]);
    // The entry's line of the menu font, and a CONTINUE line under it; on very short windows the steps grow to hold them
    let glyph = glyph_h * k as f32;
    let line_h = (LINE * u).max(LINE_FLOOR);
    let mut y = FIRST * u;
    for i in 0..ENTRIES {
        let line = continues.get(i).copied().unwrap_or(false);
        let step = if line { ((STEP + CONTINUE) * u).max(glyph + LINE_GAP * u + line_h) } else { (STEP * u).max(glyph) };
        if line {
            continue_lines[i] = Some(R::new(x, y + glyph + LINE_GAP * u, plate_x + plate_w - x, line_h));
        }
        entries.push(R::new(x, y, plate_x + plate_w - x, step));
        plates.push(R::new(plate_x, y - PLATE_UP * u, plate_w, step));
        y += step;
    }
    let foot = R::new(0.0, h - FOOT * u, w, FOOT * u);
    Layout { art, art_uv, fade, logo, entries, plates, continue_lines, foot, k }
}

/// The logo's letters alone, as RGBA the logo's size: a pixel of `logo` (RGBA, the colour key's
/// pixels already clear) is kept where any channel differs by more than `LOGO_DIFF` from the art
/// `bg` (RGBA, `bg_w` wide) under it, the logo placed at `at`, or where it is a thin gap among such
/// pixels (a line of the art as bright as the letter over it); everything else is clear.
pub fn logo_letters(logo: &[u8], bg: &[u8], bg_w: u32, at: [u32; 2], size: [u32; 2]) -> Vec<u8> {
    let [w, h] = size;
    let index = |x: u32, y: u32| (y * w + x) as usize;
    let solid = |i: usize| logo.get(i * 4..i * 4 + 4).is_some_and(|p| p[3] != 0);
    let mut kept = vec![false; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = index(x, y);
            let Some(p) = logo.get(i * 4..i * 4 + 4) else { continue };
            let j = (((at[1] + y) * bg_w + at[0] + x) * 4) as usize;
            let under = if at[0] + x < bg_w { bg.get(j..j + 3) } else { None };
            let differs = under.is_none_or(|q| p.iter().zip(q).any(|(a, b)| a.abs_diff(*b) > LOGO_DIFF));
            kept[i] = solid(i) && differs;
        }
    }
    // A gap: kept pixels on both sides of it, across or up and down, each within `LOGO_GAP`
    let near = |x: u32, y: u32, dx: i32, dy: i32| (1..=LOGO_GAP).any(|n| {
        let (x, y) = (x as i32 + dx * n, y as i32 + dy * n);
        x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h && kept[index(x as u32, y as u32)]
    });
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = index(x, y);
            let gap = || solid(i) && (near(x, y, -1, 0) && near(x, y, 1, 0) || near(x, y, 0, -1) && near(x, y, 0, 1));
            if kept[i] || gap() {
                out[i * 4..i * 4 + 4].copy_from_slice(&logo[i * 4..i * 4 + 4]);
            }
        }
    }
    out
}

/// `FACE` in a picture `art_px` big: the base picture's face scaled to it (a mod's mm_bg00 of another size)
pub fn face_for(art_px: [u32; 2]) -> [u32; 4] {
    std::array::from_fn(|i| FACE[i] * art_px[i % 2] / BASE_ART[i % 2])
}

/// The version line in the foot strip: the program, its build, the install and how many mods are on
pub fn version_line(build: &str, install: &str, mods: usize) -> String {
    let head = joined(&["OPEN-RSE", build, install], " ");
    format!("{head}, {mods} mod{} on", if mods == 1 { "" } else { "s" })
}

/// The parts that are not empty, with `sep` between
fn joined(parts: &[&str], sep: &str) -> String {
    parts.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(sep)
}

/// CAMPAIGN MODE's CONTINUE line: the campaign RESUME enters (its name, the mission it reached, its difficulty), or
/// the way to start one
pub fn campaign_line(resume: Option<(&str, &str, &str)>) -> String {
    match resume {
        Some((name, map, difficulty)) => format!("Resume {name}: {}", joined(&[map, difficulty], ", ")),
        None => "Start a campaign".to_string(),
    }
}

/// CUSTOM MISSION's CONTINUE line: the last mission played, its game and type, and its difficulty (the game left out
/// when the map names none)
pub fn custom_line(map: &str, game: &str, kind: &str, difficulty: &str) -> String {
    format!("Last: {}", joined(&[map, &joined(&[game, kind], " \u{b7} "), difficulty], ", "))
}

/// `text` cut to `max_w` (measured by `measure`), an ellipsis where it was cut
pub fn ellipsize(text: &str, max_w: f32, measure: impl Fn(&str) -> f32) -> String {
    if measure(text) <= max_w {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while chars.pop().is_some() {
        let cut = format!("{}\u{2026}", chars.iter().collect::<String>().trim_end());
        if measure(&cut) <= max_w {
            return cut;
        }
    }
    String::new()
}

/// The menu font's line at a scale of one, in points: the install's font's (`named`), else egui's stand-in
/// `MENU_FONT_H` pixels at `ppp` pixels to a point
pub fn menu_line(named: Option<f32>, ppp: f32) -> f32 {
    named.unwrap_or(MENU_FONT_H / ppp)
}

/// HOME's colours from the game's colour table: the launcher's own for the ones it has not (TEXT for the entries and
/// the version line, ACCENT for the focused entry, FOCUS for one held down)
pub fn colours_of(table: &std::collections::HashMap<String, [u8; 3]>) -> Colours {
    let colour = |key: &str| table.get(key).map_or(TEXT, |[r, g, b]| Color32::from_rgb(*r, *g, *b));
    let or = |key: &str, own: Color32| table.get(key).map_or(own, |[r, g, b]| Color32::from_rgb(*r, *g, *b));
    Colours { normal: colour("RSC_MM_TEXT_NORMAL"), highlighted: or("RSC_MM_TEXT_HIGHLIGHTED", ACCENT), pressed: or("RSC_MM_TEXT_PRESSED", FOCUS), version: colour("RSC_MM_TEXT_VERSION") }
}

/// Where a picture `size` pixels big that the main menu places at `at` (the art's pixels) is drawn: through the art's
/// crop and scale in `l` (the art `art_px` big)
pub fn art_place(l: &Layout, art_px: [u32; 2], at: [u32; 2], size: [u32; 2]) -> R {
    let (aw, ah) = (art_px[0] as f32, art_px[1] as f32);
    let (sx, sy) = (l.art.w / (l.art_uv.width() * aw), l.art.h / (l.art_uv.height() * ah));
    let x = l.art.x + (at[0] as f32 - l.art_uv.min.x * aw) * sx;
    let y = l.art.y + (at[1] as f32 - l.art_uv.min.y * ah) * sy;
    R::new(x, y, size[0] as f32 * sx, size[1] as f32 * sy)
}

/// Whether a picture (RGBA, keyed) shows nothing: every pixel clear, or all one colour
pub fn blank(px: &[u8]) -> bool {
    let mut px = px.chunks_exact(4);
    let Some(first) = px.next() else { return true };
    let clear = first[3] == 0;
    px.all(|p| if clear { p[3] == 0 } else { p == first })
}

/// HOME's menu: the entry with the focus and the one held down by the mouse
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub focus: usize,
    pub pressed: Option<usize>,
    /// Where the entries and the START prompt were drawn last (for the mouse; None: no START shown)
    pub rects: Vec<Rect>,
    pub start: Option<Rect>,
}

impl Page {
    /// The focus on `last` (the entry used last) when it is open, else on the first open entry (CAMPAIGN MODE)
    pub fn new(last: Option<usize>, open: &[bool]) -> Page {
        let focus = last.filter(|i| open.get(*i) == Some(&true)).or_else(|| open.iter().position(|o| *o)).unwrap_or(0);
        Page { focus, ..Page::default() }
    }

    /// Up and down move the focus over the open entries and stop at the ends; A (Enter) chooses the entry with the
    /// focus, which is given
    pub fn step(&mut self, open: &[bool], acts: &[Action]) -> Option<usize> {
        if open.get(self.focus) != Some(&true) {
            self.focus = Page::new(None, open).focus;
        }
        let mut chosen = None;
        for a in acts {
            match a {
                Action::Move(Dir::Up) => self.focus = (0..self.focus).rev().find(|i| open[*i]).unwrap_or(self.focus),
                Action::Move(Dir::Down) => self.focus = (self.focus + 1..open.len()).find(|i| open[*i]).unwrap_or(self.focus),
                Action::Confirm if open.get(self.focus) == Some(&true) => chosen = Some(self.focus),
                _ => {}
            }
        }
        chosen
    }
}

/// The menu font, the one the main menu's buttons are set in, and the line height egui's font stands in with when the
/// install has none
pub const MENU_FONT: &str = "IMPACT24_A";
pub const MENU_FONT_H: f32 = 24.0;

/// HOME's unit at a window `size`: its height over the design's
pub fn unit(size: [f32; 2]) -> f32 {
    size[1] / DESIGN_H
}

/// The focused entry's plate and the foot strip: black at these strengths
const PLATE_ALPHA: f32 = 0.67;
const FOOT_ALPHA: f32 = 0.63;
/// An entry that opens nothing yet: its colour at this strength, with this word after it
const COMING_ALPHA: f32 = 0.4;
const COMING: &str = "COMING";
/// The CONTINUE lines' strength of the text colour
const LINE_ALPHA: f32 = 0.9;
/// The foot strip's version line this far in, its prompts ending this far from the right and this far apart, a
/// prompt's label this far after its key, and the tooltip this far before them
const FOOT_LEFT: f32 = 24.0;
const FOOT_RIGHT: f32 = 32.0;
const PROMPT_GAP: f32 = 28.0;
const KEY_GAP: f32 = 8.0;
const TIP_GAP: f32 = 16.0;
/// COMING's text, at its listed OCRB size; the foot strip's lines and its prompts' labels in egui's font at this size,
/// with a floor
const FOOT_TEXT: u32 = 12;
const LABEL: f32 = 14.0;
/// START after the custom mission's CONTINUE line, this far after it
const START_GAP: f32 = 14.0;

/// HOME's colours: the game's main menu's (entries, the focused one, one held down, the version line)
#[derive(Clone, Copy, Debug)]
pub struct Colours {
    pub normal: Color32,
    pub highlighted: Color32,
    pub pressed: Color32,
    pub version: Color32,
}

/// What HOME draws with and shows this frame
pub struct HomeCtx<'a, 'b> {
    pub ink: &'a Ink<'b>,
    pub glyphs: &'a mut Glyphs,
    pub set: Set,
    pub art: Option<&'a egui::TextureHandle>,
    pub logo: Option<&'a egui::TextureHandle>,
    /// The publishers' pictures the install has (not blank), each at its place on the art (the art's pixels)
    pub publishers: &'a [(egui::TextureHandle, [u32; 2])],
    /// The face of the art (`face_for` its size)
    pub face: [u32; 4],
    /// The menu font's line at a scale of one, in points
    pub glyph_h: f32,
    /// The entries' words, and which open something now; an entry that is closed and `coming` opens nothing yet
    pub words: [String; ENTRIES],
    pub open: [bool; ENTRIES],
    pub coming: [bool; ENTRIES],
    /// The CONTINUE lines under CAMPAIGN MODE and CUSTOM MISSION
    pub lines: [Option<String>; 2],
    pub version: String,
    /// The text before the prompts: what the launcher has to say, else the focused entry's tooltip
    pub foot: String,
    /// Whether START plays a mission (one was played)
    pub can_start: bool,
    pub colours: Colours,
}

/// What HOME asks of the window
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeOut {
    Stay,
    Open(Screen),
    /// START: play the last custom mission again
    PlayLast,
    /// CREDITS chosen: the game's credits in rr
    Credits,
    /// QUIT chosen
    Quit,
    /// B (Esc), or a click on its prompt
    Back,
}

impl Page {
    /// Draws HOME and takes the frame's actions (`acts`: the pad's and the keys') and the mouse
    pub fn show(&mut self, c: &mut HomeCtx, ui: &egui::Ui, acts: &[Action]) -> HomeOut {
        let cx = c.ink.cx;
        let (ctx, p, u) = (&cx.ctx, &cx.p, cx.u);
        let win = ctx.content_rect();
        let size = [win.width(), win.height()];
        let px = |t: Option<&egui::TextureHandle>| t.map(|t| t.resolution().map(|v| v as u32)).unwrap_or([0, 0]);
        let art_px = c.art.map_or(BASE_ART, |t| px(Some(t)));
        let l = layout(size, art_px, px(c.logo), [c.lines[0].is_some(), c.lines[1].is_some()], c.face, c.glyph_h, ctx.pixels_per_point());
        let r = |r: &R| cx.rect(r);
        let mut out = HomeOut::Stay;

        // The mouse: the pointer over an entry moves the focus to it, a click chooses it
        let moved = ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
        self.pressed = None;
        self.rects = l.entries.iter().map(r).collect();
        let mut clicked = None;
        for (i, rect) in self.rects.iter().enumerate() {
            let resp = ui.interact(*rect, egui::Id::new(("home-entry", i)), egui::Sense::click());
            if !c.open[i] {
                continue;
            }
            if resp.hovered() && moved || crate::launcher::mouse::adopts(ui.ctx(), *rect) {
                self.focus = i;
            }
            if resp.is_pointer_button_down_on() {
                self.pressed = Some(i);
            }
            if resp.clicked() {
                self.focus = i;
                clicked = Some(i);
            }
        }
        let chosen = self.step(&c.open, acts).or(clicked);
        if acts.contains(&Action::Start) && c.can_start {
            out = HomeOut::PlayLast;
        }
        if acts.contains(&Action::Back) {
            out = HomeOut::Back;
        }
        if let Some(i) = chosen {
            out = match super::flow::entry(i) {
                Some(Entry::Open(s)) => HomeOut::Open(s),
                Some(Entry::Quit) => HomeOut::Quit,
                Some(Entry::Credits) => HomeOut::Credits,
                None => out,
            };
        }

        // The art, its right edge fading to black on wider windows, and the logo's letters
        // No art (a mod without it, files missing): the launcher's ground, the entries in its text colour
        p.rect_filled(win, 0.0, if c.art.is_some() { Color32::BLACK } else { BG });
        if let Some(t) = c.art {
            p.image(t.id(), r(&l.art), l.art_uv, Color32::WHITE);
        }
        let normal = if c.art.is_some() { c.colours.normal } else { TEXT };
        if let Some(f) = l.fade.filter(|_| c.art.is_some()) {
            let f = r(&f);
            let mut mesh = egui::epaint::Mesh::default();
            mesh.colored_vertex(f.left_top(), Color32::TRANSPARENT);
            mesh.colored_vertex(f.right_top(), Color32::BLACK);
            mesh.colored_vertex(f.right_bottom(), Color32::BLACK);
            mesh.colored_vertex(f.left_bottom(), Color32::TRANSPARENT);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            p.add(egui::Shape::mesh(mesh));
        }
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        if c.art.is_some() {
            for (t, at) in c.publishers {
                p.image(t.id(), r(&art_place(&l, art_px, *at, t.resolution().map(|v| v as u32))), whole, Color32::WHITE);
            }
        }
        if let Some(t) = c.logo {
            p.image(t.id(), r(&l.logo), whole, Color32::WHITE);
        }

        // The entries: the focused one on its plate, in the game's highlighted colour; closed ones dimmed
        let face = c.ink.face;
        let glyph = c.glyph_h * l.k as f32;
        for (i, e) in l.entries.iter().enumerate() {
            let at = r(e).min;
            let on = i == self.focus && c.open[i];
            if on {
                p.rect_filled(r(&l.plates[i]), 0.0, Color32::BLACK.gamma_multiply(PLATE_ALPHA));
            }
            let colour = match (c.open[i], self.pressed == Some(i), on) {
                (false, _, _) => normal.gamma_multiply(COMING_ALPHA),
                (true, true, _) => c.colours.pressed,
                (true, false, true) => c.colours.highlighted,
                _ => normal,
            };
            // The entry's words fit its row, COMING's room kept after them
            let coming = !c.open[i] && c.coming[i];
            let reserve = if coming { START_GAP * u + c.ink.text_w(FOOT_TEXT, COMING) } else { 0.0 };
            let word = ellipsize(&c.words[i], (r(e).width() - reserve).max(0.0), |t| face.named_width(ctx, p, MENU_FONT, l.k, glyph, t));
            face.draw_named(ctx, p, MENU_FONT, l.k, glyph, at, &word, colour);
            if coming {
                let w = face.named_width(ctx, p, MENU_FONT, l.k, glyph, &word);
                c.ink.say(FOOT_TEXT, Pos2::new(at.x + w + START_GAP * u, at.y + glyph - c.ink.face.height(ctx, FOOT_TEXT, u)), egui::Align::Min, COMING, colour);
            }
        }
        // The CONTINUE lines, START after the custom mission's when it has the focus
        for (i, line) in l.continue_lines.iter().enumerate() {
            let (Some(rect), Some(text)) = (line, &c.lines[i]) else { continue };
            let rect = r(rect);
            let font = egui::FontId::proportional(rect.height());
            let colour = TEXT.gamma_multiply(LINE_ALPHA);
            // START after the custom mission's line takes its room first; the line is cut to what is left
            let start = i == 1 && self.focus == 1 && c.can_start;
            let reserve = if start { START_GAP * u + super::prompts::width(c.ink, c.glyphs, c.set, Action::Start, binding(Action::Start).label) } else { 0.0 };
            let text = ellipsize(text, (rect.width() - reserve).max(0.0), |t| p.layout_no_wrap(t.to_string(), font.clone(), colour).size().x);
            let g = p.layout_no_wrap(text, font, colour);
            let w = g.size().x;
            p.galley(rect.min, g, colour);
            if start {
                let key_y = rect.center().y - super::prompts::KEYCAP_H * u / 2.0;
                super::prompts::draw(c.ink, c.glyphs, c.set, Pos2::new(rect.left() + w + START_GAP * u, key_y), Action::Start, binding(Action::Start).label, false);
            }
        }

        // The foot strip: the version line, the tooltip (or the launcher's word), the prompts
        let foot = r(&l.foot);
        p.rect_filled(foot, 0.0, Color32::BLACK.gamma_multiply(FOOT_ALPHA));
        let mut prompts: Vec<(Action, &str)> = vec![(Action::Confirm, "Open")];
        // Continue only beside its CONTINUE line (START with no line still says why it starts nothing)
        if c.can_start && c.lines[1].is_some() {
            prompts.push((Action::Start, "Continue"));
        }
        prompts.push((Action::Back, "Quit"));
        let mut x = foot.right() - FOOT_RIGHT * u;
        self.start = None;
        let label_font = egui::FontId::proportional((LABEL * u).max(LINE_FLOOR));
        for (act, label) in prompts {
            let g = p.layout_no_wrap(label.to_string(), label_font.clone(), BODY);
            let lw = g.size().x;
            let kw = super::prompts::width(c.ink, c.glyphs, c.set, act, binding(act).label);
            let w = kw + KEY_GAP * u + lw;
            x -= w;
            let hit = Rect::from_min_size(Pos2::new(x, foot.top()), egui::vec2(w, foot.height()));
            let key_y = foot.center().y - super::prompts::KEYCAP_H * u / 2.0;
            super::prompts::draw(c.ink, c.glyphs, c.set, Pos2::new(x, key_y), act, binding(act).label, false);
            p.galley(Pos2::new(x + kw + KEY_GAP * u, foot.center().y - g.size().y / 2.0), g, BODY);
            let resp = ui.interact(hit, egui::Id::new(("home-prompt", label)), egui::Sense::click());
            if resp.clicked() {
                out = match act {
                    Action::Start => HomeOut::PlayLast,
                    Action::Back => HomeOut::Back,
                    _ => match super::flow::entry(self.focus).filter(|_| c.open.get(self.focus) == Some(&true)) {
                        Some(Entry::Open(s)) => HomeOut::Open(s),
                        Some(Entry::Quit) => HomeOut::Quit,
                        Some(Entry::Credits) => HomeOut::Credits,
                        _ => out,
                    },
                };
            }
            if act == Action::Start {
                self.start = Some(hit);
            }
            x -= PROMPT_GAP * u;
        }
        // The version line from the left and the tooltip (or what the launcher has to say) ending before the prompts, each
        // cut to fit: the tooltip first, the version line in what is left
        let (left, right) = (foot.left() + FOOT_LEFT * u, x + PROMPT_GAP * u - TIP_GAP * u);
        let room = (right - left).max(0.0);
        let measure = |t: &str| p.layout_no_wrap(t.to_string(), label_font.clone(), TEXT).size().x;
        let tip = ellipsize(&c.foot, room, measure);
        let version = ellipsize(&c.version, (room - measure(&tip) - TIP_GAP * u).max(0.0), measure);
        let y = foot.center().y;
        p.text(Pos2::new(left, y), egui::Align2::LEFT_CENTER, &version, label_font.clone(), c.colours.version);
        p.text(Pos2::new(right, y), egui::Align2::RIGHT_CENTER, &tip, label_font.clone(), TEXT);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ART: [u32; 2] = [640, 480];
    const LOGO: [u32; 2] = [411, 216];
    /// IMPACT24's line, in its pixels
    const GLYPH: f32 = 26.0;

    fn wide(h: f32) -> [f32; 2] {
        [h * 16.0 / 9.0, h]
    }

    /// The face's columns, and its rows below the art's top crop, on the screen
    fn face_on_screen(l: &Layout, face: [u32; 4]) -> R {
        let uv = l.art_uv;
        let x = |px: u32| l.art.x + (px as f32 / ART[0] as f32 - uv.min.x) / uv.width() * l.art.w;
        let y = |px: u32| l.art.y + (px as f32 / ART[1] as f32 - uv.min.y) / uv.height() * l.art.h;
        let top = y(face[1]).max(l.art.y);
        R::new(x(face[0]), top, x(face[0] + face[2]) - x(face[0]), y(face[1] + face[3]) - top)
    }

    #[test]
    fn home_fits_every_size_of_the_addendum() {
        let sizes = [
            [1024.0, 768.0], [1280.0, 1024.0], [1280.0, 720.0], [1920.0, 1080.0], [2560.0, 1080.0],
            [2560.0, 1440.0], [3440.0, 1440.0], [3840.0, 2160.0], [5120.0, 1440.0],
        ];
        for size in sizes {
            for continues in [[false, false], [true, false], [true, true]] {
                let l = layout(size, ART, LOGO, continues, FACE, GLYPH, 1.0);
                let win = R::new(0.0, 0.0, size[0], size[1]);
                let at = format!("{size:?} {continues:?}");
                assert_eq!(l.entries.len(), ENTRIES, "{at}");
                assert_eq!(l.plates.len(), ENTRIES, "{at}");
                assert!(win.contains(&l.logo), "{at}: logo {:?}", l.logo);
                assert!(win.contains(&l.foot) && l.foot.w == size[0], "{at}: foot {:?}", l.foot);
                for (i, e) in l.entries.iter().enumerate() {
                    assert!(win.contains(e), "{at}: entry {i} {e:?} outside");
                    assert!(!e.overlaps(&l.logo), "{at}: entry {i} {e:?} under the logo {:?}", l.logo);
                    assert!(!e.overlaps(&l.foot), "{at}: entry {i} {e:?} under the foot strip");
                    assert!(win.contains(&l.plates[i]), "{at}: plate {i} {:?} outside", l.plates[i]);
                    for (j, o) in l.entries.iter().enumerate().skip(i + 1) {
                        assert!(!e.overlaps(o), "{at}: entries {i} and {j} overlap");
                    }
                }
                for c in l.continue_lines.iter().flatten() {
                    assert!(win.contains(c), "{at}: continue line {c:?} outside");
                }
                assert!(win.contains(&l.art), "{at}: art {:?}", l.art);
                let face = face_on_screen(&l, FACE);
                assert!(win.contains(&face), "{at}: face {face:?} outside");
                // The art is never cropped past the face's left edge
                assert!(l.art_uv.min.x * ART[0] as f32 <= FACE[0] as f32 + 0.01, "{at}: cropped into the face");
                // Wider than the art: black to the right and the art's right edge fades; else no fade
                let art_w = ART[0] as f32 * size[1] / (ART[1] as f32 - 22.0);
                if size[0] > art_w + 0.5 {
                    let f = l.fade.unwrap_or_else(|| panic!("{at}: no fade"));
                    assert!((f.right() - l.art.right()).abs() < 0.01 && (f.w - 0.15 * l.art.w).abs() < 0.01, "{at}: fade {f:?}");
                    assert_eq!(l.art_uv.min.x, 0.0, "{at}");
                } else {
                    assert!(l.fade.is_none(), "{at}: a fade on a window the art covers");
                }
            }
        }
    }

    #[test]
    fn the_menu_column_sits_in_a_16_9_box_on_wide_windows() {
        let l = layout([5120.0, 1440.0], ART, LOGO, [false, false], FACE, GLYPH, 1.0);
        let b = wide_box([5120.0, 1440.0]);
        assert!((l.entries[0].x - (b.x + 0.615 * b.w)).abs() < 0.01, "{:?}", l.entries[0]);
        assert!((l.logo.right() - (b.right() - 48.0 * 1440.0 / 1080.0)).abs() < 0.01, "{:?}", l.logo);
        let l = layout([1920.0, 1080.0], ART, LOGO, [false, false], FACE, GLYPH, 1.0);
        assert!((l.entries[0].x - 0.615 * 1920.0).abs() < 0.01 && (l.entries[0].y - 400.0).abs() < 0.01);
        assert!((l.logo.w - 411.0 * 1.7).abs() < 0.01 && (l.logo.y - 24.0).abs() < 0.01 && (l.logo.right() - (1920.0 - 48.0)).abs() < 0.01);
        assert!((l.foot.h - 52.0).abs() < 0.01 && (l.foot.bottom() - 1080.0).abs() < 0.01);
    }

    #[test]
    fn the_font_scale_is_floor_h_over_540() {
        for (h, k) in [(720.0, 1), (1080.0, 2), (1440.0, 2), (2160.0, 4), (480.0, 1)] {
            assert_eq!(layout(wide(h), ART, LOGO, [false, false], FACE, GLYPH, 1.0).k, k, "at {h}");
        }
    }

    #[test]
    fn a_continue_line_adds_22u() {
        let gap = |c: [bool; 2], i: usize| {
            let l = layout([1920.0, 1080.0], ART, LOGO, c, FACE, GLYPH, 1.0);
            l.entries[i + 1].y - l.entries[i].y
        };
        assert!((gap([false, false], 0) - 72.0).abs() < 0.01);
        assert!((gap([true, false], 0) - 94.0).abs() < 0.01);
        assert!((gap([true, false], 1) - 72.0).abs() < 0.01);
        assert!((gap([true, true], 1) - 94.0).abs() < 0.01);
        assert!((gap([true, true], 2) - 72.0).abs() < 0.01);
        let l = layout([1920.0, 1080.0], ART, LOGO, [false, true], FACE, GLYPH, 1.0);
        assert!(l.continue_lines[0].is_none());
        let c = l.continue_lines[1].expect("the custom mission's line");
        assert!(l.entries[1].contains(&c), "{c:?} in {:?}", l.entries[1]);
        // Half the scale's units: 720 high puts the second entry 72 x 720/1080 below the first
        let l = layout([1280.0, 720.0], ART, LOGO, [true, false], FACE, GLYPH, 1.0);
        assert!((l.entries[1].y - l.entries[0].y - 94.0 * 720.0 / 1080.0).abs() < 0.01);
    }

    #[test]
    fn logo_letters_keep_only_what_differs() {
        // The art is 3x2; the 2x2 logo sits at (1, 0)
        let bg: Vec<u8> = [[0, 0, 0, 255], [100, 100, 100, 255], [50, 60, 70, 255], [0, 0, 0, 255], [10, 10, 10, 255], [200, 200, 200, 255]]
            .concat();
        let logo: Vec<u8> = [
            [100, 141, 100, 255], // 41 off the art under it: the logo's
            [50, 60, 30, 255],    // 40 off: the art's
            [10, 10, 10, 255],    // the same: the art's
            [0, 0, 0, 0],         // the colour key, though far off the art: clear
        ]
        .concat();
        let out = logo_letters(&logo, &bg, 3, [1, 0], [2, 2]);
        assert_eq!(out.len(), 16);
        assert_eq!(&out[0..4], &[100, 141, 100, 255]);
        assert_eq!(out.chunks(4).skip(1).map(|p| p[3]).collect::<Vec<_>>(), vec![0, 0, 0]);
    }

    /// A line of the art as bright as the letter over it leaves no hole in the letter
    #[test]
    fn a_line_of_the_art_under_a_letter_leaves_no_hole_in_it() {
        let (w, h) = (9u32, 9u32);
        let white = [250u8, 250, 250, 255];
        let at = |x: u32, y: u32| (1..8).contains(&x) && (1..8).contains(&y);
        let mut logo = Vec::new();
        let mut bg = Vec::new();
        for y in 0..h {
            for x in 0..w {
                // The art's bright line runs across the whole picture, over and beside the letter
                let under = if y == 4 { white } else { [0, 0, 0, 255] };
                logo.extend(if at(x, y) { white } else { under });
                bg.extend(under);
            }
        }
        let out = logo_letters(&logo, &bg, w, [0, 0], [w, h]);
        let kept = |x: u32, y: u32| out[((y * w + x) * 4 + 3) as usize] != 0;
        assert!((2..7).all(|x| kept(x, 4)), "the letter is whole");
        assert!(!kept(0, 4) && !kept(8, 4) && !kept(0, 0), "the art beside it stays off");
    }

    /// The install's own pictures give the measured mask: 23111 of the logo's pixels, in the box
    /// x 40..407, y 8..172 of the logo picture. Skipped without the game's data.
    #[test]
    fn logo_letters_match_the_measured_mask() {
        let (Ok(logo), Ok(bg)) = (
            crate::rsb::read(std::path::Path::new("data/bitmap/mm_logo.rsb")),
            crate::rsb::read(std::path::Path::new("data/bitmap/mm_bg00.rsb")),
        ) else {
            eprintln!("SKIPPED: no data/bitmap/mm_logo.rsb or mm_bg00.rsb");
            return;
        };
        let key = crate::shell::tables::Tables::load(&crate::datapath::DataPath::plain(std::path::Path::new("."))).transparent();
        let out = logo_letters(&logo.to_rgba8_keyed_solid(key), &bg.to_rgba8_palette_solid(), bg.width, LOGO_AT, [logo.width, logo.height]);
        let kept: Vec<(u32, u32)> = out
            .chunks(4)
            .enumerate()
            .filter(|(_, p)| p[3] != 0)
            .map(|(i, _)| (i as u32 % logo.width, i as u32 / logo.width))
            .collect();
        let bx = (kept.iter().map(|p| p.0).min(), kept.iter().map(|p| p.0).max(), kept.iter().map(|p| p.1).min(), kept.iter().map(|p| p.1).max());
        assert_eq!(bx, (Some(40), Some(407), Some(8), Some(172)));
        // The measured mask is what differs from the art; the gaps filled in the letters come on top, and are few
        let (lw, rgba, art) = (logo.width, logo.to_rgba8_keyed_solid(key), bg.to_rgba8_palette_solid());
        let differs = |&(x, y): &(u32, u32)| {
            let p = &rgba[((y * lw + x) * 4) as usize..][..4];
            let q = &art[(((LOGO_AT[1] + y) * bg.width + LOGO_AT[0] + x) * 4) as usize..][..3];
            p.iter().zip(q).any(|(a, b)| a.abs_diff(*b) > LOGO_DIFF)
        };
        let measured = kept.iter().filter(|p| differs(p)).count();
        assert_eq!(measured, 23111);
        assert!(kept.len() - measured < measured / 10, "{} filled", kept.len() - measured);
    }

    #[test]
    fn the_continue_line_sits_under_the_glyph() {
        let l = layout([1920.0, 1080.0], ART, LOGO, [true, true], FACE, GLYPH, 1.0);
        for i in 0..2 {
            let c = l.continue_lines[i].expect("a line");
            assert!((c.y - (l.entries[i].y + GLYPH * 2.0 + 4.0)).abs() < 0.01, "{i}: {c:?} under {:?}", l.entries[i]);
            assert!((c.h - 16.0).abs() < 0.01);
        }
        // 720: the font at 1x, the line at its 12 px floor
        let l = layout([1280.0, 720.0], ART, LOGO, [true, false], FACE, GLYPH, 1.0);
        let c = l.continue_lines[0].unwrap();
        assert!((c.y - (l.entries[0].y + GLYPH + 4.0 * 720.0 / 1080.0)).abs() < 0.01, "{c:?}");
        assert!((c.h - 12.0).abs() < 0.01, "{c:?}");
        assert!(l.entries[0].contains(&c));
    }

    // The art's top rows are cut down to the face's top: the whole helmet shows
    #[test]
    fn the_art_is_cropped_to_the_faces_top() {
        let l = layout([1920.0, 1080.0], ART, LOGO, [false, false], FACE, GLYPH, 1.0);
        assert!((l.art_uv.min.y * ART[1] as f32 - 22.0).abs() < 0.001, "{:?}", l.art_uv);
        assert!((face_on_screen(&l, FACE).y - l.art.y).abs() < 0.01, "the face's top is the art's top row");
    }

    #[test]
    fn a_short_art_is_not_cropped_and_another_size_scales_the_face() {
        let l = layout([1920.0, 1080.0], [640, 22], LOGO, [false, false], FACE, GLYPH, 1.0);
        assert_eq!(l.art_uv.min.y, 0.0, "a picture 22 rows tall keeps every row");
        assert_eq!(face_for(BASE_ART), FACE);
        assert_eq!(face_for([1280, 960]), [174, 44, 350, 356]);
        assert_eq!(face_for([320, 240]), [43, 11, 87, 89]);
    }

    #[test]
    fn entries_never_overlap_on_short_windows() {
        for h in [300.0, 340.0, 389.0, 400.0, 480.0] {
            for continues in [[false, false], [true, true]] {
                let l = layout([h * 4.0 / 3.0, h], ART, LOGO, continues, FACE, GLYPH, 1.0);
                for (i, e) in l.entries.iter().enumerate() {
                    assert!(e.h >= GLYPH * l.k as f32, "{h} {continues:?}: entry {i} {e:?} shorter than its line");
                    if let Some(c) = l.continue_lines.get(i).copied().flatten() {
                        assert!(e.contains(&c), "{h}: line {c:?} outside {e:?}");
                    }
                    for o in l.entries.iter().skip(i + 1) {
                        assert!(!e.overlaps(o), "{h} {continues:?}: entries {i} and {o:?} overlap");
                    }
                }
            }
        }
    }

    #[test]
    fn the_foot_and_continue_lines_read_as_the_spec_says() {
        assert_eq!(version_line("1a2b3c", "Black Ops", 10), "OPEN-RSE 1a2b3c Black Ops, 10 mods on");
        assert_eq!(version_line("1a2b3c", "Black Ops", 1), "OPEN-RSE 1a2b3c Black Ops, 1 mod on");
        assert_eq!(campaign_line(Some(("Zed", "Operation Steel Wind", "Veteran"))), "Resume Zed: Operation Steel Wind, Veteran");
        assert_eq!(campaign_line(None), "Start a campaign");
        assert_eq!(custom_line("The Met", "Rogue Spear", "Assault", "Elite"), "Last: The Met, Rogue Spear \u{b7} Assault, Elite");
        assert_eq!(custom_line("Training Range", "", "Training", "Recruit"), "Last: Training Range, Training, Recruit");
    }

    #[test]
    fn home_focus_stops_at_the_ends_and_starts_on_campaign_mode() {
        let all = [true; ENTRIES];
        assert_eq!(Page::new(None, &all).focus, 0, "CAMPAIGN MODE first");
        assert_eq!(Page::new(Some(4), &all).focus, 4, "the entry used last");
        let mut some = all;
        some[1] = false;
        some[3] = false;
        assert_eq!(Page::new(Some(3), &some).focus, 0, "a closed entry used last: CAMPAIGN MODE");
        let mut p = Page::new(None, &some);
        assert_eq!(p.step(&some, &[Action::Move(Dir::Up)]), None);
        assert_eq!(p.focus, 0, "up stops at the top");
        p.step(&some, &[Action::Move(Dir::Down)]);
        assert_eq!(p.focus, 2, "closed entries are passed over");
        for _ in 0..12 {
            p.step(&some, &[Action::Move(Dir::Down)]);
        }
        assert_eq!(p.focus, ENTRIES - 1, "down stops at the bottom");
        p.step(&some, &[Action::Move(Dir::Up), Action::Move(Dir::Up), Action::Move(Dir::Up), Action::Move(Dir::Up)]);
        assert_eq!(p.focus, 2, "7, 6, 5, 4, then 2 past the closed 3");
        assert_eq!(p.step(&some, &[Action::Confirm]), Some(2), "A chooses the focused entry");
    }

    #[test]
    fn the_font_scale_follows_the_screens_pixels() {
        // 4K on a screen of two pixels a point: 1920x1080 points, the font at 4x as on a 4K screen of one
        assert_eq!(layout([1920.0, 1080.0], ART, LOGO, [false, false], FACE, GLYPH, 2.0).k, 4);
        assert_eq!(layout([3840.0, 2160.0], ART, LOGO, [false, false], FACE, GLYPH, 1.0).k, 4);
        assert_eq!(layout([1280.0, 720.0], ART, LOGO, [false, false], FACE, GLYPH, 1.5).k, 2);
        // The CONTINUE line still sits under the line as drawn: k font pixels of 1/ppp points each
        let l = layout([1920.0, 1080.0], ART, LOGO, [true, false], FACE, GLYPH / 2.0, 2.0);
        let c = l.continue_lines[0].unwrap();
        assert!((c.y - (l.entries[0].y + GLYPH / 2.0 * 4.0 + 4.0)).abs() < 0.01, "{c:?}");
    }

    #[test]
    fn a_cut_text_ends_in_an_ellipsis_and_fits() {
        let measure = |t: &str| t.chars().count() as f32 * 10.0;
        assert_eq!(ellipsize("short", 100.0, measure), "short");
        let cut = ellipsize("a much longer line than fits", 100.0, measure);
        assert!(cut.ends_with('\u{2026}') && measure(&cut) <= 100.0, "{cut:?}");
        assert_eq!(ellipsize("anything", 0.0, measure), "");
    }

    #[test]
    fn the_stand_in_menu_line_is_in_points() {
        assert_eq!(menu_line(Some(26.0), 2.0), 26.0, "the install's font is measured already");
        assert_eq!(menu_line(None, 1.0), MENU_FONT_H);
        assert_eq!(menu_line(None, 2.0), MENU_FONT_H / 2.0, "twice the size on a HiDPI screen");
    }

    #[test]
    fn a_missing_colour_table_gives_the_launchers_accent_and_focus() {
        let c = colours_of(&std::collections::HashMap::new());
        assert_eq!((c.normal, c.version), (TEXT, TEXT));
        assert_eq!((c.highlighted, c.pressed), (super::super::tokens::ACCENT, super::super::tokens::FOCUS));
        let table = std::collections::HashMap::from([("RSC_MM_TEXT_HIGHLIGHTED".to_string(), [1, 2, 3])]);
        assert_eq!(colours_of(&table).highlighted, Color32::from_rgb(1, 2, 3));
    }

    #[test]
    fn a_publishers_picture_sits_where_the_menu_places_it_on_the_art() {
        // A window the art fills uncropped at the side: the picture's place scales with the art
        let l = layout([1920.0, 1080.0], ART, LOGO, [false, false], FACE, GLYPH, 1.0);
        let s = l.art.h / (ART[1] as f32 - 22.0);
        let r = art_place(&l, ART, [19, 361], [100, 40]);
        assert!((r.x - (l.art.x + 19.0 * s)).abs() < 0.01 && (r.y - (361.0 - 22.0) * s).abs() < 0.01, "{r:?}");
        assert!((r.w - 100.0 * s).abs() < 0.01 && (r.h - 40.0 * s).abs() < 0.01, "{r:?}");
        assert!(blank(&[0, 0, 0, 0, 0, 0, 0, 0]), "all clear");
        assert!(blank(&[0, 0, 0, 255, 0, 0, 0, 255]), "all black");
        assert!(!blank(&[0, 0, 0, 255, 200, 10, 10, 255]));
    }
}
