//! Bringing a sound to another sample rate with a band-limited interpolation (a windowed sinc),
//! done once for a whole buffer. A straight line between samples (what a plain converter does)
//! dulls the top of a 22050 Hz sound by several decibels; this keeps it.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

/// How many frames `frames` at `from` Hz become at `to` Hz
pub fn frames_at(frames: usize, from: u32, to: u32) -> usize {
    ((frames as u64 * to as u64).div_ceil(from as u64)) as usize
}

/// How many samples of the slower rate the interpolation reaches either side of a point
/// (engine: the resampler's width, long enough to keep 9 kHz of a 22050 Hz sound flat)
const HALF: f64 = 24.0;
/// Where the interpolation's band ends, as a part of the slower rate's top (engine: just under
/// it, so what lies above the old top is kept well down)
const BAND: f64 = 0.95;
/// How many phases of an input sample the weights are worked out for, at most (engine: a table of
/// at most a few hundred kilobytes, made once per buffer). Rates whose phases are more are taken on
/// this many steps, the weights between two steps drawn on a line between them.
const MAX_PHASES: u64 = 4096;

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The interpolation's weight `x` samples (of the input) from a point: a sinc whose band ends at
/// `cutoff` of the input's top, under a Blackman window `half` input samples wide each side
fn weight(x: f64, cutoff: f64, half: f64) -> f64 {
    if x.abs() >= half {
        return 0.0;
    }
    let pi = std::f64::consts::PI;
    let sinc = if x.abs() < 1e-12 { 1.0 } else { (pi * cutoff * x).sin() / (pi * cutoff * x) };
    let w = 0.42 + 0.5 * (pi * x / half).cos() + 0.08 * (2.0 * pi * x / half).cos();
    sinc * w
}

/// The weights for a point `frac` (0..=1) of an input sample past input sample `0`, for the input
/// samples `1 - taps / 2 ..= taps / 2`, summing to 1 so a steady level stays as it is
fn weights(frac: f64, taps: usize, cutoff: f64, half: f64) -> Vec<f32> {
    let first = 1 - (taps / 2) as i64;
    let w: Vec<f64> = (0..taps).map(|k| weight(frac - (first + k as i64) as f64, cutoff, half)).collect();
    let sum: f64 = w.iter().sum();
    w.into_iter().map(|v| (v / sum) as f32).collect()
}

/// The band's end and the window's width for a change from `from` to `to` Hz: coming down, the band
/// ends at the new rate's top and the window widens to match
fn shape(from: u32, to: u32) -> (f64, f64) {
    let ratio = (to as f64 / from as f64).min(1.0);
    (BAND * ratio, HALF / ratio)
}

/// The table of weights for `rows` points, kept by what it is made from: a pair of rates is asked for again and
/// again (every radio line at its speaker's pitch), so theirs is made once
fn table(rows: u64, steps: u64, taps: usize, cutoff: f64, half: f64, keep: bool) -> Arc<Vec<f32>> {
    type Key = (u64, u64, u64, u64);
    static MADE: LazyLock<Mutex<HashMap<Key, Arc<Vec<f32>>>>> = LazyLock::new(Default::default);
    let key = (rows, steps, cutoff.to_bits(), half.to_bits());
    if let Some(t) = MADE.lock().ok().and_then(|m| m.get(&key).cloned()) {
        return t;
    }
    let made: Arc<Vec<f32>> = Arc::new((0..rows).flat_map(|p| weights(p as f64 / steps as f64, taps, cutoff, half)).collect());
    match MADE.lock() {
        Ok(mut m) if keep => m.entry(key).or_insert(made).clone(),
        _ => made,
    }
}

/// Output frame `n` (of `out_frames`) taken at input frame `n * num / den` of `samples`. Input
/// outside the sound is silence, or with `wrap` the sound again (a loop). The weights come from one
/// table built before the first frame: no allocation and no trigonometry per frame.
#[allow(clippy::too_many_arguments)]
fn convert(samples: &[f32], channels: usize, out_frames: usize, num: u64, den: u64, cutoff: f64, half: f64, wrap: bool) -> Vec<f32> {
    let frames = samples.len() / channels;
    let taps = 2 * half.ceil() as usize;
    let first = 1 - (taps / 2) as i64;
    let g = gcd(num, den);
    let phases = den / g;
    // Exact phases when there are few enough, else MAX_PHASES steps and a line between two
    let exact = phases <= MAX_PHASES;
    let rows = if exact { phases } else { MAX_PHASES + 1 };
    // A loop's ratio is its own length's, so its table is not worth keeping
    let table = table(rows, if exact { phases } else { MAX_PHASES }, taps, cutoff, half, !wrap);
    let mut drawn = vec![0.0f32; taps];
    let mut out = Vec::with_capacity(out_frames * channels);
    for n in 0..out_frames as u64 {
        let at = n as u128 * num as u128;
        let whole = (at / den as u128) as i64;
        let rest = (at % den as u128) as u64;
        let w: &[f32] = if exact {
            let row = (rest / g) as usize;
            &table[row * taps..(row + 1) * taps]
        } else {
            let pos = rest as f64 / den as f64 * MAX_PHASES as f64;
            let row = (pos as usize).min(MAX_PHASES as usize - 1);
            let t = (pos - row as f64) as f32;
            let (a, b) = (&table[row * taps..(row + 1) * taps], &table[(row + 1) * taps..(row + 2) * taps]);
            for (d, (x, y)) in drawn.iter_mut().zip(a.iter().zip(b)) {
                *d = x + (y - x) * t;
            }
            &drawn
        };
        let start = whole + first;
        for c in 0..channels {
            let mut v = 0.0f32;
            for (k, &wk) in w.iter().enumerate() {
                let i = start + k as i64;
                let i = if wrap {
                    i.rem_euclid(frames as i64) as usize
                } else if i >= 0 && (i as usize) < frames {
                    i as usize
                } else {
                    continue;
                };
                v += samples[i * channels + c] * wk;
            }
            out.push(v);
        }
    }
    out
}

