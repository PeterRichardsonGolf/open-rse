//! The test run's card, drawn over the frame with the HUD's layout (640x480 units, scaled by the
//! window's height). It is drawn after a picture is taken, so that no screenshot, dump or mark has it.

use rogue_reborn::hud_layout::HudLayout;
use rogue_reborn::hud_modern::CardClearance;
use rogue_reborn::testrun::{CARD_COLS, Card, Corner, Tone};
use crate::hud::draw_glyph;
use crate::opengl::*;

/// The text's size and the distance between lines, and the space round them, in units
const TEXT: f32 = 11.0;
const LINE: f32 = 15.0;
const PAD: f32 = 8.0;
/// How far the card stands from the sides, and from the top and bottom: below the debug text
/// at the top right, and the kill feed at the top left, and above the status at the bottom left
const SIDE: f32 = 10.0;
const TOP_RIGHT: f32 = 104.0;
const TOP_LEFT: f32 = 130.0;
const BOTTOM_LEFT: f32 = 130.0;
const BOTTOM_RIGHT: f32 = 12.0;

fn color(tone: Tone) -> [f32; 3] {
    match tone {
        Tone::Head => [0.55, 0.8, 1.0],
        Tone::Title => [1.0, 1.0, 1.0],
        Tone::Check => [0.92, 0.92, 0.75],
        Tone::Hint => [0.62, 0.62, 0.62],
        Tone::Status => [1.0, 0.85, 0.3],
        Tone::Warn => [1.0, 0.45, 0.3],
        Tone::Good => [0.45, 1.0, 0.5],
        Tone::Bad => [1.0, 0.35, 0.35],
    }
}

/// Where the modern HUD's blocks are, for the card to stand clear of them: its clearances in the
/// modern units, and that layout's pixels to a unit
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clear {
    pub clearance: CardClearance,
    pub modern_scale: f32,
}

/// The card's rectangle in units: left, bottom, width, height. With the modern HUD's `clear`, it
/// holds to that HUD's margins and stands clear of its blocks.
pub fn place(layout: &HudLayout, card: &Card, clear: Option<&Clear>) -> [f32; 4] {
    let width = CARD_COLS as f32 * TEXT * 0.8 + 2.0 * PAD;
    let height = card.lines.len() as f32 * LINE + 2.0 * PAD;
    let (wide, high) = (layout.units_wide(), layout.units_high());
    if let Some(Clear { clearance: c, modern_scale }) = clear {
        // The modern units are drawn at their own scale from the window's left, y down; the card's
        // are 480 high from the area's left, y up
        let k = modern_scale / layout.scale;
        let x = |m: f32| (m * modern_scale - layout.left) / layout.scale;
        return match card.corner {
            Corner::TopRight => [x(c.right) - width, high - c.top_right * k - height, width, height],
            Corner::TopLeft => [x(c.left), high - c.top_left * k - height, width, height],
            Corner::BottomLeft => [x(c.left), high - c.bottom_left * k, width, height],
            Corner::BottomRight => [x(c.right) - width, high - c.bottom_right * k, width, height],
        };
    }
    match card.corner {
        Corner::TopRight => [wide - SIDE - width, high - TOP_RIGHT - height, width, height],
        Corner::TopLeft => [SIDE, high - TOP_LEFT - height, width, height],
        Corner::BottomLeft => [SIDE, BOTTOM_LEFT, width, height],
        Corner::BottomRight => [wide - SIDE - width, BOTTOM_RIGHT, width, height],
    }
}

/// Draws the card over the window's frame, with the HUD's size setting
pub fn draw_card_over(window: &glfw::Window, hud_scale: f32, card: &Card, clear: Option<&Clear>) {
    let (w, h) = window.get_framebuffer_size();
    draw_card(w, h, &HudLayout::new(w as f32, h as f32, hud_scale), card, clear);
}

