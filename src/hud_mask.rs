//! Alpha masks for the modern HUD: text, pictures and dots as bitmaps in device pixels, made on
//! the CPU so that every element gets the same dark edge (one ring and one drop shadow, the
//! higher alpha where they overlap) and lands on whole pixels.

/// How dark the ring round the ink is, and the drop shadow's, out of 255
pub const RING_ALPHA: u32 = 140;
pub const SHADOW_ALPHA: u32 = 170;

/// A drawn round's length, how far apart two stand in the stack and the gap between them, in pixels, and how many
/// a full stack has
const ROUND_W: usize = 52;
const ROUND_PITCH: usize = 14;
const ROUND_GAP: usize = 2;
const STACK_ROWS: usize = 5;
/// The safety's stroke: how far it falls over the canvas's width, half its thickness, and how much of the round's ink is left
/// par+: hud_style
const STROKE_FALL: f32 = 30.0;
const STROKE_HALF: f32 = 2.5;
const STRUCK_DIM: f32 = 0.5;

/// A coverage bitmap, 0 to 255 a pixel, top row first
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub a: Vec<u8>,
}

/// The shape of a health dot
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DotShape {
    /// A filled disc
    Disc,
    /// A ring with its lower half filled
    HalfFilled,
    /// A filled diamond
    Diamond,
    /// A ring struck through from bottom left to top right
    Struck,
    /// Only the strike of `Struck`, to be drawn over it in another colour
    StrikeOnly,
}

impl Mask {
    pub fn new(w: usize, h: usize) -> Mask {
        Mask { w, h, a: vec![0; w * h] }
    }

    /// The rounds that show a fire mode when there is no picture for it: one for a single shot, three for a burst and
    /// a full stack for automatic, in the middle of one canvas; the safety has one dim round struck through
    pub fn rounds_of(mode: &str) -> Option<Mask> {
        let rows = match mode {
            "SINGLE" => 1,
            "BURST" => 3,
            "AUTO" => STACK_ROWS,
            "SAFETY" => return Mask::rounds_of("SINGLE").map(Mask::struck_through),
            _ => return None,
        };
        let mut out = Mask::new(ROUND_W, STACK_ROWS * ROUND_PITCH - ROUND_GAP);
        let tall = ROUND_PITCH - ROUND_GAP;
        let half = tall as f32 / 2.0;
        for row in 0..rows {
            let top = ((STACK_ROWS - rows) / 2 + row) * ROUND_PITCH;
            for y in 0..tall {
                // The nose is half an ellipse, twice as long as it is high above the middle
                let off = (y as f32 + 0.5 - half) / half;
                let nose = (2.0 * half * (1.0 - off * off).sqrt()) as usize;
                let case = ROUND_W - tall;
                for x in (0..case - ROUND_GAP).chain(case..case + nose) {
                    out.a[(top + y) * ROUND_W + x] = u8::MAX;
                }
            }
        }
        Some(out)
    }

    /// This picture dimmed, with a stroke across its middle from the top left to the bottom right and a clear edge beside it
    fn struck_through(mut self) -> Mask {
        let (w, h) = (self.w as f32, self.h as f32);
        for y in 0..self.h {
            for x in 0..self.w {
                let middle = (h - STROKE_FALL) / 2.0 + STROKE_FALL * (x as f32 + 0.5) / w;
                let off = (y as f32 + 0.5 - middle).abs();
                let a = &mut self.a[y * self.w + x];
                *a = if off <= STROKE_HALF {
                    u8::MAX
                } else if off <= STROKE_HALF + ROUND_GAP as f32 {
                    0
                } else {
                    (f32::from(*a) * STRUCK_DIM) as u8
                };
            }
        }
        self
    }

    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    pub fn at(&self, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 { 0 } else { self.a[y as usize * self.w + x as usize] }
    }

