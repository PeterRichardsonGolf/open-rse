//! The game's OCRB bitmap font in the launcher: the font's cells become one texture and each
//! glyph is a quad of it, drawn on whole pixels only (a glyph's pixel is one pixel, or a whole
//! number of them), so the type keeps the font's hard edges.
//!
//! The glyph widths and advances are `ui::font::Font`'s: this module only places them.

use crate::ui::font::Font;

/// The sizes OCRB comes in (OCRB14 is OCRB12's picture)
pub const SIZES: [u32; 6] = [10, 12, 16, 18, 22, 24];

/// The font size and the whole-pixel scale to draw a label listed at `listed` when the unit is
/// `u` **in the screen's pixels** (the window's height in pixels over 1080, `Typeface::pixels`): under 1.25 the listed size at 1x, from 1.25 to 2 one size up at
/// 1x, from 2 the listed size at 2x
pub fn scale_for(listed: u32, u: f32) -> (u32, u32) {
    let at = SIZES.iter().position(|s| *s >= listed).unwrap_or(SIZES.len() - 1);
    if u >= 2.0 {
        (SIZES[at], 2)
    } else if u >= 1.25 {
        (SIZES[(at + 1).min(SIZES.len() - 1)], 1)
    } else {
        (SIZES[at], 1)
    }
}

/// The glyphs per row of the atlas (a column of 224 cells would be too tall for some drivers)
const ATLAS_COLS: usize = 16;

/// The atlas as coverage bytes: its width, its height, and a row of `ATLAS_COLS` cells at a time
pub fn atlas(font: &Font) -> (usize, usize, Vec<u8>) {
    let [cw, ch] = font.cell;
    let cells = font.coverage.len() / (cw * ch).max(1);
    let rows = cells.div_ceil(ATLAS_COLS).max(1);
    let (w, h) = (ATLAS_COLS * cw, rows * ch);
    let mut px = vec![0u8; w * h];
    for g in 0..cells {
        let (ox, oy) = ((g % ATLAS_COLS) * cw, (g / ATLAS_COLS) * ch);
        for y in 0..ch {
            let src = (g * ch + y) * cw;
            px[(oy + y) * w + ox..(oy + y) * w + ox + cw].copy_from_slice(&font.coverage[src..src + cw]);
        }
    }
    (w, h, px)
}

/// One glyph to draw: where it starts along the line (in pixels, scale applied), the columns of
/// its cell to draw, and the cell
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub x: f32,
    pub cell: usize,
    pub left: usize,
    pub width: usize,
}

/// Where each glyph of `text` goes at `scale` pixels to a font pixel
pub fn quads(font: &Font, text: &str, scale: u32) -> Vec<Quad> {
    font.layout(text).into_iter().map(|(cell, left, width, at)| Quad { x: at * scale as f32, cell, left, width }).collect()
}

/// How wide `text` is at `scale`
pub fn width(font: &Font, text: &str, scale: u32) -> f32 {
    font.width(text) * scale as f32
}

#[cfg(feature = "launcher")]
pub use paint::{BitmapFont, Typeface};

#[cfg(feature = "launcher")]
mod paint {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use eframe::egui::{self, Align, Color32, Pos2, Rect};

    use super::{atlas, quads, scale_for, width, ATLAS_COLS};
    use crate::datapath::DataPath;
    use crate::ui::font::Font;

    /// A font with its texture
    pub struct BitmapFont {
        pub font: Font,
        tex: egui::TextureHandle,
        size: [usize; 2],
    }

    impl BitmapFont {
        pub fn new(ctx: &egui::Context, name: &str, font: Font) -> BitmapFont {
            let (w, h, cov) = atlas(&font);
            // White with the coverage as alpha, premultiplied, so a tint colours it as it is drawn
            let rgba: Vec<u8> = cov.iter().flat_map(|a| [*a, *a, *a, *a]).collect();
            let tex = ctx.load_texture(name, egui::ColorImage::from_rgba_premultiplied([w, h], &rgba), egui::TextureOptions::NEAREST);
            BitmapFont { font, tex, size: [w, h] }
        }

