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

use rogue_reborn::perf_panel::{self, Mode};
use rogue_reborn::action_bar::{self, ActionBar, ModernRects};
use rogue_reborn::hud_mask::Mask;
use rogue_reborn::hud_modern::{
    CANVAS_SCALE, CAP_L, CAP_M, CAP_P, CAP_S, CHIP_ICON, CTX_ICON, CTX_ORDER, CTX_OWN, DOT, DOT_IN, DOT_P, DOT_RING, DOT_STEP_P, DOT_STRIKE, FIG_ORIGIN,
    FIG_RING, FONTS, GAP, GROUP, Carried, Facts, Health, IconKey, ICON_BOX, MARGIN, ModernLayout, NAME_IN, OBJECTIVE_W, PAD, PANEL_ALPHA, PANEL_LINE, PITCH, Place, Reach,
    Role, STANCE, STANCE_ICON, STATUS_B1, STATUS_PITCH, STRIP, T1, T1P, T2, T2P, T3, TEAM_PAD, TEAM_PITCH, TEXT_IN, TeamBlock, TextAlign, COLUMN_HALF, WP_ARROW_SIZE, WP_DIST_ALPHA,
    WP_ACTION_GAP, WP_RING, WP_SIZE, WaypointFacts, KEEP_OUT_ALPHA, Stance, chip_glyph, fit_line, grenade_picture, inventory_picture, pick_for, team_fill,
    track_gaps, track_px, MissionGrid, OBJECTIVE_LINES, wrap_words, fit_messages, status_room, EMPTY_SLOT_ICON, kit_cell_layout, kit_alpha, KitArt, Line, PIECES_ROLE,
    WP_DIST_OUTLINE_ALPHA, WP_DIST_ROLE, boxed_name, counts_in_pieces, dist_top, fire_bullets, fit_tracked, frameless_rows, kit_look, line_role, mode_word, order_grid, pieces_text,
    tracked_width, STRIP_CLEAR, FontPick,
};
use rogue_reborn::rsb;
use rogue_reborn::ui::font::Font;
use rogue_reborn::util::find_named;

use crate::opengl::*;

