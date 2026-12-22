//! 3D sound for headphones: each 3D voice is heard through the pair of ear responses a head
//! gives a sound from its direction, each ear after its own delay, from a set of measured
//! responses loaded at run time (an `.mhr` file in `addons/hrtf`, never part of the source).
//!
//! Black Ops plays the game's sound through a DirectSound wrapper on a software 3D mixer set up
//! for stereo output with these filters (its `alsoft.ini`: `channels=stereo`,
//! `stereo-encoding=hrtf`), which turns them on for any stereo output; `tools/hrtf_extract.py`
//! takes the set it carries out of the wrapper.
//!
//! The file, little-endian: the marker `MinPHR03`; the sample rate (u32); the ears (u8: 0, one
//! ear's responses, the other ear's being the mirror image; 1, both ears); the response length in
//! samples (u8, 8 to 128); the number of fields (u8, 1 to 16). Then each field, farthest first:
//! its distance in millimetres (u16), its number of rings of elevation (u8, 5 to 128, from
//! straight down to straight up, evenly spaced) and each ring's number of azimuths (u8, 1 to 128,
//! evenly spaced and going clockwise from straight ahead, seen from above). Then every response,
//! ring after ring, as signed 24-bit samples (the two ears interleaved when there are two), and
//! every response's delay in quarter samples (u8, at most 63 samples; interleaved likewise).

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where the data set is looked for, under the folder the game runs in
pub const DIR: &str = "addons/hrtf";
/// The longest response the file may hold, in samples
pub const MAX_LEN: usize = 128;
/// The longest delay the file may hold, in samples
const MAX_DELAY: f32 = 63.0;
/// Ours: how many output frames a change of direction is faded over, from the old pair of
/// responses to the new (2.7 ms at 48 kHz): short enough to follow a quick turn of the head,
/// long enough that the change is not heard as a click
pub const FADE: usize = 128;
/// Ours: a voice's direction is followed when it has moved more than this (the cosine of half a
/// degree), finer than any data set's spacing
const SAME_DIRECTION: f32 = 0.999_96;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Field {
    /// Metres
    distance: f32,
    first_ring: usize,
    rings: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Ring {
    first: usize,
    azimuths: usize,
}

/// A set of ear responses: for each measured direction, the response of each ear and its delay
#[derive(Clone, Debug, PartialEq)]
pub struct HrtfSet {
    /// The sample rate the responses are for
    pub rate: u32,
    /// Samples in each response
    pub len: usize,
    fields: Vec<Field>,
    rings: Vec<Ring>,
    /// Every response of each ear, `len` samples each, one after another
    ears: [Vec<f32>; 2],
    /// Every response's delay for each ear, in samples
    delays: Vec<[f32; 2]>,
}

/// Reads the next bytes of a file, or says it ends too soon
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let out = self.bytes.get(self.at..self.at + n).ok_or_else(|| format!("the file ends at byte {} (needs {} more)", self.bytes.len(), self.at + n - self.bytes.len()))?;
        self.at += n;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A signed 24-bit sample, as a fraction of full scale
    fn sample(&mut self) -> Result<f32, String> {
        let b = self.take(3)?;
        let v = i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
        Ok(v as f32 / 8_388_608.0)
    }
}

