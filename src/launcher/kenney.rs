//! The Kenney Crosshair Pack's shapes (CC0, kenney.nl) as polygons, from the text `tools/kenney_shapes.py` makes from
//! the pack's vectors (kept with the launcher; a `shapes.txt` in `addons/crosshairs/kenney` takes its place), filled at
//! any pixel size: even-odd, four by four samples a pixel, with an optional black outline grown round the shape. The
//! PNG files in that folder stand in only when no shapes can be read.

use std::path::{Path, PathBuf};

/// The shapes' text kept with the launcher
pub const SHAPES_TXT: &str = include_str!("../../assets/crosshairs/kenney-shapes.txt");

/// The shapes' file in the shapes' folder, read in place of the kept text when it is there
pub const SHAPES_FILE: &str = "shapes.txt";

/// The side of the square the polygons are given in
pub const BOX: f32 = 64.0;

/// Samples a pixel along each side when filling
const SAMPLES: usize = 4;

/// The largest picture side baked
pub const MOST_PX: u32 = 1024;

/// The families the shapes are sorted in (by the tool's rule), in the order the page offers them
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fam {
    Rings,
    Chevrons,
    Lines,
    Dots,
}

pub const FAMILIES: [Fam; 4] = [Fam::Rings, Fam::Chevrons, Fam::Lines, Fam::Dots];

impl Fam {
    pub fn word(self) -> &'static str {
        match self {
            Fam::Rings => "RINGS",
            Fam::Chevrons => "CHEVRONS",
            Fam::Lines => "LINES",
            Fam::Dots => "DOTS",
        }
    }

    fn from_word(w: &str) -> Option<Fam> {
        FAMILIES.into_iter().find(|f| f.word() == w)
    }
}

/// One shape: its name in the pack, its family and its polygons in `BOX` units, y down
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub name: String,
    pub family: Fam,
    pub polys: Vec<Vec<[f32; 2]>>,
}