/// `samples` (`channels` interleaved) at `from` Hz, brought to `to` Hz by a windowed-sinc
/// interpolation. Before its start and after its end the sound is silence. The same rate gives
/// the same samples.
pub fn resample(samples: &[f32], channels: usize, from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() || channels == 0 || from == 0 || to == 0 {
        return samples.to_vec();
    }
    let frames = samples.len() / channels;
    let (cutoff, half) = shape(from, to);
    convert(samples, channels, frames_at(frames, from, to), from as u64, to as u64, cutoff, half, false)
}

/// `samples` (`channels` interleaved, at `from` Hz) as a loop at `to` Hz: its end runs on into its
/// start, so a seamless loop stays seamless at the new rate. It is a whole number of frames, the
/// nearest to its time at the new rate: a length that falls between two frames is stretched to
/// the nearer, by less than a frame over the whole loop.
pub fn resample_loop(samples: &[f32], channels: usize, from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() || channels == 0 || from == 0 || to == 0 {
        return samples.to_vec();
    }
    let frames = samples.len() / channels;
    let out_frames = ((frames as f64 * to as f64 / from as f64).round() as usize).max(1);
    let (cutoff, half) = shape(from, to);
    convert(samples, channels, out_frames, frames as u64, out_frames as u64, cutoff, half, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A speaker's pitch is an odd rate: its table of sines is made for the first line and kept
    #[test]
    fn the_table_of_weights_is_made_once_for_a_pair_of_rates() {
        let (cutoff, half) = shape(22711, 48000);
        let a = table(MAX_PHASES + 1, MAX_PHASES, 2 * half.ceil() as usize, cutoff, half, true);
        let b = table(MAX_PHASES + 1, MAX_PHASES, 2 * half.ceil() as usize, cutoff, half, true);
        assert!(Arc::ptr_eq(&a, &b));
    }

    fn sine(hz: f32, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames).map(|n| (std::f32::consts::TAU * hz * n as f32 / rate as f32).sin()).collect()
    }

    /// The level in decibels of the `hz` part of `v` at `rate` (a projection on its sine and cosine)
    fn level_db(v: &[f32], hz: f32, rate: u32) -> f32 {
        let (mut a, mut b) = (0.0f64, 0.0f64);
        for (n, &x) in v.iter().enumerate() {
            let w = std::f64::consts::TAU * hz as f64 * n as f64 / rate as f64;
            a += x as f64 * w.cos();
            b += x as f64 * w.sin();
        }
        let amp = 2.0 * (a * a + b * b).sqrt() / v.len() as f64;
        20.0 * amp.log10() as f32
    }

    #[test]
    fn a_9_khz_sine_taken_from_22050_to_48000_keeps_its_level_within_a_decibel() {
        let out = resample(&sine(9000.0, 22050, 22050), 1, 22050, 48000);
        assert_eq!(out.len(), 48000);
        // Clear of the ends, where the sound starts from silence and goes back to it
        let middle = &out[4800..43200];
        let db = level_db(middle, 9000.0, 48000);
        assert!(db.abs() < 1.0, "{db:.2} dB");
        // And next to nothing else: the images above the old top are kept down
        let rest: f32 = {
            let (a, b) = middle.iter().enumerate().fold((0.0f64, 0.0f64), |(a, b), (n, &x)| {
                let w = std::f64::consts::TAU * 9000.0 * n as f64 / 48000.0;
                (a + x as f64 * w.cos(), b + x as f64 * w.sin())
            });
            let (a, b) = (2.0 * a / middle.len() as f64, 2.0 * b / middle.len() as f64);
            let e: f64 = middle.iter().enumerate().map(|(n, &x)| {
                let w = std::f64::consts::TAU * 9000.0 * n as f64 / 48000.0;
                let r = x as f64 - (a * w.cos() + b * w.sin());
                r * r
            }).sum::<f64>() / middle.len() as f64;
            (10.0 * (2.0 * e).log10()) as f32
        };
        assert!(rest < -40.0, "what is left over: {rest:.1} dB");
    }

    #[test]
    fn a_steady_level_and_silence_come_out_as_they_went_in() {
        let out = resample(&[0.5f32; 22050], 1, 22050, 48000);
        assert!(out[4800..43200].iter().all(|v| (v - 0.5).abs() < 1e-4), "{:?}", &out[4800..4808]);
        let out = resample(&[0.0f32; 22050], 1, 22050, 48000);
        assert!(out.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn the_length_is_the_same_time_at_the_new_rate_and_the_channels_stay_apart() {
        assert_eq!(frames_at(22050, 22050, 48000), 48000);
        assert_eq!(frames_at(11025, 22050, 44100), 22050);
        assert_eq!(frames_at(3, 22050, 48000), 7);
        // Two channels: a steady left and a silent right
        let two: Vec<f32> = (0..2 * 22050).map(|i| if i % 2 == 0 { 0.25 } else { 0.0 }).collect();
        let out = resample(&two, 2, 22050, 48000);
        assert_eq!(out.len(), 2 * 48000);
        assert!(out[9600..86400].chunks(2).all(|f| (f[0] - 0.25).abs() < 1e-4 && f[1] == 0.0));
        // The same rate: the same samples
        assert_eq!(resample(&two, 2, 22050, 22050), two);
    }

    #[test]
    fn brought_down_a_sound_keeps_what_the_new_rate_can_hold() {
        let out = resample(&sine(5000.0, 48000, 48000), 1, 48000, 22050);
        assert_eq!(out.len(), 22050);
        let db = level_db(&out[2205..19845], 5000.0, 22050);
        assert!(db.abs() < 1.0, "{db:.2} dB");
        // What the new rate cannot hold is taken out, not folded down
        let out = resample(&sine(15000.0, 48000, 48000), 1, 48000, 22050);
        let peak = out[2205..19845].iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(peak < 0.05, "{peak}");
    }

    #[test]
    fn bringing_a_second_of_sound_to_the_bus_rate_is_a_small_part_of_a_second() {
        let one = sine(1000.0, 22050, 22050);
        // The fastest of a few goes: another program's load slows some of them, not the code
        let (mut each, mut sink) = (f64::INFINITY, 0.0);
        for _ in 0..20 {
            let start = std::time::Instant::now();
            sink += resample(&one, 1, 22050, 48000)[100];
            each = each.min(start.elapsed().as_secs_f64());
        }
        println!("resample: a second of 22050 Hz mono to 48000 Hz: {:.2} ms, once at load ({sink:.1})", each * 1e3);
        // Done once when a sound is first loaded: it must not hold up a frame for long, even in a
        // test build
        assert!(each < 0.05, "{:.1} ms", each * 1e3);
    }

    #[test]
    fn a_loop_runs_its_end_into_its_start_with_no_seam() {
        // 1000 Hz for a second at 22050: whole cycles, so it loops seamlessly
        let once = sine(1000.0, 22050, 22050);
        let looped = resample_loop(&once, 1, 22050, 48000);
        assert_eq!(looped.len(), 48000, "a whole number of frames for the same time");
        // Played twice over, the join is the same sine as anywhere else
        let twice: Vec<f32> = looped.iter().chain(&looped).copied().collect();
        let worst = (47_900..48_100).map(|n| (twice[n] - (std::f32::consts::TAU * 1000.0 * n as f32 / 48000.0).sin()).abs()).fold(0.0f32, f32::max);
        assert!(worst < 2e-3, "at the seam it is off by {worst}");
        // A loop whose length does not make a whole number of frames is stretched by less than a
        // frame, so it still joins
        let odd = sine(441.0, 22050, 22000);
        let looped = resample_loop(&odd, 1, 22050, 48000);
        assert_eq!(looped.len(), (22000.0f64 * 48000.0 / 22050.0).round() as usize);
    }

    #[test]
    fn any_two_rates_are_brought_across_in_bounded_time_and_keep_the_level() {
        let one = sine(9000.0, 22050, 22050);
        // The fastest of a few goes: another program's load slows some of them, not the code
        let (mut spent, mut out) = (f64::INFINITY, Vec::new());
        for _ in 0..20 {
            let start = std::time::Instant::now();
            out = resample(&one, 1, 22050, 48001);
            spent = spent.min(start.elapsed().as_secs_f64());
        }
        assert_eq!(out.len(), 48001);
        let db = level_db(&out[4800..43200], 9000.0, 48001);
        assert!(db.abs() < 1.0, "{db:.2} dB");
        assert!(spent < 0.05, "{:.1} ms", spent * 1e3);
    }
}