impl HrtfSet {
    /// Read a data set from the bytes of its file
    pub fn parse(bytes: &[u8]) -> Result<HrtfSet, String> {
        let mut r = Reader { bytes, at: 0 };
        let marker = r.take(8)?;
        if marker != b"MinPHR03" {
            return Err(format!("not a data set this game reads (it starts {:?}, not \"MinPHR03\")", String::from_utf8_lossy(marker)));
        }
        let rate = r.u32()?;
        let ears = match r.u8()? {
            0 => 1,
            1 => 2,
            n => return Err(format!("unknown ears type {n}")),
        };
        let len = r.u8()? as usize;
        if !(8..=MAX_LEN).contains(&len) {
            return Err(format!("responses of {len} samples (8 to {MAX_LEN})"));
        }
        let field_count = r.u8()? as usize;
        if !(1..=16).contains(&field_count) {
            return Err(format!("{field_count} fields (1 to 16)"));
        }
        if !(8000..=384_000).contains(&rate) {
            return Err(format!("a sample rate of {rate}"));
        }
        let mut fields = Vec::new();
        let mut rings = Vec::new();
        let mut count = 0;
        for f in 0..field_count {
            let distance = r.u16()? as f32 / 1000.0;
            let ring_count = r.u8()? as usize;
            if !(5..=128).contains(&ring_count) {
                return Err(format!("field {f} has {ring_count} rings (5 to 128)"));
            }
            if fields.last().is_some_and(|l: &Field| distance >= l.distance) {
                return Err(format!("field {f} at {distance} m is not nearer than the one before it"));
            }
            fields.push(Field { distance, first_ring: rings.len(), rings: ring_count });
            for k in 0..ring_count {
                let azimuths = r.u8()? as usize;
                if azimuths == 0 {
                    return Err(format!("field {f}, ring {k} has no azimuths"));
                }
                rings.push(Ring { first: count, azimuths });
                count += azimuths;
            }
        }
        let mut both = [vec![0.0; count * len], vec![0.0; count * len]];
        for i in 0..count {
            for t in 0..len {
                for ear in both.iter_mut().take(ears) {
                    ear[i * len + t] = r.sample()?;
                }
            }
        }
        let mut delays = vec![[0.0f32; 2]; count];
        for (i, d) in delays.iter_mut().enumerate() {
            for e in d.iter_mut().take(ears) {
                let quarters = r.u8()?;
                *e = quarters as f32 / 4.0;
                if *e > MAX_DELAY {
                    return Err(format!("response {i} has a delay of {e} samples (at most {MAX_DELAY})"));
                }
            }
        }
        // One ear only: the other ear's response to a sound at an azimuth is this ear's to the
        // sound at its mirror image across the straight-ahead line
        if ears == 1 {
            for ring in &rings {
                for j in 0..ring.azimuths {
                    let from = ring.first + (ring.azimuths - j) % ring.azimuths;
                    let to = ring.first + j;
                    let (left, right) = both.split_at_mut(1);
                    right[0][to * len..(to + 1) * len].copy_from_slice(&left[0][from * len..(from + 1) * len]);
                    delays[to][1] = delays[from][0];
                }
            }
        }
        Ok(HrtfSet { rate, len, fields, rings, ears: both, delays })
    }

    /// How many responses each ear has
    pub fn responses(&self) -> usize {
        self.delays.len()
    }

    /// Response `i` of `ear` (0 left, 1 right) and its delay in samples
    pub fn response(&self, i: usize, ear: usize) -> (&[f32], f32) {
        (&self.ears[ear][i * self.len..(i + 1) * self.len], self.delays[i][ear])
    }

    /// The longest delay of any response, in samples
    pub fn max_delay(&self) -> f32 {
        self.delays.iter().flatten().fold(0.0, |a, &b| a.max(b))
    }

    /// The field a sound `distance` metres away is heard from: the farthest one it is not nearer
    /// than, or the nearest of all
    fn field(&self, distance: f32) -> Field {
        *self.fields.iter().find(|f| distance >= f.distance).unwrap_or(self.fields.last().expect("a field"))
    }

    /// The four measured responses around the direction `dir` (the listener's right, up and
    /// ahead), `distance` metres away, and how much of each makes the response for it: between
    /// the two rings above and below it, and on each between the two azimuths either side of it
    pub fn around(&self, dir: [f32; 3], distance: f32) -> [(usize, f32); 4] {
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        let dir = if len > 1e-6 { dir.map(|v| v / len) } else { [0.0, 0.0, 1.0] };
        let elevation = dir[1].clamp(-1.0, 1.0).asin();
        // Clockwise from ahead, seen from above: toward the right is positive
        let azimuth = dir[0].atan2(dir[2]);
        let field = self.field(distance);
        let steps = (field.rings - 1) as f32;
        let ring_at = ((elevation / std::f32::consts::PI + 0.5) * steps).clamp(0.0, steps);
        let low = (ring_at.floor() as usize).min(field.rings - 1);
        let up = ring_at - low as f32;
        let high = (low + 1).min(field.rings - 1);
        let on = |k: usize| {
            let ring = self.rings[field.first_ring + k];
            let at = (azimuth / std::f32::consts::TAU).rem_euclid(1.0) * ring.azimuths as f32;
            let j = (at.floor() as usize) % ring.azimuths;
            let next = (j + 1) % ring.azimuths;
            let frac = at - at.floor();
            [(ring.first + j, 1.0 - frac), (ring.first + next, frac)]
        };
        let [a, b] = on(low);
        let [c, d] = on(high);
        [(a.0, a.1 * (1.0 - up)), (b.0, b.1 * (1.0 - up)), (c.0, c.1 * up), (d.0, d.1 * up)]
    }