        /// Draws `text` with its top-left at `pos` (snapped to a whole pixel) and returns its width in points
        pub fn draw(&self, p: &egui::Painter, ppp: f32, pos: Pos2, text: &str, scale: u32, colour: Color32) -> f32 {
            let [cw, ch] = self.font.cell;
            let origin = Pos2::new((pos.x * ppp).round(), (pos.y * ppp).round());
            let mut mesh = egui::epaint::Mesh::with_texture(self.tex.id());
            for q in quads(&self.font, text, scale) {
                if q.width == 0 {
                    continue;
                }
                let s = scale as f32;
                let (col, row) = (q.cell % ATLAS_COLS, q.cell / ATLAS_COLS);
                let min = Pos2::new((origin.x + q.x) / ppp, origin.y / ppp);
                let rect = Rect::from_min_size(min, egui::vec2(q.width as f32 * s / ppp, ch as f32 * s / ppp));
                let (aw, ah) = (self.size[0] as f32, self.size[1] as f32);
                let (u0, u1) = (((col * cw + q.left) as f32) / aw, ((col * cw + q.left + q.width) as f32) / aw);
                let (v0, v1) = ((row * ch) as f32 / ah, ((row + 1) * ch) as f32 / ah);
                mesh.add_rect_with_uv(rect, Rect::from_min_max(Pos2::new(u0, v0), Pos2::new(u1, v1)), colour);
            }
            p.add(egui::Shape::mesh(mesh));
            width(&self.font, text, scale) / ppp
        }
    }

    /// The launcher's fonts: OCRB at each size, and any other font of `fonts.fdf` by its name, as each is first asked
    /// for; without the game's font the labels fall back to egui's own
    pub struct Typeface {
        dp: DataPath,
        fonts: RefCell<HashMap<String, Option<Rc<BitmapFont>>>>,
    }

    impl Typeface {
        pub fn new(dp: DataPath) -> Typeface {
            Typeface { dp, fonts: RefCell::default() }
        }

        fn get(&self, ctx: &egui::Context, size: u32) -> Option<Rc<BitmapFont>> {
            self.named(ctx, &format!("OCRB{size}"))
        }

        /// The font `name` of the install's `fonts.fdf`, read once
        fn named(&self, ctx: &egui::Context, name: &str) -> Option<Rc<BitmapFont>> {
            if let Some(f) = self.fonts.borrow().get(name) {
                return f.clone();
            }
            let dir = self.dp.roots.iter().find_map(|r| crate::util::find_path(r, "font/fonts.fdf")).and_then(|p| p.parent().map(|d| d.to_path_buf()));
            let font = dir.and_then(|d| Font::read(&d, name).ok()).map(|f| Rc::new(BitmapFont::new(ctx, name, f)));
            self.fonts.borrow_mut().insert(name.to_string(), font.clone());
            font
        }

        /// The line height of the font `name` of `fonts.fdf` (IMPACT24_A, the main menu's), in points at a scale of one;
        /// None when the install has no such font
        pub fn named_height(&self, ctx: &egui::Context, name: &str) -> Option<f32> {
            self.named(ctx, name).map(|f| f.font.height() / ctx.pixels_per_point())
        }

        /// How wide `text` is in the font `name` at `scale` pixels to a font pixel, in points (egui's own font's width
        /// at the size of `fallback_h` points when the install has no such font)
        pub fn named_width(&self, ctx: &egui::Context, p: &egui::Painter, name: &str, scale: u32, fallback_h: f32, text: &str) -> f32 {
            match self.named(ctx, name) {
                Some(f) => width(&f.font, text, scale) / ctx.pixels_per_point(),
                None => p.layout_no_wrap(text.to_string(), egui::FontId::proportional(fallback_h), Color32::WHITE).size().x,
            }
        }

