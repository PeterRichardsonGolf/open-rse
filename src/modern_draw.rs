//! Draws the modern HUD (see `rogue_reborn::hud_modern` for where things go and
//! `rogue_reborn::hud_mask` for how they are made): words in the original's OCR-B fonts at whole
//! multiples of their pixels, health dots whose shapes differ as well as their colours, the
//! weapon's inventory picture, the coloured boxes behind the blocks, the stance figure, the
//! waypoint and the context icon. Everything carries one dark edge.
//!
//! The frameless HUD's figures are icons drawn in the text colour. The context icons and the
//! waypoint's arrow are addon art (`addons/hud/ctx`, `addons/hud/wp_arrow.png`) and the operator
//! box's stance figures too (`addons/hud/stance`), all read when the HUD is drawn: with a file
//! missing it is said once and a plain shape stands in (the plain figure, a plain disc, no context
//! icon). Credits for the addon art are in the addons folder. The weapon, grenade and gadget pictures
//! and the grenade glyphs are the
//! game's own, read from its data when the HUD is drawn.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use rogue_reborn::action_bar::{self, ActionBar, ModernRects};
use rogue_reborn::hud_mask::Mask;
use rogue_reborn::hud_modern::{
    B0, B1, CANVAS_SCALE, CAPTION_Y, CAP_L, CAP_M, CAP_P, CAP_S, CHIP_ICON, CTX_ICON, CTX_ORDER, CTX_OWN, DOT, DOT_IN, DOT_P, DOT_RING, DOT_STEP_P, DOT_STRIKE, FIG_ORIGIN,
    FIG_RING, FONTS, GAP, GROUP, Carried, Facts, Health, IconKey, ICON_BOX, MARGIN, ModernLayout, NADE_GLYPH, OBJECTIVE_W, PAD, PANEL_ALPHA, PANEL_LINE, PITCH, Place, Reach,
    Role, STANCE, STANCE_ICON, STATUS_B1, STATUS_PITCH, STRIP, T1, T1P, T2, T2P, T3, TEAM_PAD, TEAM_PITCH, TEXT_IN, TeamBlock, TextAlign, COLUMN_HALF, WP_ARROW_SIZE, WP_DIST_ALPHA,
    WP_DIST_TOP, WP_ACTION_GAP, WP_RING, WP_SIZE, WaypointFacts, KEEP_OUT_ALPHA, Stance, chip_glyph, fit_line, grenade_picture, inventory_picture, pick_for, team_fill,
    track_gaps, track_px,
};
use rogue_reborn::rsb;
use rogue_reborn::ui::font::Font;
use rogue_reborn::util::find_named;

use crate::opengl::*;

/// The text colour and its states: the game's own RSC_CW_DEFAULT, then dimmed (the magazines while
/// reloading), the dev line's, and the low-ammo red
const TEXT: [f32; 4] = [230.0 / 255.0, 230.0 / 255.0, 230.0 / 255.0, 1.0];
const TEXT_DIM: [f32; 4] = [TEXT[0], TEXT[1], TEXT[2], 128.0 / 255.0];
const TEXT_DEV: [f32; 4] = [TEXT[0], TEXT[1], TEXT[2], 200.0 / 255.0];
const LOW: [f32; 4] = [1.0, 80.0 / 255.0, 48.0 / 255.0, 1.0];
/// The stance box's fill and line
const BOX_FILL: [f32; 4] = [0.0, 0.0, 0.0, 90.0 / 255.0];
const BOX_LINE: [f32; 4] = [TEXT[0], TEXT[1], TEXT[2], 150.0 / 255.0];
/// The ring round the figure and the waypoint: black at 235
const RING_ALPHA: f32 = 235.0 / 255.0;

/// The stance figures as 128x128 alpha in hex text (see scripts/make_hud_icons.py)
const STAND: &str = include_str!("../assets/hud/stance_stand.hex");
const CROUCH: &str = include_str!("../assets/hud/stance_crouch.hex");
const FIGURE: usize = 128;
/// The waypoint's arrow, and the context icons, as 128x128 alpha
/// Where the waypoint's arrow and the context icons are, from the game's folder
const ARROW_FILE: &str = "addons/hud/wp_arrow.png";
const CTX_DIR: &str = "addons/hud/ctx";

/// Where the stance figures are, from the game's folder
pub const STANCE_DIR: &str = "addons/hud/stance";

/// More pictures than this cached and they are all dropped and made again as wanted
const CACHE_LIMIT: usize = 400;

/// A mask on the card: its ink, and the dark edge under it, as textures
#[derive(Clone, Copy)]
struct Entry {
    ink: u32,
    shadow: u32,
    w: i32,
    h: i32,
}

/// The waypoint's easing from frame to frame: its face's alpha, when it was last drawn, and
/// whether the dot was kept out of the crosshair's way
#[derive(Clone, Copy, Debug)]
struct Ease {
    alpha: f32,
    last: f32,
    kept: bool,
}

/// The modern HUD's fonts and pictures, loaded as they are first wanted
pub struct ModernArt {
    fonts: [OnceCell<Option<Font>>; 6],
    /// The original's action bar's font, IMPACT12_A
    impact: OnceCell<Option<Font>>,
    /// Inventory pictures and grenade glyphs as masks, by their name
    icons: RefCell<HashMap<String, Option<Rc<Mask>>>>,
    /// Everything drawn so far, as textures by what it is (text, size, edge width)
    cache: RefCell<HashMap<String, Option<Entry>>>,
    /// The stance figures' faces from the addons, by stance and whether the big pair is used
    stances: RefCell<HashMap<(Stance, bool), Option<Rc<Mask>>>>,
    /// The fire-mode bullets from the addons, by mode name
    firemodes: RefCell<HashMap<String, Option<Rc<Mask>>>>,
    warned: Cell<bool>,
    /// Each font's digits' ink height in its own pixels, 0 until measured
    inks: Cell<[f32; 6]>,
    ease: Cell<Ease>,
    /// Where the waypoint was drawn last, for the dump
    placed: Cell<Place>,
}

impl ModernArt {
    pub fn load() -> ModernArt {
        ModernArt {
            fonts: Default::default(),
            impact: OnceCell::new(),
            icons: RefCell::new(HashMap::new()),
            cache: RefCell::new(HashMap::new()),
            stances: RefCell::new(HashMap::new()),
            firemodes: RefCell::new(HashMap::new()),
            warned: Cell::new(false),
            inks: Cell::new([0.0; 6]),
            ease: Cell::new(Ease { alpha: 1.0, last: 0.0, kept: false }),
            placed: Cell::new(Place::None),
        }
    }

    /// A font's digits' solid ink height, measured once
    fn digit_ink(&self, i: usize) -> f32 {
        let mut all = self.inks.get();
        if all[i] == 0.0 {
            all[i] = self.font(i).map_or(1.0, rogue_reborn::hud_modern::digit_ink);
            self.inks.set(all);
        }
        all[i]
    }

    /// Where the waypoint was last drawn
    pub fn placed(&self) -> Place {
        self.placed.get()
    }

    /// The font of the original's action bar
    fn impact(&self) -> Option<&Font> {
        self.impact.get_or_init(|| Font::read(Path::new("data/font"), "IMPACT12_A").inspect_err(|e| eprintln!("{e:#}: no action bar label font")).ok()).as_ref()
    }

