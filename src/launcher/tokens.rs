//! The launcher's look in one place: its colours, its spacing scale and its corner radii. Every
//! page draws with these; the values are at u = 1 (`ops_layout::unit` scales them).

use eframe::egui::Color32;

/// The window's ground, the panels' fill, a raised control, a chosen row
pub const BG: Color32 = Color32::from_rgb(16, 18, 21);
pub const PANEL: Color32 = Color32::from_rgb(24, 27, 31);
pub const RAISED: Color32 = Color32::from_rgb(34, 38, 44);
pub const SELECTED: Color32 = Color32::from_rgb(44, 50, 58);
/// Headings and labels, sentences, and what is out of play
pub const TEXT: Color32 = Color32::from_rgb(226, 229, 233);
pub const BODY: Color32 = Color32::from_rgb(200, 204, 210);
pub const DIM: Color32 = Color32::from_rgb(140, 148, 158);
/// The one warm accent (the choice, the primary action) and the text on it
pub const ACCENT: Color32 = Color32::from_rgb(232, 163, 61);
pub const ON_ACCENT: Color32 = Color32::from_rgb(20, 20, 20);
/// The ring that follows keyboard or pad focus
pub const FOCUS: Color32 = Color32::from_rgb(110, 180, 255);
/// The 1u rules between regions
pub const LINE: Color32 = Color32::from_rgb(44, 49, 56);
/// The 1u outline under the mouse
pub const HOVER: Color32 = Color32::from_rgb(200, 206, 214);
/// The outline of a popover, a menu or a tooltip
pub const MENU_EDGE: Color32 = Color32::from_rgb(120, 128, 138);
/// The outline of an empty slot or a drop target
pub const EMPTY_EDGE: Color32 = Color32::from_rgb(104, 112, 122);

/// The spacing scale: every gap and margin is one of these
pub const SPACE: [f32; 5] = [8.0, 16.0, 24.0, 32.0, 48.0];
/// The corners of controls and rows, and of small tags
pub const RADIUS: f32 = 4.0;
pub const TAG_RADIUS: f32 = 2.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_colour_is_the_page_grammar_one() {
        assert_eq!(LINE, Color32::from_rgb(44, 49, 56));
        assert_eq!(super::super::ops_gear::LINE, LINE, "the screens draw with the same tokens");
    }

    #[test]
    fn the_spacing_scale_grows_and_starts_at_8() {
        assert_eq!(SPACE[0], 8.0);
        assert!(SPACE.windows(2).all(|w| w[0] < w[1]));
        assert!(TAG_RADIUS < RADIUS);
    }
}
