//! The shell's art and fonts, found through the data path (a mod's over data/'s): a bitmap by its
//! name (the original names `.bmp`, the files are `.rsb`), its size, and the fonts by their fdf names.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::rc::Rc;

use crate::datapath::DataPath;
use crate::ui::font::Font;

/// The folders a shell bitmap is looked for in, in order
pub const BITMAP_DIRS: [&str; 9] = ["bitmap", "shell", "shell/briefing", "shell/intel", "shell/cursor", "shell/faces", "shell/roster", "splash", "armpatch"];

pub struct Assets {
    pub dp: DataPath,
    fonts: RefCell<HashMap<String, Option<Rc<Font>>>>,
    // The gamedata::changes count the fonts were read at: a language chosen since reads them again
    fonts_read: std::cell::Cell<u64>,
    pub(super) sizes: RefCell<HashMap<String, Option<(u32, u32)>>>,
}

impl Assets {
    pub fn new(dp: DataPath) -> Assets {
        Assets { dp, fonts: RefCell::default(), fonts_read: std::cell::Cell::new(crate::gamedata::changes()), sizes: RefCell::default() }
    }

    pub fn bitmap_path(&self, name: &str) -> Option<PathBuf> {
        self.dp.find_in(&BITMAP_DIRS, name, "rsb")
    }

    /// The bitmap's width and height (all its frames), from its header
    pub fn bitmap_size(&self, name: &str) -> Option<(u32, u32)> {
        if let Some(s) = self.sizes.borrow().get(name) {
            return *s;
        }
        let size = self.bitmap_path(name).and_then(|p| {
            let mut head = [0u8; 12];
            std::fs::File::open(p).ok()?.read_exact(&mut head).ok()?;
            let w = u32::from_le_bytes(head[4..8].try_into().ok()?);
            let h = u32::from_le_bytes(head[8..12].try_into().ok()?);
            Some((w, h))
        });
        self.sizes.borrow_mut().insert(name.to_string(), size);
        size
    }

    /// A font by its fdf name, from the first root with a `font/fonts.fdf`
    pub fn font(&self, name: &str) -> Option<Rc<Font>> {
        let key = name.to_ascii_uppercase();
        if self.fonts_read.replace(crate::gamedata::changes()) != crate::gamedata::changes() {
            self.fonts.borrow_mut().clear();
        }
        if let Some(f) = self.fonts.borrow().get(&key) {
            return f.clone();
        }
        let dir = self.dp.roots.iter().find_map(|r| crate::util::find_path(r, "font/fonts.fdf")).and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let font = dir.and_then(|d| match Font::read(&d, name) {
            Ok(f) => Some(Rc::new(f)),
            Err(e) => {
                eprintln!("shell: {e:#}");
                None
            }
        });
        self.fonts.borrow_mut().insert(key, font.clone());
        font
    }

    /// How wide a line is in a font with `gap` columns between the characters (the fdf's when None)
    pub fn text_width(&self, font: &str, gap: Option<usize>, text: &str) -> f32 {
        let Some(f) = self.font(font) else { return text.chars().count() as f32 * 8.0 };
        let n = text.chars().count();
        let w = f.width(text);
        match gap {
            Some(g) if n > 1 => w - f.kerning as f32 * (n - 1) as f32 + g as f32 * (n - 1) as f32,
            _ => w,
        }
    }

    /// A fixed-pitch line's advance and the kerning after its last character, in a font: 8 and 0 without the font
    pub fn fixed_pitch(&self, font: &str) -> (f32, f32) {
        self.font(font).map_or((8.0, 0.0), |f| (f.fixed_advance() as f32, f.kerning as f32))
    }

    pub fn text_height(&self, font: &str) -> f32 {
        self.font(font).map_or(12.0, |f| f.height())
    }
}
