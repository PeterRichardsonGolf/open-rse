//! The last seconds of a test scene as small pictures, kept so that a mark can write them as a
//! clip: a frame every half second of game time, the last ten seconds, each at half size.

use std::collections::VecDeque;
use std::path::Path;

/// Game seconds between two kept frames
pub const STEP: f32 = 0.5;
/// How many frames are kept: ten seconds
pub const KEEP: usize = 20;

struct Frame {
    t: f32,
    w: u32,
    h: u32,
    rgb: Vec<u8>,
}

#[derive(Default)]
pub struct Ring {
    frames: VecDeque<Frame>,
    next: f32,
}

/// A picture at half the width and height, each pixel the average of four
pub fn half(w: u32, h: u32, rgb: &[u8]) -> (u32, u32, Vec<u8>) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity((nw * nh * 3) as usize);
    for y in 0..nh {
        for x in 0..nw {
            for c in 0..3 {
                let at = |dx: u32, dy: u32| {
                    let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                    u32::from(rgb[((sy * w + sx) * 3 + c) as usize])
                };
                out.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4) as u8);
            }
        }
    }
    (nw, nh, out)
}

impl Ring {
    /// Whether a frame is wanted at game time `now`. Time going backwards (a new scene) starts again.
    pub fn due(&mut self, now: f32) -> bool {
        if self.frames.back().is_some_and(|f| f.t > now) {
            self.frames.clear();
            self.next = 0.0;
        }
        if now < self.next {
            return false;
        }
        self.next = now + STEP;
        true
    }

    pub fn push(&mut self, t: f32, w: u32, h: u32, rgb: &[u8]) {
        let (w, h, rgb) = half(w, h, rgb);
        self.frames.push_back(Frame { t, w, h, rgb });
        while self.frames.len() > KEEP {
            self.frames.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.frames.clear();
        self.next = 0.0;
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Writes the frames as `0001.png`... in `dir`, with `clip.txt` giving each one's game time.
    /// Returns how many.
    pub fn write(&self, dir: &Path) -> std::io::Result<usize> {
        std::fs::create_dir_all(dir)?;
        let mut index = String::new();
        for (n, f) in self.frames.iter().enumerate() {
            let name = format!("{:04}.png", n + 1);
            rogue_reborn::png::write_png(&dir.join(&name), f.w, f.h, &f.rgb)?;
            index.push_str(&format!("{name} t={:.2}\n", f.t));
        }
        std::fs::write(dir.join("clip.txt"), index)?;
        Ok(self.frames.len())
    }
}

/// How many pictures the contact sheet holds at most, and how many to a row
pub const SHEET_FRAMES: usize = 40;
pub const SHEET_COLUMNS: usize = 8;

/// The frames of `rgb` pictures (all the same size, `w` by `h`) laid out `columns` to a row on one
/// picture, a thin dark gap between them. Returns its width, height and pixels.
pub fn contact_sheet(frames: &[Vec<u8>], w: u32, h: u32, columns: usize) -> (u32, u32, Vec<u8>) {
    const GAP: u32 = 2;
    let columns = columns.clamp(1, frames.len().max(1)) as u32;
    let rows = (frames.len() as u32).div_ceil(columns).max(1);
    let (sw, sh) = (columns * (w + GAP) + GAP, rows * (h + GAP) + GAP);
    let mut out = vec![24u8; (sw * sh * 3) as usize];
    for (n, f) in frames.iter().enumerate() {
        let (cx, cy) = (n as u32 % columns, n as u32 / columns);
        let (x0, y0) = (GAP + cx * (w + GAP), GAP + cy * (h + GAP));
        for y in 0..h {
            let (src, dst) = ((y * w * 3) as usize, (((y0 + y) * sw + x0) * 3) as usize);
            out[dst..dst + (w * 3) as usize].copy_from_slice(&f[src..src + (w * 3) as usize]);
        }
    }
    (sw, sh, out)
}

/// A scene played through without anyone looking, kept as a picture every `every` seconds of game
/// time in a folder (`0001.png`...), with `clip.txt` giving each one's time and `sheet.png`, a
/// contact sheet of up to `SHEET_FRAMES` of them spread over the whole scene.
pub struct Recorder {
    dir: std::path::PathBuf,
    every: f32,
    next: f32,
    /// Each kept picture's time and its quarter-size thumbnail
    thumbs: Vec<(f32, Vec<u8>)>,
    size: (u32, u32),
}

impl Recorder {
    pub fn new(dir: std::path::PathBuf, every: f32) -> Recorder {
        Recorder { dir, every: every.max(0.01), next: 0.0, thumbs: Vec::new(), size: (0, 0) }
    }

    /// Whether a picture is wanted at game time `now`
    pub fn due(&mut self, now: f32) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + self.every;
        true
    }

    /// Writes the picture at half size, and keeps a thumbnail for the sheet
    pub fn push(&mut self, t: f32, w: u32, h: u32, rgb: &[u8]) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let (hw, hh, rgb) = half(w, h, rgb);
        rogue_reborn::png::write_png(&self.dir.join(format!("{:04}.png", self.thumbs.len() + 1)), hw, hh, &rgb)?;
        let (qw, qh, thumb) = half(hw, hh, &rgb);
        self.size = (qw, qh);
        self.thumbs.push((t, thumb));
        Ok(())
    }

