//! Compare a test card's new frame with its reference frame, so only changed pictures reach the tester.
//! Both pictures are shrunk first, so a pixel of shimmer or a bit of film grain does not count.

use std::path::Path;

/// ours: both pictures are box-filtered to 1/4 size before they are compared, so a one-pixel
/// shimmer is averaged away and only a change a person could see is left
pub const SCALE: u32 = 4;
/// ours: a small pixel counts as changed when any channel moved more than this of 255; the
/// averaging of a filtered picture means a smaller step is noise, not a different scene
pub const PIXEL_STEP: u8 = 32;
/// ours: a card's frame is changed when more than 0.01% of its small pixels are. At 1920x1080 that
/// is 13 of 129600 small pixels, so a reticle-sized patch (24x24 px, 25 or more small pixels) is
/// caught; grain or shimmer over the whole frame averages below `PIXEL_STEP` and counts for none.
/// A card may set its own tolerance when its scene is lively
pub const DEFAULT_TOLERANCE: f32 = 0.0001;

/// A picture: 8-bit RGB, rows top to bottom
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub rgb: Vec<u8>,
}

/// How two pictures differ
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Diff {
    /// The share of the small pixels that changed, 0 to 1 (1 when the sizes differ)
    pub share: f32,
    pub size_differs: bool,
}

/// Read a PNG as RGB; any alpha is dropped
pub fn read_png(path: &Path) -> Result<Image, String> {
    let name = path.display();
    let file = std::fs::File::open(path).map_err(|e| format!("{name}: {e}"))?;
    let mut dec = png_reader::Decoder::new(std::io::BufReader::new(file));
    dec.set_transformations(png_reader::Transformations::EXPAND);
    let mut reader = dec.read_info().map_err(|e| format!("{name}: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("too big")?];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("{name}: {e}"))?;
    if info.bit_depth != png_reader::BitDepth::Eight {
        return Err(format!("{name}: {:?} bits a sample", info.bit_depth));
    }
    let n = info.width as usize * info.height as usize;
    let rgb = match info.color_type {
        png_reader::ColorType::Rgb => buf[..n * 3].to_vec(),
        png_reader::ColorType::Rgba => buf.chunks_exact(4).take(n).flat_map(|p| [p[0], p[1], p[2]]).collect(),
        png_reader::ColorType::Grayscale => buf.iter().take(n).flat_map(|&g| [g, g, g]).collect(),
        png_reader::ColorType::GrayscaleAlpha => buf.chunks_exact(2).take(n).flat_map(|p| [p[0], p[0], p[0]]).collect(),
        other => return Err(format!("{name}: {other:?} not read")),
    };
    Ok(Image { w: info.width, h: info.height, rgb })
}

/// The picture at 1/SCALE size: each small pixel is the mean of its block (edge blocks may be partial)
fn shrink(img: &Image) -> (usize, usize, Vec<u8>) {
    let s = SCALE as usize;
    let (w, h) = (img.w as usize, img.h as usize);
    let (sw, sh) = (w.div_ceil(s), h.div_ceil(s));
    let mut out = vec![0u8; sw * sh * 3];
    for y in 0..sh {
        for x in 0..sw {
            let mut sum = [0u32; 3];
            let mut count = 0u32;
            for yy in (y * s)..((y + 1) * s).min(h) {
                for xx in (x * s)..((x + 1) * s).min(w) {
                    let i = (yy * w + xx) * 3;
                    for c in 0..3 {
                        sum[c] += img.rgb[i + c] as u32;
                    }
                    count += 1;
                }
            }
            for c in 0..3 {
                out[(y * sw + x) * 3 + c] = ((sum[c] + count / 2) / count) as u8;
            }
        }
    }
    (sw, sh, out)
}

/// Compare two pictures
pub fn diff(a: &Image, b: &Image) -> Diff {
    if (a.w, a.h) != (b.w, b.h) {
        return Diff { share: 1.0, size_differs: true };
    }
    let (sw, sh, sa) = shrink(a);
    let (_, _, sb) = shrink(b);
    let total = sw * sh;
    if total == 0 {
        return Diff { share: 0.0, size_differs: false };
    }
    let moved = sa.chunks_exact(3).zip(sb.chunks_exact(3))
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(&x, &y)| x.abs_diff(y) > PIXEL_STEP))
        .count();
    Diff { share: moved as f32 / total as f32, size_differs: false }
}

/// Whether a card's frame has changed: its size differs, or its share is above the tolerance
pub fn changed(d: &Diff, tolerance: f32) -> bool {
    d.size_differs || d.share > tolerance
}

/// One row of the frames table
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub list: String,
    pub test: String,
    /// `new` (no reference), `same`, `changed` or `missing` (no new frame)
    pub status: &'static str,
    pub share: f32,
}

impl Row {
    pub fn line(&self) -> String {
        format!("{}\t{}\t{}\t{:.4}", self.list, self.test, self.status, self.share)
    }
}