    /// The smallest box holding every pixel above `threshold`: left, top, width, height
    pub fn ink_box(&self, threshold: u8) -> Option<[usize; 4]> {
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for y in 0..self.h {
            for x in 0..self.w {
                if self.a[y * self.w + x] > threshold {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        (x0 != usize::MAX).then(|| [x0, y0, x1 - x0 + 1, y1 - y0 + 1])
    }

    pub fn crop(&self, [x0, y0, w, h]: [usize; 4]) -> Mask {
        let mut out = Mask::new(w, h);
        for y in 0..h {
            out.a[y * w..(y + 1) * w].copy_from_slice(&self.a[(y0 + y) * self.w + x0..(y0 + y) * self.w + x0 + w]);
        }
        out
    }

    /// Cropped to the pixels above `threshold`
    pub fn cropped_to_ink(&self, threshold: u8) -> Mask {
        match self.ink_box(threshold) {
            Some(b) => self.crop(b),
            None => Mask::new(0, 0),
        }
    }

    /// A whole multiple of each pixel as a square block (what GL_NEAREST gives)
    pub fn replicated(&self, m: usize) -> Mask {
        let m = m.max(1);
        let mut out = Mask::new(self.w * m, self.h * m);
        for y in 0..out.h {
            for x in 0..out.w {
                out.a[y * out.w + x] = self.a[(y / m) * self.w + x / m];
            }
        }
        out
    }

    /// Resampled to `w` by `h`: a box average when it shrinks, bilinear when it grows (what
    /// GL_LINEAR gives)
    pub fn resized(&self, w: usize, h: usize) -> Mask {
        let (w, h) = (w.max(1), h.max(1));
        if self.is_empty() {
            return Mask::new(w, h);
        }
        let mut out = Mask::new(w, h);
        let (kx, ky) = (self.w as f32 / w as f32, self.h as f32 / h as f32);
        for y in 0..h {
            for x in 0..w {
                let v = if kx > 1.0 || ky > 1.0 {
                    // The source pixels this one covers, weighted by how much of each
                    let (sx0, sx1, sy0, sy1) = (x as f32 * kx, (x + 1) as f32 * kx, y as f32 * ky, (y + 1) as f32 * ky);
                    let (mut sum, mut wsum) = (0.0, 0.0);
                    for iy in sy0.floor() as usize..(sy1.ceil() as usize).min(self.h) {
                        let wy = ((iy + 1) as f32).min(sy1) - (iy as f32).max(sy0);
                        for ix in sx0.floor() as usize..(sx1.ceil() as usize).min(self.w) {
                            let wx = ((ix + 1) as f32).min(sx1) - (ix as f32).max(sx0);
                            sum += self.a[iy * self.w + ix] as f32 * wx * wy;
                            wsum += wx * wy;
                        }
                    }
                    if wsum > 0.0 { sum / wsum } else { 0.0 }
                } else {
                    self.sample((x as f32 + 0.5) * kx - 0.5, (y as f32 + 0.5) * ky - 0.5)
                };
                out.a[y * w + x] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
        out
    }

    fn sample(&self, x: f32, y: f32) -> f32 {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let g = |dx: i64, dy: i64| self.at(x0 as i64 + dx, y0 as i64 + dy) as f32;
        let top = g(0, 0) * (1.0 - fx) + g(1, 0) * fx;
        let bottom = g(0, 1) * (1.0 - fx) + g(1, 1) * fx;
        top * (1.0 - fy) + bottom * fy
    }

    /// Fitted into a box (pixels) with its shape kept, as large as the box lets it be
    pub fn fitted(&self, box_w: f32, box_h: f32) -> Mask {
        if self.is_empty() {
            return Mask::new(0, 0);
        }
        let k = (box_w / self.w as f32).min(box_h / self.h as f32);
        self.resized((self.w as f32 * k).round() as usize, (self.h as f32 * k).round() as usize)
    }

    /// A 3x3 maximum, then a 3x3 minimum: closes pinholes so a picture reads flat
    pub fn closed(&self) -> Mask {
        self.filter3(true).filter3(false)
    }

    fn filter3(&self, max: bool) -> Mask {
        let mut out = Mask::new(self.w, self.h);
        for y in 0..self.h as i64 {
            for x in 0..self.w as i64 {
                let mut v = if max { 0 } else { 255 };
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        // Beyond the edge the max sees clear and the min sees as much as the edge
                        let p = if max { self.at(x + dx, y + dy) } else { self.at((x + dx).clamp(0, self.w as i64 - 1), (y + dy).clamp(0, self.h as i64 - 1)) };
                        v = if max { v.max(p) } else { v.min(p) };
                    }
                }
                out.a[y as usize * self.w + x as usize] = v;
            }
        }
        out
    }

    /// Turned `degrees` about its middle, counter-clockwise for a positive angle, on a canvas
    /// big enough to hold it
    pub fn rotated(&self, degrees: f32) -> Mask {
        if self.is_empty() || degrees == 0.0 {
            return self.clone();
        }
        let (s, c) = degrees.to_radians().sin_cos();
        let (w, h) = (self.w as f32, self.h as f32);
        let (nw, nh) = ((w * c.abs() + h * s.abs()).ceil() as usize, (w * s.abs() + h * c.abs()).ceil() as usize);
        let mut out = Mask::new(nw, nh);
        for y in 0..nh {
            for x in 0..nw {
                // Back from the new pixel to the old one: the image is y down, so a counter-
                // clockwise turn on screen is a negative angle in these axes
                let (dx, dy) = (x as f32 + 0.5 - nw as f32 / 2.0, y as f32 + 0.5 - nh as f32 / 2.0);
                let (sx, sy) = (dx * c - dy * s + w / 2.0, dx * s + dy * c + h / 2.0);
                out.a[y * nw + x] = self.sample(sx - 0.5, sy - 0.5).round().clamp(0.0, 255.0) as u8;
            }
        }
        out
    }

    /// The edge under this mask's ink, on a canvas `d` bigger on every side (the ink sits at
    /// (`d`, `d`) in it): a ring at (+-d, 0) and (0, +-d) at `RING_ALPHA` and a drop shadow at
    /// (+d, +d) at `SHADOW_ALPHA`, the higher alpha where they overlap
    pub fn edge(&self, d: usize) -> Mask {
        let mut out = Mask::new(self.w + 2 * d, self.h + 2 * d);
        for (dx, dy, alpha) in [(2 * d, 2 * d, SHADOW_ALPHA), (0, d, RING_ALPHA), (2 * d, d, RING_ALPHA), (d, 0, RING_ALPHA), (d, 2 * d, RING_ALPHA)] {
            for y in 0..self.h {
                for x in 0..self.w {
                    let v = (self.a[y * self.w + x] as u32 * alpha / 255) as u8;
                    let o = &mut out.a[(y + dy) * out.w + x + dx];
                    *o = (*o).max(v);
                }
            }
        }
        out
    }

    /// A health dot's shape, `diameter` pixels across, in a square canvas two pixels bigger; the
    /// ring is `ring` pixels wide and the strike `strike`
    pub fn dot(shape: DotShape, diameter: f32, ring: f32, strike: f32) -> Mask {
        let n = diameter.ceil() as usize + 2;
        let ss = 4usize;
        let big = n * ss;
        let (c, r) = (big as f32 / 2.0, diameter * ss as f32 / 2.0);
        let (ringw, strikew) = (ring * ss as f32, strike * ss as f32);
        let mut hi = Mask::new(big, big);
        for y in 0..big {
            for x in 0..big {
                let (px, py) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
                let dist = (px * px + py * py).sqrt();
                let on = match shape {
                    DotShape::Disc => dist <= r,
                    DotShape::HalfFilled => dist <= r && (dist >= r - ringw || py >= 0.0),
                    DotShape::Diamond => px.abs() + py.abs() <= r * 1.05,
                    DotShape::StrikeOnly => {
                        let along = (px - py) * std::f32::consts::FRAC_1_SQRT_2;
                        let across = (px + py).abs() * std::f32::consts::FRAC_1_SQRT_2;
                        across <= strikew / 2.0 && along.abs() <= r * 0.7071 + strikew / 2.0 && dist <= r
                    }
                    DotShape::Struck => {
                        // Distance from the line through the middle from bottom left to top right
                        let along = (px - py) * std::f32::consts::FRAC_1_SQRT_2;
                        let across = (px + py).abs() * std::f32::consts::FRAC_1_SQRT_2;
                        (dist <= r && dist >= r - ringw) || (across <= strikew / 2.0 && along.abs() <= r * 0.7071 + strikew / 2.0 && dist <= r)
                    }
                };
                if on {
                    hi.a[y * big + x] = 255;
                }
            }
        }
        hi.resized(n, n)
    }

    /// Coverage from an inventory picture's RGBA: its brightest channel from 6 up to 30 is
    /// 0 to full cover, closed, and cropped to what is lit
    pub fn from_inventory_picture(rgba: &[u8], w: usize, h: usize) -> Mask {
        let mut m = Mask::new(w, h);
        for (o, p) in m.a.iter_mut().zip(rgba.chunks_exact(4)) {
            let lum = p[0].max(p[1]).max(p[2]) as f32;
            *o = (((lum - 6.0) / 24.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        m.closed().cropped_to_ink(32)
    }

    /// Coverage from the game's small item glyph (`act_inv_*`: 30x40, two frames of 30x20, a dark
    /// glyph on white in the lower frame): the white frame's pixels x 2-27, y 22-37, the darker
    /// the more cover, cropped to the ink
    pub fn from_item_glyph(rgba: &[u8], w: usize, h: usize) -> Mask {
        let (x0, y0, x1, y1) = (2.min(w), 22.min(h), 28.min(w), 38.min(h));
        let mut m = Mask::new(x1 - x0, y1 - y0);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = &rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
                let lum = p[0].max(p[1]).max(p[2]) as f32;
                m.a[(y - y0) * m.w + x - x0] = ((((255.0 - lum) - 40.0) / 160.0).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        m.cropped_to_ink(32)
    }

    /// Coverage from an inventory picture's RGBA on its whole canvas (as `from_inventory_picture`,
    /// not cropped), so that one scale serves every gun
    pub fn from_inventory_canvas(rgba: &[u8], w: usize, h: usize) -> Mask {
        let mut m = Mask::new(w, h);
        for (o, p) in m.a.iter_mut().zip(rgba.chunks_exact(4)) {
            let lum = p[0].max(p[1]).max(p[2]) as f32;
            *o = (((lum - 6.0) / 24.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        m.closed()
    }

    /// Coverage from an RGBA picture's alpha channel
    pub fn from_alpha(rgba: &[u8], w: usize, h: usize) -> Mask {
        Mask { w, h, a: rgba.chunks_exact(4).take(w * h).map(|p| p[3]).collect() }
    }

    /// Grown by a disc of radius `r` pixels on every side, on a canvas `r` bigger on each (the
    /// original's ink sits at (`r`, `r`)): the ring that is made at draw size, as the dot's
    pub fn dilated(&self, r: usize) -> Mask {
        let mut out = Mask::new(self.w + 2 * r, self.h + 2 * r);
        if self.is_empty() {
            return out;
        }
        let ri = r as i64;
        let reach = (r as f32 + 0.5) * (r as f32 + 0.5);
        let offsets: Vec<(i64, i64)> = (-ri..=ri).flat_map(|dy| (-ri..=ri).map(move |dx| (dx, dy)))
            .filter(|&(dx, dy)| ((dx * dx + dy * dy) as f32) <= reach).collect();
        for y in 0..out.h as i64 {
            for x in 0..out.w as i64 {
                let v = offsets.iter().map(|&(dx, dy)| self.at(x - ri + dx, y - ri + dy)).max().unwrap_or(0);
                out.a[y as usize * out.w + x as usize] = v;
            }
        }
        out
    }

    /// This one above `other`, a pixel of space between, side by side centred
    pub fn stacked_over(&self, other: &Mask) -> Mask {
        let (w, h) = (self.w.max(other.w), self.h + other.h + 1);
        let mut out = Mask::new(w, h);
        for (m, top) in [(self, 0), (other, self.h + 1)] {
            let left = (w - m.w) / 2;
            for y in 0..m.h {
                for x in 0..m.w {
                    out.a[(top + y) * w + left + x] = m.a[y * m.w + x];
                }
            }
        }
        out
    }

    /// Coverage from hex text, two digits a pixel, a row after row (whitespace between is ignored);
    /// empty if it is not `w` by `h` pixels
    pub fn from_hex(text: &str, w: usize, h: usize) -> Mask {
        let digits: Vec<u8> = text.bytes().filter_map(|c| (c as char).to_digit(16).map(|d| d as u8)).collect();
        if digits.len() != w * h * 2 {
            return Mask::new(0, 0);
        }
        Mask { w, h, a: digits.chunks_exact(2).map(|p| p[0] << 4 | p[1]).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fire_mode_with_no_picture_shows_one_round_three_or_a_full_stack() {
        let rows = |mode: &str| {
            let m = Mask::rounds_of(mode).expect(mode);
            let inked: Vec<bool> = (0..m.h).map(|y| (0..m.w).any(|x| m.at(x as i64, y as i64) > 0)).collect();
            let [_, y0, _, h] = m.ink_box(0).unwrap();
            assert_eq!(y0, m.h - y0 - h, "{mode} stands in the middle");
            ((m.w, m.h), inked.iter().enumerate().filter(|&(y, &on)| on && (y == 0 || !inked[y - 1])).count())
        };
        let (single, burst, auto) = (rows("SINGLE"), rows("BURST"), rows("AUTO"));
        assert_eq!((single.1, burst.1, auto.1), (1, 3, 5));
        assert!(single.0 == burst.0 && burst.0 == auto.0, "one canvas, so the numbers beside it stay put");
    }

    #[test]
    fn the_safety_shows_one_dim_round_struck_through() {
        let (safe, single) = (Mask::rounds_of("SAFETY").expect("a picture"), Mask::rounds_of("SINGLE").unwrap());
        assert_eq!((safe.w, safe.h), (single.w, single.h), "one canvas, so the numbers beside it stay put");
        let at = |m: &Mask, x: usize, y: usize| m.at(x as i64, y as i64);
        let all = || (0..safe.h).flat_map(|y| (0..safe.w).map(move |x| (x, y)));
        // The stroke goes from the top left to the bottom right and stands out past the round
        let stroke: Vec<(usize, usize)> = all().filter(|&(x, y)| at(&safe, x, y) == u8::MAX).collect();
        assert!(stroke.iter().any(|&(x, y)| x == 0 && y < safe.h / 2) && stroke.iter().any(|&(x, y)| x == safe.w - 1 && y > safe.h / 2));
        assert!(stroke.iter().any(|&(x, y)| at(&single, x, y) == 0), "past the round");
        // What is left of the round is dimmer, and no other round is there
        let dim: Vec<(usize, usize)> = all().filter(|&(x, y)| (1..u8::MAX).contains(&at(&safe, x, y))).collect();
        assert!(!dim.is_empty() && dim.iter().all(|&(x, y)| at(&single, x, y) > 0));
    }

    fn block(w: usize, h: usize) -> Mask {
        Mask { w, h, a: vec![255; w * h] }
    }

    #[test]
    fn the_edge_is_one_ring_and_one_shadow_with_the_higher_alpha_where_they_meet() {
        let e = block(1, 1).edge(1);
        assert_eq!((e.w, e.h), (3, 3));
        // The ink's own place is under the shadow's start: the shadow (170) beats the ring
        // (140) wherever both fall
        assert_eq!(e.at(1, 1), 0, "the ink's pixel gets no ring from itself, only a shadow from the one above-left of it");
        assert_eq!(e.at(2, 2), 170, "the drop shadow at +d, +d");
        assert_eq!(e.at(0, 1), 140, "the ring on the left");
        assert_eq!(e.at(1, 0), 140, "the ring above");
        assert_eq!(e.at(2, 1), 140);
        assert_eq!(e.at(1, 2), 140);
        assert_eq!(e.at(0, 0), 0, "no diagonal up-left");
    }

    #[test]
    fn a_larger_block_is_ringed_on_every_side_and_never_double_darkened() {
        let e = block(4, 4).edge(1);
        assert!(e.a.iter().all(|&v| v == 0 || v == 140 || v == 170), "only the two alphas appear, never a sum: {:?}", e.a);
        assert_eq!(e.at(2, 2), 170, "under the ink the shadow of the neighbour is 170 where it overlaps a ring");
    }

    #[test]
    fn replicating_makes_square_blocks_and_fitting_keeps_the_shape() {
        let m = Mask { w: 2, h: 1, a: vec![10, 200] };
        let r = m.replicated(3);
        assert_eq!((r.w, r.h), (6, 3));
        assert_eq!(r.a[..6], [10, 10, 10, 200, 200, 200]);
        let f = block(100, 50).fitted(72.0, 22.0);
        assert_eq!((f.w, f.h), (44, 22), "the height limits it");
    }

    #[test]
    fn shrinking_averages_and_growing_blends() {
        let m = Mask { w: 2, h: 2, a: vec![0, 255, 255, 0] };
        assert_eq!(m.resized(1, 1).a, vec![128]);
        let g = Mask { w: 2, h: 1, a: vec![0, 255] }.resized(4, 1);
        assert!(g.a[0] < g.a[1] && g.a[1] < g.a[2], "{:?}", g.a);
    }

    #[test]
    fn closing_fills_a_pinhole_and_cropping_finds_the_ink() {
        let mut m = block(5, 5);
        m.a[2 * 5 + 2] = 0;
        assert_eq!(m.closed().at(2, 2), 255);
        let mut d = Mask::new(6, 6);
        d.a[2 * 6 + 3] = 200;
        d.a[4 * 6 + 4] = 200;
        assert_eq!(d.ink_box(32), Some([3, 2, 2, 3]));
        assert_eq!(d.cropped_to_ink(32).w, 2);
    }

    #[test]
    fn the_picture_mask_ramps_from_6_to_30() {
        let rgba = [0, 0, 0, 255, 6, 0, 0, 255, 18, 0, 0, 255, 30, 0, 0, 255, 255, 255, 255, 255];
        // The ramp itself, before the closing and the crop
        let got: Vec<u8> = rgba.chunks_exact(4).map(|p| (((p[0].max(p[1]).max(p[2]) as f32 - 6.0) / 24.0).clamp(0.0, 1.0) * 255.0).round() as u8).collect();
        assert_eq!(got, vec![0, 0, 128, 255, 255]);
        // And the real thing crops to its lit pixels
        let mut pic = vec![0u8; 10 * 10 * 4];
        for y in 2..5 {
            for x in 3..7 {
                pic[(y * 10 + x) * 4..(y * 10 + x) * 4 + 3].copy_from_slice(&[200, 200, 200]);
            }
        }
        let mask = Mask::from_inventory_picture(&pic, 10, 10);
        assert_eq!((mask.w, mask.h), (4, 3));
    }

    #[test]
    fn a_mask_reads_from_hex_and_a_wrong_size_is_empty() {
        let m = Mask::from_hex("00ff\n80 0a\n", 2, 2);
        assert_eq!(m.a, vec![0, 255, 128, 10]);
        assert!(Mask::from_hex("00ff", 2, 2).is_empty());
    }

    #[test]
    fn the_shipped_stance_figures_are_128_square_and_not_empty() {
        for text in [include_str!("../assets/hud/stance_stand.hex"), include_str!("../assets/hud/stance_crouch.hex")] {
            let m = Mask::from_hex(text, 128, 128);
            assert_eq!((m.w, m.h), (128, 128));
            let ink = m.cropped_to_ink(32);
            assert!(ink.w > 20 && ink.h > 60 && ink.w < 128, "{}x{}", ink.w, ink.h);
        }
    }

    #[test]
    fn the_item_glyph_is_the_dark_ink_of_the_white_frame() {
        // 30x40 white everywhere but a dark bar at x 10-19, y 28-30
        let mut g = vec![255u8; 30 * 40 * 4];
        for y in 28..31 {
            for x in 10..20 {
                g[(y * 30 + x) * 4..(y * 30 + x) * 4 + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        let m = Mask::from_item_glyph(&g, 30, 40);
        assert_eq!((m.w, m.h), (10, 3));
        assert!(m.a.iter().all(|&v| v == 255));
    }

    #[test]
    fn the_four_dots_differ_in_shape_not_only_in_colour() {
        let d = 16.0;
        let sum = |s| Mask::dot(s, d, 1.5, 2.0).a.iter().map(|&v| v as u32).sum::<u32>();
        let (disc, half, diamond, struck) = (sum(DotShape::Disc), sum(DotShape::HalfFilled), sum(DotShape::Diamond), sum(DotShape::Struck));
        assert!(disc > half && half > struck, "disc {disc}, half {half}, struck {struck}");
        assert!(diamond > struck && diamond < disc + disc / 3, "diamond {diamond}");
        let m = Mask::dot(DotShape::HalfFilled, d, 1.5, 2.0);
        let (top, bottom) = (m.at(m.w as i64 / 2, m.h as i64 / 2 - 3), m.at(m.w as i64 / 2, m.h as i64 / 2 + 3));
        assert!(top < 50 && bottom > 200, "the lower half is filled and the upper half is hollow: {top} {bottom}");
        let s = Mask::dot(DotShape::Struck, d, 1.5, 2.0);
        assert!(s.at(s.w as i64 / 2, s.h as i64 / 2) > 200, "struck through the middle");
    }

    #[test]
    fn a_rotated_mask_grows_its_canvas_and_a_positive_angle_leans_the_top_left() {
        // A tall bar, turned 20 degrees counter-clockwise: its top goes left
        let mut bar = Mask::new(9, 40);
        for y in 0..40 {
            for x in 3..6 {
                bar.a[y * 9 + x] = 255;
            }
        }
        let r = bar.rotated(20.0);
        assert!(r.w > bar.w && r.h > 40 - 4);
        let centre_x = |y: usize| {
            let row = &r.a[y * r.w..(y + 1) * r.w];
            let (s, n) = row.iter().enumerate().fold((0.0, 0.0), |(s, n), (x, &v)| (s + x as f32 * v as f32, n + v as f32));
            s / n.max(1.0)
        };
        assert!(centre_x(3) < centre_x(r.h - 4), "the top is left of the bottom");
    }

    #[test]
    fn a_disc_dilation_grows_a_pixel_into_a_disc_on_a_bigger_canvas() {
        let d = block(1, 1).dilated(2);
        assert_eq!((d.w, d.h), (5, 5));
        // The middle and the four points two away are in; the corners are out
        assert_eq!((d.at(2, 2), d.at(0, 2), d.at(2, 0), d.at(4, 2), d.at(2, 4)), (255, 255, 255, 255, 255));
        assert_eq!((d.at(0, 0), d.at(4, 4)), (0, 0));
        assert_eq!(block(3, 3).dilated(0), block(3, 3));
        assert!(Mask::new(0, 0).dilated(2).a.is_empty() || Mask::new(0, 0).dilated(2).w == 4);
    }

    #[test]
    fn two_masks_stack_with_a_pixel_between_and_a_canvas_keeps_its_size() {
        let s = block(2, 2).stacked_over(&block(4, 3));
        assert_eq!((s.w, s.h), (4, 6));
        assert_eq!((s.at(1, 0), s.at(0, 0), s.at(0, 2), s.at(0, 3)), (255, 0, 0, 255), "centred, a clear row between");
        let rgba: Vec<u8> = (0..4).flat_map(|i| if i == 1 { [200, 10, 10, 255] } else { [0, 0, 0, 255] }).collect();
        let m = Mask::from_inventory_canvas(&rgba, 2, 2);
        assert_eq!((m.w, m.h), (2, 2));
        assert!(m.a.iter().any(|&a| a == 255));
        let a = Mask::from_alpha(&[1, 2, 3, 9, 1, 2, 3, 200], 2, 1);
        assert_eq!(a.a, vec![9, 200]);
    }

    #[test]
    fn the_strike_alone_is_the_struck_dots_strike_without_its_ring() {
        let (d, ring, strike) = (20.0, 3.0, 2.0);
        let whole = Mask::dot(DotShape::Struck, d, ring, strike);
        let only = Mask::dot(DotShape::StrikeOnly, d, ring, strike);
        assert_eq!((whole.w, whole.h), (only.w, only.h));
        let c = (only.w / 2) as i64;
        assert!(only.at(c, c) > 200, "the strike passes the middle");
        assert_eq!(only.at(c, 1), 0, "the ring's top is not in it");
        assert!(whole.at(c, 2) > 100, "the whole has the ring");
        assert!(only.a.iter().zip(&whole.a).all(|(o, w)| o <= w), "nothing beyond the whole");
    }
}