    fn font(&self, i: usize) -> Option<&Font> {
        self.fonts[i].get_or_init(|| Font::read(Path::new("data/font"), FONTS[i]).inspect_err(|e| eprintln!("{e:#}: no {} for the HUD", FONTS[i])).ok()).as_ref()
    }

    /// The picture of what is carried, as a mask cropped to its ink (or on its whole canvas)
    fn picture(&self, key: &IconKey, glyph: bool) -> Option<Rc<Mask>> {
        let name = match key {
            IconKey::Gun(f) => format!("gun:{f}"),
            IconKey::Grenade(n) if glyph => format!("glyph:{n}"),
            IconKey::Grenade(n) => format!("grenade:{n}"),
            IconKey::Item(n) => format!("item:{n}"),
        };
        self.icons.borrow_mut().entry(name).or_insert_with(|| load_picture(key, glyph, false).map(Rc::new)).clone()
    }

    fn canvas(&self, key: &IconKey) -> Option<Rc<Mask>> {
        let name = format!("canvas:{key:?}");
        self.icons.borrow_mut().entry(name).or_insert_with(|| load_picture(key, false, true).map(Rc::new)).clone()
    }

    /// The magazine strip's glyph, stacked twice
    fn strip(&self) -> Option<Rc<Mask>> {
        self.icons.borrow_mut().entry("strip".to_string()).or_insert_with(|| {
            let tex = rsb::read(&find_named(Path::new("data/bitmap"), "act_inv_9mmclip.rsb")?).ok()?;
            let g = Mask::from_item_glyph(&tex.to_rgba8(), tex.width as usize, tex.height as usize);
            (!g.is_empty()).then(|| Rc::new(g.stacked_over(&g)))
        }).clone()
    }

    /// An addon picture's alpha as a mask cropped to its ink; none, said once, when it is missing
    fn addon_mask(&self, id: &str, file: &str) -> Option<Rc<Mask>> {
        self.icons.borrow_mut().entry(id.to_string()).or_insert_with(|| {
            match read_png_alpha(Path::new(file)) {
                Ok(m) => Some(Rc::new(m.cropped_to_ink(32))).filter(|m| !m.is_empty()),
                Err(e) => {
                    eprintln!("no HUD picture {file} ({e}): a plain shape stands in");
                    None
                }
            }
        }).clone()
    }

    /// The fire mode's bullets (`SINGLE`, `BURST`, `AUTO`) from the addons, on the strip's whole canvas; none
    /// (said once) when the file is missing, and the weapon box keeps its magazine stack and the word
    fn firemode(&self, mode: &str) -> Option<Rc<Mask>> {
        let name = mode.to_ascii_lowercase();
        self.firemodes.borrow_mut().entry(name.clone()).or_insert_with(|| {
            let dir = "addons/hud/firemode";
            let file = [format!("{dir}/{name}@2x.png"), format!("{dir}/{name}.png")].into_iter().find(|f| Path::new(f).exists());
            match file.as_deref().map(|f| read_png_alpha(Path::new(f))) {
                Some(Ok(m)) => Some(Rc::new(m)),
                other => {
                    if !self.warned.replace(true) {
                        eprintln!("no fire mode picture for {name} ({}): the weapon box keeps its magazine stack", other.map_or("not found".to_string(), |r| r.err().unwrap_or_default()));
                    }
                    None
                }
            }
        }).clone()
    }

    /// The stance figure's face from the addons: the big pair at a high scale; none when the files
    /// are missing (said once)
    fn stance_face(&self, stance: Stance, big: bool) -> Option<Rc<Mask>> {
        self.stances.borrow_mut().entry((stance, big)).or_insert_with(|| {
            let file = format!("{STANCE_DIR}/{}-face{}.png", stance.name(), if big { "@2x" } else { "" });
            match read_png_alpha(Path::new(&file)) {
                Ok(m) => Some(Rc::new(m)),
                Err(e) => {
                    if !self.warned.replace(true) {
                        eprintln!("no stance figure ({file}: {e}): the operator box keeps its plain figure");
                    }
                    None
                }
            }
        }).clone()
    }

    /// The texture pair for the mask `make` builds, cached under `key`; `shadow` makes the dark
    /// edge under it, on a canvas `pad` bigger on every side
    fn entry_with(&self, key: String, make: impl FnOnce() -> Mask, shadow: impl FnOnce(&Mask) -> Mask) -> Option<Entry> {
        if let Some(e) = self.cache.borrow().get(&key) {
            return *e;
        }
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= CACHE_LIMIT {
            for e in cache.values().flatten() {
                unsafe { glDeleteTextures(2, [e.ink, e.shadow].as_ptr()) };
            }
            cache.clear();
        }
        let mask = make();
        let made = (!mask.is_empty()).then(|| {
            let ink: Vec<u8> = mask.a.iter().flat_map(|&a| [255, 255, 255, a]).collect();
            let edge = shadow(&mask);
            let shadow: Vec<u8> = edge.a.iter().flat_map(|&a| [0, 0, 0, a]).collect();
            Some(Entry { ink: upload_rgba_to_gl(mask.w as u32, mask.h as u32, &ink)?, shadow: upload_rgba_to_gl(edge.w as u32, edge.h as u32, &shadow)?, w: mask.w as i32, h: mask.h as i32 })
        }).flatten();
        cache.insert(key, made);
        made
    }

    /// With the HUD's edge (a ring and a drop shadow, `d` pixels)
    fn entry(&self, key: String, d: usize, make: impl FnOnce() -> Mask) -> Option<Entry> {
        self.entry_with(key, make, |m| m.edge(d))
    }

    /// With a ring of radius `r` pixels made by disc dilation, black at 235
    fn entry_ringed(&self, key: String, r: usize, make: impl FnOnce() -> Mask) -> Option<Entry> {
        self.entry_with(key, make, |m| {
            let mut d = m.dilated(r);
            for a in d.a.iter_mut() {
                *a = (*a as f32 * RING_ALPHA).round() as u8;
            }
            d
        })
    }
}

/// An addon PNG's alpha channel as a mask
fn read_png_alpha(path: &Path) -> Result<Mask, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut reader = png_reader::Decoder::new(std::io::BufReader::new(file)).read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("too big")?];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (info.width as usize, info.height as usize);
    let a = match info.color_type {
        png_reader::ColorType::Rgba => buf.chunks_exact(4).take(w * h).map(|p| p[3]).collect(),
        png_reader::ColorType::GrayscaleAlpha => buf.chunks_exact(2).take(w * h).map(|p| p[1]).collect(),
        other => return Err(format!("{other:?} has no alpha")),
    };
    Ok(Mask { w, h, a })
}

