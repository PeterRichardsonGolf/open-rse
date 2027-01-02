//! The PLAYERS page laid out: every rectangle from the window's size, with no drawing types in it.
//! par+: splitscreen

use super::bitmap_text::{SIZES, scale_for};
use super::ops_layout::{R, wide_box};
use crate::net::party::PLACES;

/// The picture the page was drawn as, which the numbers below are measured on
const DESIGN: [f32; 2] = [1920.0, 1080.0];

/// The slots of a man's kit: two guns, two items and his uniform. Their left edges and widths in a place
const SLOTS: [[f32; 2]; 5] = [[200.0, 254.0], [466.0, 204.0], [682.0, 204.0], [898.0, 204.0], [1114.0, 202.0]];

/// The font size and the whole-pixel scale of a text listed at `listed`: as on every page, but in a small window the size
/// below, so the rows do not crowd. `u` here and below is the unit in the screen's pixels
pub fn text(listed: u32, u: f32) -> (u32, u32) {
    if u >= 1.0 {
        return scale_for(listed, u);
    }
    (SIZES.iter().copied().rev().find(|&s| s as f32 <= listed as f32 * u).unwrap_or(SIZES[0]), 1)
}

/// The second line of a kit's slot: one size less again in a small window
pub fn detail(u: f32) -> (u32, u32) {
    let (size, scale) = text(18, u);
    let at = SIZES.iter().position(|&s| s == size).unwrap_or(0);
    if u >= 1.0 { (size, scale) } else { (SIZES[at.saturating_sub(1)], scale) }
}

/// The page's large words, at twice the unit in whole pixels
pub fn large(u: f32) -> (u32, u32) {
    (24, ((2.0 * u) as u32).max(1))
}

/// One player's place
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub ground: R,
    pub face: R,
    /// The bar with his number, name and team
    pub bar: R,
    /// Beside the bar: what his buttons do
    pub prompts: R,
    /// Primary, secondary, two items, uniform
    pub slots: [R; 5],
}

/// The page's rectangles. `u` is a unit of the design in points
#[derive(Clone, Debug)]
pub struct Lobby {
    pub u: f32,
    /// This PC's box
    pub pc: R,
    pub places: [Place; PLACES],
    /// The level's picture
    pub picture: R,
    /// The game's name, the level's, the facts and what wins it
    pub words: R,
    /// Where the design's left edge is, in points
    left: f32,
}

/// The widths of the foot's words and button pictures, in points
#[derive(Clone, Copy, Debug)]
pub struct FootWords {
    pub chip: f32,
    /// The pictures before Back, the AI backup, Free the place and PLAY
    pub prompts: [f32; 4],
    pub back: f32,
    /// None in a game without men of the AI
    pub backup: Option<f32>,
    /// None while no controller is lost
    pub free: Option<f32>,
    pub play: f32,
}

/// The page's last row
#[derive(Clone, Copy, Debug)]
pub struct Foot {
    pub chip: R,
    pub back: R,
    pub backup: Option<R>,
    pub free: Option<R>,
    pub play: R,
    /// The note beside PLAY: from the last button's words to PLAY
    pub note: R,
}

/// The page in a window. Its columns take more width than the launcher's other pages, so the unit is this page's own:
/// the whole design fits, and a taller window has room under it
pub fn lobby(size: [f32; 2]) -> Lobby {
    let b = wide_box(size);
    let u = (b.w / DESIGN[0]).min(b.h / DESIGN[1]);
    let left = b.x + (b.w - DESIGN[0] * u) / 2.0;
    let at = |x: f32, y: f32, w: f32, h: f32| R::new(left + x * u, y * u, w * u, h * u);
    let places = std::array::from_fn(|n| {
        let y = 164.0 + 196.0 * n as f32;
        let part = |x: f32, dy: f32, w: f32, h: f32| at(48.0 + x, y + dy, w, h);
        Place {
            ground: part(0.0, 0.0, 1328.0, 184.0),
            face: part(0.0, 0.0, 184.0, 184.0),
            bar: part(200.0, 10.0, 736.0, 60.0),
            prompts: part(956.0, 10.0, 352.0, 60.0),
            slots: SLOTS.map(|[x, w]| part(x, 80.0, w, 100.0)),
        }
    });
    Lobby { u, pc: at(32.0, 96.0, 1360.0, 856.0), places, picture: at(1416.0, 96.0, 472.0, 324.0), words: at(1416.0, 424.0, 472.0, 400.0), left }
}

impl Lobby {
    fn at(&self, x: f32, y: f32, w: f32, h: f32) -> R {
        R::new(self.left + x * self.u, y * self.u, w * self.u, h * self.u)
    }

    /// The heads under the words, side by side: a hunt's four teams, or the two sides
    pub fn heads(&self, count: usize) -> Vec<R> {
        let gap = if count > 2 { 12.0 } else { 24.0 };
        let w = (472.0 - gap * (count as f32 - 1.0)) / count as f32;
        (0..count).map(|n| self.at(1416.0 + (w + gap) * n as f32, 848.0, w, 78.0)).collect()
    }

