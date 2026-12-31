//! Where the HUD's blocks go, from the window's size.
//!
//! The yardstick is the look at 640x480: every size and offset is a number of those units, times
//! `scale = height / 480 * hud_scale`. Blocks hold to the corners of the area they are laid out
//! in, which is the whole window up to 16:9 and a 16:9 middle of it beyond, and keep their 4:3
//! proportions. Nothing stretches sideways.

/// The height of the picture the sizes are measured on
const UNIT_HEIGHT: f32 = 480.0;
/// The widest the HUD's area goes, as a shape: on a wider window it is centred
const WIDEST: f32 = 16.0 / 9.0;

/// The game's window, wide and high, when it does not fill the screen and `--resolution` asks for no other
pub const DEFAULT_WINDOW: [u32; 2] = [1280, 1024];

/// The text's size, in units
pub const TEXT: f32 = 14.0;
/// How far the status and the kill feed stand in from the left
pub const MARGIN: f32 = 12.0;
/// How far the kill feed's first line is below the top
pub const FEED_TOP: f32 = 24.0;
/// How far the debug text stands in from the top and right
pub const DEBUG_MARGIN: f32 = 10.0;
/// How far the centre message is below the middle
pub const MESSAGE_BELOW: f32 = 50.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HudLayout {
    /// Pixels to a unit
    pub scale: f32,
    /// The area's left edge and its width, in pixels, and the window's height
    pub left: f32,
    pub width: f32,
    pub height: f32,
    /// How far down, in units, the kill feed and the debug text are pushed, to stand clear of
    /// panels at the top (the modern HUD's)
    pub feed_drop: f32,
    pub debug_drop: f32,
}

impl HudLayout {
    pub fn new(window_w: f32, window_h: f32, hud_scale: f32) -> HudLayout {
        let (w, h) = (window_w.max(1.0), window_h.max(1.0));
        let width = w.min(h * WIDEST);
        HudLayout { scale: h / UNIT_HEIGHT * hud_scale, left: (w - width) / 2.0, width, height: h, feed_drop: 0.0, debug_drop: 0.0 }
    }

    /// The area's width and the window's height, in units
    pub fn units_wide(&self) -> f32 {
        self.width / self.scale
    }

    pub fn units_high(&self) -> f32 {
        self.height / self.scale
    }

    /// A point of the area in pixels, from units across from its left edge and up from the
    /// window's bottom
    pub fn pixels(&self, x: f32, y: f32) -> [f32; 2] {
        [self.left + x * self.scale, y * self.scale]
    }

    /// Where the status block's first line starts, in units: the top left, and the lines go down
    /// from it (the mission's counters, the kills, the objective)
    pub fn status(&self) -> [f32; 2] {
        [MARGIN, self.units_high() - FEED_TOP - self.feed_drop]
    }

    /// The foot of the status block's last line, in units, for `lines` lines
    pub fn status_foot(&self, lines: usize) -> f32 {
        self.status()[1] - lines.saturating_sub(1) as f32 * TEXT * 1.5
    }

    /// How far, in units, the kill feed and the lag meter are pushed down to stand under `lines`
    /// lines of the status block
    pub fn status_clearance(&self, lines: usize) -> f32 {
        if lines == 0 { 0.0 } else { lines as f32 * TEXT * 1.5 + TEXT * 0.5 }
    }

    /// Where the kill feed's first line starts, in units, when nothing is above it
    pub fn feed(&self) -> [f32; 2] {
        [MARGIN, self.units_high() - FEED_TOP - self.feed_drop]
    }

    /// The right end of the debug text, and the foot of its top line, in units
    pub fn debug(&self) -> [f32; 2] {
        [self.units_wide() - DEBUG_MARGIN, self.units_high() - DEBUG_MARGIN - TEXT - self.debug_drop]
    }

    /// The middle of the centre message's line, in units
    pub fn message(&self) -> [f32; 2] {
        [self.units_wide() / 2.0, self.units_high() / 2.0 - MESSAGE_BELOW]
    }
}