/// A picture of a gun, grenade or gadget from the game's data: for a grenade chip, the small glyph
/// the original's inventory uses, else the inventory picture, cropped to its ink or (`canvas`) whole
fn load_picture(key: &IconKey, glyph: bool, canvas: bool) -> Option<Mask> {
    let kit = Path::new("data/kit");
    let bitmaps = Path::new("data/bitmap");
    let read = |file: &str| rsb::read(&find_named(bitmaps, file)?).inspect_err(|e| eprintln!("{e:#}")).ok();
    if let (true, IconKey::Grenade(n)) = (glyph, key) {
        if let Some(tex) = chip_glyph(n).and_then(read) {
            return Some(Mask::from_item_glyph(&tex.to_rgba8(), tex.width as usize, tex.height as usize));
        }
    }
    let file = match key {
        IconKey::Gun(f) => {
            let path = find_named(kit, &format!("{f}.wpn"))?;
            inventory_picture(&String::from_utf8_lossy(&std::fs::read(path).ok()?))?
        }
        IconKey::Grenade(n) | IconKey::Item(n) => grenade_picture(kit, n)?,
    };
    let tex = read(&file)?;
    Some(if canvas {
        Mask::from_inventory_canvas(&tex.to_rgba8(), tex.width as usize, tex.height as usize)
    } else {
        Mask::from_inventory_picture(&tex.to_rgba8(), tex.width as usize, tex.height as usize)
    })
}

/// A line of a font as a mask: each glyph's lit columns, side by side as the font lays them out,
/// with `track` extra columns after each letter that is not beside a space
fn text_mask(font: &Font, text: &str, track: usize) -> Mask {
    let (cw, h) = (font.cell[0], font.cell[1]);
    let width = font.width(text).ceil() as usize + track * track_gaps(text);
    let mut m = Mask::new(width, h);
    let chars: Vec<char> = text.chars().collect();
    let mut extra = 0usize;
    for (i, (cell, left, gw, at)) in font.layout(text).into_iter().enumerate() {
        for y in 0..h {
            for x in 0..gw {
                let (dx, src) = (at as usize + extra + x, font.coverage[(cell * h + y) * cw + left + x]);
                if dx < m.w {
                    m.a[y * m.w + dx] = m.a[y * m.w + dx].max(src);
                }
            }
        }
        if chars[i] != ' ' && chars.get(i + 1).is_some_and(|&c| c != ' ') {
            extra += track;
        }
    }
    m
}

fn figure(crouched: bool) -> Mask {
    Mask::from_hex(if crouched { CROUCH } else { STAND }, FIGURE, FIGURE).cropped_to_ink(32)
}

fn blit(tex: u32, x: i32, y: i32, w: i32, h: i32, c: [f32; 4]) {
    unsafe {
        glEnable(GL_TEXTURE_2D);
        glBindTexture(GL_TEXTURE_2D, tex);
        glColor4f(c[0], c[1], c[2], c[3]);
        glBegin(GL_QUADS);
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            glTexCoord2f(u, v);
            glVertex3f((x as f32) + u * w as f32, (y as f32) + v * h as f32, 0.0);
        }
        glEnd();
        glDisable(GL_TEXTURE_2D);
    }
}

fn fill(x: i32, y: i32, w: i32, h: i32, c: [f32; 4]) {
    unsafe {
        glDisable(GL_TEXTURE_2D);
        glColor4f(c[0], c[1], c[2], c[3]);
        glBegin(GL_QUADS);
        for (dx, dy) in [(0, 0), (w, 0), (w, h), (0, h)] {
            glVertex3f((x + dx) as f32, (y + dy) as f32, 0.0);
        }
        glEnd();
    }
}

/// Draws in device pixels with the layout's scale
struct Pen<'a> {
    art: &'a ModernArt,
    /// Pixels to a unit
    s: f32,
    /// The edge's width in pixels
    d: usize,
    /// The dots being drawn are on a red box: a dead one's strike is then in the text colour
    on_red: std::cell::Cell<bool>,
}

