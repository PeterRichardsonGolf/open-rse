//! The strip drawn over a view that takes the whole window (the setting `hud_strip`): in one
//! piece, split to the corners and the middle, or without the member page. The strip is drawn once
//! at a whole multiple of its units and its pieces are put on the screen from that drawing, at any
//! size.

use super::{part_rect, Part, PageMode};

/// Where the strip stands over the view, which always has the whole window
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StripLayout {
    #[default]
    Overlay,
    Split,
    Compact,
}

/// The layouts' words
pub const LAYOUT_NAMES: [&str; 3] = ["overlay", "split", "compact"];

/// What older configs saved: the layouts' numbers, and the smaller view that is no longer offered
pub const LAYOUT_ALIASES: [(&str, &str); 5] = [("original", "overlay"), ("0", "overlay"), ("1", "overlay"), ("2", "split"), ("3", "compact")];

/// The word the layout saved as `word` has now
pub fn current_name(word: &str) -> &str {
    let word = word.trim();
    LAYOUT_ALIASES.iter().find(|(old, _)| old.eq_ignore_ascii_case(word)).map_or(word, |(_, now)| now)
}

/// The sizes `hud_strip_scale` takes, 1 being one mode unit a panel unit
pub const SCALE_RANGE: (f32, f32) = (0.5, 2.5);

/// How solid `hud_strip_opacity` draws the strip
pub const OPACITY_RANGE: (f32, f32) = (0.3, 1.0);

impl StripLayout {
    pub fn from_name(name: &str) -> StripLayout {
        match current_name(name).to_ascii_lowercase().as_str() {
            "split" => StripLayout::Split,
            "compact" => StripLayout::Compact,
            _ => StripLayout::Overlay,
        }
    }
}

/// Screen pixels to a pixel of the video mode `mode` on a display of `framebuffer`: the smaller of
/// the two ratios, so that the mode keeps its shape
pub fn mode_unit(framebuffer: [i32; 2], mode: [u32; 2]) -> f32 {
    (framebuffer[0] as f32 / mode[0].max(1) as f32).min(framebuffer[1] as f32 / mode[1].max(1) as f32).max(1e-3)
}

/// The strip's panel in its units: as wide as the grid, and this tall
pub const PANEL_UNITS: [f32; 2] = [640.0, 122.0];
/// The video mode a unit of the game's windows comes from until its settings say another
pub const FIRST_MODE: [u32; 2] = [640, 480];

/// One piece of the strip on the screen: the columns of the panel it shows, from `from` for
/// `width` of its units (the panel's whole height), and where they go (x, y, w, h; pixels, y down)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub from: u32,
    pub width: u32,
    pub to: [i32; 4],
}

/// The pieces of the strip over the view. A unit is `mode_unit`
/// times `scale` pixels, less where the whole strip would not fit the window.
pub fn pieces(panel: [f32; 2], layout: StripLayout, framebuffer: [i32; 2], mode: [u32; 2], scale: f32, page: PageMode) -> Vec<Piece> {
    let [panel_w, panel_h] = panel.map(|v| v as u32);
    // The panel's columns: each ends where the next part begins
    let [map_end, inventory_end, page_end] = [Part::Inventory, Part::Page, Part::Teams].map(|part| part_rect(part)[0] as u32);
    // Never under the smallest size: half a pixel a unit, under which the strip's lines would break up
    let unit = (mode_unit(framebuffer, mode) * scale.clamp(SCALE_RANGE.0, SCALE_RANGE.1))
        .max(SCALE_RANGE.0)
        .min(framebuffer[0] as f32 / panel[0])
        .min(framebuffer[1] as f32 / panel[1]);
    // Rounded from the panel's left edge, so that pieces side by side add up to the whole
    let edge = |column: u32| (column as f32 * unit).round() as i32;
    let height = (panel[1] * unit).round() as i32;
    let wide = |from: u32, to: u32| edge(to) - edge(from);
    let piece = |from: u32, to: u32, x: i32| Piece { from, width: to - from, to: [x, framebuffer[1] - height, wide(from, to), height] };
    let centred = |width: i32| (framebuffer[0] - width) / 2;
    let whole = || vec![piece(0, panel_w, centred(edge(panel_w)))];
    match layout {
        StripLayout::Overlay => whole(),
        StripLayout::Split => {
            let right = framebuffer[0] - wide(page_end, panel_w);
            // The maps page's four maps stand where the map, the window and the page are
            let (left_end, middle) = if page != PageMode::Member { (page_end, None) } else { (map_end, Some((map_end, page_end))) };
            let mut out = vec![piece(0, left_end, 0)];
            if let Some((from, to)) = middle {
                // In the middle of the screen, or as near to it as the map and the teams leave
                let x = centred(wide(from, to)).clamp(edge(left_end), right - wide(from, to));
                out.push(piece(from, to, x));
            }
            out.push(piece(page_end, panel_w, right));
            out
        }
        StripLayout::Compact if page != PageMode::Member => whole(),
        StripLayout::Compact => {
            let columns = [(0, map_end), (map_end, inventory_end), (page_end, panel_w)];
            let mut x = centred(columns.iter().map(|&(from, to)| wide(from, to)).sum());
            columns.iter().map(|&(from, to)| {
                let p = piece(from, to, x);
                x += p.to[2];
                p
            }).collect()
        }
    }
}

