//! The original's bitmap fonts (`data/font`, described by `fonts.fdf`).
//!
//! Each font is one RSB, a column of cells from character 32 to 255. The plain fonts draw their
//! ink in magenta on black, and the antialiased ones in grey on black, so a pixel's brightness
//! is how much it covers. The text is proportional, as the original draws it: each glyph is as
//! wide as its columns with any pixel that is not black (the faintest edge too), and the next
//! starts the fdf's kerning after it. Cell 32 is blank in
//! use, but holds a short line as wide as a space.

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::rsb;

/// Coverage below this is drawn as none
const FAINT: u8 = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Glyph {
    /// The first lit column, and how many columns from there to the last
    left: usize,
    width: usize,
}

/// A font, or the dot font (`hud::draw_glyph`) that stands in when the game's are not there
#[derive(Clone, Debug)]
pub struct Font {
    pub cell: [usize; 2],
    pub kerning: usize,
    glyphs: Vec<Glyph>,
    /// How much each pixel of the column of cells covers, 0 to 255, top row first
    pub coverage: Vec<u8>,
}

/// One font's line in `fonts.fdf`
#[derive(Clone, Debug, PartialEq)]
pub struct FontDef {
    pub name: String,
    pub file: String,
    pub cell: [usize; 2],
    pub first: u32,
    pub last: u32,
    pub kerning: usize,
}

/// The fonts `fonts.fdf` describes
pub fn read_fdf(text: &str) -> Vec<FontDef> {
    text.lines().filter_map(|line| {
        let line = line.split("//").next()?.trim();
        let mut quoted = line.split('"');
        let (_, name, _, file, rest) = (quoted.next()?, quoted.next()?, quoted.next()?, quoted.next()?, quoted.next()?);
        let n: Vec<usize> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        let &[w, h, first, last, kerning] = n.as_slice() else { return None };
        Some(FontDef { name: name.to_string(), file: file.to_string(), cell: [w, h], first: first as u32, last: last as u32, kerning })
    }).collect()
}

/// The text drawn over the game in the original's style, by what it is. Each is written in one of
/// the original's fonts (see `font_name`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InGameText {
    /// The lines at the bottom left: kills, ammunition, terrorists left, the time
    Status,
    /// The kill feed and the game's messages
    Feed,
    /// The message in the middle of the view (a round's or the mission's end)
    Message,
    /// A range finder's figure
    Range,
    /// A name over a teammate
    Tag,
    /// Our readouts: the lag meter and the debug lines
    Dev,
}

impl InGameText {
    pub const ALL: [InGameText; 6] = [InGameText::Status, InGameText::Feed, InGameText::Message, InGameText::Range, InGameText::Tag, InGameText::Dev];

    /// The original's font for it, by its fonts.fdf name. The original writes its messages over
    /// the view in OCR-B 12, its end-of-mission banner in Impact 18 (antialiased), and the names
    /// in its team panels in OCR-B 10. The kill feed is written as its messages are. The status
    /// lines, name tags and readouts are ours, in the panels' OCR-B 10, so the status block at the
    /// top left and the readouts at the top right are one size.
    pub fn font_name(self) -> &'static str {
        match self {
            InGameText::Feed | InGameText::Range => "OCRB12",
            InGameText::Message => "IMPACT18_A",
            InGameText::Status | InGameText::Tag | InGameText::Dev => "OCRB10",
        }
    }

    /// The font it is drawn in with the HUD in the original's style (`original`) or not: the
    /// game's font in the original's style, and None (the dot font, as it always was) under the
    /// modern HUD, which keeps its look as it is: there the kill feed and the lag meter are the
    /// only lines drawn this way.
    pub fn font_for(self, original: bool) -> Option<&'static str> {
        original.then(|| self.font_name())
    }
}

impl Font {
    /// The game's font named `name` in `data/font/fonts.fdf`, found as the original finds its
    /// files: the active mods' before data's. Black Ops' language tool copies the language's
    /// `fontsXX.fdf` over `fonts.fdf`, so this is the language's set. None without it.
    pub fn original(name: &str) -> Option<Font> {
        Font::read(Path::new("data/font"), name).inspect_err(|e| eprintln!("{e:#}")).ok()
    }

    /// The game's font, or the dot font `height` tall when the game's data has none
    pub fn original_or_dots(name: &str, height: usize) -> Font {
        Font::original(name).unwrap_or_else(|| Font::dots(height))
    }

