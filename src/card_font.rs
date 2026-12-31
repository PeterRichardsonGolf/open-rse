//! The test run card's face. The card is a tester's overlay, not the game's UI, so it is set in a
//! face of its own: Fira Sans (SIL Open Font License 1.1) in three weights, read at run time from
//! the addon folder `addons/testcard/fonts` beside the game (it is not in the repository;
//! test-runs/README.md says where it comes from). Its runs of text are measured here and
//! rasterised to coverage at the window's own pixel size, so nothing is scaled up.
//!
//! Without the addon, the card falls back to the game's own font (`data/font`, which has small
//! letters), scaled to the size asked for; without the game's data, to the HUD's dot capitals,
//! which the card draws itself (`raster` gives none). A face that lacks a character the card uses
//! shows a stand-in for it (`shown`): the arrows in words, the middle dot as a hyphen, an
//! accented letter as its plain one.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ab_glyph::{Font as _, FontRef, PxScale, ScaleFont, point};

use crate::ui::font::Font;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Medium,
    SemiBold,
}

/// Where the card's face comes from
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Fira Sans, the design's face, from the addon folder
    Fira,
    /// The game's own font, from its data
    Game,
    /// The HUD's dot capitals
    Caps,
}

/// The addon folder of the card's face and pictures, under the game's folder
pub const ADDON: &str = "addons/testcard";
const FILES: [&str; 3] = ["FiraSans-Regular.ttf", "FiraSans-Medium.ttf", "FiraSans-SemiBold.ttf"];
/// The game's fonts the card falls back to, smallest first (the modern HUD's)
const GAME_FONTS: [&str; 6] = ["OCRB10_A", "OCRB12_A", "OCRB16_A", "OCRB18_A", "OCRB22_A", "OCRB24_A"];

/// The punctuation the HUD's dot capitals have, besides letters and digits: the card's last
/// fallback, and so what a list's text may use
pub const CAPS_PUNCTUATION: &str = " .,:;'!?()[]%/+=_<>-";

/// The card's addon folder: beside the program first, as the game's folder holds `rr` and its
/// `addons/`; else the one in the folder the game runs in
pub fn addon_dir() -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(ADDON)));
    beside.filter(|d| d.is_dir()).unwrap_or_else(|| crate::portable::addon(ADDON))
}

/// Whether the dot capitals draw `c` (a small letter as its capital): what every face draws
pub fn caps_has(c: char) -> bool {
    c.is_ascii_alphanumeric() || CAPS_PUNCTUATION.contains(c)
}

/// What the design face draws: the Latin characters (U+20 to U+7E and U+A0 to U+FF), the dashes,
/// quotes, bullet and ellipsis (U+2010 to U+2027) and the arrows
pub fn design_has(c: char) -> bool {
    matches!(c as u32, 0x20..=0x7E | 0xA0..=0xFF | 0x2010..=0x2027 | 0x2190..=0x2195 | 0x2212)
}