impl Pen<'_> {
    fn new<'a>(art: &'a ModernArt, layout: &ModernLayout) -> Pen<'a> {
        Pen { art, s: layout.scale, d: (layout.scale / 1.8).round().max(1.0) as usize, on_red: Default::default() }
    }

    fn px(&self, u: f32) -> i32 {
        (u * self.s).round() as i32
    }

    /// A mask drawn with its edge, its top left at (x, y) pixels
    fn stamp(&self, e: Entry, x: i32, y: i32, color: [f32; 4]) {
        let d = self.d as i32;
        blit(e.shadow, x - d, y - d, e.w + 2 * d, e.h + 2 * d, [0.0, 0.0, 0.0, 1.0]);
        blit(e.ink, x, y, e.w, e.h, color);
    }

    /// A mask drawn with its ring of `r` pixels at `ring` alpha (the ring's alpha is in its pixels)
    fn stamp_ringed(&self, e: Entry, x: i32, y: i32, r: i32, color: [f32; 4], ring: f32) {
        blit(e.shadow, x - r, y - r, e.w + 2 * r, e.h + 2 * r, [0.0, 0.0, 0.0, ring]);
        blit(e.ink, x, y, e.w, e.h, color);
    }

    /// The font and size of the weapon box's rounds, from the digits' real ink
    fn rounds_pick(&self) -> rogue_reborn::hud_modern::FontPick {
        rogue_reborn::hud_modern::rounds_pick(self.s, &|i| self.art.digit_ink(i))
    }

    /// How wide `text` is in a font and size already picked, in units
    fn width_picked(&self, p: rogue_reborn::hud_modern::FontPick, text: &str) -> f32 {
        self.art.font(p.font).map_or(0.0, |f| (f.width(text) * p.scale).round() / self.s)
    }

    /// How wide `text` is in role `role`, in units
    fn width(&self, role: Role, text: &str) -> f32 {
        rogue_reborn::hud_modern::text_width(text, role, self.s, &|i, t| self.art.font(i).map_or(0.0, |f| f.width(t)))
    }

    /// A line of words in `role`, its baseline at `base` units, set against `x` units; one that is
    /// wider than `fit` units is drawn smaller, then cut at a word (a tracked role never is: its box
    /// widens). Returns the width drawn, in units.
    fn text(&self, role: Role, text: &str, x: f32, base: f32, align: TextAlign, color: [f32; 4], fit: Option<f32>) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let tracked = role.tracked();
        let (p, shown) = if tracked {
            (pick_for(role, self.s), text.to_string())
        } else {
            let width = |i: usize, t: &str| self.art.font(i).map_or(0.0, |f| f.width(t));
            fit_line(text, role, self.s, fit.unwrap_or(f32::INFINITY), &width)
        };
        self.draw_picked(p, &shown, tracked, x, base, align, color)
    }

    /// A line in a font and size already picked
    fn draw_picked(&self, p: rogue_reborn::hud_modern::FontPick, shown: &str, tracked: bool, x: f32, base: f32, align: TextAlign, color: [f32; 4]) -> f32 {
        let Some(font) = self.art.font(p.font) else { return 0.0 };
        let track = if tracked { track_px(self.s, p.scale) } else { 0 };
        let key = format!("t:{}:{:.3}:{}:{}:{}", p.font, p.scale, self.d, track, shown);
        let Some(e) = self.art.entry(key, self.d, || {
            let m = text_mask(font, shown, track);
            if p.crisp() { m.replicated(p.scale as usize) } else { m.resized((m.w as f32 * p.scale).round() as usize, (m.h as f32 * p.scale).round() as usize) }
        }) else { return 0.0 };
        let left = match align {
            TextAlign::Left => self.px(x),
            TextAlign::Centre => (x * self.s - e.w as f32 / 2.0).round() as i32,
            TextAlign::Right => (x * self.s - e.w as f32).round() as i32,
        };
        self.stamp(e, left, (base * self.s - p.baseline_px()).round() as i32, color);
        e.w as f32 / self.s
    }

    /// A picture fitted into `box_u` units, its bottom on `bottom`, its left at `left` units or its
    /// middle at `middle`. Returns its size in units.
    fn picture(&self, id: &str, mask: &Mask, bottom: f32, left: Option<f32>, middle: f32, box_u: [f32; 2], degrees: f32, color: [f32; 4]) -> [f32; 2] {
        let key = format!("p:{id}:{:.2}x{:.2}:{degrees}:{}", box_u[0] * self.s, box_u[1] * self.s, self.d);
        let Some(e) = self.art.entry(key, self.d, || mask.fitted(box_u[0] * self.s, box_u[1] * self.s).rotated(degrees)) else { return [0.0, 0.0] };
        let x = match left {
            Some(l) => self.px(l),
            None => (middle * self.s - e.w as f32 / 2.0).round() as i32,
        };
        self.stamp(e, x, self.px(bottom) - e.h, color);
        [e.w as f32 / self.s, e.h as f32 / self.s]
    }

    /// A picture fitted into `box_u`, centred on (`cx`, `cy`) units
    fn picture_centred(&self, id: &str, mask: &Mask, cx: f32, cy: f32, box_u: [f32; 2], color: [f32; 4]) {
        let k = (box_u[0] * self.s / mask.w as f32).min(box_u[1] * self.s / mask.h as f32);
        let h = (mask.h as f32 * k).round() / self.s;
        self.picture(id, mask, cy + h / 2.0, None, cx, box_u, 0.0, color);
    }

    /// An inventory canvas drawn at `scale` units to a pixel of it, cropped to its ink, the ink's
    /// middle at `middle` units and its bottom on `bottom` (the weapon box's one scale for every gun)
    fn canvas_picture(&self, id: &str, mask: &Mask, scale: f32, middle: f32, bottom: f32) {
        let k = scale * self.s;
        let key = format!("c:{id}:{k:.3}:{}", self.d);
        let Some(e) = self.art.entry(key, self.d, || {
            mask.resized((mask.w as f32 * k).round().max(1.0) as usize, (mask.h as f32 * k).round().max(1.0) as usize).cropped_to_ink(32)
        }) else { return };
        self.stamp(e, (middle * self.s - e.w as f32 / 2.0).round() as i32, self.px(bottom) - e.h, TEXT);
    }

    /// A health dot of `diameter` units centred at (`cx`, `cy`) units
    fn dot_sized(&self, cx: f32, cy: f32, health: Health, diameter: f32) {
        let (shape, d) = (health.shape(), diameter * self.s);
        let key = format!("d:{shape:?}:{d:.2}:{}", self.d);
        let Some(e) = self.art.entry(key, self.d, || Mask::dot(shape, d, DOT_RING * self.s, DOT_STRIKE * self.s)) else { return };
        let [r, g, b] = health.color();
        let (x, y) = ((cx * self.s - e.w as f32 / 2.0).round() as i32, (cy * self.s - e.h as f32 / 2.0).round() as i32);
        self.stamp(e, x, y, [r, g, b, 1.0]);
        // Red on a red box: the strike alone again over it in the text colour
        if health == Health::Dead && self.on_red.get() {
            let key = format!("ds:{d:.2}:{}", self.d);
            if let Some(s) = self.art.entry(key, self.d, || Mask::dot(rogue_reborn::hud_mask::DotShape::StrikeOnly, d, DOT_RING * self.s, DOT_STRIKE * self.s)) {
                self.stamp(s, x, y, TEXT);
            }
        }
    }

    /// A health dot centred at (`cx`, `cy`) units
    fn dot(&self, cx: f32, cy: f32, health: Health) {
        self.dot_sized(cx, cy, health, DOT);
    }

    /// A row of dots `step` apart, middle at `cx`
    fn dots_of(&self, cx: f32, cy: f32, healths: &[Health], step: f32, diameter: f32) {
        let x0 = cx - step * (healths.len() as f32 - 1.0) / 2.0;
        for (i, h) in healths.iter().enumerate() {
            self.dot_sized(x0 + i as f32 * step, cy, *h, diameter);
        }
    }

    /// A row of dots, middle at `cx`
    fn dots(&self, cx: f32, cy: f32, healths: &[Health]) {
        self.dots_of(cx, cy, healths, rogue_reborn::hud_modern::DOT_STEP, DOT);
    }

    /// A box in units from the corners [x0, y0, x1, y1]: its team's fill at the boxes' alpha and a
    /// thin light line
    fn boxed(&self, r: [f32; 4], team: u32) {
        let [fr, fg, fb] = team_fill(team);
        let (x0, y0, x1, y1) = (self.px(r[0]), self.px(r[1]), self.px(r[2]), self.px(r[3]));
        let d = self.d as i32;
        fill(x0, y0, x1 - x0, y1 - y0, [fr as f32 / 255.0, fg as f32 / 255.0, fb as f32 / 255.0, PANEL_ALPHA as f32 / 255.0]);
        let line = [PANEL_LINE[0] as f32 / 255.0, PANEL_LINE[1] as f32 / 255.0, PANEL_LINE[2] as f32 / 255.0, PANEL_LINE[3] as f32 / 255.0];
        for (x, y, w, h) in [(x0, y0, x1 - x0, d), (x0, y1 - d, x1 - x0, d), (x0, y0 + d, d, y1 - y0 - 2 * d), (x1 - d, y0 + d, d, y1 - y0 - 2 * d)] {
            fill(x, y, w, h, line);
        }
    }

    /// A thin line of the boxes' weight and alpha: horizontal from `a` to `b` units at `at`, or
    /// vertical (`vertical`) from `a` to `b` down at `at`; its middle on `at`
    fn line(&self, vertical: bool, at: f32, a: f32, b: f32) {
        let d = self.d as i32;
        let line = [PANEL_LINE[0] as f32 / 255.0, PANEL_LINE[1] as f32 / 255.0, PANEL_LINE[2] as f32 / 255.0, PANEL_LINE[3] as f32 / 255.0];
        let c = (at * self.s - d as f32 / 2.0).round() as i32;
        if vertical {
            fill(c, self.px(a), d, self.px(b) - self.px(a), line);
        } else {
            fill(self.px(a), c, self.px(b) - self.px(a), d, line);
        }
    }
}