    /// The measured response nearest the direction `dir` (as `around` takes it)
    pub fn nearest(&self, dir: [f32; 3], distance: f32) -> usize {
        self.around(dir, distance).into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |(i, _)| i)
    }

    /// The direction (azimuth clockwise from ahead and elevation, in degrees) response `i` was
    /// measured from
    pub fn direction_of(&self, i: usize) -> (f32, f32) {
        for f in &self.fields {
            for k in 0..f.rings {
                let ring = self.rings[f.first_ring + k];
                if (ring.first..ring.first + ring.azimuths).contains(&i) {
                    let elevation = -90.0 + 180.0 * k as f32 / (f.rings - 1) as f32;
                    return (360.0 * (i - ring.first) as f32 / ring.azimuths as f32, elevation);
                }
            }
        }
        (0.0, 0.0)
    }

    /// The pair of responses for a sound from `dir`, `distance` metres away: the four around it
    /// mixed by their weights, and their delays likewise, to the nearest whole sample
    pub fn pair_into(&self, dir: [f32; 3], distance: f32, out: &mut Pair) {
        let around = self.around(dir, distance);
        let width = out.taps[0].len();
        for ear in 0..2 {
            let taps = &mut out.taps[ear];
            taps.fill(0.0);
            let mut delay = 0.0;
            for &(i, w) in &around {
                let (resp, d) = self.response(i, ear);
                delay += d * w;
                // Kept last tap first, at the end of the padded taps, so a dot product with the
                // input history (oldest first) applies it
                for (t, v) in resp.iter().enumerate() {
                    taps[width - 1 - t] += v * w;
                }
            }
            out.delay[ear] = delay.round().max(0.0) as usize;
        }
    }

    /// The set for a mixer running at `rate`: each response brought to the new rate by a
    /// band-limited interpolation that keeps its gain, and each delay scaled to it
    pub fn resampled(&self, rate: u32) -> HrtfSet {
        if rate == self.rate {
            return self.clone();
        }
        let ratio = rate as f64 / self.rate as f64;
        let len = ((self.len as f64 * ratio).ceil() as usize).clamp(8, MAX_LEN);
        // Ours: the interpolation's window reaches this many samples of the old rate either side
        const HALF: f64 = 16.0;
        let cutoff = ratio.min(1.0);
        let kernel = |x: f64| -> f64 {
            if x.abs() >= HALF {
                return 0.0;
            }
            let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * cutoff * x).sin() / (std::f64::consts::PI * cutoff * x) };
            // A Blackman window
            let w = 0.42 + 0.5 * (std::f64::consts::PI * x / HALF).cos() + 0.08 * (2.0 * std::f64::consts::PI * x / HALF).cos();
            cutoff * sinc * w
        };
        let count = self.responses();
        let mut ears = [vec![0.0; count * len], vec![0.0; count * len]];
        for (e, out) in ears.iter_mut().enumerate() {
            for i in 0..count {
                let (resp, _) = self.response(i, e);
                for n in 0..len {
                    let t = n as f64 / ratio;
                    let v: f64 = resp.iter().enumerate().map(|(k, &h)| h as f64 * kernel(t - k as f64)).sum();
                    // The same filter at more samples a second has smaller samples
                    out[i * len + n] = (v / ratio) as f32;
                }
            }
        }
        let max = self.max_delay() * ratio as f32;
        // A delay longer than the file's limit after the change: all of them shortened alike
        let shrink = if max > MAX_DELAY * 2.0 { MAX_DELAY * 2.0 / max } else { 1.0 };
        let delays = self.delays.iter().map(|d| d.map(|v| v * ratio as f32 * shrink)).collect();
        HrtfSet { rate, len, fields: self.fields.clone(), rings: self.rings.clone(), ears, delays }
    }

    /// Find and read the data set in `dir` for a mixer at `rate`: of the `.mhr` files there, the
    /// first by name made for that rate, else the first by name that reads, brought to the rate.
    /// None (with why) when there is none.
    pub fn load(dir: &Path, rate: u32) -> Result<(PathBuf, HrtfSet), String> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mhr")))
            .collect();
        files.sort();
        let mut read = Vec::new();
        let mut why = Vec::new();
        for f in files {
            match std::fs::read(&f).map_err(|e| e.to_string()).and_then(|b| HrtfSet::parse(&b)) {
                Ok(set) => read.push((f, set)),
                Err(e) => why.push(format!("{}: {e}", f.display())),
            }
        }
        let pick = read.iter().position(|(_, s)| s.rate == rate).unwrap_or(0);
        if read.is_empty() {
            return Err(if why.is_empty() { format!("no .mhr file in {}", dir.display()) } else { why.join("; ") });
        }
        let (path, set) = read.swap_remove(pick);
        Ok((path, set.resampled(rate)))
    }
}

