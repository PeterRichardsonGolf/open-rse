//! MPEG audio layer II (ISO 11172-3).

use std::f64::consts::PI;
use std::sync::OnceLock;

use super::Sound;
use super::bits::Bits;
use super::window::WINDOW;

/// Samples in one frame, for each channel.
const SAMPLES: usize = 1152;

/// Bit rates of layer II in kbit/s; index 0 (free format) and 15 are not taken.
const BIT_RATES: [u32; 15] = [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384];
const SAMPLE_RATES: [u32; 3] = [44_100, 48_000, 32_000];

// Tables B.2a to B.2d: the quantiser steps each allocation value of a subband stands for.
const LOW: &[u32] = &[3, 7, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767, 65535];
const MIDDLE: &[u32] = &[3, 5, 7, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 65535];
const HIGH: &[u32] = &[3, 5, 7, 9, 15, 31, 65535];
const TOP: &[u32] = &[3, 5, 65535];
const NARROW: &[u32] = &[3, 5, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767];
const NARROW_HIGH: &[u32] = &[3, 5, 9, 15, 31, 63, 127];

/// The bits an allocation takes and its steps, for one subband.
type Subband = (u32, &'static [u32]);

/// Which table a frame uses, from its sample rate and its bit rate for each channel.
fn subbands(rate: u32, per_channel: u32) -> Vec<Subband> {
    let runs: &[(usize, u32, &[u32])] = if (rate == 48_000 && per_channel >= 56)
        || (56..=80).contains(&per_channel)
    {
        &[(3, 4, LOW), (8, 4, MIDDLE), (12, 3, HIGH), (4, 2, TOP)]
    } else if rate != 48_000 && per_channel >= 96 {
        &[(3, 4, LOW), (8, 4, MIDDLE), (12, 3, HIGH), (7, 2, TOP)]
    } else if rate != 32_000 && per_channel <= 48 {
        &[(2, 4, NARROW), (6, 3, NARROW_HIGH)]
    } else {
        &[(2, 4, NARROW), (10, 3, NARROW_HIGH)]
    };
    runs.iter().flat_map(|(n, bits, steps)| std::iter::repeat_n((*bits, *steps), *n)).collect()
}

#[derive(Clone, Copy)]
struct Header {
    rate: u32,
    bit_rate: u32,
    channels: usize,
    /// The first subband the two channels share their samples in.
    joint: usize,
    crc: bool,
    length: usize,
}

fn header(data: &[u8]) -> Option<Header> {
    let [a, b, c, d] = *data.first_chunk::<4>()?;
    // Sync, MPEG-1, layer II.
    if a != 0xFF || b & 0xFE != 0xFC {
        return None;
    }
    let bit_rate = *BIT_RATES.get((c >> 4) as usize).filter(|r| **r > 0)?;
    let rate = *SAMPLE_RATES.get((c >> 2 & 3) as usize)?;
    let mode = d >> 6;
    Some(Header {
        rate,
        bit_rate,
        channels: if mode == 3 { 1 } else { 2 },
        joint: if mode == 1 { ((d >> 4 & 3) as usize + 1) * 4 } else { 32 },
        crc: b & 1 == 0,
        length: (144_000 * bit_rate / rate + (c >> 1 & 1) as u32) as usize,
    })
}

/// The first whole frame at or after `from`, and where it starts.
fn frame(data: &[u8], from: usize) -> Option<(usize, Header)> {
    (from..data.len().saturating_sub(3))
        .filter_map(|at| header(&data[at..]).map(|h| (at, h)))
        .find(|(at, h)| at + h.length <= data.len())
}

/// The synthesis filterbank of one channel.
struct Filter {
    v: [f32; 1024],
    at: usize,
}

/// `matrix[i][k] = cos((16 + i)(2k + 1) pi / 64)`.
fn matrix() -> &'static [[f32; 32]; 64] {
    static MATRIX: OnceLock<[[f32; 32]; 64]> = OnceLock::new();
    MATRIX.get_or_init(|| {
        std::array::from_fn(|i| {
            std::array::from_fn(|k| (((16 + i) * (2 * k + 1)) as f64 * PI / 64.0).cos() as f32)
        })
    })
}

impl Filter {
    /// Turns one sample of each subband into 32 samples of sound, every `step` places of `out`.
    fn run(&mut self, subbands: &[f32; 32], out: &mut [f32], step: usize) {
        self.at = (self.at + 1024 - 64) % 1024;
        for (i, row) in matrix().iter().enumerate() {
            self.v[self.at + i] = row.iter().zip(subbands).map(|(n, s)| n * s).sum();
        }
        let mut sums = [0f32; 32];
        // Of each pair of the last blocks of 64, the first 32 of the newer and the last 32 of
        // the older.
        for i in 0..16 {
            let block = (self.at + i / 2 * 128 + (i % 2) * 96) % 1024;
            for j in 0..32 {
                sums[j] += self.v[(block + j) % 1024] * WINDOW[i * 32 + j] as f32;
            }
        }
        for (j, sum) in sums.iter().enumerate() {
            out[j * step] = sum / 65536.0;
        }
    }
}