/// The count row, the name and the picture of what is in hand, in the left column. Returns where
/// the count row ends (units) and how wide the picture is, for the chip.
fn carried(pen: &Pen, layout: &ModernLayout, art: &ModernArt, c: &Carried, id: &str) -> (f32, f32) {
    let (lx, align) = layout.left_column();
    let has_count = !c.count.is_empty();
    let name_base = if has_count { B1 } else { B0 };
    let mut row_end = 0.0;
    if has_count {
        // Reloading says so in place of the rounds, and the magazines dim
        let (role, rounds, color) = if c.reloading { (Role::M, "RELOAD", TEXT) } else { (Role::C, c.count.as_str(), if c.low { LOW } else { TEXT }) };
        let cw = pen.width(role, rounds);
        let mags = c.mags.as_deref();
        let mw = mags.map_or(0.0, |m| pen.width(Role::M, m));
        let gap = if mags.is_some() { GROUP } else { 0.0 };
        let left = match align {
            TextAlign::Left => lx,
            _ => lx - (cw + gap + mw) / 2.0,
        };
        pen.text(role, rounds, left, B0, TextAlign::Left, color, None);
        if let Some(m) = mags {
            pen.text(Role::M, m, left + cw + gap, B0, TextAlign::Left, if c.reloading { TEXT_DIM } else { TEXT }, None);
        }
        row_end = left + cw + gap + mw;
        // The fire mode hangs off the row's end; a low magazine says LOW in its place
        if !c.reloading && mags.is_some() {
            let word = if c.low { Some(("LOW", LOW)) } else { c.mode.map(|m| (m, TEXT)) };
            if let Some((word, color)) = word {
                row_end += GROUP + pen.text(Role::L, word, row_end + GROUP, B0, TextAlign::Left, color, None);
            }
        }
    }
    pen.text(Role::L, &c.name, lx, name_base, align, TEXT, Some(2.0 * COLUMN_HALF));
    let bottom = name_base - CAP_L - GAP;
    let mut picture_w = 0.0;
    if let Some(mask) = c.icon.as_ref().and_then(|k| art.picture(k, false)) {
        let [w, _] = pen.picture(id, &mask, bottom, (align == TextAlign::Left).then_some(lx), lx, ICON_BOX, 0.0, TEXT);
        picture_w = w;
    }
    (row_end, picture_w)
}

fn chip(pen: &Pen, layout: &ModernLayout, art: &ModernArt, c: &Carried, row_end: f32, picture_w: f32) {
    let x = layout.chip_x(picture_w, row_end);
    if let Some((key, mask)) = c.icon.as_ref().and_then(|k| art.picture(k, true).map(|m| (k, m))) {
        let id = format!("chip:{key:?}");
        pen.picture(&id, &mask, B1 - CAP_L - GAP, Some(x), x, CHIP_ICON, 0.0, TEXT);
    }
    pen.text(Role::L, &c.name, x, B1, TextAlign::Left, TEXT, None);
    pen.text(Role::M, &format!("x {}", c.count), x, B0, TextAlign::Left, TEXT, None);
}

fn other_team(pen: &Pen, layout: &ModernLayout, t: &TeamBlock, k: usize) {
    let (x, align) = layout.right_text();
    let off = TEAM_PITCH * k as f32;
    let fit = Some(2.0 * COLUMN_HALF);
    pen.text(Role::L, &t.state, x, B0 - off, align, TEXT, fit);
    pen.dots(layout.right_dots_middle(t.members.len()), B0 - off - CAP_L - GAP - DOT / 2.0, &t.members);
    pen.text(Role::L, &t.name, x, B1 - off, align, TEXT, fit);
}

fn begin(w: i32, h: i32) {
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
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
    }
}

fn end() {
    unsafe {
        glLoadIdentity();
        glDisable(GL_BLEND);
        glDisable(GL_TEXTURE_2D);
        glColor4f(1.0, 1.0, 1.0, 1.0);
        glEnable(GL_DEPTH_TEST);
    }
}

/// The player's stance figure in the operator box, from the addon art: the face at draw size, ringed
/// by a disc dilation of 1 unit, its frame's top left at the plan's place. False when the art is
/// missing (the caller draws today's figure).
fn stance_figure(pen: &Pen, layout: &ModernLayout, art: &ModernArt, stance: Stance) -> bool {
    let big = pen.s > 2.7;
    let Some(face) = art.stance_face(stance, big) else { return false };
    let native = if big { 3.6 } else { 1.8 };
    let k = pen.s / native;
    let r = (FIG_RING * pen.s).round().max(1.0) as usize;
    let key = format!("fig:{}:{k:.3}:{r}", stance.name());
    let Some(e) = art.entry_ringed(key, r, || face.resized((face.w as f32 * k).round().max(1.0) as usize, (face.h as f32 * k).round().max(1.0) as usize)) else { return false };
    let (x, y) = (pen.px(layout.left() + FIG_ORIGIN[0]), pen.px(FIG_ORIGIN[1]));
    pen.stamp_ringed(e, x, y, r as i32, [TEXT[0], TEXT[1], TEXT[2], 1.0], RING_ALPHA);
    true
}

/// The weapon box's contents on its grid: the gun's picture, name, the rounds group, the magazine
/// strip, then the item's section behind the thin line when one is carried
fn weapon_panel(pen: &Pen, layout: &ModernLayout, art: &ModernArt, facts: &Facts, g: &rogue_reborn::hud_modern::WeaponGrid) {
    let c = &facts.in_hand;
    let l = layout.left();
    if let Some(mask) = c.icon.as_ref().and_then(|k| art.canvas(k)) {
        pen.canvas_picture(&format!("{:?}", c.icon), &mask, CANVAS_SCALE, g.gx, g.pic_base);
    }
    pen.text(Role::P, &c.name, g.gx, g.b1, TextAlign::Centre, TEXT, None);
    // The strip, at the left, for a gun with magazines
    let mut strip_w = 0.0;
    let mut has_bullets = false;
    if c.mags.is_some() {
        // The fire mode's bullets (one, three, or the full stack) take the strip; without them the magazine stack
        // and the mode's word
        let bullets = c.mode.and_then(|m| art.firemode(m).map(|k| (m, k)));
        if let Some((m, mask)) = bullets.as_ref() {
            let [w, _] = pen.picture(&format!("fm:{m}"), mask, g.b0, Some(l + PAD), 0.0, STRIP, 0.0, TEXT);
            strip_w = w;
        } else if let Some(mask) = art.strip() {
            let [w, _] = pen.picture("strip", &mask, g.b0, Some(l + PAD), 0.0, STRIP, 0.0, TEXT);
            strip_w = w;
        }
        has_bullets = bullets.is_some();
    }
    if !c.count.is_empty() {
        let (rounds, color) = if c.reloading { ("RELOAD", TEXT) } else { (c.count.as_str(), if c.low { LOW } else { TEXT }) };
        let rp = pen.rounds_pick();
        let wr = if c.reloading { pen.width(Role::M, rounds) } else { pen.width_picked(rp, rounds) };
        let mags = c.mags.as_deref();
        let wm = mags.map_or(0.0, |m| pen.width(Role::M, m));
        // The fire mode (or LOW) hangs off the group's end, and drops out if the group does not fit
        let word = if c.reloading || mags.is_none() { None } else if c.low { Some(("LOW", LOW)) } else if has_bullets { None } else { c.mode.map(|m| (m, TEXT)) };
        let wo = word.map_or(0.0, |(t, _)| pen.width(Role::L, t));
        let base = wr + if mags.is_some() { 4.0 + wm } else { 0.0 };
        let (lo, hi) = (l + PAD + strip_w + rogue_reborn::hud_modern::STRIP_CLEAR, g.gun_right - PAD);
        let with_mode = word.is_some() && base + GROUP + wo <= hi - lo;
        let group = if with_mode { base + GROUP + wo } else { base };
        let x = (g.gx - group / 2.0).min(hi - group).max(lo);
        let mut at = x + if c.reloading { pen.text(Role::M, rounds, x, g.b0, TextAlign::Left, color, None) } else { pen.draw_picked(rp, rounds, false, x, g.b0, TextAlign::Left, color) };
        if let Some(m) = mags {
            at += 4.0;
            at += pen.text(Role::M, m, at, g.b0, TextAlign::Left, if c.reloading { TEXT_DIM } else { TEXT }, None);
        }
        if let (true, Some((t, color))) = (with_mode, word) {
            pen.text(Role::L, t, at + GROUP, g.b0, TextAlign::Left, color, None);
        }
    }
    // The item: its glyph over the divider's cell, its count on the rounds' baseline
    match (&facts.grenade, g.item_x) {
        (Some(n), Some(nx)) => {
            if let Some((key, mask)) = n.icon.as_ref().and_then(|k| art.picture(k, true).map(|m| (k, m))) {
                pen.picture_centred(&format!("item:{key:?}"), &mask, nx, g.cell_mid, NADE_GLYPH, TEXT);
            }
            pen.text(Role::M, &format!("x {}", n.count), nx, g.b0, TextAlign::Centre, TEXT, None);
        }
        _ => {}
    }
    // The divider, in two parts round the line so the crossing is drawn once
    let right = g.boxed[2];
    match g.line_x {
        Some(xv) => {
            let half = pen.d as f32 / pen.s / 2.0;
            pen.line(false, g.div, 0.0, xv - half);
            pen.line(false, g.div, xv + half, right);
            pen.line(true, xv, g.boxed[1], g.boxed[3]);
        }
        None => pen.line(false, g.div, 0.0, right),
    }
}