/// A card's own frame tolerance (its `frame_tolerance`, as a share), if the lists have the card and it has one
pub fn tolerance_of(lists: &[crate::testrun::List], list: &str, test: &str) -> Option<f32> {
    lists.iter().find(|l| l.id == list)?.test(test)?.frame_tolerance
}

/// The `<list>/<test>` pairs of the PNGs under a folder
fn frames_in(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Ok(lists) = std::fs::read_dir(dir) else { return out };
    for l in lists.flatten().filter(|e| e.path().is_dir()) {
        let list = l.file_name().to_string_lossy().into_owned();
        let Ok(tests) = std::fs::read_dir(l.path()) else { continue };
        for t in tests.flatten() {
            let p = t.path();
            if p.extension().is_some_and(|x| x == "png") {
                if let Some(stem) = p.file_stem() {
                    out.push((list.clone(), stem.to_string_lossy().into_owned()));
                }
            }
        }
    }
    out
}

/// The frames table for a folder of references and a folder of new frames, sorted by list and test.
/// `tolerance` gives a card's own tolerance by list and test id, if it has one.
pub fn table(refs: &Path, new: &Path, tolerance: &dyn Fn(&str, &str) -> Option<f32>) -> Result<Vec<Row>, String> {
    let mut pairs = frames_in(refs);
    pairs.extend(frames_in(new));
    pairs.sort();
    pairs.dedup();
    let mut rows = Vec::new();
    for (list, test) in pairs {
        let file = format!("{list}/{test}.png");
        let (r, n) = (refs.join(&file), new.join(&file));
        let (status, share) = if !n.is_file() {
            ("missing", 0.0)
        } else if !r.is_file() {
            ("new", 0.0)
        } else {
            match (read_png(&r), read_png(&n)) {
                (Ok(a), Ok(b)) => {
                    let d = diff(&a, &b);
                    let tol = tolerance(&list, &test).unwrap_or(DEFAULT_TOLERANCE);
                    (if changed(&d, tol) { "changed" } else { "same" }, d.share)
                }
                // A picture nobody can read is one a tester has to see
                (a, b) => {
                    for e in [a.err(), b.err()].into_iter().flatten() {
                        eprintln!("testrun-frames: {e}");
                    }
                    ("changed", 1.0)
                }
            }
        };
        rows.push(Row { list, test, status, share });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: u32, h: u32, v: u8) -> Image {
        Image { w, h, rgb: vec![v; (w * h * 3) as usize] }
    }

    fn block(img: &mut Image, x0: u32, y0: u32, size: u32, v: u8) {
        for y in y0..y0 + size {
            for x in x0..x0 + size {
                let i = ((y * img.w + x) * 3) as usize;
                img.rgb[i..i + 3].fill(v);
            }
        }
    }

    fn moved_block() -> (Image, Image) {
        let (mut a, mut b) = (flat(640, 360, 20), flat(640, 360, 20));
        block(&mut a, 100, 100, 64, 220);
        block(&mut b, 140, 100, 64, 220);
        (a, b)
    }

    #[test]
    fn the_same_picture_is_not_changed() {
        let a = flat(640, 360, 90);
        let d = diff(&a, &a.clone());
        assert_eq!(d.share, 0.0);
        assert!(!changed(&d, DEFAULT_TOLERANCE));
    }

    #[test]
    fn a_one_pixel_speck_is_noise() {
        let a = flat(640, 360, 20);
        let mut b = a.clone();
        b.rgb[(100 * 640 + 100) * 3..][..3].fill(255);
        assert!(!changed(&diff(&a, &b), DEFAULT_TOLERANCE));
    }

    #[test]
    fn a_moved_block_is_changed() {
        let (a, b) = moved_block();
        let d = diff(&a, &b);
        assert!(!d.size_differs);
        assert!(changed(&d, DEFAULT_TOLERANCE), "share {}", d.share);
    }

    #[test]
    fn a_reticle_sized_patch_is_changed() {
        let a = flat(1920, 1080, 20);
        let mut b = a.clone();
        block(&mut b, 948, 528, 24, 220);
        assert!(changed(&diff(&a, &b), DEFAULT_TOLERANCE));
    }

    #[test]
    fn grain_on_every_pixel_is_noise() {
        let a = flat(1920, 1080, 120);
        let mut b = a.clone();
        let mut s = 12345u32;
        for v in b.rgb.iter_mut() {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            *v = 120 + ((s >> 24) % 81) as u8 - 40;
        }
        let d = diff(&a, &b);
        assert!(!changed(&d, DEFAULT_TOLERANCE), "share {}", d.share);
    }

    #[test]
    fn a_step_of_the_pixel_step_is_noise_and_one_more_is_not() {
        let a = flat(1920, 1080, 100);
        let (mut at, mut over) = (a.clone(), a.clone());
        block(&mut at, 400, 400, 200, 100 + PIXEL_STEP);
        block(&mut over, 400, 400, 200, 101 + PIXEL_STEP);
        assert!(!changed(&diff(&a, &at), DEFAULT_TOLERANCE));
        assert!(changed(&diff(&a, &over), DEFAULT_TOLERANCE));
    }

    #[test]
    fn an_unreadable_png_is_a_changed_row() {
        let dir = tempfile::tempdir().unwrap();
        let (refs, new) = (dir.path().join("refs"), dir.path().join("new"));
        for root in [&refs, &new] {
            std::fs::create_dir_all(root.join("l")).unwrap();
        }
        let a = flat(64, 64, 20);
        crate::png::write_png(&refs.join("l/bad.png"), 64, 64, &a.rgb).unwrap();
        std::fs::write(new.join("l/bad.png"), b"not a png").unwrap();
        crate::png::write_png(&refs.join("l/ok.png"), 64, 64, &a.rgb).unwrap();
        crate::png::write_png(&new.join("l/ok.png"), 64, 64, &a.rgb).unwrap();
        let rows = table(&refs, &new, &|_, _| None).unwrap();
        assert_eq!((rows[0].test.as_str(), rows[0].status, rows[0].share), ("bad", "changed", 1.0));
        assert_eq!(rows[1].status, "same");
    }

    #[test]
    fn another_size_is_changed() {
        let d = diff(&flat(640, 360, 20), &flat(640, 361, 20));
        assert!(d.size_differs);
        assert!(changed(&d, 0.99));
    }

    #[test]
    fn the_tolerance_is_the_cards() {
        let (a, b) = moved_block();
        let d = diff(&a, &b);
        assert!(changed(&d, 0.005), "share {}", d.share);
        assert!(!changed(&d, 0.05), "share {}", d.share);
    }

    #[test]
    fn a_png_written_and_read_is_the_same_picture() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.png");
        let (a, _) = moved_block();
        crate::png::write_png(&p, a.w, a.h, &a.rgb).unwrap();
        assert_eq!(read_png(&p).unwrap(), a);
    }

    #[test]
    fn a_cards_frame_tolerance_comes_from_its_list() {
        let text = "id = \"l\"\nfeature = \"L\"\n\
            [[test]]\nid = \"lively\"\nrev = 1\ntitle = \"T\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nframe_tolerance = \"50%\"\nsteps = [\"wait 1\"]\n\
            [[test]]\nid = \"plain\"\nrev = 1\ntitle = \"T\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nsteps = [\"wait 1\"]\n";
        let lists = vec![crate::testrun::List::parse(text).unwrap()];
        assert_eq!(tolerance_of(&lists, "l", "lively"), Some(0.5));
        assert_eq!(tolerance_of(&lists, "l", "plain"), None, "the default share then");
        assert_eq!(tolerance_of(&lists, "other", "lively"), None);
        // In the table: the moved block is `same` for the lively card only
        let dir = tempfile::tempdir().unwrap();
        let (refs, new) = (dir.path().join("refs"), dir.path().join("new"));
        let (a, b) = moved_block();
        for (root, img) in [(&refs, &a), (&new, &b)] {
            std::fs::create_dir_all(root.join("l")).unwrap();
            for name in ["lively", "plain"] {
                crate::png::write_png(&root.join("l").join(format!("{name}.png")), img.w, img.h, &img.rgb).unwrap();
            }
        }
        let rows = table(&refs, &new, &|l, t| tolerance_of(&lists, l, t)).unwrap();
        let status: Vec<_> = rows.iter().map(|r| (r.test.as_str(), r.status)).collect();
        assert_eq!(status, [("lively", "same"), ("plain", "changed")]);
    }

    #[test]
    fn the_table_tells_new_same_changed_and_missing() {
        let dir = tempfile::tempdir().unwrap();
        let (refs, new) = (dir.path().join("refs"), dir.path().join("new"));
        let (a, b) = moved_block();
        let put = |root: &Path, name: &str, img: &Image| {
            std::fs::create_dir_all(root.join("l")).unwrap();
            crate::png::write_png(&root.join("l").join(format!("{name}.png")), img.w, img.h, &img.rgb).unwrap();
        };
        put(&refs, "same", &a);
        put(&new, "same", &a);
        put(&refs, "changed", &a);
        put(&new, "changed", &b);
        put(&refs, "missing", &a);
        put(&new, "new", &a);
        let rows = table(&refs, &new, &|_, _| None).unwrap();
        let status: Vec<_> = rows.iter().map(|r| (r.test.as_str(), r.status)).collect();
        assert_eq!(status, [("changed", "changed"), ("missing", "missing"), ("new", "new"), ("same", "same")]);
        assert!(rows[0].line().starts_with("l\tchanged\tchanged\t0.0"));
        // the card's own tolerance of 50% makes the moved block "same"
        let rows = table(&refs, &new, &|_, t| (t == "changed").then_some(0.5)).unwrap();
        assert_eq!(rows[0].status, "same");
    }
}