/// The card's face, one of the three
pub enum Face {
    Fira([FontRef<'static>; 3]),
    /// The game's fonts, each a size
    Game(Vec<Font>),
    Caps,
}

/// How wide a dot capital is at `px`, as the HUD draws them
const CAPS_ADVANCE: f32 = 0.8;
/// How far below its top a fallback face's baseline is, of its height
const BASELINE: f32 = 0.8;
/// ours: how tall a fallback face's line is for a size, so that the game's font's capitals stand
/// about as tall as the design face's
const LINE: f32 = 1.25;

impl Face {
    /// The three weights read from `dir`, or none if one is missing or does not read
    pub fn fira(dir: &Path) -> Option<Face> {
        let read = |file: &str| {
            let bytes: &'static [u8] = Box::leak(std::fs::read(dir.join(file)).ok()?.into_boxed_slice());
            FontRef::try_from_slice(bytes).ok()
        };
        Some(Face::Fira([read(FILES[0])?, read(FILES[1])?, read(FILES[2])?]))
    }

    /// The game's fonts, none if it has none
    pub fn game(fonts: Vec<Font>) -> Option<Face> {
        let fonts: Vec<Font> = fonts.into_iter().filter(|f| !f.is_dots()).collect();
        (!fonts.is_empty()).then_some(Face::Game(fonts))
    }

    pub fn kind(&self) -> Kind {
        match self {
            Face::Fira(_) => Kind::Fira,
            Face::Game(_) => Kind::Game,
            Face::Caps => Kind::Caps,
        }
    }

    /// Whether this face draws `c`
    pub fn has(&self, c: char) -> bool {
        match self {
            Face::Fira(f) => c == ' ' || f[0].glyph_id(c).0 != 0,
            Face::Game(fonts) => fonts.iter().all(|f| f.has(c)),
            Face::Caps => caps_has(c),
        }
    }

    /// `text` with a stand-in for each character this face does not draw
    pub fn shown<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if text.chars().all(|c| self.has(c)) {
            return Cow::Borrowed(text);
        }
        let mut out = String::new();
        for c in text.chars() {
            if self.has(c) {
                out.push(c);
            } else {
                let stand = stand_ins(c).into_iter().find(|s| s.chars().all(|c| self.has(c))).unwrap_or_else(|| "?".to_string());
                out.push_str(&stand);
            }
        }
        Cow::Owned(out)
    }

    /// The game's font for `px`: the one whose cell is nearest a line of that size, and its scale
    fn game_font(fonts: &[Font], px: f32) -> (&Font, f32) {
        let want = px * LINE;
        let f = fonts.iter().min_by(|a, b| (a.height() - want).abs().total_cmp(&(b.height() - want).abs())).expect("one font at least");
        (f, want / f.height())
    }

    /// How wide `text` is at `px` pixels, kerned
    pub fn width(&self, weight: Weight, px: f32, text: &str) -> f32 {
        match self {
            Face::Fira(f) => {
                let f = f[weight as usize].as_scaled(PxScale::from(px));
                let mut w = 0.0;
                let mut last = None;
                for c in text.chars() {
                    let id = f.glyph_id(c);
                    if let Some(prev) = last {
                        w += f.kern(prev, id);
                    }
                    w += f.h_advance(id);
                    last = Some(id);
                }
                w
            }
            Face::Game(fonts) => {
                let (f, k) = Face::game_font(fonts, px);
                f.width(&self.shown(text)) * k
            }
            Face::Caps => self.shown(text).chars().count() as f32 * px * CAPS_ADVANCE,
        }
    }

    /// The face's ascent and descent at `px` pixels (the descent is below the baseline, negative)
    pub fn metrics(&self, weight: Weight, px: f32) -> (f32, f32) {
        match self {
            Face::Fira(f) => {
                let f = f[weight as usize].as_scaled(PxScale::from(px));
                (f.ascent(), f.descent())
            }
            Face::Game(_) | Face::Caps => (px * LINE * BASELINE, -px * LINE * (1.0 - BASELINE)),
        }
    }

    /// `text` at `px` pixels, its pen starting at the raster's left edge; none for the dot
    /// capitals, which the card draws itself
    pub fn raster(&self, weight: Weight, px: f32, text: &str) -> Option<Raster> {
        match self {
            Face::Fira(f) => Some(fira_raster(&f[weight as usize], px, text)),
            Face::Game(fonts) => {
                let (f, k) = Face::game_font(fonts, px);
                Some(game_raster(f, k, &self.shown(text)))
            }
            Face::Caps => None,
        }
    }
}

/// What may stand in for a character a face lacks, best first
fn stand_ins(c: char) -> Vec<String> {
    const PLAIN: &str = "AAAAAAaaaaaaCcEEEEeeeeIIIIiiiiNnOOOOOOooooooUUUUuuuuYyy";
    const ACCENTED: &str = "\u{c0}\u{c1}\u{c2}\u{c3}\u{c4}\u{c5}\u{e0}\u{e1}\u{e2}\u{e3}\u{e4}\u{e5}\u{c7}\u{e7}\u{c8}\u{c9}\u{ca}\u{cb}\u{e8}\u{e9}\u{ea}\u{eb}\u{cc}\u{cd}\u{ce}\u{cf}\u{ec}\u{ed}\u{ee}\u{ef}\u{d1}\u{f1}\u{d2}\u{d3}\u{d4}\u{d5}\u{d6}\u{d8}\u{f2}\u{f3}\u{f4}\u{f5}\u{f6}\u{f8}\u{d9}\u{da}\u{db}\u{dc}\u{f9}\u{fa}\u{fb}\u{fc}\u{dd}\u{fd}\u{ff}";
    let fixed: &[&str] = match c {
        '\u{b7}' | '\u{2022}' | '\u{2010}'..='\u{2015}' | '\u{2212}' => &["-"],
        '\u{2026}' => &["...", "."],
        '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}' => &["'"],
        '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{201f}' => &["\"", "'"],
        '\u{2190}' => &["left"],
        '\u{2191}' => &["up"],
        '\u{2192}' => &["right"],
        '\u{2193}' => &["down"],
        '\u{d7}' => &["x"],
        _ => &[],
    };
    if !fixed.is_empty() {
        return fixed.iter().map(|s| s.to_string()).collect();
    }
    // An accented letter as its plain one
    match ACCENTED.chars().position(|a| a == c) {
        Some(i) => PLAIN.chars().nth(i).map(|p| vec![p.to_string()]).unwrap_or_default(),
        None => Vec::new(),
    }
}

/// The card's face, read once: the design face from the addon folder, else the game's font, else
/// the dot capitals
pub fn face() -> &'static Face {
    static FACE: OnceLock<Face> = OnceLock::new();
    FACE.get_or_init(|| {
        if let Some(f) = Face::fira(&addon_dir().join("fonts")) {
            return f;
        }
        let game = Face::game(GAME_FONTS.iter().filter_map(|n| Font::read(Path::new("data/font"), n).ok()).collect());
        match game {
            Some(g) => {
                eprintln!("no {ADDON}/fonts: the test card is drawn in the game's own font");
                g
            }
            None => {
                eprintln!("no {ADDON}/fonts and no game fonts: the test card is drawn in the HUD's capitals");
                Face::Caps
            }
        }
    })
}