        /// Draws `text` in the font `name` at `scale` with its top-left at `at` (egui's own font `fallback_h` points
        /// tall when the install has no such font)
        #[allow(clippy::too_many_arguments)]
        pub fn draw_named(&self, ctx: &egui::Context, p: &egui::Painter, name: &str, scale: u32, fallback_h: f32, at: Pos2, text: &str, colour: Color32) {
            match self.named(ctx, name) {
                Some(f) => {
                    f.draw(p, ctx.pixels_per_point(), at, text, scale, colour);
                }
                None => {
                    p.text(at, egui::Align2::LEFT_TOP, text, egui::FontId::proportional(fallback_h), colour);
                }
            }
        }

        /// The unit `u` of a page in the screen's pixels: a screen of two pixels a point shows a unit of one on two
        pub fn pixels(ctx: &egui::Context, u: f32) -> f32 {
            u * ctx.pixels_per_point()
        }

        /// How wide `text` is when set at the listed size with unit `u`, in points
        pub fn width(&self, ctx: &egui::Context, listed: u32, u: f32, text: &str) -> f32 {
            let (size, scale) = scale_for(listed, Self::pixels(ctx, u));
            // With no such font, egui's own at the size `draw` sets it in, measured as it is drawn
            self.width_at(ctx, size, scale, text)
        }

        /// How wide `text` is in the font of `size` at `scale` pixels to a font pixel
        pub fn width_at(&self, ctx: &egui::Context, size: u32, scale: u32, text: &str) -> f32 {
            match self.get(ctx, size) {
                Some(f) => width(&f.font, text, scale) / ctx.pixels_per_point(),
                None => {
                    // Asked before: inside `fonts_mut` the context is held, and asking it again never returns
                    let font = egui::FontId::proportional(size as f32 * scale as f32 / ctx.pixels_per_point());
                    ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x)
                }
            }
        }

        /// How tall a line is, in points
        pub fn height(&self, ctx: &egui::Context, listed: u32, u: f32) -> f32 {
            let (size, scale) = scale_for(listed, Self::pixels(ctx, u));
            match self.get(ctx, size) {
                Some(f) => f.font.height() * scale as f32 / ctx.pixels_per_point(),
                None => listed as f32 * u.max(0.6),
            }
        }

        /// Draws `text`: `at` is the left end, the middle or the right end of the line (by `align`) at its top
        pub fn draw(&self, ctx: &egui::Context, p: &egui::Painter, listed: u32, u: f32, at: Pos2, align: Align, text: &str, colour: Color32) {
            let (size, scale) = scale_for(listed, Self::pixels(ctx, u));
            self.draw_at(ctx, p, size, scale, at, align, text, colour);
        }