/// The text colour and its states: the game's own RSC_CW_DEFAULT, then dimmed (the magazines while
/// reloading), the dev line's, and the low-ammo red
const TEXT: [f32; 4] = [230.0 / 255.0, 230.0 / 255.0, 230.0 / 255.0, 1.0];
const TEXT_DIM: [f32; 4] = [TEXT[0], TEXT[1], TEXT[2], 128.0 / 255.0];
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

    /// A kit slot's icon as a mask: the game's `act_inv_*` named by the item's own file (a gun's
    /// `.wpn`, a grenade's or gadget's `.eq`), or the empty slot's
    fn kit_icon(&self, art: &KitArt) -> Option<Rc<Mask>> {
        self.icons.borrow_mut().entry(format!("kit:{art:?}")).or_insert_with(|| load_kit_icon(art).map(Rc::new)).clone()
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
            match read_png_alpha(&rogue_reborn::portable::addon(file)) {
                Ok(m) => Some(Rc::new(m.cropped_to_ink(32))).filter(|m| !m.is_empty()),
                Err(e) => {
                    eprintln!("no HUD picture {file} ({e}): a plain shape stands in");
                    None
                }
            }
        }).clone()
    }

    /// The fire mode's bullets (`SINGLE`, `BURST`, `AUTO`) from the addons, on the strip's whole canvas; drawn
    /// plain (said once) when the file is missing. The safety's is always drawn, unless the addons have one
    fn firemode(&self, mode: &str) -> Option<Rc<Mask>> {
        let name = mode.to_ascii_lowercase();
        self.firemodes.borrow_mut().entry(name.clone()).or_insert_with(|| {
            let dir = "addons/hud/firemode";
            let file = [format!("{dir}/{name}@2x.png"), format!("{dir}/{name}.png")].into_iter().find(|f| rogue_reborn::portable::addon(f).exists());
            match file.as_deref().map(|f| read_png_alpha(&rogue_reborn::portable::addon(f))) {
                Some(Ok(m)) => Some(Rc::new(m)),
                other => {
                    if mode != "SAFETY" && !self.warned.replace(true) {
                        eprintln!("no fire mode picture for {name} ({}): plain rounds stand in", other.map_or("not found".to_string(), |r| r.err().unwrap_or_default()));
                    }
                    Mask::rounds_of(mode).map(Rc::new)
                }
            }
        }).clone()
    }

    /// The stance figure's face from the addons: the big pair at a high scale; none when the files
    /// are missing (said once)
    fn stance_face(&self, stance: Stance, big: bool) -> Option<Rc<Mask>> {
        self.stances.borrow_mut().entry((stance, big)).or_insert_with(|| {
            let file = format!("{STANCE_DIR}/{}-face{}.png", stance.name(), if big { "@2x" } else { "" });
            match read_png_alpha(&rogue_reborn::portable::addon(&file)) {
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

/// The slot icon of a kit cell from the game's data: the second picture its item's file names
fn load_kit_icon(art: &KitArt) -> Option<Mask> {
    let name = match art {
        KitArt::Empty => EMPTY_SLOT_ICON.to_string(),
        KitArt::Slot(key) => {
            let kit = Path::new("data/kit");
            let text = match key {
                IconKey::Gun(f) => String::from_utf8_lossy(&std::fs::read(find_named(kit, &format!("{f}.wpn"))?).ok()?).into_owned(),
                IconKey::Grenade(n) | IconKey::Item(n) => rogue_reborn::strip::item_file(kit, n)?,
            };
            rogue_reborn::strip::pictures_in(&text).1?
        }
    };
    let tex = rsb::read(&find_named(Path::new("data/bitmap"), &format!("{name}.rsb"))?).inspect_err(|e| eprintln!("{e:#}")).ok()?;
    let m = Mask::from_item_glyph(&tex.to_rgba8(), tex.width as usize, tex.height as usize);
    (!m.is_empty()).then_some(m)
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
    /// The area the boxes are set in, in pixels: x0, y0, x1, y1
    area: [f32; 4],
    /// How much of the dark edge is drawn: less while a message fades out
    shade: Cell<f32>,
}

impl Pen<'_> {
    fn new<'a>(art: &'a ModernArt, layout: &ModernLayout) -> Pen<'a> {
        Pen { art, s: layout.scale, d: rogue_reborn::hud_modern::line_weight(layout.scale) as usize, area: [layout.left() * layout.scale, 0.0, layout.right() * layout.scale, layout.height], shade: Cell::new(1.0) }
    }

    fn px(&self, u: f32) -> i32 {
        (u * self.s).round() as i32
    }

    /// A mask drawn with its edge, its top left at (x, y) pixels
    fn stamp(&self, e: Entry, x: i32, y: i32, color: [f32; 4]) {
        let d = self.d as i32;
        blit(e.shadow, x - d, y - d, e.w + 2 * d, e.h + 2 * d, [0.0, 0.0, 0.0, self.shade.get()]);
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
        self.draw_picked(p, &shown, role.track(), x, base, align, color)
    }

    /// A line in a font and size already picked
    fn draw_picked(&self, p: rogue_reborn::hud_modern::FontPick, shown: &str, track: f32, x: f32, base: f32, align: TextAlign, color: [f32; 4]) -> f32 {
        self.draw_picked_outlined(p, shown, track, x, base, align, color, None)
    }

    /// A line of words in `role` with a dark outline one pixel wide under it (black at `outline`
    /// alpha, at the four one-pixel offsets), its baseline at `base` units, set against `x`
    fn text_outlined(&self, role: Role, text: &str, x: f32, base: f32, align: TextAlign, color: [f32; 4], outline: f32) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        self.draw_picked_outlined(pick_for(role, self.s), text, role.track(), x, base, align, color, Some(outline))
    }

    /// The operator's name in the tracked role, fitted to `room` units: a size down, then cut at a word
    fn fitted_name(&self, text: &str, room: f32) -> (FontPick, String) {
        fit_tracked(text, self.s, room, &|i, t| self.art.font(i).map_or(0.0, |f| f.width(t)))
    }

    /// The operator's name as his box shows it. The views of a split screen stand by one another: with panels on, their
    /// boxes keep one width, and a name too long for it gives the first name's initial or goes a size down (par+: splitscreen)
    fn operators_name(&self, facts: &Facts, layout: &ModernLayout) -> (FontPick, String) {
        if facts.panels && crate::split::window().is_some() {
            return boxed_name(&facts.operator, self.s, layout.name_room_in_panel(), &|i, t| self.art.font(i).map_or(0.0, |f| f.width(t)));
        }
        self.fitted_name(&facts.operator, layout.name_room())
    }

    /// How wide a tracked line is in a pick already made, in units
    fn tracked_width_of(&self, p: FontPick, text: &str) -> f32 {
        tracked_width(p, text, self.s, &|i, t| self.art.font(i).map_or(0.0, |f| f.width(t)))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_picked_outlined(&self, p: rogue_reborn::hud_modern::FontPick, shown: &str, track: f32, x: f32, base: f32, align: TextAlign, color: [f32; 4], outline: Option<f32>) -> f32 {
        let Some(font) = self.art.font(p.font) else { return 0.0 };
        let track = track_px(track, self.s, p.scale);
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
        let top = (base * self.s - p.baseline_px()).round() as i32;
        if let Some(a) = outline {
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                blit(e.ink, left + dx, top + dy, e.w, e.h, [0.0, 0.0, 0.0, a]);
            }
        }
        self.stamp(e, left, top, color);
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
        // The strike alone again over it in the text colour, on every team's box alike: red alone is lost on the red one
        if health == Health::Dead {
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
    /// thin light line, its corners off the window's edges rounded
    fn boxed(&self, r: [f32; 4], team: u32) {
        let [fr, fg, fb] = team_fill(team);
        let outer = [self.px(r[0]) as f32, self.px(r[1]) as f32, self.px(r[2]) as f32, self.px(r[3]) as f32];
        let d = self.d as f32;
        let round = (rogue_reborn::hud_modern::BOX_CORNER * self.s).round();
        let free = rogue_reborn::hud_modern::free_corners(outer, self.area);
        let radii = free.map(|f| if f { round } else { 0.0 });
        let o = rogue_reborn::hud_modern::rounded_outline(outer, radii);
        let i = rogue_reborn::hud_modern::rounded_outline([outer[0] + d, outer[1] + d, outer[2] - d, outer[3] - d], radii.map(|v| (v - d).max(0.0)));
        let fill_c = [fr as f32 / 255.0, fg as f32 / 255.0, fb as f32 / 255.0, PANEL_ALPHA as f32 / 255.0];
        let line = [PANEL_LINE[0] as f32 / 255.0, PANEL_LINE[1] as f32 / 255.0, PANEL_LINE[2] as f32 / 255.0, PANEL_LINE[3] as f32 / 255.0];
        let (cx, cy) = ((outer[0] + outer[2]) / 2.0, (outer[1] + outer[3]) / 2.0);
        unsafe {
            glDisable(GL_TEXTURE_2D);
            // The fill: a fan from the middle round the outline
            glColor4f(fill_c[0], fill_c[1], fill_c[2], fill_c[3]);
            glBegin(GL_TRIANGLE_FAN);
            glVertex3f(cx, cy, 0.0);
            for p in o.iter().chain(o.first()) {
                glVertex3f(p[0], p[1], 0.0);
            }
            glEnd();
            // The line: the band between the outline and the same outline inset by its weight
            glColor4f(line[0], line[1], line[2], line[3]);
            glBegin(GL_QUADS);
            for k in 0..o.len() {
                let n = (k + 1) % o.len();
                for p in [o[k], o[n], i[n], i[k]] {
                    glVertex3f(p[0], p[1], 0.0);
                }
            }
            glEnd();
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
    let name_base = if has_count { layout.b1() } else { layout.b0() };
    let mut row_end = 0.0;
    if has_count {
        // Reloading says so in place of the rounds, and the magazines dim
        let (role, rounds, color) = if c.reloading { (Role::M, "RELOAD", TEXT) } else { (Role::C, c.count.as_str(), if c.low { LOW } else { TEXT }) };
        let cw = pen.width(role, rounds);
        let mags = c.mags.as_deref();
        let mw = mags.map_or(0.0, |m| pen.width(Role::M, m));
        let gap = if mags.is_some() { GROUP } else { 0.0 };
        // The fire mode's bullets (the boxed style's too) stand first in the row, the rounds after them
        let bullets = fire_bullets(c).filter(|_| align == TextAlign::Left).and_then(|m| art.firemode(m).map(|k| (m, k)));
        let lead = match bullets.as_ref() {
            Some((m, mask)) => pen.picture(&format!("fm:{m}"), mask, layout.b0(), Some(lx), 0.0, STRIP, 0.0, TEXT)[0] + STRIP_CLEAR,
            None => 0.0,
        };
        let left = match align {
            TextAlign::Left => lx + lead,
            _ => lx - (cw + gap + mw) / 2.0,
        };
        pen.text(role, rounds, left, layout.b0(), TextAlign::Left, color, None);
        if let Some(m) = mags {
            pen.text(Role::M, m, left + cw + gap, layout.b0(), TextAlign::Left, if c.reloading { TEXT_DIM } else { TEXT }, None);
        }
        row_end = left + cw + gap + mw;
        // A low magazine says LOW at the row's end; the mode is the bullets, a word only without their art
        if let Some((word, low)) = mode_word(c, bullets.is_some()) {
            row_end += GROUP + pen.text(Role::L, word, row_end + GROUP, layout.b0(), TextAlign::Left, if low { LOW } else { TEXT }, None);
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
        pen.picture(&id, &mask, layout.b1() - CAP_L - GAP, Some(x), x, CHIP_ICON, 0.0, TEXT);
    }
    pen.text(Role::L, &c.name, x, layout.b1(), TextAlign::Left, TEXT, None);
    pen.text(Role::M, &format!("x {}", c.count), x, layout.b0(), TextAlign::Left, TEXT, None);
}

fn other_team(pen: &Pen, layout: &ModernLayout, t: &TeamBlock, k: usize) {
    let (x, align) = layout.right_text();
    let off = TEAM_PITCH * k as f32;
    let fit = Some(2.0 * COLUMN_HALF);
    pen.text(line_role(Line::TeamState), &t.state, x, layout.b0() - off, align, TEXT, fit);
    pen.dots(layout.right_dots_middle(t.members.len()), layout.b0() - off - CAP_L - GAP - DOT / 2.0, &t.members);
    pen.text(line_role(Line::TeamName), &t.name, x, layout.b1() - off, align, TEXT, fit);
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
        let bullets = fire_bullets(c).and_then(|m| art.firemode(m).map(|k| (m, k)));
        if let Some((m, mask)) = bullets.as_ref() {
            let [w, _] = pen.picture(&format!("fm:{m}"), mask, g.b0, Some(l + PAD), 0.0, STRIP, 0.0, TEXT);
            strip_w = w;
        } else if let Some(mask) = art.strip() {
            let [w, _] = pen.picture("strip", &mask, g.b0, Some(l + PAD), 0.0, STRIP, 0.0, TEXT);
            strip_w = w;
        }
        has_bullets = bullets.is_some();
    }
    if counts_in_pieces(c) {
        // A grenade or a charge: how many, in the magazines' size, in the middle of the section
        pen.text(PIECES_ROLE, &pieces_text(c), g.gx, g.b0, TextAlign::Centre, TEXT, None);
    } else if !c.count.is_empty() {
        let (rounds, color) = if c.reloading { ("RELOAD", TEXT) } else { (c.count.as_str(), if c.low { LOW } else { TEXT }) };
        let rp = pen.rounds_pick();
        let wr = if c.reloading { pen.width(Role::M, rounds) } else { pen.width_picked(rp, rounds) };
        let mags = c.mags.as_deref();
        let wm = mags.map_or(0.0, |m| pen.width(Role::M, m));
        // The fire mode (or LOW) hangs off the group's end, and drops out if the group does not fit
        let word = mode_word(c, has_bullets).map(|(t, low)| (t, if low { LOW } else { TEXT }));
        let wo = word.map_or(0.0, |(t, _)| pen.width(Role::L, t));
        let base = wr + if mags.is_some() { 4.0 + wm } else { 0.0 };
        let (lo, hi) = (l + PAD + strip_w + rogue_reborn::hud_modern::STRIP_CLEAR, g.gun_right - PAD);
        let with_mode = word.is_some() && base + GROUP + wo <= hi - lo;
        let group = if with_mode { base + GROUP + wo } else { base };
        let x = (g.gx - group / 2.0).min(hi - group).max(lo);
        let mut at = x + if c.reloading { pen.text(Role::M, rounds, x, g.b0, TextAlign::Left, color, None) } else { pen.draw_picked(rp, rounds, 0.0, x, g.b0, TextAlign::Left, color) };
        if let Some(m) = mags {
            at += 4.0;
            at += pen.text(Role::M, m, at, g.b0, TextAlign::Left, if c.reloading { TEXT_DIM } else { TEXT }, None);
        }
        if let (true, Some((t, color))) = (with_mode, word) {
            pen.text(Role::L, t, at + GROUP, g.b0, TextAlign::Left, color, None);
        }
    }
    // The kit column: the four slots in the strip's order, each with its own icon and its count; the
    // one in hand is a light cell with its icon drawn dark
    if let Some(cells) = g.cells {
        for (r, cell) in cells.iter().zip(&facts.kit) {
            kit_cell(pen, art, *r, cell);
        }
    }
    // The divider under the gun's name, then the thin line down the middle of the box when there is a kit
    match g.line_x {
        Some(xv) => {
            let half = pen.d as f32 / pen.s / 2.0;
            pen.line(false, g.div, 0.0, xv - half);
            pen.line(true, xv, g.boxed[1], g.boxed[3]);
        }
        None => pen.line(false, g.div, 0.0, g.boxed[2]),
    }
}

/// One cell of the kit column: its icon fitted inside with a little padding and its count ("x 3", the
/// magazines' size) right of it. The slot in hand is full white inside a thin outline; the others dim.
fn kit_cell(pen: &Pen, art: &ModernArt, r: [f32; 4], cell: &Option<rogue_reborn::hud_modern::KitCell>) {
    let look = kit_look(cell);
    let alpha = kit_alpha(look.in_hand) as f32 / 255.0;
    let ink = [TEXT[0], TEXT[1], TEXT[2], alpha];
    let line = [PANEL_LINE[0] as f32 / 255.0, PANEL_LINE[1] as f32 / 255.0, PANEL_LINE[2] as f32 / 255.0, PANEL_LINE[3] as f32 / 255.0];
    let (x0, y0, x1, y1) = (pen.px(r[0]), pen.px(r[1]), pen.px(r[2]), pen.px(r[3]));
    if look.in_hand {
        let d = 1;
        for (x, y, w, h) in [(x0, y0, x1 - x0, d), (x0, y1 - d, x1 - x0, d), (x0, y0 + d, d, y1 - y0 - 2 * d), (x1 - d, y0 + d, d, y1 - y0 - 2 * d)] {
            fill(x, y, w, h, line);
        }
    }
    let shade = pen.shade.replace(alpha);
    // The count is the digit alone; the icon takes the room left of it
    let label = cell.as_ref().and_then(|c| c.count.as_deref());
    let at = kit_cell_layout(r, label.map(|c| pen.width(PIECES_ROLE, c)));
    let cy = (r[1] + r[3]) / 2.0;
    if let Some(mask) = art.kit_icon(&look.art) {
        pen.picture_centred(&format!("kit:{:?}", look.art), &mask, at.icon_cx, cy, at.icon_box, ink);
    }
    if let (Some(c), Some(right)) = (label, at.count_right) {
        pen.text(PIECES_ROLE, c, right, cy + CAP_M / 2.0, TextAlign::Right, ink, None);
    }
    pen.shade.set(shade);
}

/// Draws the waypoint: a dot on the point or an arrow toward it, with its words. Returns where it
/// was put.
fn waypoint(pen: &Pen, layout: &ModernLayout, art: &ModernArt, wp: &WaypointFacts, blocks: &[[f32; 4]]) -> Place {
    let dist = rogue_reborn::waypoint::distance_text(wp.dist);
    let action = wp.action.as_deref();
    let word_w = action.map_or(0.0, |a| pen.width(Role::L, a)).max(pen.width(WP_DIST_ROLE, &dist));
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
        // The distance: the small label's size, the text colour a little under full, a dark outline under it
        let base = y + dist_top(size) + WP_DIST_ROLE.cap();
        let face = [TEXT[0], TEXT[1], TEXT[2], WP_DIST_ALPHA as f32 / 255.0 * alpha];
        pen.text_outlined(WP_DIST_ROLE, &dist, x, base, TextAlign::Centre, face, WP_DIST_OUTLINE_ALPHA as f32 / 255.0 * alpha);
    }
    place
}

/// Draws the waypoint alone, over the classic HUD's view `view` (x, y from the top, w, h in the window's pixels): the marker and
/// words of the modern HUD's, placed in the view and clear of `blocks` (window pixels: left, top, right, bottom). Returns
/// where it was put, in the view's units.
pub fn draw_waypoint(w: i32, h: i32, layout: &ModernLayout, view: [i32; 4], wp: &WaypointFacts, blocks: &[[f32; 4]], art: &ModernArt) -> Place {
    let [vx, vy, vw, vh] = view.map(|v| v as f32);
    let layout = layout.within(vw, vh);
    let blocks: Vec<[f32; 4]> = blocks.iter().map(|b| [(b[0] - vx) / layout.scale, (b[1] - vy) / layout.scale, (b[2] - vx) / layout.scale, (b[3] - vy) / layout.scale]).chain([layout.under()]).collect();
    begin(w, h);
    unsafe { glTranslatef(vx, vy, 0.0) };
    let place = waypoint(&Pen::new(art, &layout), &layout, art, wp, &blocks);
    end();
    place
}

/// The layout as this window's HUD has it: a split screen's views have panels of one width, wide enough for any team's
/// rules of engagement. par+: splitscreen
pub fn window_layout(layout: ModernLayout, art: &ModernArt) -> ModernLayout {
    if crate::split::window().is_none() {
        return layout;
    }
    layout.with_room_for_any_roe(&|i, t| art.font(i).map_or(0.0, |f| f.width(t)))
}

/// Draws the modern HUD over the frame. `mission` is the lines of status (the mission's and the
/// round's, the kills) as label and value, under the top left block.
pub fn draw_modern(w: i32, h: i32, layout: &ModernLayout, facts: &Facts, mission: &[(String, String)], art: &ModernArt) {
    begin(w, h);
    let pen = Pen::new(art, layout);
    let shown = &facts.others[..facts.others.len().min(3)];
    // Where everything goes: the boxes and what a waypoint keeps clear of
    let (name_pick, name_shown) = pen.operators_name(facts, layout);
    let name_w = ModernLayout::name_or_roe(pen.tracked_width_of(name_pick, &name_shown), pen.width(line_role(Line::Class), &facts.roe_line()));
    let gun_w = pen.width(Role::P, &facts.in_hand.name);
    let item = facts.kit_shown();
    let mut boxes = facts.panels.then(|| layout.panel_boxes(name_w, gun_w, item, shown.len()));
    if let (Some(b), true) = (boxes.as_mut(), facts.snipers_hold) {
        b.add_sniper_row();
    }
    // An action in progress takes the bottom centre slot from the context icon: its box is the block there
    let action = facts.action.map(|a| {
        let label = action_bar::modern_label(&a.id.label(&rogue_reborn::weapon::texts()));
        let rects = action_bar::modern_geometry_at(layout.centre(), layout.bottom(), pen.width(Role::P, &label));
        (a, label, rects)
    });
    if let (Some(b), Some((_, _, r))) = (boxes.as_mut(), &action) {
        b.context = r.boxed;
    }
    // The mission box holds the lines it has: the objective wrapped at its inner width
    let mission_box = boxes.as_mut().map(|b| {
        let room = layout.mission_grid(b.operator[2], 0, 0);
        let objective = facts.objective.as_deref().map_or_else(Vec::new, |o| wrap_words(o.trim(), &|t| pen.width(Role::L, t), room.right - room.left, OBJECTIVE_LINES));
        let grid = layout.mission_grid(b.operator[2], mission.len(), objective.len());
        b.mission = grid.boxed;
        (grid, objective)
    });
    // The messages, fitted to the room between the top boxes
    let status = fitted_messages(&pen, &facts.status, &facts.status_whole, status_room(layout, boxes.as_ref()));
    let status_w = status.iter().map(|(t, _)| pen.width(Role::P, t)).fold(0.0, f32::max);
    let status_block = layout.status_block(status.len(), status_w);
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
    if let (Some(b), Some((grid, objective))) = (&boxes, &mission_box) {
        panels_body(&pen, layout, art, facts, (mission, grid, objective), b, shown);
    } else {
        frameless_body(&pen, layout, art, facts, mission, shown);
    }
    if let Some((bar, label, r)) = &action {
        action_box(&pen, facts.panels, facts.own_team, *bar, label, r, layout.centre());
    }
    // The messages at the top centre, then the caption under the crosshair
    let c = layout.centre();
    messages(&pen, c, &status);
    if let Some(cap) = &facts.caption {
        pen.text(Role::Cap, cap, c, layout.caption_y() + CAP_M / 2.0, TextAlign::Centre, TEXT, None);
    }
    end();
}

/// The messages in `room` units: each cut at a word, but one of `whole` on as many lines as it takes
fn fitted_messages(pen: &Pen, lines: &[(String, f32)], whole: &[String], room: f32) -> Vec<(String, f32)> {
    fit_messages(lines, whole, &|x| pen.width(Role::P, x), room)
}

/// The messages at the top centre, centred on `c`, each with its alpha (the ink and its edge fade)
fn messages(pen: &Pen, c: f32, lines: &[(String, f32)]) {
    for (i, (line, alpha)) in lines.iter().enumerate() {
        pen.shade.set(*alpha);
        pen.text(Role::P, line, c, STATUS_B1 + i as f32 * STATUS_PITCH, TextAlign::Centre, [TEXT[0], TEXT[1], TEXT[2], *alpha], None);
    }
    pen.shade.set(1.0);
}

/// Draws only the modern HUD's messages at the top centre: while the player is dead and looking
/// about, or watching another, when the rest of the HUD is not the player's
pub fn draw_modern_messages(w: i32, h: i32, layout: &ModernLayout, lines: &[(String, f32)], whole: &[String], art: &ModernArt) {
    if lines.is_empty() {
        return;
    }
    begin(w, h);
    let pen = Pen::new(art, layout);
    let lines = fitted_messages(&pen, lines, whole, status_room(layout, None));
    messages(&pen, layout.centre(), &lines);
    end();
}

/// The coloured boxes and what is in them
fn panels_body(pen: &Pen, layout: &ModernLayout, art: &ModernArt, facts: &Facts, (mission, grid, objective): (&[(String, String)], &MissionGrid, &[String]), b: &rogue_reborn::hud_modern::PanelBoxes, shown: &[TeamBlock]) {
    let (l, r) = (layout.left(), layout.right());
    let own = facts.own_team;
    // The boxes first
    pen.boxed(b.operator, own);
    if !mission.is_empty() || !objective.is_empty() {
        pen.boxed(grid.boxed, own);
    }
    pen.boxed(b.team, own);
    pen.boxed(b.weapon, own);
    for (i, t) in shown.iter().enumerate() {
        // `others` has the lowest box first; the shown list has the highest-numbered block on top
        pen.boxed(b.others[shown.len() - 1 - i], t.number);
        // A member's health just changed: the box takes its fill twice, which brightens it
        if t.flash {
            pen.boxed(b.others[shown.len() - 1 - i], t.number);
        }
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
    pen.dot_sized(l + DOT_IN + DOT_P / 2.0, T1P - cap_p / 2.0, facts.health, DOT_P);
    let (name_pick, name_shown) = pen.operators_name(facts, layout);
    pen.draw_picked(name_pick, &name_shown, Role::P.track(), layout.name_x(), T1P, TextAlign::Left, TEXT);
    pen.text(line_role(Line::Class), &facts.roe_line(), l + DOT_IN, T2P, TextAlign::Left, TEXT, None);
    // The mission's lines in their box: the labels and the objective on its left pad, the values
    // against its right pad (a label with no value has the whole width)
    let room = grid.right - grid.left;
    for ((k, v), &base) in mission.iter().zip(&grid.rows) {
        let label_w = pen.text(Role::L, k, grid.left, base, TextAlign::Left, TEXT, Some(room));
        pen.text(Role::L, v, grid.right, base, TextAlign::Right, TEXT, Some(room - label_w - GROUP));
    }
    for (line, &base) in objective.iter().zip(&grid.objective) {
        pen.text(Role::L, line, grid.left, base, TextAlign::Left, TEXT, None);
    }
    // The team: the teammates' dots and the order, centred in the box
    let tc = r - layout.panel_w() / 2.0;
    let order = order_grid(!facts.team.is_empty());
    if let Some(dots_y) = order.dots {
        pen.dots_of(tc, dots_y, &facts.team, DOT_STEP_P, DOT_P);
    }
    pen.text(line_role(Line::Order), &facts.order, tc, order.base, TextAlign::Centre, TEXT, None);
    if facts.snipers_hold {
        pen.text(line_role(Line::Order), rogue_reborn::hud_modern::SNIPERS_HOLD_TEXT, tc, rogue_reborn::hud_modern::sniper_base(!facts.team.is_empty()), TextAlign::Centre, TEXT, Some(layout.panel_w() - 2.0 * TEAM_PAD));
    }
    // The other teams: name, dots, state, centred
    for (i, t) in shown.iter().enumerate() {
        let o = b.others[shown.len() - 1 - i];
        let (nb, sb) = (o[1] + TEAM_PAD + CAP_P, o[3] - TEAM_PAD);
        pen.text(line_role(Line::TeamName), &t.name, tc, nb, TextAlign::Centre, TEXT, None);
        pen.dots_of(tc, (nb + sb - CAP_P) / 2.0, &t.members, DOT_STEP_P, DOT_P);
        pen.text(line_role(Line::TeamState), &t.state, tc, sb, TextAlign::Centre, TEXT, None);
    }
    // The weapon box
    // The box holds only what is in hand: no side section and no kit column (the reference box has none)
    let grid = layout.weapon_grid(pen.width(Role::P, &facts.in_hand.name), false);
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
/// `view_bottom` is the 3D view's bottom edge in pixels from the window's top and `unit` the strip's
/// pixels to a unit, `size` the HUD's size (see `par_geometry_sized`). Returns whether it drew (it
/// needs the game's font).
pub fn draw_par_bar(w: i32, h: i32, m: u32, size: f32, label: &str, fill_to: f32, view_bottom: f32, unit: f32, art: &ModernArt) -> bool {
    let Some(font) = art.impact() else { return false };
    let mask = text_mask(font, label, 0);
    let m = m.max(1) as i32;
    let r = action_bar::par_geometry_sized(w, h, mask.w as i32, m, view_bottom, unit, size);
    let c = |rgb: [u8; 3]| [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, 1.0];
    let colours = action_bar::ParColours::game();
    let key = format!("par:{m}:{label}");
    let Some(e) = art.entry_with(key, || mask.replicated(m as usize), |k| Mask::new(k.w.min(1), k.h.min(1))) else { return false };
    begin(w, h);
    fill(r.boxed[0], r.boxed[1], r.boxed[2] - r.boxed[0], r.boxed[3] - r.boxed[1], c(colours.boxed));
    blit(e.ink, r.label[0], r.label[1], e.w, e.h, c(colours.text));
    fill(r.track[0], r.track[1], r.track[2] - r.track[0], r.track[3] - r.track[1], c(colours.track));
    let on = action_bar::par_fill_px(r.track[2] - r.track[0], fill_to);
    if on > 0 {
        fill(r.track[0], r.track[1], on, r.track[3] - r.track[1], c(colours.fill));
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
    // The name and the class line are the boxed style's roles and tracking, the name fitted to its column
    let (name_pick, name_shown) = pen.fitted_name(&facts.operator, layout.centre() - xt - PAD);
    pen.draw_picked(name_pick, &name_shown, Role::P.track(), xt, T1, TextAlign::Left, TEXT);
    pen.text(line_role(Line::Class), &facts.roe_line(), xt, T2, TextAlign::Left, TEXT, fit);
    // The mission's rows; the kills row stands under the class line, with the name block
    let label_w = mission.iter().map(|(k, _)| pen.width(Role::L, k)).fold(0.0, f32::max);
    let labels: Vec<&str> = mission.iter().map(|(k, _)| k.as_str()).collect();
    let rows = frameless_rows(&labels);
    for ((k, v), &base) in mission.iter().zip(&rows.bases) {
        pen.text(Role::L, k, xt, base, TextAlign::Left, TEXT, None);
        pen.text(Role::L, v, xt + label_w + GROUP, base, TextAlign::Left, TEXT, None);
    }
    if let Some(o) = &facts.objective {
        pen.text(Role::L, o.trim(), xt, rows.objective, TextAlign::Left, TEXT, Some(OBJECTIVE_W));
    }
    // Top right: the teammates' dots (not the player's) and the order
    let (rx, ralign) = layout.right_text();
    if !facts.team.is_empty() {
        pen.dots(layout.right_dots_middle(facts.team.len()), T1 - CAP_L / 2.0, &facts.team);
    }
    pen.text(line_role(Line::Order), &facts.order, rx, T2, ralign, TEXT, Some(2.0 * COLUMN_HALF));
    if facts.snipers_hold {
        pen.text(line_role(Line::Order), rogue_reborn::hud_modern::SNIPERS_HOLD_TEXT, rx, T2 + PITCH, ralign, TEXT, Some(2.0 * COLUMN_HALF));
    }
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
        let (x0, y0, x1, y1) = (pen.px(cx - b / 2.0), pen.px(layout.b0() - b), pen.px(cx + b / 2.0), pen.px(layout.b0()));
        let d = pen.d as i32;
        fill(x0 + d, y0 + d, x1 - x0 - 2 * d, y1 - y0 - 2 * d, BOX_FILL);
        for (x, y, bw, bh) in [(x0, y0, x1 - x0, d), (x0, y1 - d, x1 - x0, d), (x0, y0 + d, d, y1 - y0 - 2 * d), (x1 - d, y0 + d, d, y1 - y0 - 2 * d)] {
            fill(x, y, bw, bh, BOX_LINE);
        }
        pen.picture_centred(&id, &mask, cx, layout.b0() - b / 2.0, [STANCE_ICON, STANCE_ICON], [c, c, c, 1.0]);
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

/// Draws the frame rate readout `mode` at the top right under `below` (the order box or what is under it): Compact and
/// Full in the order box's own dress and between its edges, FPS the number alone. `others`: the other teams' boxes the
/// full readout stays above; `team`: the colour of the box. Returns the readout's bottom in units, when it is drawn.
#[allow(clippy::too_many_arguments)]
pub fn draw_modern_dev(w: i32, h: i32, layout: &ModernLayout, mode: Mode, facts: &perf_panel::Facts, panels: bool, below: f32, others: usize, team: u32, art: &ModernArt) -> Option<f32> {
    let mut rows = perf_panel::lines(mode, facts);
    if rows.is_empty() {
        return None;
    }
    begin(w, h);
    let pen = Pen::new(art, layout);
    let place = layout.readout_box(mode, rows.len(), panels, below, others);
    rows.truncate(place.bases.len());
    if panels && mode != Mode::Fps {
        pen.boxed(place.boxed, team);
    }
    let p = rogue_reborn::hud_modern::pick_for(Role::L, pen.s);
    // Unrounded, so that fixed digits add up to the same width as the text drawn whole
    let width = |t: &str| pen.art.font(p.font).map_or(0.0, |f| f.width(t) * p.scale / pen.s);
    for piece in perf_panel::pieces(&rows, place.left, place.right, GROUP, GROUP, &width) {
        let ink = match piece.cue {
            perf_panel::Cue::Neutral | perf_panel::Cue::Good => TEXT,
            perf_panel::Cue::Slow => perf_panel::SLOW,
            perf_panel::Cue::Bad => perf_panel::BAD,
        };
        pen.draw_picked(p, &piece.text, 0.0, piece.x, place.bases[piece.row], TextAlign::Left, ink);
    }
    end();
    Some(place.boxed[3])
}