/// The pair of responses a voice is heard through: each ear's taps (last tap first, padded at
/// the front with zeros to a multiple of 8) and its delay in samples
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    pub taps: [Vec<f32>; 2],
    pub delay: [usize; 2],
}

impl Pair {
    fn new(len: usize) -> Pair {
        let width = len.div_ceil(8) * 8;
        Pair { taps: [vec![0.0; width], vec![0.0; width]], delay: [0, 0] }
    }
}

/// The sum of the products of `a` and `b` (as long as each other, a multiple of 8), in eight
/// running sums so that it is done eight at a time
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            acc[i] += x[i] * y[i];
        }
    }
    acc.iter().sum()
}

/// One voice heard through the data set: a mono sound in, the two ears out. Its direction is
/// set by `steer`; a change fades from the old pair to the new over `FADE` frames.
pub struct Binaural {
    set: Arc<HrtfSet>,
    /// The input so far, oldest first, written twice (at `at` and `at + size`) so that the last
    /// `size` samples always lie in one piece
    history: Vec<f32>,
    size: usize,
    at: usize,
    now: Pair,
    next: Pair,
    /// Frames left of the fade from `now` to `next` (0: none)
    fade: usize,
    /// The direction and distance `now` (or `next`, while fading) is for
    aim: ([f32; 3], f32),
}

impl Binaural {
    /// A voice heard from `dir` (the listener's right, up and ahead), `distance` metres away
    pub fn new(set: Arc<HrtfSet>, dir: [f32; 3], distance: f32) -> Binaural {
        let mut now = Pair::new(set.len);
        set.pair_into(dir, distance, &mut now);
        let width = now.taps[0].len();
        let size = set.max_delay().ceil() as usize + width + 1;
        let next = now.clone();
        Binaural { set, history: vec![0.0; size * 2], size, at: 0, now, next, fade: 0, aim: (dir, distance) }
    }