        /// The same in the font of `size` at an explicit scale
        pub fn draw_at(&self, ctx: &egui::Context, p: &egui::Painter, size: u32, scale: u32, at: Pos2, align: Align, text: &str, colour: Color32) {
            let w = self.width_at(ctx, size, scale, text);
            let x = match align {
                Align::Min => at.x,
                Align::Center => at.x - w / 2.0,
                Align::Max => at.x - w,
            };
            match self.get(ctx, size) {
                Some(f) => {
                    f.draw(p, ctx.pixels_per_point(), Pos2::new(x, at.y), text, scale, colour);
                }
                None => {
                    p.text(Pos2::new(x, at.y), egui::Align2::LEFT_TOP, text, egui::FontId::proportional(size as f32 * scale as f32 / ctx.pixels_per_point()), colour);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font of 4 x 3 cells from 32 to 127: each glyph a bar of ink as wide as its code's last two
    /// bits plus one, a column in from the left (as the font module's own tests have it)
    fn bars() -> Font {
        let (w, h) = (4, 3);
        let mut rgba = vec![0u8; w * h * 96 * 4];
        for g in 0..96usize {
            let width = if g == 0 { 3 } else { (g + 32) % 4 + 1 };
            for x in 0..width.min(w - 1) {
                let o = ((g * h + 1) * w + 1 + x) * 4;
                rgba[o..o + 4].copy_from_slice(&[255, 0, 132, 255]);
            }
        }
        Font::from_pixels(&rgba, [w, h], 1)
    }

    #[test]
    fn the_scale_follows_the_unit_in_whole_pixels() {
        assert_eq!(scale_for(16, 1.0), (16, 1));
        assert_eq!(scale_for(16, 0.6), (16, 1));
        assert_eq!(scale_for(16, 1.25), (18, 1));
        assert_eq!(scale_for(16, 1.9), (18, 1));
        assert_eq!(scale_for(16, 2.0), (16, 2));
        assert_eq!(scale_for(16, 3.0), (16, 2));
        // The sizes OCRB has: 14 is 16's neighbour below, and the largest has none above it
        assert_eq!(scale_for(14, 1.0), (16, 1));
        assert_eq!(scale_for(24, 1.5), (24, 1));
        assert_eq!(scale_for(10, 1.5), (12, 1));
    }

    #[cfg(feature = "launcher")]
    #[test]
    fn letters_take_the_same_part_of_the_window_at_any_system_scale() {
        use eframe::egui;
        let dir = tempfile::tempdir().unwrap();
        let dp = crate::datapath::DataPath::plain(dir.path());
        // A 3840x2160 screen at 100, 200 and 225 percent: the unit shrinks as the points grow, the letters' pixels stay
        let pixels = [1.0f32, 2.0, 2.25].map(|ppp| {
            let ctx = egui::Context::default();
            let mut input = egui::RawInput::default();
            input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(ppp), ..Default::default() });
            let mut wide = 0.0;
            let _ = ctx.run_ui(input, |ui| wide = super::Typeface::new(dp.clone()).width(ui.ctx(), 16, 2.0 / ppp, "MISSION ROSTER") * ppp);
            wide
        });
        assert!(pixels.iter().all(|w| (w - pixels[0]).abs() < 0.05 * pixels[0]), "{pixels:?}");
    }

    #[test]
    fn the_glyphs_advance_as_the_games_font_says() {
        let font = bars();
        for scale in [1u32, 2] {
            let q = quads(&font, "A B", scale);
            let laid: Vec<f32> = font.layout("A B").iter().map(|l| l.3 * scale as f32).collect();
            assert_eq!(q.iter().map(|g| g.x).collect::<Vec<_>>(), laid);
            assert_eq!(width(&font, "AB", scale), font.width("AB") * scale as f32);
        }
        assert_eq!(quads(&font, "A", 1)[0], Quad { x: 0.0, cell: 33, left: 1, width: 2 });
    }

    #[test]
    fn the_atlas_holds_every_cell_where_a_quad_looks_for_it() {
        let font = bars();
        let (w, h, px) = atlas(&font);
        assert_eq!((w, h), (16 * 4, 6 * 3));
        // 'A' is cell 33: column 1, row 2 of the atlas; its ink is on the cell's middle row
        let (ox, oy) = ((33 % 16) * 4, (33 / 16) * 3);
        assert_eq!(px[(oy + 1) * w + ox + 1], font.coverage[(33 * 3 + 1) * 4 + 1]);
        assert!(px[(oy + 1) * w + ox + 1] > 0);
        assert_eq!(px[oy * w + ox + 1], 0);
    }

    /// The main menu's font is read by its name from the install's fonts.fdf, as OCRB is. Skipped without the data
    #[cfg(feature = "launcher")]
    #[test]
    fn the_menu_font_is_read_by_name() {
        let dp = crate::datapath::DataPath::plain(std::path::Path::new("."));
        if !std::path::Path::new("data/font/fonts.fdf").exists() {
            eprintln!("SKIPPED: no data/font/fonts.fdf");
            return;
        }
        let ctx = eframe::egui::Context::default();
        let face = Typeface::new(dp);
        let want = crate::ui::font::Font::read(std::path::Path::new("data/font"), "IMPACT24_A").unwrap().height();
        assert_eq!(face.named_height(&ctx, "IMPACT24_A"), Some(want));
        assert_eq!(face.named_height(&ctx, "NO_SUCH_FONT"), None);
    }
}