/// Draws the waypoint: a dot on the point or an arrow toward it, with its words. Returns where it
/// was put.
fn waypoint(pen: &Pen, layout: &ModernLayout, art: &ModernArt, wp: &WaypointFacts, blocks: &[[f32; 4]]) -> Place {
    let dist = rogue_reborn::waypoint::distance_text(wp.dist);
    let action = wp.action.as_deref();
    let word_w = action.map_or(0.0, |a| pen.width(Role::L, a)).max(pen.width(Role::S, &dist));
    let ease = art.ease.get();
    let place = layout.waypoint_place(wp, word_w, blocks, ease.kept);
    let (target, kept) = match place {
        Place::Dot { keep_out: true, .. } => (KEEP_OUT_ALPHA, true),
        _ => (rogue_reborn::hud_modern::face_alpha(wp.fades, wp.dist), false),
    };
    // A 120 ms ease to the target alpha
    let dt = (wp.now - ease.last).clamp(0.0, 0.2);
    let alpha = if wp.now < ease.last || dt > 0.19 { target } else { ease.alpha + (target - ease.alpha) * (dt / 0.12).min(1.0) };
    art.ease.set(Ease { alpha, last: wp.now, kept });
    art.placed.set(place);
    let ring_r = (WP_RING * pen.s).round().max(1.0) as usize;
    let (x, y, size) = match place {
        Place::Dot { x, y, .. } => (x, y, WP_SIZE),
        Place::Arrow { x, y, .. } => (x, y, WP_ARROW_SIZE),
        Place::None => return place,
    };
    // The face fills the outer size less the ring all round
    let face_d = (size - 2.0 * WP_RING) * pen.s;
    let white = [TEXT[0], TEXT[1], TEXT[2], alpha];
    let entry = match place {
        Place::Dot { .. } => art.entry_ringed(format!("wpd:{face_d:.1}:{ring_r}"), ring_r, || Mask::dot(rogue_reborn::hud_mask::DotShape::Disc, face_d, 0.0, 0.0)),
        Place::Arrow { angle, .. } => {
            let deg = (-angle.to_degrees() / 2.0).round() * 2.0;
            match art.addon_mask("wp_arrow", ARROW_FILE) {
                Some(m) => art.entry_ringed(format!("wpa:{face_d:.1}:{deg}:{ring_r}"), ring_r, || m.fitted(face_d, face_d).rotated(deg)),
                // Without the arrow's art: the plain disc
                None => art.entry_ringed(format!("wpd:{face_d:.1}:{ring_r}"), ring_r, || Mask::dot(rogue_reborn::hud_mask::DotShape::Disc, face_d, 0.0, 0.0)),
            }
        }
        Place::None => None,
    };
    if let Some(e) = entry {
        pen.stamp_ringed(e, (x * pen.s - e.w as f32 / 2.0).round() as i32, (y * pen.s - e.h as f32 / 2.0).round() as i32, ring_r as i32, white, RING_ALPHA * alpha);
    }
    // The words: the action above the ring, the distance under; none while the dot is kept out
    if !kept {
        if let Some(a) = action {
            pen.text(Role::L, a, x, y - size / 2.0 - WP_ACTION_GAP, TextAlign::Centre, TEXT, None);
        }
        pen.text(Role::S, &dist, x, y + WP_DIST_TOP + CAP_S, TextAlign::Centre, [TEXT[0], TEXT[1], TEXT[2], WP_DIST_ALPHA * alpha], None);
    }
    place
}

/// Draws the modern HUD over the frame. `mission` is the lines of status (the mission's and the
/// round's, the kills) as label and value, under the top left block.
pub fn draw_modern(w: i32, h: i32, layout: &ModernLayout, facts: &Facts, mission: &[(String, String)], art: &ModernArt) {
    begin(w, h);
    let pen = Pen::new(art, layout);
    let shown = &facts.others[..facts.others.len().min(3)];
    // Where everything goes: the boxes and what a waypoint keeps clear of
    let name_w = pen.width(Role::P, &facts.operator);
    let gun_w = pen.width(Role::P, &facts.in_hand.name);
    let item = facts.grenade.is_some();
    let mut boxes = facts.panels.then(|| layout.panel_boxes(name_w, gun_w, item, shown.len()));
    // An action in progress takes the bottom centre slot from the context icon: its box is the block there
    let action = facts.action.map(|a| {
        let label = action_bar::modern_label(&a.id.label(rogue_reborn::weapon::texts()));
        let rects = action_bar::modern_geometry(layout.centre(), pen.width(Role::P, &label));
        (a, label, rects)
    });
    if let (Some(b), Some((_, _, r))) = (boxes.as_mut(), &action) {
        b.context = r.boxed;
    }
    let status_w = facts.status.iter().map(|t| pen.width(Role::P, t)).fold(0.0, f32::max);
    let status_block = layout.status_block(facts.status.len(), status_w);
    let mut blocks = layout.blocks(boxes.as_ref(), shown.len(), status_block);
    if let (None, Some((_, _, r))) = (&boxes, &action) {
        blocks.push(r.boxed);
    }
    // The waypoint goes under the blocks
    match &facts.waypoint {
        Some(wp) => {
            waypoint(&pen, layout, art, wp, &blocks);
        }
        None => art.placed.set(Place::None),
    }
    if let Some(b) = &boxes {
        panels_body(&pen, layout, art, facts, mission, b, shown);
    } else {
        frameless_body(&pen, layout, art, facts, mission, shown);
    }
    if let Some((bar, label, r)) = &action {
        action_box(&pen, facts.panels, facts.own_team, *bar, label, r, layout.centre());
    }
    // The messages at the top centre, then the caption under the crosshair
    let c = layout.centre();
    for (i, line) in facts.status.iter().enumerate() {
        pen.text(Role::P, line, c, STATUS_B1 + i as f32 * STATUS_PITCH, TextAlign::Centre, TEXT, None);
    }
    if let Some(cap) = &facts.caption {
        pen.text(Role::Cap, cap, c, CAPTION_Y + CAP_M / 2.0, TextAlign::Centre, TEXT, None);
    }
    end();
}