/// The whole multiple of its units the strip is drawn at before its pieces are put on the screen:
/// the first that is not smaller than what is on the screen
pub fn drawn_at(panel: [f32; 2], pieces: &[Piece]) -> u32 {
    pieces.first().map_or(1, |p| (p.to[3].max(1) as u32).div_ceil(panel[1] as u32))
}

/// The strip's top on the screen: what stands above the strip stands above this
pub fn top(pieces: &[Piece]) -> Option<i32> {
    pieces.iter().map(|p| p.to[1]).min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use StripLayout::{Compact, Overlay, Split};

    const FULL_HD: [i32; 2] = [1920, 1080];
    const PANEL: [f32; 2] = [640.0, 122.0];

    fn of(layout: StripLayout, framebuffer: [i32; 2], mode: [u32; 2], scale: f32) -> Vec<Piece> {
        pieces(PANEL, layout, framebuffer, mode, scale, PageMode::Member)
    }

    fn piece(from: u32, width: u32, to: [i32; 4]) -> Piece {
        Piece { from, width, to }
    }

    #[test]
    fn the_orders_page_stays_in_one_piece_with_the_left_of_the_panel() {
        for layout in [Split, Compact] {
            assert_eq!(pieces(PANEL, layout, FULL_HD, [1920, 1080], 1.0, PageMode::Orders), pieces(PANEL, layout, FULL_HD, [1920, 1080], 1.0, PageMode::Maps));
        }
    }

    #[test]
    fn every_layout_stands_over_the_view_and_has_its_word() {
        for layout in [Overlay, Split, Compact] {
            for page in [PageMode::Member, PageMode::Maps] {
                assert!(!pieces(PANEL, layout, FULL_HD, [1920, 1080], 0.6, page).is_empty(), "{layout:?}");
            }
        }
        assert_eq!(LAYOUT_NAMES.map(StripLayout::from_name), [Overlay, Split, Compact]);
    }

    #[test]
    fn overlay_is_one_piece_at_the_bottom_centre() {
        // A mode of the screen's own size: a unit is a pixel
        assert_eq!(of(Overlay, FULL_HD, [1920, 1080], 1.0), [piece(0, 640, [640, 958, 640, 122])]);
        assert_eq!(of(Overlay, FULL_HD, [1920, 1080], 0.6), [piece(0, 640, [768, 1007, 384, 73])]);
        // A 640x480 mode on a 4K screen: 4.5 pixels a unit; then smaller
        assert_eq!(of(Overlay, [3840, 2160], [640, 480], 1.0), [piece(0, 640, [480, 1611, 2880, 549])]);
        assert_eq!(of(Overlay, [3840, 2160], [640, 480], 0.6), [piece(0, 640, [1056, 1831, 1728, 329])]);
    }

    #[test]
    fn split_puts_the_parts_at_the_corners_and_centre() {
        // The map at the left, the inventory and the page in the middle, the teams at the right
        assert_eq!(of(Split, FULL_HD, [1920, 1080], 1.0), [piece(0, 160, [0, 958, 160, 122]), piece(160, 358, [781, 958, 358, 122]), piece(518, 122, [1798, 958, 122, 122])]);
        // Where the strip is as wide as the screen, the middle stands clear of the map and the teams
        assert_eq!(of(Split, [1280, 960], [640, 480], 1.0), [piece(0, 160, [0, 716, 320, 244]), piece(160, 358, [320, 716, 716, 244]), piece(518, 122, [1036, 716, 244, 244])]);
        // On the maps page the four maps are one piece at the left
        assert_eq!(pieces(PANEL, Split, FULL_HD, [1920, 1080], 1.0, PageMode::Maps), [piece(0, 518, [0, 958, 518, 122]), piece(518, 122, [1798, 958, 122, 122])]);
    }

    #[test]
    fn compact_has_no_page() {
        let p = of(Compact, FULL_HD, [1920, 1080], 1.0);
        assert_eq!(p, [piece(0, 160, [739, 958, 160, 122]), piece(160, 160, [899, 958, 160, 122]), piece(518, 122, [1059, 958, 122, 122])]);
        // No column of the member page (320 to 518)
        assert!(p.iter().all(|p| p.from + p.width <= 320 || p.from >= 518), "{p:?}");
        // The maps page has no member page to leave out: the whole strip
        assert_eq!(pieces(PANEL, Compact, FULL_HD, [1920, 1080], 1.0, PageMode::Maps), of(Overlay, FULL_HD, [1920, 1080], 1.0));
    }

    #[test]
    fn no_piece_leaves_the_window_and_none_covers_another() {
        for fb in [[640, 480], [1280, 720], [1280, 1024], [1920, 1080], [2560, 1080], [3360, 1890], [3840, 2160]] {
            for mode in [[640, 480], [1280, 720], [1920, 1080], [3840, 2160]] {
                for scale in [0.1, SCALE_RANGE.0, 0.6, 0.77, 1.0, 1.3, SCALE_RANGE.1, 9.0] {
                    for layout in [Overlay, Split, Compact] {
                        for page in [PageMode::Member, PageMode::Maps] {
                            let p = pieces(PANEL, layout, fb, mode, scale, page);
                            let ctx = format!("{fb:?} {mode:?} {scale} {layout:?} {page:?} {p:?}");
                            assert!(!p.is_empty(), "{ctx}");
                            let mut end = 0;
                            for q in &p {
                                let [x, y, w, h] = q.to;
                                assert!(x >= end && y >= 0 && w > 0 && h > 0 && x + w <= fb[0], "{ctx}");
                                assert_eq!(y + h, fb[1], "{ctx}: on the bottom edge");
                                end = x + w;
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_scale_stops_at_its_ends() {
        let at = |scale| of(Overlay, [3840, 2160], [1920, 1080], scale)[0].to[2];
        assert_eq!([at(0.1), at(0.5), at(1.5), at(9.0)], [640, 640, 1920, 3200]);
    }

    #[test]
    fn the_strip_is_drawn_at_the_whole_multiple_not_smaller_than_the_screens() {
        // 4.5 pixels a unit is drawn at 5 and brought down, 2.7 at 3, a whole number at itself
        for (scale, n) in [(1.0, 5), (0.6, 3), (2.0 / 3.0, 3)] {
            assert_eq!(drawn_at(PANEL, &of(Overlay, [3840, 2160], [640, 480], scale)), n, "{scale}");
        }
        for layout in [Overlay, Split, Compact] {
            assert_eq!(drawn_at(PANEL, &of(layout, FULL_HD, [1920, 1080], 1.0)), 1, "{layout:?}: one to one");
            assert_eq!(drawn_at(PANEL, &of(layout, FULL_HD, [1920, 1080], 0.6)), 1, "{layout:?}");
            assert_eq!(drawn_at(PANEL, &of(layout, FULL_HD, [1920, 1080], 2.0)), 2, "{layout:?}");
        }
    }

    #[test]
    fn the_strips_top_is_its_highest_pieces() {
        assert_eq!(top(&of(Split, FULL_HD, [1920, 1080], 1.0)), Some(958));
        assert_eq!(top(&[]), None);
    }
}