    /// Writes `clip.txt` and `sheet.png`. Returns how many pictures there are.
    pub fn finish(&self) -> std::io::Result<usize> {
        if self.thumbs.is_empty() {
            return Ok(0);
        }
        let index: String = self.thumbs.iter().enumerate().map(|(n, (t, _))| format!("{:04}.png t={t:.2}\n", n + 1)).collect();
        std::fs::write(self.dir.join("clip.txt"), index)?;
        // The sheet's pictures are spread evenly over the scene, first and last included
        let n = self.thumbs.len().min(SHEET_FRAMES);
        let picks: Vec<Vec<u8>> = (0..n).map(|i| self.thumbs[if n == 1 { 0 } else { i * (self.thumbs.len() - 1) / (n - 1) }].1.clone()).collect();
        let (w, h, rgb) = contact_sheet(&picks, self.size.0, self.size.1, SHEET_COLUMNS);
        rogue_reborn::png::write_png(&self.dir.join("sheet.png"), w, h, &rgb)?;
        Ok(self.thumbs.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_averages_four_pixels() {
        let rgb = [10, 20, 30, 20, 40, 60, 30, 60, 90, 40, 80, 120];
        assert_eq!(half(2, 2, &rgb), (1, 1, vec![25, 50, 75]));
        let (w, h, out) = half(5, 3, &vec![7u8; 5 * 3 * 3]);
        assert_eq!((w, h, out.len()), (2, 1, 6));
    }

    #[test]
    fn it_keeps_ten_seconds_every_half_second() {
        let mut r = Ring::default();
        let mut kept = 0;
        for i in 0..400 {
            let t = i as f32 * 0.05;
            if r.due(t) {
                r.push(t, 2, 2, &[0; 12]);
                kept += 1;
            }
        }
        assert_eq!(kept, 40);
        assert_eq!(r.len(), KEEP);
        // A new scene starts the time again
        assert!(r.due(0.0));
        assert_eq!(r.len(), 0);
    }

    #[test]
    fn it_writes_the_frames_and_an_index() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Ring::default();
        r.push(1.0, 4, 4, &[9; 48]);
        r.push(1.5, 4, 4, &[9; 48]);
        assert_eq!(r.write(&dir.path().join("clip")).unwrap(), 2);
        assert!(dir.path().join("clip/0002.png").exists());
        assert_eq!(std::fs::read_to_string(dir.path().join("clip/clip.txt")).unwrap(), "0001.png t=1.00\n0002.png t=1.50\n");
    }

    #[test]
    fn the_contact_sheet_lays_pictures_out_in_rows() {
        let a = vec![200u8; 2 * 2 * 3];
        let b = vec![100u8; 2 * 2 * 3];
        let (w, h, rgb) = contact_sheet(&[a, b.clone(), b], 2, 2, 2);
        // 2 columns, 2 rows, 2 pixel gaps around and between
        assert_eq!((w, h), (2 * 4 + 2, 2 * 4 + 2));
        assert_eq!(rgb.len(), (w * h * 3) as usize);
        assert_eq!(rgb[((2 * w + 2) * 3) as usize], 200, "the first picture is at the top left");
        assert_eq!(rgb[((2 * w + 6) * 3) as usize], 100, "the second beside it");
        assert_eq!(rgb[0], 24, "the gap is dark");
        let (w, h, _) = contact_sheet(&[], 2, 2, 8);
        assert!(w > 0 && h > 0);
    }

    #[test]
    fn a_recorder_keeps_a_picture_every_interval_and_writes_an_index_and_a_sheet() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Recorder::new(dir.path().join("clip"), 0.1);
        let mut kept = 0;
        for i in 0..100 {
            let t = i as f32 * 0.02;
            if r.due(t) {
                r.push(t, 8, 8, &[(i * 2) as u8; 8 * 8 * 3]).unwrap();
                kept += 1;
            }
        }
        assert!((19..=20).contains(&kept), "about one in five of the 0.02 s ticks: {kept}");
        assert_eq!(r.finish().unwrap(), kept);
        assert!(dir.path().join("clip/0019.png").exists() && dir.path().join("clip/sheet.png").exists());
        let index = std::fs::read_to_string(dir.path().join("clip/clip.txt")).unwrap();
        assert!(index.starts_with("0001.png t=0.00\n0002.png t=0.1"), "{index}");
        assert_eq!(Recorder::new(dir.path().join("none"), 0.1).finish().unwrap(), 0);
    }
}