/// The coloured boxes and what is in them
fn panels_body(pen: &Pen, layout: &ModernLayout, art: &ModernArt, facts: &Facts, mission: &[(String, String)], b: &rogue_reborn::hud_modern::PanelBoxes, shown: &[TeamBlock]) {
    let (l, r) = (layout.left(), layout.right());
    let own = facts.own_team;
    // The boxes first
    pen.boxed(b.operator, own);
    pen.boxed(b.team, own);
    pen.boxed(b.weapon, own);
    for (i, t) in shown.iter().enumerate() {
        // `others` has the lowest box first; the shown list has the highest-numbered block on top
        pen.boxed(b.others[shown.len() - 1 - i], t.number);
    }
    let ctx = context_icon(art, facts);
    if ctx.is_some() {
        pen.boxed(b.context, own);
    }
    // The operator: the stance figure, the health dot, the full name, the rules of engagement
    if !stance_figure(pen, layout, art, facts.posture.stance) {
        let degrees = 0.0;
        let mask = figure(facts.posture.crouched);
        pen.picture(if facts.posture.crouched { "crouch" } else { "stand" }, &mask, rogue_reborn::hud_modern::TOP_H - PAD, Some(l + PAD), 0.0, [rogue_reborn::hud_modern::FIG_SLOT, 24.5], degrees, TEXT);
    }
    let cap_p = CAP_P;
    pen.on_red.set(team_fill(own) == team_fill(1));
    pen.dot_sized(l + DOT_IN + DOT_P / 2.0, T1P - cap_p / 2.0, facts.health, DOT_P);
    pen.text(Role::P, &facts.operator, layout.name_x(), T1P, TextAlign::Left, TEXT, None);
    pen.text(Role::P, facts.roe, l + DOT_IN, T2P, TextAlign::Left, TEXT, None);
    // The mission's lines, unboxed, 8 units under the operator box
    let xd = l + DOT_IN;
    let top = layout.mission_top();
    let label_w = mission.iter().map(|(k, _)| pen.width(Role::L, k)).fold(0.0, f32::max);
    for (i, (k, v)) in mission.iter().enumerate() {
        let base = top + i as f32 * PITCH;
        pen.text(Role::L, k, xd, base, TextAlign::Left, TEXT, None);
        pen.text(Role::L, v, xd + label_w + GROUP, base, TextAlign::Left, TEXT, None);
    }
    if let Some(o) = &facts.objective {
        pen.text(Role::L, o.trim(), xd, top + mission.len() as f32 * PITCH, TextAlign::Left, TEXT, Some(OBJECTIVE_W));
    }
    // The team: the teammates' dots and the order, centred in the box
    let tc = r - layout.panel_w() / 2.0;
    pen.on_red.set(team_fill(own) == team_fill(1));
    if !facts.team.is_empty() {
        pen.dots_of(tc, T1P - CAP_P / 2.0, &facts.team, DOT_STEP_P, DOT_P);
    }
    pen.text(Role::P, &facts.order, tc, T2P, TextAlign::Centre, TEXT, None);
    // The other teams: name, dots, state, centred
    for (i, t) in shown.iter().enumerate() {
        let o = b.others[shown.len() - 1 - i];
        let (nb, sb) = (o[1] + TEAM_PAD + CAP_P, o[3] - TEAM_PAD);
        pen.text(Role::P, &t.name, tc, nb, TextAlign::Centre, TEXT, None);
        pen.on_red.set(team_fill(t.number) == team_fill(1));
        pen.dots_of(tc, (nb + sb - CAP_P) / 2.0, &t.members, DOT_STEP_P, DOT_P);
        pen.text(Role::P, &t.state, tc, sb, TextAlign::Centre, TEXT, None);
    }
    // The weapon box
    let grid = layout.weapon_grid(pen.width(Role::P, &facts.in_hand.name), facts.grenade.is_some());
    weapon_panel(pen, layout, art, facts, &grid);
    // The context icon, in its own box, only when the use key would do something
    if let Some((id, mask, c)) = ctx {
        let (cx, cy) = ((b.context[0] + b.context[2]) / 2.0, (b.context[1] + b.context[3]) / 2.0);
        pen.picture_centred(&id, &mask, cx, cy, [CTX_ICON, CTX_ICON], [c, c, c, 1.0]);
    }
}

/// The action box in the bottom centre slot: the label in the boxes' type and the track under it, which
/// fills in the text colour; a grenade's has the switch tick at 60%
fn action_box(pen: &Pen, panels: bool, team: u32, bar: ActionBar, label: &str, r: &ModernRects, centre: f32) {
    if panels {
        pen.boxed(r.boxed, team);
    } else {
        let (x0, y0, x1, y1) = (pen.px(r.boxed[0]), pen.px(r.boxed[1]), pen.px(r.boxed[2]), pen.px(r.boxed[3]));
        let d = pen.d as i32;
        fill(x0 + d, y0 + d, x1 - x0 - 2 * d, y1 - y0 - 2 * d, BOX_FILL);
        for (x, y, bw, bh) in [(x0, y0, x1 - x0, d), (x0, y1 - d, x1 - x0, d), (x0, y0 + d, d, y1 - y0 - 2 * d), (x1 - d, y0 + d, d, y1 - y0 - 2 * d)] {
            fill(x, y, bw, bh, BOX_LINE);
        }
    }
    pen.text(Role::P, label, centre, r.baseline, TextAlign::Centre, TEXT, None);
    let d = pen.d as i32;
    let outer = [pen.px(r.track[0]), pen.px(r.track[1]), pen.px(r.track[2]), pen.px(r.track[3])];
    let m = action_bar::modern_bar(outer, d, pen.s, bar.fill, bar.id.is_grenade());
    let line = [PANEL_LINE[0] as f32 / 255.0, PANEL_LINE[1] as f32 / 255.0, PANEL_LINE[2] as f32 / 255.0, PANEL_LINE[3] as f32 / 255.0];
    // The well, its outline, then the fill inside the outline
    fill(outer[0], outer[1], outer[2] - outer[0], outer[3] - outer[1], [0.0, 0.0, 0.0, action_bar::ACT_WELL as f32 / 255.0]);
    let (w, h) = (outer[2] - outer[0], outer[3] - outer[1]);
    for (x, y, bw, bh) in [(outer[0], outer[1], w, d), (outer[0], outer[3] - d, w, d), (outer[0], outer[1] + d, d, h - 2 * d), (outer[2] - d, outer[1] + d, d, h - 2 * d)] {
        fill(x, y, bw, bh, line);
    }
    if m.fill_w > 0 {
        fill(m.inner[0], m.inner[1], m.fill_w, m.inner[3] - m.inner[1], TEXT);
    }
    if let Some(t) = m.tick {
        for [a, b] in [t.above, t.below] {
            fill(t.x, a, t.width, b - a, TEXT);
        }
        if t.passed {
            let c = action_bar::ACT_CUT;
            fill(t.x, m.inner[1], t.width, m.inner[3] - m.inner[1], [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]);
        }
    }
}

