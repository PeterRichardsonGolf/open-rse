//! The launcher's painter: a frame's drawing context (`Cx`) and `Ink`, the few ways every page
//! draws text, boxes, rules, the focus ring and pictures, in the launcher's units.

use eframe::egui::{self, Align, Color32, Pos2, Rect, Stroke, StrokeKind, Vec2};

use super::bitmap_text::Typeface;
use super::ops_layout::R;
use super::tokens::{FOCUS, RADIUS};

/// A frame's drawing: the painter, the context, the unit, and where the screen starts
pub struct Cx {
    pub ctx: egui::Context,
    pub p: egui::Painter,
    pub u: f32,
    pub origin: Vec2,
}

impl Cx {
    pub fn rect(&self, r: &R) -> Rect {
        Rect::from_min_size(Pos2::new(r.x + self.origin.x, r.y + self.origin.y), egui::vec2(r.w, r.h))
    }
}

/// What a page draws with: the frame and the game's font
pub struct Ink<'a> {
    pub cx: &'a Cx,
    pub face: &'a Typeface,
}

impl Ink<'_> {
    /// Text in the game's font at the listed size
    pub fn say(&self, listed: u32, at: Pos2, align: Align, text: &str, colour: Color32) {
        let cx = self.cx;
        self.face.draw(&cx.ctx, &cx.p, listed, cx.u, at, align, text, colour);
    }

    pub fn text_w(&self, listed: u32, text: &str) -> f32 {
        self.face.width(&self.cx.ctx, listed, self.cx.u, text)
    }

    /// egui's own font at a body size, in this frame's unit
    pub fn body_font(&self, size: f32) -> egui::FontId {
        egui::FontId::proportional(size * self.cx.u.max(0.75))
    }

    /// A line of body text laid out (wrapped at `wrap` when it is finite), to measure or draw
    pub fn body_galley(&self, size: f32, text: &str, colour: Color32, wrap: f32) -> std::sync::Arc<egui::Galley> {
        self.cx.p.layout(text.to_string(), self.body_font(size), colour, wrap)
    }

    /// Body text wrapped to `wide` and cut at `rows` lines, laid out but not drawn
    pub fn note_galley(&self, size: f32, text: &str, colour: Color32, wide: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
        let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat::simple(self.body_font(size), colour));
        job.wrap = egui::text::TextWrapping { max_width: wide, max_rows: rows, break_anywhere: false, overflow_character: Some('\u{2026}') };
        self.cx.p.layout_job(job)
    }

    /// Body text in egui's own font, wrapped to `rect` and cut at `rows` lines
    pub fn body(&self, rect: Rect, size: f32, rows: usize, text: &str, colour: Color32) {
        let cx = self.cx;
        let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat::simple(self.body_font(size), colour));
        job.wrap = egui::text::TextWrapping { max_width: rect.width(), max_rows: rows, break_anywhere: false, overflow_character: Some('\u{2026}') };
        let galley = cx.p.layout_job(job);
        cx.p.galley(rect.min, galley, colour);
    }

    /// Body text wrapped to `rect`'s width, all of it, moved up by `top` and cut to `rect`; its whole height
    pub fn body_scrolled(&self, rect: Rect, size: f32, text: &str, colour: Color32, top: f32) -> f32 {
        let cx = self.cx;
        let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat::simple(self.body_font(size), colour));
        job.wrap = egui::text::TextWrapping { max_width: rect.width(), ..Default::default() };
        let galley = cx.p.layout_job(job);
        let height = galley.size().y;
        cx.p.with_clip_rect(rect).galley(rect.min - egui::vec2(0.0, top), galley, colour);
        height
    }

    /// Body text wrapped to `rect`'s width less `pad` each side, at most `rows` rows, each row centred, the block centred
    /// in `rect` up and down
    pub fn body_centred(&self, rect: Rect, pad: f32, size: f32, rows: usize, text: &str, colour: Color32) {
        let cx = self.cx;
        let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat::simple(self.body_font(size), colour));
        job.wrap = egui::text::TextWrapping { max_width: (rect.width() - 2.0 * pad).max(1.0), max_rows: rows, break_anywhere: false, overflow_character: Some('\u{2026}') };
        job.halign = egui::Align::Center;
        let galley = cx.p.layout_job(job);
        cx.p.galley(Pos2::new(rect.center().x, rect.center().y - galley.size().y / 2.0), galley, colour);
    }

    /// A line of the game's font in a box, centred up and down
    pub fn say_in(&self, listed: u32, r: Rect, align: Align, pad: f32, text: &str, colour: Color32) {
        let h = self.face.height(&self.cx.ctx, listed, self.cx.u);
        let x = match align {
            Align::Min => r.left() + pad,
            Align::Center => r.center().x,
            Align::Max => r.right() - pad,
        };
        self.say(listed, Pos2::new(x, r.center().y - h / 2.0), align, text, colour);
    }

    pub fn fill(&self, r: Rect, colour: Color32) {
        self.cx.p.rect_filled(r, 0.0, colour);
    }

    pub fn round(&self, r: Rect, radius: f32, colour: Color32) {
        self.cx.p.rect_filled(r, radius * self.cx.u, colour);
    }

    pub fn outline(&self, r: Rect, width: f32, colour: Color32) {
        self.cx.p.rect_stroke(r, 0.0, Stroke::new((width * self.cx.u).max(1.0), colour), StrokeKind::Inside);
    }

    /// The one focus ring: 2u FOCUS, 3u outside the element
    pub fn ring(&self, r: Rect) {
        let u = self.cx.u;
        crate::launcher::mouse::ringed(&self.cx.ctx, r);
        self.cx.p.rect_stroke(r.expand(3.0 * u), RADIUS * u, Stroke::new((2.0 * u).max(1.5), FOCUS), StrokeKind::Outside);
    }

    /// A picture in a rectangle, kept in proportion and centred
    pub fn picture_in(&self, tex: &egui::TextureHandle, r: Rect, scale: f32) {
        let s = tex.resolution_vec2();
        let size = if scale > 0.0 { s * scale } else { s * (r.width() / s.x).min(r.height() / s.y) };
        let rect = Rect::from_center_size(r.center(), size);
        self.cx.p.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }
}