    /// The font named `name` in `dir`'s `fonts.fdf`
    pub fn read(dir: &Path, name: &str) -> Result<Font> {
        let fdf = crate::gamedata::read(dir.join("fonts.fdf")).with_context(|| format!("no fonts.fdf in {}", dir.display()))?;
        let defs = read_fdf(&String::from_utf8_lossy(&fdf));
        let Some(def) = defs.iter().find(|d| d.name.eq_ignore_ascii_case(name)) else { bail!("fonts.fdf has no font {name}") };
        if def.first != 32 {
            bail!("font {name} starts at character {}, not 32", def.first);
        }
        // The fdf names a BMP, and the files are RSBs of the same name in any case. Each is looked
        // for on its own, as the original does, so a mod's font replaces data's even when the mod
        // has only some of the fonts.
        let stem = Path::new(&def.file).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let file = crate::gamedata::resolve(&dir.join(format!("{stem}.rsb"))).or_else(|| {
            crate::gamedata::read_dir(dir).ok()?.flatten().map(|e| e.path())
                .find(|p| p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase() == stem) && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("rsb")))
        }).with_context(|| format!("no {stem}.rsb in {}", dir.display()))?;
        let tex = rsb::read(&file)?;
        if tex.width as usize != def.cell[0] {
            bail!("{} is {} wide, not the {} its cells are", file.display(), tex.width, def.cell[0]);
        }
        Ok(Font::from_pixels(&tex.to_rgba8(), def.cell, def.kerning))
    }

    /// A font from a column of cells as RGBA pixels, character 32 first
    pub fn from_pixels(rgba: &[u8], cell: [usize; 2], kerning: usize) -> Font {
        let [w, h] = cell;
        let raw: Vec<u8> = rgba.chunks(4).map(|p| p[0].max(p[1]).max(p[2])).collect();
        let cells = raw.len() / (w * h).max(1);
        // A glyph spans the columns with any pixel that is not black, however faint (the
        // antialiased fonts' edges count). Its first column is the first such column after the
        // cell's own first: ink in that column alone (the plain fonts' specks) never starts a glyph
        let glyphs = (0..cells).map(|g| {
            let lit: Vec<usize> = (0..w).filter(|&x| (0..h).any(|y| raw[(g * h + y) * w + x] > 0)).collect();
            let left = lit.iter().copied().find(|&x| x > 0).unwrap_or(0);
            match lit.last() {
                Some(&b) => Glyph { left, width: b + 1 - left },
                None => Glyph::default(),
            }
        }).collect();
        let mut coverage: Vec<u8> = raw.into_iter().map(|c| if c < FAINT { 0 } else { c }).collect();
        // The space's line marks its width and is not drawn
        coverage.iter_mut().take(w * h).for_each(|c| *c = 0);
        Font { cell, kerning, glyphs, coverage }
    }

    /// The dot font, this tall: only for when the game's fonts are not there
    pub fn dots(height: usize) -> Font {
        Font { cell: [height * 4 / 5, height], kerning: 0, glyphs: Vec::new(), coverage: Vec::new() }
    }

    pub fn is_dots(&self) -> bool {
        self.glyphs.is_empty()
    }

    pub fn height(&self) -> f32 {
        self.cell[1] as f32
    }

    /// Whether the font draws `ch` itself, not as the question mark that stands in for it
    pub fn has(&self, ch: char) -> bool {
        let code = ch as u32;
        ch == ' ' || ((32..32 + self.glyphs.len() as u32).contains(&code) && self.glyphs[(code - 32) as usize].width > 0)
    }

    /// The cell a character is drawn from: its own, or the question mark's if it has none
    fn glyph_of(&self, ch: char) -> usize {
        let code = ch as u32;
        let i = if (32..32 + self.glyphs.len() as u32).contains(&code) { (code - 32) as usize } else { usize::MAX };
        match self.glyphs.get(i) {
            Some(g) if g.width > 0 => i,
            _ if ch == ' ' => 0,
            _ => ('?' as u32 - 32) as usize,
        }
    }

    /// Where each character goes: its cell, the first column of the cell to draw, how many
    /// columns, and how far along the line it starts
    pub fn layout(&self, text: &str) -> Vec<(usize, usize, usize, f32)> {
        let mut x = 0.0;
        text.chars().map(|ch| {
            let (cell, left, width, advance) = if self.is_dots() {
                (0, 0, 0, self.cell[0] as f32)
            } else {
                let g = self.glyph_of(ch);
                let glyph = self.glyphs[g];
                (g, glyph.left, glyph.width, (glyph.width + self.kerning) as f32)
            };
            let at = x;
            x += advance;
            (cell, left, width, at)
        }).collect()
    }

    /// How far each character advances in a fixed-pitch line: the widest inked glyph and the kerning
    pub fn fixed_advance(&self) -> usize {
        if self.is_dots() {
            return self.cell[0];
        }
        self.glyphs.iter().map(|g| g.width).max().unwrap_or(0) + self.kerning
    }

    /// How wide a line of text is
    pub fn width(&self, text: &str) -> f32 {
        if self.is_dots() {
            return text.chars().count() as f32 * self.cell[0] as f32;
        }
        let w: f32 = text.chars().map(|ch| (self.glyphs[self.glyph_of(ch)].width + self.kerning) as f32).sum();
        // No space after the last
        (w - self.kerning as f32).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font of 4 x 3 cells from 32 to 127, each glyph a bar of ink as wide as its code's last
    /// two bits plus one, a column in from the left; the space's line three wide
    fn bars() -> Font {
        let (w, h) = (4, 3);
        let mut rgba = vec![0u8; w * h * 96 * 4];
        for g in 0..96usize {
            let width = if g == 0 { 3 } else { (g + 32) % 4 + 1 };
            for x in 0..width.min(w - 1) {
                let o = ((g * h + 1) * w + 1 + x) * 4;
                rgba[o..o + 4].copy_from_slice(&[255, 0, 132, 255]);
            }
            // A speck of near black in the cell's first column, which never starts a glyph
            rgba[(g * h * w) * 4] = 8;
        }
        // Character 127 is blank, speck and all
        let o = (95 * h + 1) * w * 4;
        rgba[o..o + w * 4].fill(0);
        rgba[95 * h * w * 4] = 0;
        Font::from_pixels(&rgba, [w, h], 1)
    }

    #[test]
    fn the_fdf_is_read_as_the_original_lays_it_out() {
        let text = "// Font Definition File\n\n33\t// number of fonts\n\"OCRB14\"\t\"ocrb14.bmp\"\t\t16\t16\t32\t255\t1\t\"NORMAL\"\n\"OCRB14_A\" \"ocrb14_aa.bmp\" 16 16 32 255 1 \"ANTIALIASED\"\n";
        let defs = read_fdf(text);
        assert_eq!(defs.len(), 2);
        assert_eq!(defs[1], FontDef { name: "OCRB14_A".to_string(), file: "ocrb14_aa.bmp".to_string(), cell: [16, 16], first: 32, last: 255, kerning: 1 });
    }

    #[test]
    fn a_fixed_pitch_advance_is_the_widest_glyph_and_the_kerning() {
        assert_eq!(bars().fixed_advance(), 3 + 1);
    }

    /// OCRB12's widest glyph is 7 wide and its kerning 1: 8 a character. Reads the install RR_BO_INSTALL names
    #[test]
    fn the_installs_ocrb12_advances_eight() {
        let Some(install) = std::env::var_os("RR_BO_INSTALL") else { return };
        let font = Font::read(&Path::new(&install).join("data/font"), "OCRB12").unwrap();
        assert_eq!(font.fixed_advance(), 8);
    }

    #[test]
    fn text_is_as_wide_as_its_glyphs_and_the_kerning_between_them() {
        let font = bars();
        // A is 65: 2 wide; B 3 wide (capped at 3 by the cell); space 3
        assert_eq!(font.width("A"), 2.0);
        assert_eq!(font.width("AB"), 2.0 + 1.0 + 3.0);
        assert_eq!(font.width("A B"), 2.0 + 1.0 + 3.0 + 1.0 + 3.0);
        let laid: Vec<f32> = font.layout("A B").iter().map(|l| l.3).collect();
        assert_eq!(laid, [0.0, 3.0, 7.0]);
        // The specks in the first column do not start a glyph, and are not drawn
        assert_eq!(font.layout("A")[0].1, 1);
        assert_eq!(font.coverage[(65 - 32) * 12], 0);
        // The space's line is not drawn
        assert!(font.coverage[..12].iter().all(|&c| c == 0));
    }

    /// Any pixel that is not black counts toward a glyph's width, the faintest edge too, though it
    /// is too faint to draw
    #[test]
    fn a_faint_edge_widens_its_glyph() {
        let (w, h) = (6, 2);
        let mut rgba = vec![0u8; w * h * 2 * 4];
        // Cell 1 ('!'): a bright column at 1, a faint one (4 of 255) at 3
        for (x, v) in [(1, 255u8), (3, 4)] {
            let o = ((h + 1) * w + x) * 4;
            rgba[o..o + 4].copy_from_slice(&[v, v, v, 255]);
        }
        let font = Font::from_pixels(&rgba, [w, h], 1);
        assert_eq!(font.width("!"), 3.0);
        assert_eq!(font.coverage[(h + 1) * w + 3], 0, "too faint to draw");
    }

    /// The prompt's message in the game's own font: as wide as the original makes it, so that it
    /// wraps where the original's does in its 213-wide list
    #[test]
    fn the_start_prompts_message_is_as_wide_as_the_originals() {
        let Ok(font) = Font::read(Path::new("data/font"), "IMPACT14_A") else { return };
        assert_eq!(font.width("Press OK to start the mission."), 217.0);
        assert!(font.width("Press OK to start the") <= 213.0);
    }

    #[test]
    fn a_character_the_font_lacks_is_a_question_mark() {
        let font = bars();
        for ch in ['\u{7f}', 'é', '\u{2603}'] {
            assert_eq!(font.layout(&ch.to_string())[0].0, '?' as usize - 32, "{ch:?}");
        }
    }

    #[test]
    fn the_dot_font_stands_in_without_the_games_fonts() {
        let font = Font::read(Path::new("no/such/dir"), "OCRB12_A").unwrap_or(Font::dots(10));
        assert!(font.is_dots());
        assert_eq!(font.width("ABC"), 24.0);
    }

    #[test]
    fn original_hud_text_uses_ocrb() {
        // The lines over the view are written in OCR-B, as the original's messages and panels are
        for kind in [InGameText::Status, InGameText::Feed, InGameText::Tag, InGameText::Dev] {
            assert!(kind.font_name().starts_with("OCRB"), "{kind:?} is in {}", kind.font_name());
        }
        assert_eq!(InGameText::Feed.font_name(), "OCRB12");
        // The status block and the readouts across the top are one size
        assert_eq!(InGameText::Status.font_name(), InGameText::Dev.font_name());
        assert_eq!(InGameText::Message.font_name(), "IMPACT18_A");
        // With the game's data, each is the game's own font, read through the data path
        if crate::gamedata::resolve(Path::new("data/font/fonts.fdf")).is_none() {
            return;
        }
        let fdf = read_fdf(&String::from_utf8_lossy(&crate::gamedata::read("data/font/fonts.fdf").unwrap()));
        for kind in InGameText::ALL {
            let font = Font::original(kind.font_name()).unwrap_or_else(|| panic!("no {} in the game's data", kind.font_name()));
            assert!(!font.is_dots(), "{kind:?}");
            // As big as the loaded fonts.fdf says, whichever game's it is; any case of the name
            let def = fdf.iter().find(|d| d.name == kind.font_name()).unwrap();
            assert_eq!(font.cell, def.cell, "{kind:?}");
            assert!(font.height() > 0.0);
            assert_eq!(Font::original(&kind.font_name().to_lowercase()).unwrap().cell, def.cell);
        }
    }

    #[test]
    fn the_modern_hud_keeps_the_dot_font_for_the_feed_and_the_lag_meter() {
        // The modern HUD's look stays as it was: the lines hud.rs draws under it are the dots
        for kind in [InGameText::Feed, InGameText::Dev] {
            assert_eq!(kind.font_for(false), None, "{kind:?}");
        }
        assert_eq!(InGameText::Feed.font_for(true), Some("OCRB12"));
        assert!(InGameText::Dev.font_for(true).is_some_and(|n| n.starts_with("OCRB")));
        for kind in InGameText::ALL {
            assert_eq!(kind.font_for(true), Some(kind.font_name()));
        }
    }

    #[test]
    fn missing_font_falls_back_to_dots() {
        assert!(Font::original("NO_SUCH_FONT").is_none());
        let font = Font::original_or_dots("NO_SUCH_FONT", 14);
        assert!(font.is_dots());
        assert_eq!(font.height(), 14.0);
    }

    // A folder of its own, emptied first
    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rogue-reborn-font-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_missing_fdf_or_picture_is_an_error_not_a_panic() {
        // No fonts.fdf at all
        let empty = temp_dir("empty");
        let err = Font::read(&empty, "OCRB12").unwrap_err();
        assert!(format!("{err:#}").contains("fonts.fdf"), "{err:#}");
        // A fonts.fdf naming a picture that is not there
        let no_rsb = temp_dir("no-rsb");
        std::fs::write(no_rsb.join("fonts.fdf"), "1\n\"OCRB12\"\t\"ocrb12.bmp\"\t13\t13\t32\t255\t1\t\"NORMAL\"\n").unwrap();
        let err = Font::read(&no_rsb, "OCRB12").unwrap_err();
        assert!(format!("{err:#}").contains("ocrb12.rsb"), "{err:#}");
        // A font the fdf does not have
        assert!(Font::read(&no_rsb, "IMPACT18_A").is_err());
        // Either way the game's text gets the dot font
        let font = Font::read(&no_rsb, "OCRB12").unwrap_or_else(|_| Font::dots(14));
        assert!(font.is_dots());
        let _ = std::fs::remove_dir_all(&empty);
        let _ = std::fs::remove_dir_all(&no_rsb);
    }

    #[test]
    fn the_games_fonts_are_proportional() {
        let Ok(font) = Font::read(Path::new("data/font"), "OCRB14_A") else { return };
        assert_eq!(font.cell, [16, 16]);
        assert!(font.width("i") < font.width("m"));
        assert!(font.width("Team Survival") < 13.0 * 16.0);
        assert!(font.width(" ") > 0.0);
        let plain = Font::read(Path::new("data/font"), "OCRB14").unwrap();
        assert!(plain.width("Team Survival") > 0.0);
    }
}