/// A run of text as coverage, a byte a pixel, rows from the top: its width and height in pixels
/// and how far down its baseline is
pub struct Raster {
    pub w: usize,
    pub h: usize,
    pub baseline: f32,
    pub a: Vec<u8>,
}

fn fira_raster(font: &FontRef<'static>, px: f32, text: &str) -> Raster {
    let f = font.as_scaled(PxScale::from(px));
    let (ascent, descent) = (f.ascent(), f.descent());
    let mut advance = 0.0;
    let mut last = None;
    for c in text.chars() {
        let id = f.glyph_id(c);
        if let Some(prev) = last {
            advance += f.kern(prev, id);
        }
        advance += f.h_advance(id);
        last = Some(id);
    }
    let w = advance.ceil() as usize + 2;
    let h = (ascent - descent).ceil() as usize + 2;
    let baseline = ascent.ceil() + 1.0;
    let mut a = vec![0u8; w * h];
    let mut x = 1.0;
    let mut last = None;
    for c in text.chars() {
        let id = f.glyph_id(c);
        if let Some(prev) = last {
            x += f.kern(prev, id);
        }
        let glyph = id.with_scale_and_position(PxScale::from(px), point(x, baseline));
        if let Some(outline) = font.outline_glyph(glyph) {
            let b = outline.px_bounds();
            outline.draw(|gx, gy, cover| {
                let (px_x, px_y) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px_x >= 0 && px_y >= 0 && (px_x as usize) < w && (px_y as usize) < h {
                    let i = px_y as usize * w + px_x as usize;
                    a[i] = a[i].max((cover.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
            });
        }
        x += f.h_advance(id);
        last = Some(id);
    }
    Raster { w, h, baseline, a }
}

/// The game's font's line of text, scaled by `k` (each pixel the mean of the cell's pixels it
/// covers, so a smaller size stays smooth)
fn game_raster(f: &Font, k: f32, text: &str) -> Raster {
    let [cw, ch] = f.cell;
    let src_w = f.width(text).ceil() as usize + 1;
    let mut src = vec![0u8; src_w * ch];
    for (cell, left, gw, at) in f.layout(text) {
        for y in 0..ch {
            for x in 0..gw {
                let dx = at as usize + x;
                if dx < src_w {
                    let v = f.coverage[(cell * ch + y) * cw + left + x];
                    src[y * src_w + dx] = src[y * src_w + dx].max(v);
                }
            }
        }
    }
    let (w, h) = (((src_w as f32) * k).ceil().max(1.0) as usize, ((ch as f32) * k).round().max(1.0) as usize);
    let mut a = vec![0u8; w * h];
    for oy in 0..h {
        for ox in 0..w {
            let (x0, x1) = (ox as f32 / k, (ox + 1) as f32 / k);
            let (y0, y1) = (oy as f32 / k, (oy + 1) as f32 / k);
            let (mut sum, mut area) = (0.0, 0.0);
            for sy in y0.floor() as usize..(y1.ceil() as usize).min(ch) {
                for sx in x0.floor() as usize..(x1.ceil() as usize).min(src_w) {
                    let cover = ((sx as f32 + 1.0).min(x1) - (sx as f32).max(x0)).max(0.0) * ((sy as f32 + 1.0).min(y1) - (sy as f32).max(y0)).max(0.0);
                    sum += src[sy * src_w + sx] as f32 * cover;
                    area += cover;
                }
            }
            a[oy * w + ox] = if area > 0.0 { (sum / area).round() as u8 } else { 0 };
        }
    }
    Raster { w, h, baseline: h as f32 * BASELINE, a }
}

/// A game font for tests: `cell` sized cells for characters 32 to 255, each glyph a bar of ink
/// `ink` columns wide from its second column (the space blank)
pub fn test_game_font(cell: [usize; 2], ink: usize) -> Font {
    let [w, h] = cell;
    let mut rgba = vec![0u8; w * h * 224 * 4];
    for g in 1..224 {
        for y in 0..h {
            for x in 1..=ink.min(w - 1) {
                let i = ((g * h + y) * w + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
    Font::from_pixels(&rgba, cell, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The design face from the addon folder, where it is
    fn fira() -> Option<Face> {
        Face::fira(&addon_dir().join("fonts"))
    }

    #[test]
    fn each_face_says_what_it_draws() {
        for c in ('a'..='z').chain('A'..='Z').chain('0'..='9').chain(CAPS_PUNCTUATION.chars()) {
            assert!(caps_has(c) && design_has(c) && Face::Caps.has(c), "{c:?}");
        }
        // The arrows, the middle dot and an accented letter: the design face's, not the capitals'
        for c in ['\u{2191}', '\u{2190}', '\u{b7}', '\u{e9}', '\u{2026}', '"', '*'] {
            assert!(design_has(c) && !caps_has(c) && !Face::Caps.has(c), "{c:?}");
        }
        assert!(!design_has('\u{3a9}') && !design_has('\u{65e5}') && !design_has('\n'));
        // A game font with the Latin-1 cells only
        let game = Face::game(vec![test_game_font([8, 12], 5)]).unwrap();
        assert!(game.has('\u{e9}') && game.has('\u{b7}') && !game.has('\u{2191}') && !game.has('\u{2026}'));
        if let Some(f) = fira() {
            assert!(['\u{2191}', '\u{b7}', '\u{e9}', '\u{2026}'].iter().all(|&c| f.has(c)));
        }
    }

    #[test]
    fn a_face_shows_a_stand_in_for_what_it_lacks() {
        let caps = Face::Caps;
        assert_eq!(caps.shown("D-pad\u{2191}\u{2193} Move \u{b7} caf\u{e9} \u{2026} \u{201c}x\u{201d} \u{3a9}"), "D-padupdown Move - cafe ... 'x' ?");
        assert!(matches!(caps.shown("Pass"), Cow::Borrowed("Pass")));
        let game = Face::game(vec![test_game_font([8, 12], 5)]).unwrap();
        assert_eq!(game.shown("\u{2191} Redo \u{b7} caf\u{e9}"), "up Redo \u{b7} caf\u{e9}");
        // What is shown is all the face draws
        for face in [&caps, &game] {
            let s = face.shown("\u{2190}\u{2192} Ten at a time  1 of 2 \u{b7} rm05 \u{2013} \u{2022} \u{d7}");
            assert!(s.chars().all(|c| face.has(c)), "{s}");
        }
    }

    #[test]
    fn the_game_fonts_and_the_capitals_measure_and_draw_at_their_size() {
        // A game font of 8x12 cells, each glyph 5 columns and 1 apart: 6 columns a character, the
        // last without its gap; asked for 16 px the 12-row cell scales to a 20 px line
        let game = Face::game(vec![test_game_font([8, 12], 5)]).unwrap();
        let k = 16.0 * LINE / 12.0;
        assert!((game.width(Weight::Regular, 16.0, "Pass") - (4.0 * 6.0 - 1.0) * k).abs() < 1e-3);
        assert_eq!(game.width(Weight::SemiBold, 16.0, "Pass"), game.width(Weight::Regular, 16.0, "Pass"), "one weight");
        // The arrow it lacks is measured as the word that stands in for it
        assert_eq!(game.width(Weight::Regular, 16.0, "\u{2191}"), game.width(Weight::Regular, 16.0, "up"));
        let r = game.raster(Weight::Regular, 16.0, "Pass").unwrap();
        assert_eq!(r.h, 20);
        assert!(r.w as f32 >= game.width(Weight::Regular, 16.0, "Pass") && r.a.iter().any(|&a| a > 200));
        assert!((r.baseline - 16.0).abs() < 1e-3);
        // The biggest font nearest the size is taken
        let two = Face::game(vec![test_game_font([8, 12], 5), test_game_font([16, 24], 10)]).unwrap();
        assert_eq!(two.raster(Weight::Regular, 19.0, "A").unwrap().h, 24);
        // The capitals: 0.8 of the size a character, drawn by the card
        assert_eq!(Face::Caps.width(Weight::Regular, 10.0, "Pass"), 32.0);
        assert_eq!(Face::Caps.width(Weight::Regular, 10.0, "\u{2191}"), 16.0, "up");
        assert!(Face::Caps.raster(Weight::Regular, 10.0, "Pass").is_none());
        let (ascent, descent) = Face::Caps.metrics(Weight::Regular, 16.0);
        assert!((ascent - 16.0).abs() < 1e-4 && (descent + 4.0).abs() < 1e-4, "{ascent} {descent}");
        assert!(Face::game(Vec::new()).is_none());
    }

    #[test]
    fn the_design_face_is_read_from_the_addon_folder() {
        assert!(Face::fira(Path::new("/nonexistent/addons/testcard/fonts")).is_none());
        let Some(f) = fira() else {
            // Nothing to read here: the fallbacks are proven above
            assert!(!addon_dir().join("fonts").join(FILES[0]).exists());
            return;
        };
        assert_eq!(f.kind(), Kind::Fira);
        let w16 = f.width(Weight::Regular, 16.0, "Your teammate goes beside the door");
        assert!((f.width(Weight::Regular, 32.0, "Your teammate goes beside the door") / w16 - 2.0).abs() < 0.02);
        assert!(f.width(Weight::SemiBold, 16.0, "Pass") > f.width(Weight::Regular, 16.0, "Pass"));
        let r = f.raster(Weight::Regular, 16.0, "Pass").unwrap();
        assert!(r.w as f32 >= f.width(Weight::Regular, 16.0, "Pass") && r.h >= 16 && r.a.iter().any(|&a| a > 200));
        assert_eq!(face().kind(), Kind::Fira, "the card takes it");
    }
}