/// The shapes of the text (`shape <name> <family>`, then `p x y x y ...` per polygon); lines it cannot read are left out
pub fn parse(text: &str) -> Vec<Shape> {
    let mut out: Vec<Shape> = Vec::new();
    for line in text.lines() {
        let mut w = line.split_whitespace();
        match w.next() {
            Some("shape") => {
                let (Some(name), Some(fam)) = (w.next(), w.next().and_then(Fam::from_word)) else { continue };
                out.push(Shape { name: name.to_string(), family: fam, polys: Vec::new() });
            }
            Some("p") => {
                let v: Vec<f32> = w.filter_map(|n| n.parse().ok()).collect();
                if let Some(s) = out.last_mut() {
                    let poly: Vec<[f32; 2]> = v.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
                    if poly.len() >= 3 {
                        s.polys.push(poly);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The shapes as the text `parse` reads
pub fn to_text(shapes: &[Shape]) -> String {
    let mut out = String::new();
    for s in shapes {
        out.push_str(&format!("shape {} {}\n", s.name, s.family.word()));
        for p in &s.polys {
            out.push('p');
            for [x, y] in p {
                out.push_str(&format!(" {x} {y}"));
            }
            out.push('\n');
        }
    }
    out
}

/// Where a shape comes from: its vectors, or (none read) its PNG file
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Vector(Shape),
    Png(PathBuf),
}

/// A shape the page offers: its name (the pack's, without `.png`), its family when its vectors say, its source
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub family: Option<Fam>,
    pub source: Source,
}

impl Entry {
    /// Whether this is the shape a set says it was made from (`shape.txt` holds the name, or the PNG's file name)
    pub fn is(&self, kept: &str) -> bool {
        kept == self.name || kept.strip_suffix(".png") == Some(self.name.as_str())
    }
}

/// The shapes: the folder `dir`'s `shapes.txt` when it holds shapes, else the text kept with the launcher, else the
/// folder's PNG files
pub fn load(dir: &Path) -> Vec<Entry> {
    let own = std::fs::read_to_string(dir.join(SHAPES_FILE)).unwrap_or_default();
    // A file that draws nothing (a shape line with no polygon) is no catalogue
    let draws = parse(&own).iter().any(|s| !s.polys.is_empty());
    entries(if draws { &own } else { SHAPES_TXT }, dir)
}

/// The shapes of `text`, or when it holds none, the PNG files in `png_dir`
pub fn entries(text: &str, png_dir: &Path) -> Vec<Entry> {
    let shapes = parse(text);
    if !shapes.is_empty() {
        return shapes.into_iter().map(|s| Entry { name: s.name.clone(), family: Some(s.family), source: Source::Vector(s) }).collect();
    }
    super::crosshair::shapes(png_dir)
        .into_iter()
        .map(|p| Entry { name: p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), family: None, source: Source::Png(p) })
        .collect()
}

/// The outline's width in a window `height` pixels tall: one pixel at 1080 lines, scaled with the height, never under one
pub fn outline_px(height: f32) -> f32 {
    (height / 1080.0).round().max(1.0)
}

/// A side of `units` half-size (a list's centre width or length) in pixels at `scale` pixels a unit
pub fn picture_px(units: f32, scale: f32) -> u32 {
    let px = (2.0 * units * scale).round();
    if px.is_finite() { (px as u32).clamp(1, MOST_PX) } else { 1 }
}

/// The shape filled into a `w` x `h` picture (RGBA, top row first) in `colour`: its `BOX` square stretched over the
/// picture less `outline` pixels on each side; with an outline, the shape grown by `outline` pixels is drawn black under
/// it. Clear elsewhere
pub fn raster(shape: &Shape, w: u32, h: u32, colour: [u8; 3], outline: f32) -> Vec<u8> {
    let inner = [w as f32 - 2.0 * outline, h as f32 - 2.0 * outline];
    if inner[0] <= 0.0 || inner[1] <= 0.0 {
        return vec![0u8; (w * h * 4) as usize];
    }
    raster_at(&stretched(&shape.polys, w, h, outline), [0, 0], w, h, colour, outline)
}

/// Polygons in `BOX` units in the pixels of a `w` x `h` picture less `outline` pixels on each side
fn stretched(polys: &[Vec<[f32; 2]>], w: u32, h: u32, outline: f32) -> Vec<Vec<[f32; 2]>> {
    let (kx, ky) = ((w as f32 - 2.0 * outline) / BOX, (h as f32 - 2.0 * outline) / BOX);
    polys.iter().map(|p| p.iter().map(|[x, y]| [x * kx + outline, y * ky + outline]).collect()).collect()
}

/// `raster` of polygons in pixels: the `w` x `h` part of the picture whose top left pixel is `at`
fn raster_at(polys: &[Vec<[f32; 2]>], at: [u32; 2], w: u32, h: u32, colour: [u8; 3], outline: f32) -> Vec<u8> {
    let (wu, hu) = (w as usize, h as usize);
    let mut out = vec![0u8; wu * hu * 4];
    let polys: Vec<Vec<[f32; 2]>> = polys.iter().map(|p| p.iter().map(|[x, y]| [x - at[0] as f32, y - at[1] as f32]).collect()).collect();
    let fill = samples(&[polys], w, h);
    let f = cover(&fill, w, h);
    let g = if outline > 0.0 { cover(&grow(&fill, wu * SAMPLES, hu * SAMPLES, (outline * SAMPLES as f32).round() as usize), w, h) } else { f.clone() };
    for (i, (&f, &g)) in f.iter().zip(&g).enumerate() {
        let g = g.max(f);
        if g == 0 {
            continue;
        }
        for c in 0..3 {
            out[i * 4 + c] = (colour[c] as u32 * f / g) as u8;
        }
        out[i * 4 + 3] = (255 * g / AREA) as u8;
    }
    out
}

/// A part of a shape that moves on its own as the crosshair opens
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub polys: Vec<Vec<[f32; 2]>>,
    /// Which way it goes from the shape's middle, a unit long, y down as the polygons; `[0, 0]`: it stays
    pub out: [f32; 2],
}

/// How far from the shape's middle, in `BOX` units, a piece's own middle may be for it to stay (a dot, a centre ring)
pub const STAYS: f32 = 3.0;

/// The pieces of a shape: each polygon that is no hole of another, with its holes
pub fn pieces(shape: &Shape) -> Vec<Piece> {
    // Each polygon's samples over the box, a cell a unit
    let side = BOX as u32;
    let masks: Vec<Vec<u8>> = shape.polys.iter().map(|p| samples(&[vec![p.clone()]], side, side)).collect();
    let area = |m: &[u8]| m.iter().filter(|&&v| v > 0).count();
    let areas: Vec<usize> = masks.iter().map(|m| area(m)).collect();
    // Inside a larger one when most of it is
    let inside = |i: usize, j: usize| i != j && areas[j] > areas[i] && 2 * masks[i].iter().zip(&masks[j]).filter(|(a, b)| **a > 0 && **b > 0).count() > areas[i];
    let depth = |i: usize| (0..masks.len()).filter(|&j| inside(i, j)).count();
    let depths: Vec<usize> = (0..masks.len()).map(depth).collect();
    // A hole's piece: the smallest that is itself no hole
    let owner: Vec<Option<usize>> = (0..masks.len()).map(|h| {
        (0..masks.len()).filter(|&j| depths[h] % 2 == 1 && depths[j] % 2 == 0 && inside(h, j)).min_by_key(|&j| areas[j])
    }).collect();
    let mut out = Vec::new();
    for i in (0..masks.len()).filter(|&i| owner[i].is_none()) {
        let holes = (0..masks.len()).filter(|&h| owner[h] == Some(i));
        let whole: Vec<usize> = std::iter::once(i).chain(holes).collect();
        let (mut n, mut at) = (0.0f32, [0.0f32; 2]);
        for k in 0..masks[i].len() {
            if whole.iter().filter(|&&p| masks[p][k] > 0).count() % 2 == 1 {
                n += 1.0;
                at[0] += (k % (side as usize * SAMPLES)) as f32 + 0.5;
                at[1] += (k / (side as usize * SAMPLES)) as f32 + 0.5;
            }
        }
        let way = at.map(|v| if n > 0.0 { v / n / SAMPLES as f32 - BOX / 2.0 } else { 0.0 });
        let far = way[0].hypot(way[1]);
        out.push(Piece { polys: whole.iter().map(|&p| shape.polys[p].clone()).collect(), out: if far > STAYS { way.map(|v| v / far) } else { [0.0; 2] } });
    }
    out
}

/// A piece's picture: its pixels cut out of the whole picture's, where its top left pixel is there, and its way out
/// (y down, as `Piece::out`)
#[derive(Clone, Debug, PartialEq)]
pub struct PiecePicture {
    pub at: [u32; 2],
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub out: [f32; 2],
}

/// The part of a `w` x `h` picture that polygons in its pixels reach, grown by `outline`: its top left pixel and size
pub fn reach_px(polys: &[Vec<[f32; 2]>], w: u32, h: u32, outline: f32) -> Option<([u32; 2], [u32; 2])> {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in polys.iter().flatten() {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let side = [w, h];
    let from = [0, 1].map(|i| (lo[i] - outline).floor().max(0.0) as u32);
    let to = [0, 1].map(|i| ((hi[i] + outline).ceil().max(0.0) as u32).min(side[i]));
    (from[0] < to[0] && from[1] < to[1]).then(|| (from, [to[0] - from[0], to[1] - from[1]]))
}

/// The pictures of a shape's pieces as `raster` draws the whole at `w` x `h`: at rest they make the same picture. None
/// when no piece moves
pub fn piece_pictures(shape: &Shape, w: u32, h: u32, colour: [u8; 3], outline: f32) -> Vec<PiecePicture> {
    let all = pieces(shape);
    if all.iter().all(|p| p.out == [0.0; 2]) || w as f32 <= 2.0 * outline || h as f32 <= 2.0 * outline {
        return Vec::new();
    }
    all.iter().filter_map(|p| {
        let polys = stretched(&p.polys, w, h, outline);
        let (at, [pw, ph]) = reach_px(&polys, w, h, outline)?;
        Some(PiecePicture { at, w: pw, h: ph, rgba: raster_at(&polys, at, pw, ph, colour, outline), out: p.out })
    }).collect()
}

/// Samples a pixel in all
pub const AREA: u32 = (SAMPLES * SAMPLES) as u32;

/// The samples (4 x 4 a pixel, top row first) a `w` x `h` picture's groups of polygons cover, in pixels: each group
/// filled by the even-odd rule, the groups together
pub fn samples(groups: &[Vec<Vec<[f32; 2]>>], w: u32, h: u32) -> Vec<u8> {
    let (sw, sh) = (w as usize * SAMPLES, h as usize * SAMPLES);
    let s = SAMPLES as f32;
    let mut fill = vec![0u8; sw * sh];
    let mut xs: Vec<f32> = Vec::new();
    for group in groups {
        for j in 0..sh {
            let y = (j as f32 + 0.5) / s;
            xs.clear();
            for p in group {
                for (i, a) in p.iter().enumerate() {
                    let b = p[(i + 1) % p.len()];
                    if (a[1] <= y) != (b[1] <= y) {
                        let t = (y - a[1]) / (b[1] - a[1]);
                        xs.push(a[0] + t * (b[0] - a[0]));
                    }
                }
            }
            xs.sort_by(f32::total_cmp);
            for pair in xs.chunks_exact(2) {
                // Samples whose centres are in [left, right)
                let from = ((pair[0] * s - 0.5).ceil().max(0.0) as usize).min(sw);
                let to = ((pair[1] * s - 0.5).ceil().max(0.0) as usize).min(sw);
                for v in &mut fill[j * sw + from..j * sw + to.max(from)] {
                    *v = 1;
                }
            }
        }
    }
    fill
}

/// How many of each pixel's samples are set
pub fn cover(mask: &[u8], w: u32, h: u32) -> Vec<u32> {
    let (w, h) = (w as usize, h as usize);
    let sw = w * SAMPLES;
    let mut out = vec![0u32; w * h];
    for py in 0..h {
        for j in 0..SAMPLES {
            let row = (py * SAMPLES + j) * sw;
            for px in 0..w {
                out[py * w + px] += mask[row + px * SAMPLES..row + (px + 1) * SAMPLES].iter().map(|&v| v as u32).sum::<u32>();
            }
        }
    }
    out
}

/// The samples grown by a disc of `px` pixels
pub fn grow_px(mask: &[u8], w: u32, h: u32, px: f32) -> Vec<u8> {
    grow(mask, w as usize * SAMPLES, h as usize * SAMPLES, (px * SAMPLES as f32).round() as usize)
}

/// The mask grown by a disc of `r` samples
fn grow(mask: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    if r == 0 {
        return mask.to_vec();
    }
    // For each half width k, whether a row has a set sample within k of each place
    let mut prefix = vec![0u32; w + 1];
    let mut wide: Vec<Vec<u8>> = vec![vec![0u8; w * h]; r + 1];
    for y in 0..h {
        let row = &mask[y * w..(y + 1) * w];
        for x in 0..w {
            prefix[x + 1] = prefix[x] + row[x] as u32;
        }
        for (k, out) in wide.iter_mut().enumerate() {
            for x in 0..w {
                let (a, b) = (x.saturating_sub(k), (x + k + 1).min(w));
                out[y * w + x] = (prefix[b] > prefix[a]) as u8;
            }
        }
    }
    let mut out = vec![0u8; w * h];
    let r2 = (r * r) as f32;
    for dy in -(r as isize)..=(r as isize) {
        let k = (r2 - (dy * dy) as f32).sqrt().floor() as usize;
        for y in 0..h {
            let from = y as isize + dy;
            if from < 0 || from >= h as isize {
                continue;
            }
            let src = &wide[k][from as usize * w..(from as usize + 1) * w];
            for (o, &v) in out[y * w..(y + 1) * w].iter_mut().zip(src) {
                *o |= v;
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn square(from: f32, to: f32) -> Shape {
        Shape { name: "sq".into(), family: Fam::Dots, polys: vec![vec![[from, from], [to, from], [to, to], [from, to]]] }
    }

    /// Three shapes as the tool writes them (its header, a ring with a hole, a chevron, a dot)
    pub(crate) const FIXTURE: &str = "# Kenney Crosshair Pack (CC0, kenney.nl): its shapes as polygons\nshape crosshair-000 DOTS\np 30 30 34 30 34 34 30 34\nshape crosshair-012 RINGS\np 0 0 64 0 64 64 0 64\np 8 8 56 8 56 56 8 56\nshape crosshair-020 CHEVRONS\np 0 0 10.5 10.25 0 20\n";

    #[test]
    fn shapes_txt_round_trips() {
        let all = parse(FIXTURE);
        assert_eq!(all.iter().map(|s| (s.name.as_str(), s.family, s.polys.len())).collect::<Vec<_>>(), [("crosshair-000", Fam::Dots, 1), ("crosshair-012", Fam::Rings, 2), ("crosshair-020", Fam::Chevrons, 1)]);
        assert_eq!(all[2].polys[0][1], [10.5, 10.25]);
        assert_eq!(parse(&to_text(&all)), all);
        // The text kept with the launcher, made from the whole pack
        let all = parse(SHAPES_TXT);
        assert_eq!(all.len(), 200);
        assert_eq!(parse(&to_text(&all)), all);
        let count = |f: Fam| all.iter().filter(|s| s.family == f).count();
        assert_eq!([Fam::Rings, Fam::Chevrons, Fam::Lines, Fam::Dots].map(count), [133, 27, 21, 19]);
        assert!(all.iter().all(|s| !s.polys.is_empty()), "every shape has polygons");
    }

    #[test]
    fn outline_grows_by_one_pixel() {
        let s = square(16.0, 48.0);
        let plain = raster(&s, 64, 64, [255, 255, 255], 0.0);
        let row = |px: &[u8], w: usize, y: usize| (0..w).filter(|&x| px[(y * w + x) * 4 + 3] > 0).collect::<Vec<_>>();
        assert_eq!(row(&plain, 64, 32), (16..48).collect::<Vec<_>>());
        // One pixel kept on each side for the outline: the shape stays one pixel a unit
        let lined = raster(&s, 66, 66, [255, 255, 255], 1.0);
        assert_eq!(row(&lined, 66, 33), (16..50).collect::<Vec<_>>());
        let at = |x: usize| &lined[(33 * 66 + x) * 4..(33 * 66 + x) * 4 + 4];
        assert_eq!(at(16), [0, 0, 0, 255]);
        assert_eq!(at(49), [0, 0, 0, 255]);
        assert_eq!(at(17), [255, 255, 255, 255]);
        assert_eq!(at(48), [255, 255, 255, 255]);
    }

    #[test]
    fn a_hole_is_clear_by_the_even_odd_rule() {
        let mut s = square(0.0, 64.0);
        s.polys.push(vec![[16.0, 16.0], [48.0, 16.0], [48.0, 48.0], [16.0, 48.0]]);
        let px = raster(&s, 64, 64, [10, 20, 30], 0.0);
        assert_eq!(&px[(32 * 64 + 32) * 4..][..4], [0, 0, 0, 0]);
        assert_eq!(&px[(4 * 64 + 4) * 4..][..4], [10, 20, 30, 255]);
        // Half a pixel in: half covered
        let half = Shape { polys: vec![vec![[0.0, 0.0], [0.5, 0.0], [0.5, 64.0], [0.0, 64.0]]], ..s };
        assert_eq!(raster(&half, 64, 64, [255; 3], 0.0)[3], 127);
    }

    #[test]
    fn a_shape_comes_apart_into_its_pieces_each_with_its_holes_and_a_way_out() {
        let all = parse(SHAPES_TXT);
        let of = |name: &str| pieces(all.iter().find(|s| s.name == name).unwrap());
        assert_eq!(of("crosshair-012").len(), 8, "four ticks and four arcs");
        // A ring with a hole, a dot in its hole and a tick to the right
        let sq = |l: f32, t: f32, r: f32, b: f32| vec![[l, t], [r, t], [r, b], [l, b]];
        let s = Shape { polys: vec![sq(12.0, 12.0, 52.0, 52.0), sq(16.0, 16.0, 48.0, 48.0), sq(31.0, 31.0, 33.0, 33.0), sq(56.0, 31.0, 64.0, 33.0), sq(31.0, 0.0, 33.0, 8.0)], ..square(0.0, 1.0) };
        let p = pieces(&s);
        assert_eq!(p.iter().map(|p| p.polys.len()).collect::<Vec<_>>(), [2, 1, 1, 1], "the ring keeps its hole");
        assert_eq!((p[0].out, p[1].out), ([0.0; 2], [0.0; 2]), "the ring and the dot stay");
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
        assert!(near(p[2].out, [1.0, 0.0]) && near(p[3].out, [0.0, -1.0]), "{p:?}");
        // Every shape: no polygon lost or drawn twice, each way out a unit long or none
        for s in &all {
            let p = pieces(s);
            assert_eq!(p.iter().map(|p| p.polys.len()).sum::<usize>(), s.polys.len(), "{}", s.name);
            assert!(p.iter().all(|p| p.out == [0.0; 2] || (p.out[0].hypot(p.out[1]) - 1.0).abs() < 1e-3), "{}", s.name);
        }
    }

    #[test]
    fn the_pieces_pictures_at_rest_make_the_whole_picture() {
        let all = parse(SHAPES_TXT);
        let s = all.iter().find(|s| s.name == "crosshair-012").unwrap();
        for outline in [0.0, 1.0] {
            let (w, h) = (90, 90);
            let whole = raster(s, w, h, [10, 200, 30], outline);
            let pics = piece_pictures(s, w, h, [10, 200, 30], outline);
            assert_eq!(pics.len(), 8, "each piece its own picture");
            let mut seen = vec![0u32; (w * h) as usize];
            for p in &pics {
                assert!(p.w < w && p.h < h && p.out != [0.0; 2], "cut to the piece: {} x {}", p.w, p.h);
                for (i, px) in p.rgba.chunks_exact(4).enumerate() {
                    let (x, y) = (p.at[0] + i as u32 % p.w, p.at[1] + i as u32 / p.w);
                    let at = (y * w + x) as usize;
                    seen[at] = seen[at].max(px[3] as u32);
                }
            }
            for (i, px) in whole.chunks_exact(4).enumerate() {
                assert!(px[3] as u32 >= seen[i] && px[3] as u32 <= seen[i] + 40, "pixel {i}: {} of the whole, {} of the pieces", px[3], seen[i]);
            }
        }
        assert!(piece_pictures(&square(16.0, 48.0), 64, 64, [255; 3], 1.0).is_empty(), "a shape of one middle piece has none");
    }

    #[test]
    fn png_shapes_stand_in_when_there_are_no_vectors() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("crosshair-007.png"), b"x").unwrap();
        let e = entries("", tmp.path());
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].name.as_str(), e[0].family), ("crosshair-007", None));
        assert!(e[0].is("crosshair-007.png") && e[0].is("crosshair-007"));
        assert_eq!(load(tmp.path()).len(), 200, "no shapes.txt: the shapes kept with the launcher");
        assert!(matches!(load(tmp.path())[12].source, Source::Vector(_)));
        std::fs::write(tmp.path().join(SHAPES_FILE), FIXTURE).unwrap();
        let v = load(tmp.path());
        assert_eq!(v.len(), 3);
        assert!(matches!(v[1].source, Source::Vector(_)) && v[1].name == "crosshair-012" && v[1].family == Some(Fam::Rings));
    }

    #[test]
    fn sizes_in_pixels() {
        assert_eq!(picture_px(8.0, 2.25), 36);
        assert_eq!(picture_px(5000.0, 2.25), MOST_PX);
        assert_eq!((outline_px(720.0), outline_px(1080.0), outline_px(2160.0)), (1.0, 1.0, 2.0));
    }

    #[test]
    fn a_shapes_file_with_no_polygon_leaves_the_catalogue() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SHAPES_FILE), "shape crosshair-000 DOTS\n").unwrap();
        let got = load(dir.path());
        assert_eq!(got.len(), parse(SHAPES_TXT).len(), "a file with a shape but no polygon is not a catalogue");
    }
}