pub struct Sounds {
    es: Vec<u8>,
    at: usize,
    rate: u32,
    channels: usize,
    /// When the first sample is heard, in seconds.
    pub(crate) offset: f64,
    decoded: u64,
    filters: [Filter; 2],
}

impl Sounds {
    /// The sound of `es`; one with no frames has a rate and channel count of 0.
    pub(crate) fn new(es: Vec<u8>) -> Sounds {
        let (rate, channels) = frame(&es, 0).map_or((0, 0), |(_, h)| (h.rate, h.channels));
        let filter = || Filter { v: [0.0; 1024], at: 0 };
        Sounds { es, at: 0, rate, channels, offset: 0.0, decoded: 0, filters: [filter(), filter()] }
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// The samples of one channel in the frames that begin before byte `at`.
    pub(crate) fn samples_before(&self, at: usize) -> u64 {
        let (mut next, mut samples) = (0, 0);
        while let Some((start, header)) = frame(&self.es, next).filter(|f| f.0 < at) {
            next = start + header.length;
            if header.rate == self.rate && header.channels == self.channels {
                samples += SAMPLES as u64;
            }
        }
        samples
    }

    pub fn channels(&self) -> u16 {
        self.channels as u16
    }

    /// When in the movie the first sample is heard, in seconds.
    pub fn offset(&self) -> f64 {
        self.offset
    }

    fn decode(&mut self, at: usize, header: Header, out: &mut [f32]) {
        let mut bits = Bits::new(&self.es[at..at + header.length], if header.crc { 6 } else { 4 });
        let table = subbands(header.rate, header.bit_rate / header.channels as u32);
        let limit = table.len();
        let joint = header.joint.min(limit);
        let channels = header.channels;
        // Steps of each subband of each channel; 0 where nothing is sent.
        let mut steps = [[0u32; 32]; 2];
        for (sb, (width, choices)) in table.iter().enumerate() {
            for ch in 0..if sb < joint { channels } else { 1 } {
                let value = bits.take(*width) as usize;
                steps[ch][sb] = value.checked_sub(1).and_then(|i| choices.get(i)).map_or(0, |s| *s);
            }
            if sb >= joint {
                steps[1][sb] = steps[0][sb];
            }
        }
        let mut selection = [[0u32; 32]; 2];
        for sb in 0..limit {
            for ch in 0..channels {
                if steps[ch][sb] != 0 {
                    selection[ch][sb] = bits.take(2);
                }
            }
        }
        // A scale factor for each third of the frame: 2 ^ (1 - index / 3).
        let mut scales = [[[0f32; 3]; 32]; 2];
        for sb in 0..limit {
            for ch in 0..channels {
                if steps[ch][sb] == 0 {
                    continue;
                }
                let mut next = || (2.0f64).powf(1.0 - bits.take(6) as f64 / 3.0) as f32;
                scales[ch][sb] = match selection[ch][sb] {
                    0 => [next(), next(), next()],
                    1 => {
                        let (a, b) = (next(), next());
                        [a, a, b]
                    }
                    2 => [next(); 3],
                    _ => {
                        let (a, b) = (next(), next());
                        [a, b, b]
                    }
                };
            }
        }
        for granule in 0..12 {
            let mut samples = [[[0f32; 32]; 3]; 2];
            for sb in 0..limit {
                let mut codes = [0u32; 3];
                for ch in 0..channels {
                    let n = steps[ch][sb];
                    if n == 0 {
                        continue;
                    }
                    if ch == 0 || sb < joint {
                        codes = read_samples(&mut bits, n);
                    }
                    for (s, code) in codes.iter().enumerate() {
                        let fraction = (2 * *code as i64 + 1 - n as i64) as f32 / n as f32;
                        samples[ch][s][sb] = fraction * scales[ch][sb][granule / 4];
                    }
                }
            }
            for ch in 0..channels {
                for s in 0..3 {
                    let first = (granule * 3 + s) * 32 * channels + ch;
                    self.filters[ch].run(&samples[ch][s], &mut out[first..], channels);
                }
            }
        }
    }
}

/// Three samples of a subband quantised in `steps` steps.
fn read_samples(bits: &mut Bits, steps: u32) -> [u32; 3] {
    // 3, 5 and 9 steps send the three in one code.
    let grouped = match steps {
        3 => Some(5),
        5 => Some(7),
        9 => Some(10),
        _ => None,
    };
    match grouped {
        Some(width) => {
            let mut code = bits.take(width);
            std::array::from_fn(|_| {
                let sample = code % steps;
                code /= steps;
                sample
            })
        }
        None => {
            let width = 32 - steps.leading_zeros();
            std::array::from_fn(|_| bits.take(width))
        }
    }
}

impl Iterator for Sounds {
    type Item = Sound;

    fn next(&mut self) -> Option<Sound> {
        loop {
            let (at, header) = frame(&self.es, self.at)?;
            self.at = at + header.length;
            // A frame of another rate or channel count is no part of this sound.
            if header.rate != self.rate || header.channels != self.channels {
                continue;
            }
            let mut samples = vec![0.0; SAMPLES * self.channels];
            self.decode(at, header, &mut samples);
            let time = self.offset + self.decoded as f64 / self.rate as f64;
            self.decoded += SAMPLES as u64;
            return Some(Sound { samples, time });
        }
    }
}
