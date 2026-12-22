//! The face fit: the game's headshots frame their men differently (some heads fill the picture, some sit small in
//! it), so every face the launcher shows is cut to the same head size. The head is found as the bright pixels above
//! the shoulders; the square face and the tall card are then cut round it, the head the same share of each.

use eframe::egui::{Pos2, Rect};

/// A pixel brighter than this is part of the head (the headshots stand on a dark ground)
const BRIGHT: u8 = 70;
/// The head is looked for in this top share of the picture (below it are the shoulders)
const HEAD_ROWS: f32 = 0.62;
/// The share of the bright pixels left out at each side, so a stray bright pixel does not widen the head
const SIDE_CUT: f32 = 0.03;
/// The square face: the head's width is this share of the square's side, and the square's top this share of its side
/// above the head's top
const SQUARE_HEAD: f32 = 0.62;
const SQUARE_TOP: f32 = 0.06;
/// The tall card: the head's width is this share of the card's width, and the card's top this share of its width above
/// the head's top
const CARD_HEAD: f32 = 0.85;
const CARD_TOP: f32 = 0.05;

/// Where the head is in a `w` x `h` grey picture (one byte a pixel, rows top to bottom): left, top, right, bottom, in
/// pixels. The whole picture when nothing is bright
pub fn head_box(grey: &[u8], w: u32, h: u32) -> [u32; 4] {
    let rows = ((h as f32 * HEAD_ROWS) as u32).min(h);
    let mut xs = Vec::new();
    let (mut top, mut bottom) = (u32::MAX, 0);
    for y in 0..rows {
        for x in 0..w {
            if grey.get((y * w + x) as usize).is_some_and(|v| *v > BRIGHT) {
                xs.push(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
        }
    }
    if xs.is_empty() {
        return [0, 0, w, h];
    }
    xs.sort_unstable();
    let at = |share: f32| xs[((xs.len() as f32 * share) as usize).min(xs.len() - 1)];
    [at(SIDE_CUT), top, at(1.0 - SIDE_CUT), bottom]
}

/// A picture's grey (the eye's weights of red, green and blue) from its RGBA pixels
pub fn grey_of(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4).map(|c| ((c[0] as u32 * 299 + c[1] as u32 * 587 + c[2] as u32 * 114) / 1000) as u8).collect()
}

/// The part of the picture a box of `cut_w` x `cut_h` pixels round the head shows, its top `top` share of `cut_w` above
/// the head, in the picture's own 0..1 coordinates (it may reach past the picture's edges)
fn cut(b: [u32; 4], w: u32, h: u32, cut_w: f32, cut_h: f32, top: f32) -> Rect {
    let cx = (b[0] + b[2]) as f32 / 2.0;
    let y0 = b[1] as f32 - cut_w * top;
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    Rect::from_min_max(Pos2::new((cx - cut_w / 2.0) / w, y0 / h), Pos2::new((cx + cut_w / 2.0) / w, (y0 + cut_h) / h))
}

/// The square face round the head `b` of a `w` x `h` picture: the head's width a fixed share of the side
pub fn square_uv(b: [u32; 4], w: u32, h: u32) -> Rect {
    let side = (b[2] - b[0]).max(1) as f32 / SQUARE_HEAD;
    cut(b, w, h, side, side, SQUARE_TOP)
}

/// The tall card (`card` its width and height) round the head `b` of a `w` x `h` picture: the head's width a fixed
/// share of the card's width
pub fn card_uv(b: [u32; 4], w: u32, h: u32, card: [f32; 2]) -> Rect {
    let cw = (b[2] - b[0]).max(1) as f32 / CARD_HEAD;
    cut(b, w, h, cw, cw * card[1] / card[0].max(1.0), CARD_TOP)
}

/// The colour a cut that reaches past the picture's edge is filled with: the picture's own ground, read near its top
/// left corner (RGBA, `w` x `h`)
pub fn ground(rgba: &[u8], w: u32, h: u32) -> [u8; 4] {
    const BLACK: [u8; 4] = [0, 0, 0, u8::MAX];
    if w == 0 || h == 0 {
        return BLACK;
    }
    let (x, y) = (GROUND_AT.min(w - 1), GROUND_AT.min(h - 1));
    let i = ((y * w + x) * 4) as usize;
    rgba.get(i..i + 4).and_then(|p| <[u8; 4]>::try_from(p).ok()).unwrap_or(BLACK)
}

/// The ground is read this many pixels in from the corner (past a border a picture may have)
const GROUND_AT: u32 = 2;

/// A cut (`uv`, which may reach past the picture) drawn into `r`: the part of `r` the picture covers and the part of
/// the picture it shows, both kept inside the picture. None when the cut misses the picture
pub fn clip(uv: Rect, r: Rect) -> Option<(Rect, Rect)> {
    let inside = uv.intersect(Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)));
    if inside.width() <= 0.0 || inside.height() <= 0.0 {
        return None;
    }
    let to_r = |p: Pos2| Pos2::new(r.left() + (p.x - uv.left()) / uv.width() * r.width(), r.top() + (p.y - uv.top()) / uv.height() * r.height());
    Some((Rect::from_min_max(to_r(inside.min), to_r(inside.max)), inside))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `w` x `h` grey picture, black with a white disc of radius `r` at (`cx`, `cy`)
    fn disc(w: u32, h: u32, cx: i32, cy: i32, r: i32) -> Vec<u8> {
        (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| if (x - cx).pow(2) + (y - cy).pow(2) <= r * r { 255 } else { 0 })).collect()
    }

    #[test]
    fn head_box_finds_a_bright_head_on_black() {
        let b = head_box(&disc(100, 120, 50, 40, 20), 100, 120);
        // The disc spans x 30..70; the 3rd and 97th percentiles of its pixels sit just inside
        assert!((30..=34).contains(&b[0]) && (66..=70).contains(&b[2]), "{b:?}");
        assert_eq!((b[1], b[3]), (20, 60));
        // Bright pixels below the top 62% (the shoulders) are not the head
        let mut low = vec![0u8; 100 * 120];
        low[110 * 100 + 50] = 255;
        assert_eq!(head_box(&low, 100, 120), [0, 0, 100, 120], "nothing bright up top: the whole picture");
    }

    #[test]
    fn square_uv_gives_the_same_head_size_for_two_framings() {
        let (a, b) = (head_box(&disc(100, 120, 50, 40, 20), 100, 120), head_box(&disc(120, 150, 40, 50, 20), 120, 150));
        let (ua, ub) = (square_uv(a, 100, 120), square_uv(b, 120, 150));
        // The same head is the same share of each square: the squares are the same size in pixels
        let (sa, sb) = (ua.width() * 100.0, ub.width() * 120.0);
        assert!((sa - sb).abs() / sa < 0.02, "{sa} {sb}");
        assert!((ua.height() * 120.0 - sa).abs() < 0.01, "a square");
        // The head's width is 62% of the side, its top 6% of the side under the square's top
        assert!(((a[2] - a[0]) as f32 / sa - 0.62).abs() < 0.01);
        assert!((a[1] as f32 - ua.top() * 120.0 - 0.06 * sa).abs() < 0.01);
    }

    #[test]
    fn card_uv_puts_the_head_at_85_percent_of_the_card_width() {
        let b = head_box(&disc(100, 120, 50, 40, 20), 100, 120);
        let uv = card_uv(b, 100, 120, [146.0, 216.0]);
        let cw = uv.width() * 100.0;
        assert!(((b[2] - b[0]) as f32 / cw - 0.85).abs() < 0.01);
        assert!((uv.height() * 120.0 / cw - 216.0 / 146.0).abs() < 0.01, "the card's own shape");
        assert!((b[1] as f32 - uv.top() * 120.0 - 0.05 * cw).abs() < 0.01);
    }

    #[test]
    fn the_ground_past_the_picture_is_its_corner_pixel() {
        let (w, h) = (6u32, 5u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        let at = ((2 * w + 2) * 4) as usize;
        px[at..at + 4].copy_from_slice(&[40, 50, 60, 255]);
        assert_eq!(ground(&px, w, h), [40, 50, 60, 255]);
        // A picture smaller than the corner's place: its last pixel
        assert_eq!(ground(&[9, 8, 7, 255], 1, 1), [9, 8, 7, 255]);
        assert_eq!(ground(&[], 0, 0), [0, 0, 0, 255], "no picture: black");
    }

    #[test]
    fn a_cut_past_the_picture_draws_only_the_picture_part() {
        let r = Rect::from_min_size(Pos2::new(10.0, 10.0), eframe::egui::vec2(100.0, 100.0));
        let (dest, uv) = clip(Rect::from_min_max(Pos2::new(-0.5, 0.0), Pos2::new(0.5, 1.0)), r).unwrap();
        assert_eq!(uv, Rect::from_min_max(Pos2::ZERO, Pos2::new(0.5, 1.0)));
        assert_eq!(dest, Rect::from_min_max(Pos2::new(60.0, 10.0), Pos2::new(110.0, 110.0)));
        assert!(clip(Rect::from_min_max(Pos2::new(2.0, 2.0), Pos2::new(3.0, 3.0)), r).is_none());
    }
}