/// The original's action bar over the frame: an opaque black box, the label of the string table in
/// amber, and a teal track under it that fills in amber, the font's pixels at a whole multiple `m`.
/// `view_bottom` is the 3D view's bottom in the 480-high layout. Returns whether it drew (it needs the
/// game's font).
pub fn draw_par_bar(w: i32, h: i32, m: u32, label: &str, fill_to: f32, view_bottom: f32, art: &ModernArt) -> bool {
    let Some(font) = art.impact() else { return false };
    let mask = text_mask(font, label, 0);
    let m = m.max(1) as i32;
    let r = action_bar::par_geometry(w, h, mask.w as i32, m, view_bottom);
    let c = |rgb: [u8; 3]| [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, 1.0];
    let key = format!("par:{m}:{label}");
    let Some(e) = art.entry_with(key, || mask.replicated(m as usize), |k| Mask::new(k.w.min(1), k.h.min(1))) else { return false };
    begin(w, h);
    fill(r.boxed[0], r.boxed[1], r.boxed[2] - r.boxed[0], r.boxed[3] - r.boxed[1], c(action_bar::PAR_BOX));
    blit(e.ink, r.label[0], r.label[1], e.w, e.h, c(action_bar::PAR_TEXT));
    fill(r.track[0], r.track[1], r.track[2] - r.track[0], r.track[3] - r.track[1], c(action_bar::PAR_TRACK));
    let on = action_bar::par_fill_px(r.track[2] - r.track[0], fill_to);
    if on > 0 {
        fill(r.track[0], r.track[1], on, r.track[3] - r.track[1], c(action_bar::PAR_FILL));
    }
    end();
    true
}

/// The context icon to draw: its id, its mask and its grey; none when there is no action or its art
/// is missing
fn context_icon(art: &ModernArt, facts: &Facts) -> Option<(String, Rc<Mask>, f32)> {
    if rogue_reborn::hud_modern::bottom_centre_slot(facts.action.is_some(), facts.context.is_some()) != rogue_reborn::hud_modern::Slot::Context {
        return None;
    }
    let (action, reach) = facts.context?;
    let id = format!("ctx:{}", action.icon());
    let mask = art.addon_mask(&id, &format!("{CTX_DIR}/{}.png", action.icon()))?;
    Some((id, mask, if reach == Reach::Own { CTX_OWN } else { CTX_ORDER } as f32 / 255.0))
}

/// Today's frameless HUD, pixel for pixel
fn frameless_body(pen: &Pen, layout: &ModernLayout, art: &ModernArt, facts: &Facts, mission: &[(String, String)], shown: &[TeamBlock]) {
    let l = layout.left();
    // Top left: the operative's dot, name and rules of engagement, then the mission's lines and
    // the objective, all on one text column
    pen.dot(l + MARGIN + DOT / 2.0, T1 - CAP_L / 2.0, facts.health);
    let xt = l + TEXT_IN;
    let fit = Some(2.0 * COLUMN_HALF - (TEXT_IN - MARGIN));
    pen.text(Role::L, &facts.operator, xt, T1, TextAlign::Left, TEXT, fit);
    pen.text(Role::L, facts.roe, xt, T2, TextAlign::Left, TEXT, fit);
    let label_w = mission.iter().map(|(k, _)| pen.width(Role::L, k)).fold(0.0, f32::max);
    for (i, (k, v)) in mission.iter().enumerate() {
        let base = T3 + i as f32 * PITCH;
        pen.text(Role::L, k, xt, base, TextAlign::Left, TEXT, None);
        pen.text(Role::L, v, xt + label_w + GROUP, base, TextAlign::Left, TEXT, None);
    }
    if let Some(o) = &facts.objective {
        pen.text(Role::L, o.trim(), xt, T3 + mission.len() as f32 * PITCH, TextAlign::Left, TEXT, Some(OBJECTIVE_W));
    }
    // Top right: the teammates' dots (not the player's) and the order
    let (rx, ralign) = layout.right_text();
    if !facts.team.is_empty() {
        pen.dots(layout.right_dots_middle(facts.team.len()), T1 - CAP_L / 2.0, &facts.team);
    }
    pen.text(Role::L, &facts.order, rx, T2, ralign, TEXT, Some(2.0 * COLUMN_HALF));
    // Bottom right: the other teams, the first in the stack's top
    for (i, t) in shown.iter().enumerate() {
        other_team(pen, layout, t, shown.len() - 1 - i);
    }
    // Bottom left: what is in hand, and the grenade beside it
    let (row_end, picture_w) = carried(pen, layout, art, &facts.in_hand, &format!("hand:{:?}", facts.in_hand.icon));
    if let Some(g) = &facts.grenade {
        chip(pen, layout, art, g, row_end, picture_w);
    }
    // Bottom centre: a box only for an action, never the stance
    if let Some((id, mask, c)) = context_icon(art, facts) {
        let (cx, b) = (layout.centre(), STANCE);
        let (x0, y0, x1, y1) = (pen.px(cx - b / 2.0), pen.px(B0 - b), pen.px(cx + b / 2.0), pen.px(B0));
        let d = pen.d as i32;
        fill(x0 + d, y0 + d, x1 - x0 - 2 * d, y1 - y0 - 2 * d, BOX_FILL);
        for (x, y, bw, bh) in [(x0, y0, x1 - x0, d), (x0, y1 - d, x1 - x0, d), (x0, y0 + d, d, y1 - y0 - 2 * d), (x1 - d, y0 + d, d, y1 - y0 - 2 * d)] {
            fill(x, y, bw, bh, BOX_LINE);
        }
        pen.picture_centred(&id, &mask, cx, B0 - b / 2.0, [STANCE_ICON, STANCE_ICON], [c, c, c, 1.0]);
    }
}

/// Draws a tag over each selected teammate, in the operator name's type: where its head is, in
/// pixels from the window's bottom left, and what it says
pub fn draw_modern_tags(w: i32, h: i32, layout: &ModernLayout, tags: &[([f32; 2], String)], art: &ModernArt) {
    begin(w, h);
    let pen = Pen::new(art, layout);
    for (at, text) in tags {
        let (x, base) = rogue_reborn::hud_modern::tag_anchor(*at, h as f32, layout.scale);
        pen.text(Role::L, text, x, base, TextAlign::Centre, [0.45, 1.0, 0.45, 1.0], None);
    }
    end();
}

/// Draws the dev readout, the lines top right under the order line: right-aligned on the margin
pub fn draw_modern_dev(w: i32, h: i32, layout: &ModernLayout, lines: &[String], panels: bool, art: &ModernArt) {
    begin(w, h);
    let pen = Pen::new(art, layout);
    // Under the team box when there is one
    let first = if panels { layout.mission_top() } else { T3 };
    for (i, line) in lines.iter().enumerate() {
        pen.text(Role::L, line, layout.right() - MARGIN, first + i as f32 * PITCH, TextAlign::Right, TEXT_DEV, None);
    }
    end();
}