/// Where a point of the world is in a view from `eye` turned to `yaw` and `pitch` (degrees, the
/// player's): how far to the right of the look, above it, and ahead of it (negative: behind),
/// in map units
pub fn view_vector(eye: [f32; 3], yaw: f32, pitch: f32, point: [f32; 3]) -> [f32; 3] {
    let f = crate::sim::movement::forward(yaw, pitch);
    let f = [f[0], f[1], -f[2]];
    // The map is left-handed: with up on y and a look along +z, +x is to the right
    let flat = (f[0] * f[0] + f[2] * f[2]).sqrt().max(1e-6);
    let right = [f[2] / flat, 0.0, -f[0] / flat];
    let up = [f[1] * right[2] - f[2] * right[1], f[2] * right[0] - f[0] * right[2], f[0] * right[1] - f[1] * right[0]];
    let q = [point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    [dot(q, right), dot(q, up), dot(q, f)]
}

/// Where a point of the world shows in a view from `eye` turned to `yaw` and `pitch` (degrees,
/// the player's): across and up from the middle, each -1 to 1 at the edges. `half_tan` is the
/// tangent of half the picture's height in angle (see fov.rs), `aspect` its width over its height.
/// None for a point behind the view.
pub fn project(eye: [f32; 3], yaw: f32, pitch: f32, point: [f32; 3], half_tan: f32, aspect: f32) -> Option<[f32; 2]> {
    let [r, u, depth] = view_vector(eye, yaw, pitch, point);
    (depth > 1.0).then(|| [r / depth / (half_tan * aspect), u / depth / half_tan])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 2], b: [f32; 2]) {
        assert!((a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01, "{a:?} is not {b:?}");
    }

    #[test]
    fn at_640_by_480_a_unit_is_a_pixel() {
        let l = HudLayout::new(640.0, 480.0, 1.0);
        assert_eq!(l.scale, 1.0);
        assert_eq!((l.left, l.units_wide(), l.units_high()), (0.0, 640.0, 480.0));
        near(l.pixels(l.status()[0], l.status()[1]), [12.0, 456.0]);
        near(l.pixels(l.feed()[0], l.feed()[1]), [12.0, 456.0]);
        near(l.pixels(l.debug()[0], l.debug()[1]), [630.0, 456.0]);
        near(l.pixels(l.message()[0], l.message()[1]), [320.0, 190.0]);
    }

    #[test]
    fn at_1080p_the_same_picture_is_scaled_up_whole() {
        let l = HudLayout::new(1920.0, 1080.0, 1.0);
        assert_eq!((l.scale, l.left, l.width), (2.25, 0.0, 1920.0));
        near(l.pixels(l.status()[0], l.status()[1]), [27.0, 1026.0]);
        near(l.pixels(l.feed()[0], l.feed()[1]), [27.0, 1026.0]);
        near(l.pixels(l.debug()[0], l.debug()[1]), [1897.5, 1026.0]);
        near(l.pixels(l.message()[0], l.message()[1]), [960.0, 427.5]);
    }

    #[test]
    fn on_an_ultrawide_the_blocks_stay_in_a_16_by_9_middle() {
        let l = HudLayout::new(3440.0, 1440.0, 1.0);
        assert_eq!((l.scale, l.left, l.width), (3.0, 440.0, 2560.0));
        near(l.pixels(l.status()[0], l.status()[1]), [476.0, 1368.0]);
        // The right end of the debug text is the middle's right edge less its margin
        near(l.pixels(l.debug()[0], l.debug()[1]), [440.0 + 2560.0 - 30.0, 1368.0]);
        // The message is at the window's middle
        near(l.pixels(l.message()[0], l.message()[1]), [1720.0, 570.0]);
    }

    #[test]
    fn the_feed_and_the_debug_text_can_be_pushed_down() {
        let mut l = HudLayout::new(640.0, 480.0, 1.0);
        l.feed_drop = 50.0;
        l.debug_drop = 30.0;
        near(l.pixels(l.feed()[0], l.feed()[1]), [12.0, 406.0]);
        near(l.pixels(l.debug()[0], l.debug()[1]), [630.0, 426.0]);
    }

    #[test]
    fn the_status_block_is_at_the_top_left_and_the_feed_goes_under_it() {
        let l = HudLayout::new(1920.0, 1080.0, 1.0);
        assert_eq!(l.status(), l.feed());
        assert!(l.status_foot(5) < l.status()[1] && l.status_foot(1) == l.status()[1]);
        assert_eq!(l.status_clearance(0), 0.0);
        assert!(l.status_clearance(5) > 5.0 * TEXT * 1.5);
        // At 1280x720 and 1920x1080 the block is the same in units; its foot is clear of the strip
        // along the bottom (122 units tall), it is inside the window, and a line of 40 characters
        // ends left of the debug text's corner
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0)] {
            let l = HudLayout::new(w, h, 1.0);
            let (x0, top, foot) = (l.status()[0], l.status()[1], l.status_foot(6));
            assert!(foot - TEXT > 122.0, "{w}: above the strip");
            assert!(top + TEXT <= l.units_high(), "{w}: inside the window");
            assert!(x0 + 40.0 * TEXT * 0.6 < l.debug()[0] - 15.0 * TEXT * 0.6, "{w}: left of the debug text");
        }
    }

    #[test]
    fn a_taller_window_than_4_by_3_keeps_to_its_edges() {
        let l = HudLayout::new(1280.0, 1024.0, 1.0);
        assert_eq!((l.left, l.width), (0.0, 1280.0));
    }

    #[test]
    fn the_hud_scale_sizes_the_whole_hud() {
        let l = HudLayout::new(1920.0, 1080.0, 0.75);
        assert_eq!(l.scale, 1.6875);
        near(l.pixels(l.status()[0], l.status()[1]), [20.25, 1080.0 - 24.0 * 1.6875]);
        // The message stays centred
        near(l.pixels(l.message()[0], l.message()[1]), [960.0, 540.0 - 50.0 * 1.6875]);
    }

    #[test]
    fn every_block_holds_to_its_corner_with_its_margin_at_every_hud_size() {
        let (lo, hi) = crate::hud_modern::HUD_SIZES;
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (2560.0, 1080.0), (3840.0, 2160.0), (1024.0, 768.0), (1280.0, 1024.0)] {
            let mut last = 0.0;
            for n in 0..=20 {
                let size = lo + (hi - lo) * n as f32 / 20.0;
                let l = HudLayout::new(w, h, size);
                let s = l.scale;
                let ctx = format!("{w}x{h} size {size}");
                // Even steps: the scale is a straight line in the size
                if n > 0 {
                    assert!((s - last - h / 480.0 * (hi - lo) / 20.0).abs() < 1e-4, "{ctx}");
                }
                last = s;
                let area_left = (w - w.min(h * 16.0 / 9.0)) / 2.0;
                let at = |p: [f32; 2]| l.pixels(p[0], p[1]);
                near(at(l.status()), [area_left + MARGIN * s, h - FEED_TOP * s]);
                near(at(l.feed()), [area_left + MARGIN * s, h - FEED_TOP * s]);
                near(at(l.debug()), [area_left + l.width - DEBUG_MARGIN * s, h - (DEBUG_MARGIN + TEXT) * s]);
                near(at(l.message()), [w / 2.0, h / 2.0 - MESSAGE_BELOW * s]);
                // The status block (seven lines, 1.5 lines apart) is at the top left, its first
                // line where the kill feed's would be, and the feed stands under it
                let foot = l.status_foot(7);
                assert!(l.status()[1] > l.units_high() * 0.9, "{ctx}");
                assert!(l.feed()[1] - l.status_clearance(7) < foot, "{ctx}");
            }
        }
    }

    #[test]
    fn a_point_ahead_is_in_the_middle_and_one_to_the_right_is_right_of_it() {
        use crate::sim::movement::forward;
        let at = |yaw: f32, pitch: f32, d: f32| {
            let f = forward(yaw, pitch);
            [500.0 + f[0] * d, 60.0 + f[1] * d, -300.0 - f[2] * d]
        };
        let eye = [500.0, 60.0, -300.0];
        let p = project(eye, 35.0, 10.0, at(35.0, 10.0, 800.0), 1.0, 4.0 / 3.0).unwrap();
        near(p, [0.0, 0.0]);
        // Turning right lowers the yaw, so a point at a lower yaw is on the right
        assert!(project(eye, 35.0, 0.0, at(25.0, 0.0, 800.0), 1.0, 4.0 / 3.0).unwrap()[0] > 0.1);
        assert!(project(eye, 35.0, 0.0, at(45.0, 0.0, 800.0), 1.0, 4.0 / 3.0).unwrap()[0] < -0.1);
        // Above the look is up, and a point behind is not shown
        assert!(project(eye, 35.0, 0.0, at(35.0, 10.0, 800.0), 1.0, 4.0 / 3.0).unwrap()[1] > 0.1);
        assert_eq!(project(eye, 35.0, 0.0, at(215.0, 0.0, 800.0), 1.0, 4.0 / 3.0), None);
        // The edge of the picture is 1: half the height's tangent up
        let edge = at(0.0, 45.0, 100.0);
        near(project(eye, 0.0, 0.0, edge, 1.0, 1.0).unwrap(), [0.0, 1.0]);
    }

    #[test]
    fn the_view_vector_has_right_up_and_depth() {
        use crate::sim::movement::forward;
        let eye = [500.0, 60.0, -300.0];
        let at = |yaw: f32, pitch: f32, d: f32| {
            let f = forward(yaw, pitch);
            [500.0 + f[0] * d, 60.0 + f[1] * d, -300.0 - f[2] * d]
        };
        // Ahead and a little above: depth is positive and up is positive (the upper half of the screen)
        let v = view_vector(eye, 35.0, 0.0, at(35.0, 10.0, 800.0));
        assert!(v[2] > 700.0 && v[1] > 50.0 && v[0].abs() < 1.0, "{v:?}");
        // Behind and to the right: depth negative, right positive
        let v = view_vector(eye, 35.0, 0.0, at(35.0 - 150.0, 0.0, 800.0));
        assert!(v[2] < -100.0, "{v:?}");
        assert!(v[0] > 100.0, "behind-right: right > 0, {v:?}");
        // The same point a little to the right of ahead
        assert!(view_vector(eye, 35.0, 0.0, at(25.0, 0.0, 800.0))[0] > 100.0);
    }
}