    /// The last row, from the left the commander's chip, Back and Free the place, PLAY at the right end
    pub fn foot(&self, w: FootWords) -> Foot {
        let u = self.u;
        let row = self.at(32.0, 984.0, 1856.0, 64.0);
        let chip = R::new(row.x, self.at(0.0, 996.0, 0.0, 0.0).y, w.chip + 32.0 * u, 40.0 * u);
        let button = |x: f32, prompt: f32, word: f32| R::new(x, row.y, prompt + 10.0 * u + word, row.h);
        let back = button(chip.right() + 24.0 * u, w.prompts[0], w.back);
        let backup = w.backup.map(|word| button(back.right() + 32.0 * u, w.prompts[1], word));
        let free = w.free.map(|word| button(backup.unwrap_or(back).right() + 32.0 * u, w.prompts[2], word));
        let play_w = (24.0 + 16.0 + 24.0) * u + w.prompts[3] + w.play;
        let play = R::new(row.right() - play_w, row.y, play_w, row.h);
        let left = free.or(backup).unwrap_or(back).right() + 32.0 * u;
        Foot { chip, back, backup, free, play, note: R::new(left, row.y, (play.x - 32.0 * u - left).max(0.0), row.h) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [[f32; 2]; 8] = [[1280.0, 720.0], [1920.0, 1080.0], [2560.0, 1440.0], [3840.0, 2160.0], [1920.0, 1200.0], [1280.0, 800.0], [3440.0, 1440.0], [1600.0, 1200.0]];
    /// The words' widths at 1920x1080, in units
    const WORDS: FootWords = FootWords { chip: 86.0, prompts: [36.0; 4], back: 133.0, backup: Some(196.0), free: Some(141.0), play: 96.0 };

    fn scaled(w: FootWords, u: f32) -> FootWords {
        FootWords { chip: w.chip * u, prompts: w.prompts.map(|p| p * u), back: w.back * u, backup: w.backup.map(|b| b * u), free: w.free.map(|f| f * u), play: w.play * u }
    }

    #[test]
    fn the_places_are_where_the_picture_has_them() {
        let l = lobby([1920.0, 1080.0]);
        assert_eq!(l.pc, R::new(32.0, 96.0, 1360.0, 856.0));
        assert_eq!(l.places[0].ground, R::new(48.0, 164.0, 1328.0, 184.0));
        assert_eq!(l.places[3].ground, R::new(48.0, 752.0, 1328.0, 184.0));
        assert_eq!(l.places[0].bar, R::new(248.0, 174.0, 736.0, 60.0));
        assert_eq!(l.places[0].face, R::new(48.0, 164.0, 184.0, 184.0));
        assert_eq!(l.places[0].slots.map(|s| (s.x, s.w)), [(248.0, 254.0), (514.0, 204.0), (730.0, 204.0), (946.0, 204.0), (1162.0, 202.0)]);
        assert_eq!(l.picture, R::new(1416.0, 96.0, 472.0, 324.0));
        assert_eq!(l.heads(4)[3], R::new(1779.0, 848.0, 109.0, 78.0));
        assert_eq!(l.heads(2)[1], R::new(1664.0, 848.0, 224.0, 78.0));
        let f = l.foot(WORDS);
        assert_eq!((f.play, f.chip), (R::new(1692.0, 984.0, 196.0, 64.0), R::new(32.0, 996.0, 118.0, 40.0)));
        assert_eq!((f.back.x, f.note), (174.0, R::new(878.0, 984.0, 782.0, 64.0)));
        assert_eq!(lobby([3840.0, 2160.0]).places[1].bar, R::new(496.0, 740.0, 1472.0, 120.0));
    }

    #[test]
    fn nothing_overlaps_or_leaves_the_window() {
        for size in SIZES {
            let l = lobby(size);
            let f = l.foot(scaled(WORDS, l.u));
            let window = R::new(0.0, 0.0, size[0], size[1]);
            let header = super::super::ops_layout::page_grid(size).header;
            let mut top = vec![("header", header), ("this PC", l.pc), ("picture", l.picture), ("words", l.words), ("play", f.play), ("chip", f.chip), ("back", f.back), ("note", f.note)];
            top.push(("free", f.free.expect("asked for")));
            top.push(("backup", f.backup.expect("asked for")));
            top.extend(l.heads(4).into_iter().map(|h| ("head", h)));
            for (i, (a, ra)) in top.iter().enumerate() {
                assert!(window.contains(ra), "{a} leaves {size:?}: {ra:?}");
                for (b, rb) in &top[i + 1..] {
                    assert!(!ra.overlaps(rb), "{a} and {b} at {size:?}");
                }
            }
            for (n, p) in l.places.iter().enumerate() {
                assert!(l.pc.contains(&p.ground), "place {n} at {size:?}");
                assert!(l.places[n + 1..].iter().all(|q| !p.ground.overlaps(&q.ground)));
                let mut parts = vec![p.face, p.bar, p.prompts];
                parts.extend(p.slots);
                for (i, a) in parts.iter().enumerate() {
                    assert!(p.ground.contains(a), "part {i} of place {n} at {size:?}");
                    assert!(parts[i + 1..].iter().all(|b| !a.overlaps(b)), "part {i} of place {n} at {size:?}");
                }
            }
        }
    }

    #[test]
    fn small_windows_take_the_font_size_below_and_large_text_whole_pixels() {
        assert_eq!([text(24, 0.667), text(22, 0.667), detail(0.667)], [(16, 1), (12, 1), (10, 1)]);
        assert_eq!([text(24, 1.0), text(22, 1.0), detail(1.0)], [(24, 1), (22, 1), (18, 1)]);
        assert_eq!([text(24, 2.0), detail(2.0)], [(24, 2), (18, 2)]);
        assert_eq!([large(0.667), large(1.0), large(1.334), large(2.0)], [(24, 1), (24, 2), (24, 2), (24, 4)]);
    }

    #[test]
    fn a_wide_window_has_the_page_in_its_middle() {
        let l = lobby([3440.0, 1440.0]);
        let left = l.pc.x;
        let right = 3440.0 - l.picture.right();
        assert!((left - right).abs() < 0.01, "{left} and {right}");
    }
}