fn draw_card(win_w: i32, win_h: i32, layout: &HudLayout, card: &Card, clear: Option<&Clear>) {
    let [left, bottom, width, height] = place(layout, card, clear);
    unsafe {
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        ortho_2d(0.0, win_w.max(1) as f32, 0.0, win_h.max(1) as f32);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        glDisable(GL_DEPTH_TEST);
        glDisable(GL_TEXTURE_2D);
        glTranslatef(layout.left, 0.0, 0.0);
        glScalef(layout.scale, layout.scale, 1.0);

        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glColor4f(0.0, 0.0, 0.0, 0.72);
        glBegin(GL_QUADS);
        for (x, y) in [(left, bottom), (left + width, bottom), (left + width, bottom + height), (left, bottom + height)] {
            glVertex3f(x, y, 0.0);
        }
        glEnd();
        glDisable(GL_BLEND);
        glColor3f(0.4, 0.4, 0.45);
        glBegin(GL_LINE_LOOP);
        for (x, y) in [(left, bottom), (left + width, bottom), (left + width, bottom + height), (left, bottom + height)] {
            glVertex3f(x, y, 0.0);
        }
        glEnd();

        for (i, line) in card.lines.iter().enumerate() {
            let [r, g, b] = color(line.tone);
            glColor3f(r, g, b);
            let y = bottom + height - PAD - (i as f32 + 1.0) * LINE + (LINE - TEXT) / 2.0;
            for (k, ch) in line.text.chars().enumerate() {
                draw_glyph(ch, left + PAD + k as f32 * TEXT * 0.8, y, TEXT);
            }
        }
        glColor3f(1.0, 1.0, 1.0);
        glLoadIdentity();
        glEnable(GL_DEPTH_TEST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::hud_modern::ModernLayout;
    use rogue_reborn::testrun::CardLine;

    fn card(corner: Corner, lines: usize) -> Card {
        Card { lines: (0..lines).map(|_| CardLine { text: "x".to_string(), tone: Tone::Title }).collect(), corner }
    }

    #[test]
    fn the_card_stays_in_the_window_in_every_corner() {
        for (w, h) in [(640.0, 480.0), (1920.0, 1080.0), (3440.0, 1440.0), (1280.0, 1024.0)] {
            let layout = HudLayout::new(w, h, 1.0);
            for corner in [Corner::TopRight, Corner::TopLeft, Corner::BottomRight, Corner::BottomLeft] {
                let [x, y, cw, ch] = place(&layout, &card(corner, 10), None);
                assert!(x >= 0.0 && y >= 0.0 && x + cw <= layout.units_wide() && y + ch <= layout.units_high(), "{corner:?} at {w}x{h}: {x} {y} {cw} {ch}");
            }
        }
    }

    #[test]
    fn the_card_holds_to_its_corner_and_grows_down_or_up() {
        let layout = HudLayout::new(640.0, 480.0, 1.0);
        let [x, y, w, h] = place(&layout, &card(Corner::TopRight, 4), None);
        assert_eq!((x + w, y + h), (630.0, 480.0 - TOP_RIGHT));
        let [_, y2, _, h2] = place(&layout, &card(Corner::TopRight, 8), None);
        assert!(h2 > h && (y2 + h2 - (y + h)).abs() < 1e-3, "the top edge stays put");
        let [x, y, ..] = place(&layout, &card(Corner::BottomLeft, 4), None);
        assert_eq!((x, y), (SIDE, BOTTOM_LEFT));
    }

    /// The card in modern units, y down: left, top, right, bottom
    fn modern_box(layout: &HudLayout, modern: &ModernLayout, r: [f32; 4]) -> [f32; 4] {
        let k = modern.scale / layout.scale;
        let to_x = |u: f32| (u * layout.scale + layout.left) / modern.scale;
        [to_x(r[0]), (layout.units_high() - r[1] - r[3]) / k, to_x(r[0] + r[2]), (layout.units_high() - r[1]) / k]
    }

    #[test]
    fn in_the_modern_style_the_card_stands_inside_the_margins_and_clear_of_the_blocks() {
        use rogue_reborn::hud_modern::{MARGIN, Panel, T2};
        for (w, h, aspect) in [(1920.0, 1080.0, 16.0 / 9.0), (2560.0, 1080.0, 16.0 / 9.0), (2560.0, 1080.0, 0.0), (1280.0, 1024.0, 16.0 / 9.0), (3840.0, 2160.0, 16.0 / 9.0)] {
            let layout = HudLayout::new(w, h, 1.0);
            let modern = ModernLayout::new(w, h, 1.0, aspect);
            let clear = Clear { clearance: modern.card_clearance(3, 0, 3), modern_scale: modern.scale };
            for corner in [Corner::TopRight, Corner::TopLeft, Corner::BottomRight, Corner::BottomLeft] {
                let c = card(corner, 6);
                let [l, t, r, b] = modern_box(&layout, &modern, place(&layout, &c, Some(&clear)));
                let ctx = format!("{corner:?} {w}x{h} aspect {aspect}: {l} {t} {r} {b}");
                assert!(l >= modern.left() + MARGIN - 0.01 && r <= modern.right() - MARGIN + 0.01, "inside the margins: {ctx}");
                match corner {
                    Corner::TopRight => assert!(t >= T2 + 8.0 - 0.01, "8 units below the order line: {ctx}"),
                    Corner::TopLeft => assert!(t >= modern.rect(Panel::Mission)[1] + 3.0 * 13.0, "below the mission lines: {ctx}"),
                    Corner::BottomRight => assert!(b <= modern.other_team(2)[1] - 8.0 + 0.01, "8 units above the stack: {ctx}"),
                    Corner::BottomLeft => assert!(b <= modern.rect(Panel::Weapon)[1] - 8.0 + 0.01, "above the picture row: {ctx}"),
                }
            }
        }
    }
}
