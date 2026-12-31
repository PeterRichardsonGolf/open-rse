//! The 3D view's size levels: where the view goes in the window around the panel along the bottom.
//!
//! Level 8, the one a mission starts at, is the window less the panel; the levels below it are
//! smaller windows centred in the area above the panel. Level 9 is the whole window with no panel,
//! the small map and the ammo in its corners, and one step more takes those two away.

/// The level a mission starts at
pub const DEFAULT_LEVEL: u8 = 8;
/// The smallest and the largest level
pub const MIN_LEVEL: u8 = 1;
pub const MAX_LEVEL: u8 = 10;
/// The level whose view is the whole window with the map and the ammo in its corners
pub const FULL_LEVEL: u8 = 9;

/// A step of the view size: one level up or down, or straight to a level
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Bigger,
    Smaller,
    To(u8),
}

/// The level a setting's stored value (0 to 8) shows
pub fn level_of_setting(stored: usize) -> u8 {
    (stored.min(MAX_LEVEL as usize - 1) + 1) as u8
}

/// The stored value of a level
pub fn setting_of_level(level: u8) -> usize {
    (level.clamp(MIN_LEVEL, MAX_LEVEL) - 1) as usize
}

/// The level after a step, kept between the smallest and the largest
pub fn step_level(level: u8, step: Step) -> u8 {
    let next = match step {
        Step::Bigger => level.saturating_add(1),
        Step::Smaller => level.saturating_sub(1),
        Step::To(to) => to,
    };
    next.clamp(MIN_LEVEL, MAX_LEVEL)
}

/// How much of the area above the panel a level's view covers each way: a fifth, and the rest in
/// eighths of the way up to level 8
fn share(level: u8) -> f64 {
    0.2 + 0.8 * (level as f64 * 0.125)
}

/// The level a mission starts at with PREFERRED ACTION DISPLAY's `choice`: a step bigger for each
pub fn start_level(choice: usize) -> u8 {
    DEFAULT_LEVEL + choice.min((MAX_LEVEL - DEFAULT_LEVEL) as usize) as u8
}

/// Whether the map and the ammo stand in the view's corners at `level`
pub fn corners_shown(level: u8) -> bool {
    level == FULL_LEVEL
}

/// The view's rectangle (x, y, width, height; pixels, y down) at `level` in a window of `size`
/// with a panel `panel_h` pixels tall along its bottom. Levels 1 to 8 are centred in the window less
/// the panel; past them it is the whole window.
pub fn view_rect(level: u8, size: [i32; 2], panel_h: i32) -> [i32; 4] {
    let level = level.clamp(MIN_LEVEL, MAX_LEVEL);
    if level >= FULL_LEVEL {
        return [0, 0, size[0], size[1]];
    }
    let area = [size[0], (size[1] - panel_h).max(1)];
    // Each size cut off at the pixel (a hair of slack for products that are whole numbers)
    let cut = |whole: i32| (whole as f64 * share(level) + 1e-6) as i32;
    let (w, h) = (cut(area[0]).max(1), cut(area[1]).max(1));
    [(area[0] - w) / 2, (area[1] - h) / 2, w, h]
}

/// Whether the panel is shown at `level`
pub fn panel_shown(level: u8) -> bool {
    level < FULL_LEVEL
}

/// The tangent of half the picture's height in angle and the picture's width over its height, for
/// a view in `rect` of a `fov` setting. The vertical angle stays what it is whatever the view's
/// size (which angle the original keeps is not known), and the width follows the rectangle.
pub fn projection(rect: [i32; 4], fov: f32) -> (f32, f32) {
    (crate::fov::half_view_tan(fov), (rect[2].max(1) as f32 / rect[3].max(1) as f32).max(0.1))
}

/// Where a point of the view, as -1 to 1 across and up from its middle, is in the window: pixels
/// across and down from the window's top left
pub fn ndc_to_window(rect: [i32; 4], ndc: [f32; 2]) -> [f32; 2] {
    fraction_to_window(rect, [(ndc[0] + 1.0) / 2.0, (1.0 - ndc[1]) / 2.0])
}

/// Where a point of the view given as a fraction across and down it (0, 0 its top left) is in the
/// window: pixels across and down from the window's top left
pub fn fraction_to_window(rect: [i32; 4], at: [f32; 2]) -> [f32; 2] {
    [rect[0] as f32 + at[0] * rect[2] as f32, rect[1] as f32 + at[1] * rect[3] as f32]
}