    /// The voice is now at `dir`, `distance` metres away: when it has moved and no fade is under
    /// way, a fade to the pair for there starts (a move during a fade is taken at the next call)
    pub fn steer(&mut self, dir: [f32; 3], distance: f32) {
        if self.fade > 0 {
            return;
        }
        let unit = |d: [f32; 3]| {
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if l > 1e-6 { d.map(|v| v / l) } else { [0.0, 0.0, 1.0] }
        };
        let (a, b) = (unit(dir), unit(self.aim.0));
        let same_way = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] > SAME_DIRECTION;
        if same_way && self.set.field(distance) == self.set.field(self.aim.1) {
            return;
        }
        self.aim = (dir, distance);
        self.set.pair_into(dir, distance, &mut self.next);
        self.fade = FADE;
    }

    /// Whether a change of direction is being faded in
    pub fn fading(&self) -> bool {
        self.fade > 0
    }

    /// The next sample of the sound in, the next of each ear out
    #[inline]
    pub fn process(&mut self, x: f32) -> [f32; 2] {
        self.at = (self.at + 1) % self.size;
        self.history[self.at] = x;
        self.history[self.at + self.size] = x;
        let newest = self.at + self.size;
        let width = self.now.taps[0].len();
        let history = &self.history;
        let ear = |p: &Pair, e: usize| {
            let end = newest - p.delay[e];
            dot(&p.taps[e], &history[end + 1 - width..end + 1])
        };
        let old = [ear(&self.now, 0), ear(&self.now, 1)];
        if self.fade == 0 {
            return old;
        }
        let new = [ear(&self.next, 0), ear(&self.next, 1)];
        let w = 1.0 - self.fade as f32 / (FADE + 1) as f32;
        self.fade -= 1;
        if self.fade == 0 {
            std::mem::swap(&mut self.now, &mut self.next);
        }
        [old[0] + (new[0] - old[0]) * w, old[1] + (new[1] - old[1]) * w]
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A data set file put together by hand: one ear, at `rate`, responses of 8 samples, one
    /// field at 1.4 m with five rings (straight down, -45, level, 45, straight up) of 1, 4, 4, 4
    /// and 1 azimuths. Each response is an impulse at its first sample, as loud as the ear is
    /// near the sound (1 when the sound is on the ear's side, 0.25 when on the other, 0.5 ahead,
    /// behind, above and below), and its delay is 0 on the near side, 2 samples on the far side
    /// and 1 elsewhere. The one ear is the left: azimuth 270 is its side.
    pub(crate) fn hand_made(rate: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"MinPHR03");
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&[0, 8, 1]);
        b.extend_from_slice(&1400u16.to_le_bytes());
        b.push(5);
        let azimuths = [1u8, 4, 4, 4, 1];
        b.extend_from_slice(&azimuths);
        // (azimuth, loudness, delay in quarters) for each response, ring after ring
        let mut responses = Vec::new();
        for (k, &n) in azimuths.iter().enumerate() {
            for j in 0..n as usize {
                let az = 360 * j / n as usize;
                let (gain, delay) = match (k, az) {
                    (1..=3, 270) => (1.0, 0u8),
                    (1..=3, 90) => (0.25, 8),
                    _ => (0.5, 4),
                };
                responses.push((gain, delay));
            }
        }
        for (gain, _) in &responses {
            for t in 0..8 {
                let v = if t == 0 { (*gain * 8_388_607.0f32) as i32 } else { 0 };
                b.extend_from_slice(&v.to_le_bytes()[..3]);
            }
        }
        b.extend(responses.iter().map(|(_, d)| *d));
        b
    }

    const AHEAD: [f32; 3] = [0.0, 0.0, 1.0];
    const LEFT: [f32; 3] = [-1.0, 0.0, 0.0];
    const RIGHT: [f32; 3] = [1.0, 0.0, 0.0];
    const BEHIND: [f32; 3] = [0.0, 0.0, -1.0];
    const ABOVE: [f32; 3] = [0.0, 1.0, 0.0];

    #[test]
    fn the_reader_takes_a_hand_made_file_and_mirrors_the_one_ear_to_the_other() {
        let set = HrtfSet::parse(&hand_made(48000)).unwrap();
        assert_eq!((set.rate, set.len, set.responses()), (48000, 8, 14));
        // The level ring's azimuth 270 (to the left): loud and at once in the left ear, quiet
        // and late in the right, which is the left ear's response to azimuth 90
        let left_side = 1 + 4 + 3;
        let (l, ld) = set.response(left_side, 0);
        let (r, rd) = set.response(left_side, 1);
        assert!((l[0] - 1.0).abs() < 1e-6 && ld == 0.0, "{l:?} {ld}");
        assert!((r[0] - 0.25).abs() < 1e-6 && rd == 2.0, "{r:?} {rd}");
        // The sample is signed: a negative one reads back negative
        let mut bytes = hand_made(48000);
        let first = 8 + 4 + 3 + 2 + 1 + 5;
        bytes[first..first + 3].copy_from_slice(&(-4_194_304i32).to_le_bytes()[..3]);
        let set = HrtfSet::parse(&bytes).unwrap();
        assert!((set.response(0, 0).0[0] + 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_reader_refuses_what_is_not_a_data_set_or_is_cut_short() {
        let good = hand_made(48000);
        assert!(HrtfSet::parse(&good[..good.len() - 1]).unwrap_err().contains("ends"));
        let mut other = good.clone();
        other[..8].copy_from_slice(b"MinPHR02");
        assert!(HrtfSet::parse(&other).unwrap_err().contains("MinPHR03"));
        let mut long_delay = good.clone();
        let n = long_delay.len();
        long_delay[n - 1] = 255;
        assert!(HrtfSet::parse(&long_delay).unwrap_err().contains("delay"));
    }

    #[test]
    fn a_direction_picks_the_response_measured_nearest_it() {
        let set = HrtfSet::parse(&hand_made(48000)).unwrap();
        let at = |dir| set.direction_of(set.nearest(dir, 2.0));
        assert_eq!(at(AHEAD), (0.0, 0.0));
        assert_eq!(at(RIGHT), (90.0, 0.0));
        assert_eq!(at(BEHIND), (180.0, 0.0));
        assert_eq!(at(LEFT), (270.0, 0.0));
        assert_eq!(at(ABOVE).1, 90.0);
        assert_eq!(at([0.0, -1.0, 0.0]).1, -90.0);
        // Up and to the right, nearer the 45 degree ring
        assert_eq!(at([0.6, 0.8, 0.0]), (90.0, 45.0));
    }

    #[test]
    fn between_measured_directions_the_weights_share_out_by_closeness() {
        let set = HrtfSet::parse(&hand_made(48000)).unwrap();
        // 30 degrees right of ahead, level: a third of the way from azimuth 0 to 90
        let a = 30f32.to_radians();
        let around = set.around([a.sin(), 0.0, a.cos()], 2.0);
        let weight_of = |az: f32| around.iter().filter(|(i, _)| set.direction_of(*i) == (az, 0.0)).map(|(_, w)| w).sum::<f32>();
        assert!((weight_of(0.0) - 2.0 / 3.0).abs() < 1e-4, "{around:?}");
        assert!((weight_of(90.0) - 1.0 / 3.0).abs() < 1e-4, "{around:?}");
        assert!((around.iter().map(|(_, w)| w).sum::<f32>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_far_ear_hears_a_sound_later_and_the_near_ear_sooner() {
        let set = HrtfSet::parse(&hand_made(48000)).unwrap();
        let mut pair = Pair::new(set.len);
        set.pair_into(LEFT, 2.0, &mut pair);
        assert_eq!(pair.delay, [0, 2], "from the left: the right ear later");
        set.pair_into(RIGHT, 2.0, &mut pair);
        assert_eq!(pair.delay, [2, 0], "from the right: the left ear later");
        set.pair_into(AHEAD, 2.0, &mut pair);
        assert_eq!(pair.delay[0], pair.delay[1], "ahead: both alike");
    }

    /// Feed `input` through a voice from `dir`, and give each ear's output
    fn heard(set: HrtfSet, dir: [f32; 3], input: &[f32]) -> [Vec<f32>; 2] {
        let mut b = Binaural::new(Arc::new(set), dir, 2.0);
        let mut out = [Vec::new(), Vec::new()];
        for &x in input {
            let [l, r] = b.process(x);
            out[0].push(l);
            out[1].push(r);
        }
        out
    }

    fn onset(v: &[f32]) -> usize {
        v.iter().position(|x| x.abs() > 1e-4).unwrap_or(usize::MAX)
    }

    fn energy(v: &[f32]) -> f32 {
        v.iter().map(|x| x * x).sum()
    }

    #[test]
    fn a_click_from_the_left_is_louder_and_earlier_in_the_left_ear() {
        let set = HrtfSet::parse(&hand_made(48000)).unwrap();
        let mut click = vec![0.0; 64];
        click[4] = 1.0;
        let [l, r] = heard(set.clone(), LEFT, &click);
        assert!(energy(&l) > 4.0 * energy(&r), "left {} right {}", energy(&l), energy(&r));
        assert!(onset(&l) < onset(&r), "left at {} right at {}", onset(&l), onset(&r));
        assert_eq!(onset(&l), 4);
        assert_eq!(onset(&r), 6);
        // And from the right, the other way round
        let [l, r] = heard(set, RIGHT, &click);
        assert!(energy(&r) > 4.0 * energy(&l) && onset(&r) < onset(&l));
    }

    #[test]
    fn a_turn_fades_to_the_new_direction_without_a_jump() {
        let set = Arc::new(HrtfSet::parse(&hand_made(48000)).unwrap());
        let mut b = Binaural::new(set, LEFT, 2.0);
        let tone: Vec<f32> = (0..4000).map(|i| (i as f32 * 0.05).sin()).collect();
        let mut out = Vec::new();
        for (i, &x) in tone.iter().enumerate() {
            if i == 1000 {
                b.steer(RIGHT, 2.0);
                assert!(b.fading());
            }
            out.push(b.process(x));
        }
        assert!(!b.fading());
        // The left ear's largest step from one sample to the next is no larger through the turn
        // than the tone's own
        let step = |from: usize, to: usize| (from + 1..to).map(|i| (out[i][0] - out[i - 1][0]).abs()).fold(0.0, f32::max);
        assert!(step(990, 1000 + FADE + 10) <= step(100, 900) * 1.05, "{} against {}", step(990, 1000 + FADE + 10), step(100, 900));
        // Before, the left ear is the loud one; after, the right
        let late: Vec<[f32; 2]> = out[3000..].to_vec();
        assert!(late.iter().map(|s| s[1] * s[1]).sum::<f32>() > 4.0 * late.iter().map(|s| s[0] * s[0]).sum::<f32>());
        // Steering where it already is starts nothing
        let mut b = Binaural::new(Arc::new(HrtfSet::parse(&hand_made(48000)).unwrap()), LEFT, 2.0);
        b.steer([-1.0, 0.001, 0.0], 2.0);
        assert!(!b.fading());
    }

    #[test]
    fn brought_to_another_rate_a_response_keeps_its_gain_and_its_delay_in_time() {
        let set = HrtfSet::parse(&hand_made(48000)).unwrap();
        let low = set.resampled(44100);
        assert_eq!(low.rate, 44100);
        let left_side = 1 + 4 + 3;
        let sum = |s: &HrtfSet, ear| s.response(left_side, ear).0.iter().sum::<f32>();
        // A short impulse's sum over its samples is its gain at the lowest frequencies
        assert!((sum(&low, 0) - sum(&set, 0)).abs() < 0.05 * sum(&set, 0), "{} against {}", sum(&low, 0), sum(&set, 0));
        assert!((low.response(left_side, 1).1 - 2.0 * 44100.0 / 48000.0).abs() < 1e-4);
        assert_eq!(set.resampled(48000), set);
    }

    #[test]
    fn with_no_data_set_there_is_nothing_to_load_and_it_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let err = HrtfSet::load(dir.path(), 48000).unwrap_err();
        assert!(err.contains("no .mhr file"), "{err}");
        assert!(HrtfSet::load(&dir.path().join("missing"), 48000).is_err());
        // One that is not a data set is passed over, and said
        std::fs::write(dir.path().join("bad.mhr"), b"nothing").unwrap();
        assert!(HrtfSet::load(dir.path(), 48000).unwrap_err().contains("bad.mhr"));
        // A good one is taken, brought to the mixer's rate; one made for the rate is preferred
        std::fs::write(dir.path().join("a.mhr"), hand_made(48000)).unwrap();
        std::fs::write(dir.path().join("b.mhr"), hand_made(44100)).unwrap();
        let (path, set) = HrtfSet::load(dir.path(), 44100).unwrap();
        assert!(path.ends_with("b.mhr") && set.rate == 44100);
        let (path, set) = HrtfSet::load(dir.path(), 96000).unwrap();
        assert!(path.ends_with("a.mhr") && set.rate == 96000);
    }

    #[test]
    fn the_cost_of_a_voice_is_a_small_part_of_real_time() {
        // A set as large as a real one: 128-sample responses, delays to 50 samples
        let mut set = HrtfSet::parse(&hand_made(48000)).unwrap();
        set.len = MAX_LEN;
        set.ears = [vec![0.01; set.responses() * MAX_LEN], vec![0.01; set.responses() * MAX_LEN]];
        set.delays.iter_mut().for_each(|d| *d = [0.0, 50.0]);
        let set = Arc::new(set);
        let mut b = Binaural::new(set.clone(), LEFT, 2.0);
        let rate = 48000;
        let seconds = 2;
        let start = std::time::Instant::now();
        let mut sink = 0.0;
        for i in 0..rate * seconds {
            // A turn every game frame at 60 a second, so the voice is always fading
            if i % 800 == 0 {
                let a = i as f32 * 0.001;
                b.steer([a.sin(), 0.0, a.cos()], 2.0);
            }
            let [l, r] = b.process((i as f32 * 0.01).sin());
            sink += l + r;
        }
        let spent = start.elapsed().as_secs_f64();
        let share = spent / seconds as f64;
        println!("hrtf: one voice, {MAX_LEN}-sample responses at {rate} Hz: {:.0} ns a frame, {:.2}% of real time ({sink:.1})", spent * 1e9 / (rate * seconds) as f64, share * 100.0);
        // Twenty-four voices at once (both pools full) must stay well inside real time even in a
        // test build
        assert!(share * 24.0 < 0.5, "{:.2}% of real time a voice", share * 100.0);
    }
}