/// The picture of the counter that takes the corner of a view that is the whole window
pub const AMMO_ICON: &str = "fullscreenammo";

/// Where that picture's top left goes in a window `size` units wide and high (a unit is one pixel
/// of the original's video mode): 100 in from the right edge and 67 up from the bottom (the
/// fullscreen ammo counter's icon, hud.md section 5)
pub fn ammo_icon_at(size: [f32; 2]) -> [f32; 2] {
    [size[0] - 100.0, size[1] - 67.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_8_is_the_window_less_the_panel() {
        assert_eq!(view_rect(8, [640, 480], 122), [0, 0, 640, 358]);
        assert_eq!(view_rect(8, [1920, 1080], 122), [0, 0, 1920, 958]);
        assert_eq!(DEFAULT_LEVEL, 8);
    }

    #[test]
    fn levels_below_8_are_centred_and_scaled_as_the_original() {
        // 1920 x 1080 with the panel 122 tall: the view's area is 1920 x 958; level L is
        // (0.2 + 0.8 * L / 8) of it each way, truncated, centred by whole halves
        let want = [
            (1, [672, 335, 576, 287]),
            (2, [576, 287, 768, 383]),
            (3, [480, 239, 960, 479]),
            (4, [384, 192, 1152, 574]),
            (5, [288, 144, 1344, 670]),
            (6, [192, 96, 1536, 766]),
            (7, [96, 48, 1728, 862]),
            (8, [0, 0, 1920, 958]),
        ];
        for (level, rect) in want {
            assert_eq!(view_rect(level, [1920, 1080], 122), rect, "level {level}");
        }
    }

    #[test]
    fn level_9_is_the_whole_window_and_hides_the_panel() {
        assert_eq!(view_rect(9, [1920, 1080], 122), [0, 0, 1920, 1080]);
        assert_eq!(view_rect(9, [640, 480], 122), [0, 0, 640, 480]);
        assert!(!panel_shown(9) && !panel_shown(10));
        assert!((1..=8).all(panel_shown));
        assert_eq!(view_rect(10, [640, 480], 122), [0, 0, 640, 480]);
        assert_eq!([7, 8, 9, 10].map(corners_shown), [false, false, true, false], "one step past it the view stands alone");
    }

    #[test]
    fn the_action_display_starts_the_view_a_step_bigger_for_each_choice() {
        assert_eq!([0, 1, 2].map(start_level), [8, 9, 10]);
        assert_eq!(start_level(7), 10);
    }

    #[test]
    fn the_panel_is_centred_at_any_width_and_the_view_stops_on_it() {
        // The panel is 640 wide and stands on the window's bottom edge, centred; the view is as
        // wide as the window and ends where the panel begins, however wide the window is
        for size in [[2560, 1080], [1280, 1024], [3840, 2160]] {
            let panel_h = 122;
            let panel_x = (size[0] - 640) / 2;
            let panel_top = size[1] - panel_h;
            let r = view_rect(8, size, panel_h);
            assert_eq!(r, [0, 0, size[0], panel_top], "{size:?}");
            assert_eq!(r[1] + r[3], panel_top);
            assert!(panel_x >= 0 && panel_x + 640 <= size[0]);
            // A smaller level stays inside that area, centred in it
            let small = view_rect(3, size, panel_h);
            assert!(small[0] + small[2] <= size[0] && small[1] + small[3] <= panel_top, "{size:?}");
            assert_eq!(small[0], (r[2] - small[2]) / 2);
            assert_eq!(small[1], (r[3] - small[3]) / 2);
        }
    }

    #[test]
    fn the_projection_keeps_the_angle_the_original_keeps() {
        // Which angle the original keeps as the view shrinks is not known: the view keeps the
        // vertical angle it has always had, whatever its rectangle
        let fov = 90.0;
        let whole = projection([0, 0, 1920, 1080], fov).0;
        for rect in [[0, 0, 1920, 958], [672, 335, 576, 287], [96, 48, 1728, 862]] {
            assert_eq!(projection(rect, fov).0, whole, "{rect:?}");
        }
        assert_eq!(whole, crate::fov::half_view_tan(fov));
    }

    #[test]
    fn the_aspect_is_the_rects() {
        let (_, aspect) = projection([0, 0, 1920, 958], 90.0);
        assert!((aspect - 1920.0 / 958.0).abs() < 1e-6);
        assert!((aspect - 1920.0 / 1080.0).abs() > 0.1, "not the window's");
        let (_, small) = projection([672, 335, 576, 287], 90.0);
        assert!((small - 576.0 / 287.0).abs() < 1e-6);
    }

    #[test]
    fn a_centred_point_lands_at_the_rects_centre_not_the_windows() {
        use crate::hud_layout::project;
        let rect = view_rect(8, [1920, 1080], 122);
        let (half_tan, aspect) = projection(rect, 90.0);
        // A point straight ahead of the look is the middle of the picture
        let ahead = crate::sim::movement::forward(0.0, 0.0);
        let point = [ahead[0] * 100.0, ahead[1] * 100.0, -ahead[2] * 100.0];
        let ndc = project([0.0; 3], 0.0, 0.0, point, half_tan, aspect).expect("a point ahead");
        assert!(ndc[0].abs() < 1e-4 && ndc[1].abs() < 1e-4, "{ndc:?}");
        let [x, y] = ndc_to_window(rect, ndc);
        assert!((x - 960.0).abs() < 0.01 && (y - 479.0).abs() < 0.01, "{x} {y}");
        assert!((y - 540.0).abs() > 10.0, "not the window's middle");
        // The corners of the picture are the corners of the rect
        assert_eq!(ndc_to_window(rect, [-1.0, 1.0]), [0.0, 0.0]);
        assert_eq!(ndc_to_window(rect, [1.0, -1.0]), [1920.0, 958.0]);
        // A smaller view's middle is its own
        let small = view_rect(5, [1920, 1080], 122);
        assert_eq!(ndc_to_window(small, [0.0, 0.0]), [288.0 + 672.0, 144.0 + 335.0]);
    }

    #[test]
    fn a_flash_in_the_view_is_placed_in_the_rect() {
        use crate::flash::Afterimage;
        // A blast straight ahead is placed in the middle of the view `place_flash` was given the
        // aspect of; the rect puts that in the window, and a blast to the right of the look to the right of it
        let rect = view_rect(8, [1920, 1080], 122);
        let (half_tan, aspect) = projection(rect, 90.0);
        let ahead = Afterimage::project([0.0, 0.0, 500.0], half_tan, aspect).expect("on the view");
        assert_eq!(fraction_to_window(rect, ahead.at), [960.0, 479.0]);
        let right = Afterimage::project([200.0, 0.0, 500.0], half_tan, aspect).expect("on the view");
        let [x, y] = fraction_to_window(rect, right.at);
        assert!(x > 960.0 && (y - 479.0).abs() < 1e-3, "{x} {y}");
        // Not the window's middle, which is lower than the view's
        assert_ne!(fraction_to_window(rect, ahead.at)[1], 540.0);
    }

    #[test]
    fn the_fullscreen_ammo_icon_is_in_the_bottom_right_corner() {
        assert_eq!(ammo_icon_at([640.0, 480.0]), [540.0, 413.0]);
        assert_eq!(ammo_icon_at([1920.0, 1080.0]), [1820.0, 1013.0]);
    }

    #[test]
    fn viewsize_steps_between_1_and_10_and_stops() {
        assert_eq!(step_level(8, Step::Bigger), 9);
        assert_eq!(step_level(9, Step::Bigger), 10);
        assert_eq!(step_level(10, Step::Bigger), 10);
        assert_eq!(step_level(10, Step::Smaller), 9);
        assert_eq!(step_level(8, Step::Smaller), 7);
        assert_eq!(step_level(1, Step::Smaller), 1);
        assert_eq!(step_level(4, Step::To(6)), 6);
        assert_eq!(step_level(4, Step::To(0)), 1);
        assert_eq!(step_level(4, Step::To(12)), 10);
    }

    #[test]
    fn view_level_zero_is_level_one_and_nine_is_the_view_alone() {
        assert_eq!(level_of_setting(0), 1);
        assert_eq!(level_of_setting(7), DEFAULT_LEVEL);
        assert_eq!(level_of_setting(8), 9);
        assert_eq!(level_of_setting(9), 10);
        assert_eq!(setting_of_level(10), 9);
        assert_eq!(setting_of_level(1), 0);
        assert_eq!(setting_of_level(9), 8);
        assert_eq!(setting_of_level(DEFAULT_LEVEL), 7);
    }
}
