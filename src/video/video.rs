//! MPEG-1 video (ISO 11172-2).

use std::sync::OnceLock;

use super::Picture;
use super::bits::{Bits, Vlc, start_code};
use super::tables::*;

struct Codes {
    increment: Vlc,
    kinds: [Vlc; 4],
    pattern: Vlc,
    motion: Vlc,
    dc: [Vlc; 2],
    coefficients: Vlc,
    /// `cosines[u][x]`: the weight of frequency u at place x in the inverse transform.
    cosines: [[f32; 8]; 8],
}

fn codes() -> &'static Codes {
    static CODES: OnceLock<Codes> = OnceLock::new();
    CODES.get_or_init(|| Codes {
        increment: Vlc::new(INCREMENT),
        kinds: [TYPE_I, TYPE_P, TYPE_B, TYPE_D].map(Vlc::new),
        pattern: Vlc::new(PATTERNS),
        motion: Vlc::new(MOTION),
        dc: [DC_LUMA, DC_CHROMA].map(Vlc::new),
        coefficients: Vlc::new(COEFFICIENTS),
        cosines: std::array::from_fn(|u| {
            std::array::from_fn(|x| {
                let scale = if u == 0 { std::f64::consts::FRAC_1_SQRT_2 / 2.0 } else { 0.5 };
                (scale * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0).cos()) as f32
            })
        }),
    })
}

/// A decoded frame, in whole macroblocks.
#[derive(Default, Clone)]
struct Frame {
    /// Luma, then the two chroma planes.
    planes: [Vec<u8>; 3],
}

#[derive(Clone, Copy, Default)]
struct Vector {
    /// As sent, for the next one's prediction.
    x: i32,
    y: i32,
    r_size: u32,
    full_pel: bool,
}

impl Vector {
    fn read(&mut self, bits: &mut Bits) -> Option<()> {
        for value in [&mut self.x, &mut self.y] {
            let size = codes().motion.read(bits)? as i32;
            let mut delta = size;
            if size != 0 {
                let negative = bits.flag();
                if self.r_size > 0 {
                    delta = ((size - 1) << self.r_size) + bits.take(self.r_size) as i32 + 1;
                }
                if negative {
                    delta = -delta;
                }
            }
            let range = 16 << self.r_size;
            *value += delta;
            if *value >= range {
                *value -= 2 * range;
            } else if *value < -range {
                *value += 2 * range;
            }
        }
        Some(())
    }

    fn reset(&mut self) {
        (self.x, self.y) = (0, 0);
    }

    /// In half pixels of luma.
    fn halves(&self) -> (i32, i32) {
        let scale = if self.full_pel { 2 } else { 1 };
        (self.x * scale, self.y * scale)
    }
}

/// Copies the `n` by `n` block that is `mv` half pixels from (`x`, `y`) in `plane`. Places
/// outside the plane repeat its edge.
fn fetch(out: &mut [u8], n: usize, plane: &[u8], width: usize, x: usize, y: usize, mv: (i32, i32)) {
    let height = plane.len() / width;
    let (left, top) = (x as isize + (mv.0 >> 1) as isize, y as isize + (mv.1 >> 1) as isize);
    let (hx, hy) = (mv.0 & 1 != 0, mv.1 & 1 != 0);
    let span = (n + hx as usize, n + hy as usize);
    let mut edged = [0u8; 17 * 17];
    let (from, stride) = if left >= 0
        && top >= 0
        && left as usize + span.0 <= width
        && top as usize + span.1 <= height
    {
        (&plane[top as usize * width + left as usize..], width)
    } else {
        for row in 0..span.1 {
            let r = (top + row as isize).clamp(0, height as isize - 1) as usize;
            for col in 0..span.0 {
                let c = (left + col as isize).clamp(0, width as isize - 1) as usize;
                edged[row * 17 + col] = plane[r * width + c];
            }
        }
        (&edged[..], 17)
    };
    for row in 0..n {
        let out = &mut out[row * n..][..n];
        let a = &from[row * stride..][..span.0];
        match (hx, hy) {
            (false, false) => out.copy_from_slice(a),
            (true, false) => {
                for (i, o) in out.iter_mut().enumerate() {
                    *o = ((a[i] as u16 + a[i + 1] as u16 + 1) >> 1) as u8;
                }
            }
            (false, true) => {
                let b = &from[(row + 1) * stride..][..n];
                for (i, o) in out.iter_mut().enumerate() {
                    *o = ((a[i] as u16 + b[i] as u16 + 1) >> 1) as u8;
                }
            }
            (true, true) => {
                let b = &from[(row + 1) * stride..][..n + 1];
                for (i, o) in out.iter_mut().enumerate() {
                    let sum = a[i] as u16 + a[i + 1] as u16 + b[i] as u16 + b[i + 1] as u16;
                    *o = ((sum + 2) >> 2) as u8;
                }
            }
        }
    }
}

/// The prediction of one macroblock: 256 luma samples and 64 of each chroma.
struct Prediction {
    y: [u8; 256],
    c: [[u8; 64]; 2],
}

impl Prediction {
    fn new() -> Prediction {
        Prediction { y: [0; 256], c: [[0; 64]; 2] }
    }

    fn take(&mut self, from: &Frame, mbw: usize, col: usize, row: usize, mv: (i32, i32)) {
        fetch(&mut self.y, 16, &from.planes[0], mbw * 16, col * 16, row * 16, mv);
        // The chroma vector is half the luma one, towards zero.
        let half = (mv.0 / 2, mv.1 / 2);
        for (i, c) in self.c.iter_mut().enumerate() {
            fetch(c, 8, &from.planes[i + 1], mbw * 8, col * 8, row * 8, half);
        }
    }

    fn average(&mut self, other: &Prediction) {
        let halves = self.y.iter_mut().chain(self.c.iter_mut().flatten());
        for (a, b) in halves.zip(other.y.iter().chain(other.c.iter().flatten())) {
            *a = ((*a as u16 + *b as u16 + 1) >> 1) as u8;
        }
    }
}

/// The inverse discrete cosine transform of `block`, to the nearest integer.
fn transform(block: &[i16; 64]) -> [i16; 64] {
    let cosines = &codes().cosines;
    if block[1..].iter().all(|v| *v == 0) {
        return [(block[0] + 4) >> 3; 64];
    }
    let mut rows = [[0f32; 8]; 8];
    let mut used = [false; 8];
    for v in 0..8 {
        for u in 0..8 {
            let f = block[v * 8 + u];
            if f != 0 {
                used[v] = true;
                for x in 0..8 {
                    rows[v][x] += f as f32 * cosines[u][x];
                }
            }
        }
    }
    let mut sums = [[0f32; 8]; 8];
    for v in (0..8).filter(|v| used[*v]) {
        for y in 0..8 {
            for x in 0..8 {
                sums[y][x] += cosines[v][y] * rows[v][x];
            }
        }
    }
    // Shifted up before the cast, which rounds towards zero.
    std::array::from_fn(|i| ((sums[i / 8][i % 8] + 4096.5) as i32 - 4096) as i16)
}

/// Writes an 8 by 8 block at (`x`, `y`): the prediction (with its row length), or nothing, plus
/// the residual.
fn put(
    plane: &mut [u8],
    width: usize,
    x: usize,
    y: usize,
    prediction: Option<(&[u8], usize)>,
    residual: Option<&[i16; 64]>,
) {
    for row in 0..8 {
        let out = &mut plane[(y + row) * width + x..][..8];
        match prediction {
            Some((p, stride)) => out.copy_from_slice(&p[row * stride..][..8]),
            None => out.fill(0),
        }
        if let Some(r) = residual {
            for (o, r) in out.iter_mut().zip(&r[row * 8..row * 8 + 8]) {
                *o = (*o as i16 + r).clamp(0, 255) as u8;
            }
        }
    }
}

/// What a slice carries from macroblock to macroblock.
struct Slice {
    scale: i32,
    /// The last intra block's first coefficient, for Y, Cb and Cr.
    dc: [i32; 3],
    forward: Vector,
    backward: Vector,
    /// The directions of the last macroblock, which a skipped one of a B picture repeats.
    directions: u16,
}

/// The most macroblocks of a picture that is decoded: those of 1920 by 1088.
const MAX_MACROBLOCKS: usize = 120 * 68;

pub struct Pictures {
    es: Vec<u8>,
    at: usize,
    width: usize,
    height: usize,
    rate: f64,
    /// When the first picture is shown, in seconds.
    pub(crate) offset: f64,
    shown: u64,
    mbw: usize,
    mbh: usize,
    intra_matrix: [u8; 64],
    other_matrix: [u8; 64],
    /// The last two I or P pictures, the older first.
    references: [Frame; 2],
    current: Frame,
    /// How many references there are.
    count: u8,
    /// Whether the newer reference is still to be shown.
    held: bool,
    closed_group: bool,
    /// The group was cut from the one before: its pictures that lean on that one are not shown.
    broken_link: bool,
    references_in_group: u32,
    /// The type of the picture being decoded: 1 I, 2 P, 3 B, 4 D.
    kind: u32,
}

impl Pictures {
    /// None when `es` has no sequence header.
    pub(crate) fn new(es: Vec<u8>) -> Option<Pictures> {
        let mut pictures = Pictures {
            es,
            at: 0,
            width: 0,
            height: 0,
            rate: 0.0,
            offset: 0.0,
            shown: 0,
            mbw: 0,
            mbh: 0,
            intra_matrix: INTRA_MATRIX,
            other_matrix: [16; 64],
            references: Default::default(),
            current: Frame::default(),
            count: 0,
            held: false,
            closed_group: false,
            broken_link: false,
            references_in_group: 0,
            kind: 0,
        };
        while pictures.width == 0 {
            let (start, code) = start_code(&pictures.es, pictures.at)?;
            pictures.at = start + 4;
            if code == 0xB3 {
                pictures.sequence_header();
            }
        }
        Some(pictures)
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    pub fn frame_rate(&self) -> f64 {
        self.rate
    }

    /// The place, in the order pictures are shown, of the first one whose start is at or after
    /// byte `from`: those of the groups before its group, and its place in that.
    pub(crate) fn place_after(&self, from: usize) -> u32 {
        let (mut at, mut before_group, mut sent) = (0, 0, 0);
        while let Some((start, code)) = start_code(&self.es, at) {
            at = start + 4;
            match code {
                0xB8 => before_group = sent,
                0x00 if start >= from => return before_group + Bits::new(&self.es, at).peek(10),
                0x00 => sent += 1,
                _ => {}
            }
        }
        0
    }

    fn sequence_header(&mut self) {
        let mut bits = Bits::new(&self.es, self.at);
        let (width, height) = (bits.take(12) as usize, bits.take(12) as usize);
        bits.skip(4);
        let rate = bits.take(4) as usize;
        bits.skip(18 + 1 + 10 + 1);
        let too_large = width.div_ceil(16) * height.div_ceil(16) > MAX_MACROBLOCKS;
        if width == 0 || height == 0 || too_large || rate == 0 || rate >= RATES.len() || bits.ended() {
            return;
        }
        let mut matrices = [INTRA_MATRIX, [16; 64]];
        for matrix in &mut matrices {
            if bits.flag() {
                for place in ZIGZAG {
                    matrix[place] = bits.take(8) as u8;
                }
            }
        }
        [self.intra_matrix, self.other_matrix] = matrices;
        // The size and rate of a movie are those of its first header.
        if self.width != 0 {
            return;
        }
        (self.width, self.height, self.rate) = (width, height, RATES[rate]);
        (self.mbw, self.mbh) = (width.div_ceil(16), height.div_ceil(16));
        let luma = self.mbw * self.mbh * 256;
        let blank = Frame { planes: [vec![0; luma], vec![128; luma / 4], vec![128; luma / 4]] };
        self.references = [blank.clone(), blank.clone()];
        self.current = blank;
    }

    /// Decodes the picture whose header starts at `self.at`, into `self.current`. False when it
    /// cannot be shown: a broken header, or a reference it needs is missing.
    fn decode(&mut self) -> bool {
        let mut bits = Bits::new(&self.es, self.at);
        bits.skip(10);
        self.kind = bits.take(3);
        bits.skip(16);
        let mut vectors = [Vector::default(); 2];
        for (i, vector) in vectors.iter_mut().enumerate() {
            if self.kind == 3 || (self.kind == 2 && i == 0) {
                vector.full_pel = bits.flag();
                let code = bits.take(3);
                if code == 0 {
                    return false;
                }
                vector.r_size = code - 1;
            }
        }
        let needed = match self.kind {
            1 | 4 => 0,
            2 => 1,
            // Between pictures at the start of a closed group use the later reference only.
            3 if self.closed_group => 1,
            3 => 2,
            _ => return false,
        };
        if self.count < needed || (self.kind == 3 && self.broken_link && self.references_in_group < 2) {
            return false;
        }
        let es = std::mem::take(&mut self.es);
        let mut covered = 0;
        while let Some((start, code)) = start_code(&es, self.at) {
            match code {
                0x01..=0xAF => {
                    self.at = start + 4;
                    let mut bits = Bits::new(&es, self.at);
                    covered += self.slice(&mut bits, code as usize, vectors).unwrap_or(0);
                    self.at = bits.byte().clamp(self.at, es.len());
                }
                // Extension and user data.
                0xB2 | 0xB5 => self.at = start + 4,
                _ => break,
            }
        }
        self.es = es;
        // Every macroblock has to be there: a picture with a hole is neither shown nor followed.
        covered >= self.mbw * self.mbh
    }

    /// One slice; how many macroblocks it covers, or None when it breaks off.
    fn slice(&mut self, bits: &mut Bits, position: usize, vectors: [Vector; 2]) -> Option<usize> {
        if position > self.mbh {
            return None;
        }
        let mut slice = Slice {
            scale: bits.take(5) as i32,
            dc: [1024; 3],
            forward: vectors[0],
            backward: vectors[1],
            directions: FORWARD,
        };
        while bits.flag() {
            bits.skip(8);
        }
        let total = self.mbw * self.mbh;
        let mut next = (position - 1) * self.mbw;
        let mut first = true;
        let mut start = next;
        // A slice ends where 23 zero bits begin the next start code.
        while bits.peek(23) != 0 {
            let mut increment = 0;
            loop {
                match codes().increment.read(bits)? {
                    STUFFING => {}
                    ESCAPE => increment += 33,
                    n => {
                        increment += n as usize;
                        break;
                    }
                }
                if bits.ended() {
                    return None;
                }
            }
            let address = next + increment - 1;
            if address >= total {
                return None;
            }
            if !first && address > next {
                slice.dc = [1024; 3];
                if self.kind == 2 {
                    slice.forward.reset();
                }
                for skipped in next..address {
                    let directions = if self.kind == 2 { FORWARD } else { slice.directions };
                    let prediction = self.predict(&slice, directions, skipped);
                    self.store(skipped, Some(&prediction), &[None; 6]);
                }
            }
            if first {
                start = address;
            }
            first = false;
            next = address + 1;
            self.macroblock(bits, &mut slice, address)?;
        }
        (!first && !bits.overrun()).then(|| next - start)
    }

    fn macroblock(&mut self, bits: &mut Bits, slice: &mut Slice, address: usize) -> Option<()> {
        let kind = codes().kinds[self.kind as usize - 1].read(bits)?;
        if kind & QUANT != 0 {
            slice.scale = bits.take(5) as i32;
        }
        if kind & FORWARD != 0 {
            slice.forward.read(bits)?;
        }
        if kind & BACKWARD != 0 {
            slice.backward.read(bits)?;
        }
        let intra = kind & INTRA != 0;
        let pattern = if intra {
            63
        } else if kind & PATTERN != 0 {
            codes().pattern.read(bits)?
        } else {
            0
        };
        let mut residuals = [None; 6];
        for (i, residual) in residuals.iter_mut().enumerate() {
            if pattern & (32 >> i) != 0 {
                *residual = Some(transform(&self.block(bits, slice, i, intra)?));
            }
        }
        if self.kind == 4 {
            bits.skip(1); // end of macroblock
        }
        if intra {
            slice.forward.reset();
            slice.backward.reset();
            self.store(address, None, &residuals);
        } else {
            slice.dc = [1024; 3];
            let mut directions = kind & (FORWARD | BACKWARD);
            if self.kind == 2 && directions == 0 {
                slice.forward.reset();
                directions = FORWARD;
            }
            slice.directions = directions;
            let prediction = self.predict(slice, directions, address);
            self.store(address, Some(&prediction), &residuals);
        }
        Some(())
    }

    /// One block's coefficients, dequantised.
    fn block(&self, bits: &mut Bits, slice: &mut Slice, index: usize, intra: bool) -> Option<[i16; 64]> {
        let codes = codes();
        let mut block = [0i16; 64];
        let matrix = if intra { &self.intra_matrix } else { &self.other_matrix };
        let mut at = 0;
        if intra {
            let component = index.saturating_sub(3);
            let size = codes.dc[(index >= 4) as usize].read(bits)? as u32;
            let mut difference = 0;
            if size > 0 {
                difference = bits.take(size) as i32;
                if difference < 1 << (size - 1) {
                    difference -= (1 << size) - 1;
                }
            }
            slice.dc[component] = (slice.dc[component] + difference * 8).clamp(-2048, 2047);
            block[0] = slice.dc[component] as i16;
            at = 1;
            if self.kind == 4 {
                return Some(block);
            }
        }
        loop {
            // The first coefficient of a block that is not intra has a shorter code for 0, 1.
            let (run, level) = if at == 0 && bits.peek(1) == 1 {
                bits.skip(1);
                (0, if bits.flag() { -1 } else { 1 })
            } else {
                match codes.coefficients.read(bits)? {
                    END => break,
                    ESCAPED => {
                        let run = bits.take(6) as usize;
                        let level = match bits.take(8) as i32 {
                            0 => bits.take(8) as i32,
                            128 => bits.take(8) as i32 - 256,
                            n => (n as u8 as i8) as i32,
                        };
                        (run, level)
                    }
                    word => {
                        let level = (word & 0xFF) as i32;
                        ((word >> 8) as usize, if bits.flag() { -level } else { level })
                    }
                }
            };
            at += run;
            if at > 63 {
                return None;
            }
            let place = ZIGZAG[at];
            at += 1;
            let doubled = 2 * level + if intra { 0 } else { level.signum() };
            let mut value = doubled * slice.scale * matrix[place] as i32 / 16;
            // Even values step one towards zero.
            if value & 1 == 0 {
                value -= value.signum();
            }
            block[place] = value.clamp(-2048, 2047) as i16;
        }
        Some(block)
    }

    fn predict(&self, slice: &Slice, directions: u16, address: usize) -> Prediction {
        let (col, row) = (address % self.mbw, address / self.mbw);
        // A P picture follows the newer reference; a B picture lies between the two.
        let forward = &self.references[if self.kind == 3 { 0 } else { 1 }];
        let mut prediction = Prediction::new();
        if directions & FORWARD != 0 {
            prediction.take(forward, self.mbw, col, row, slice.forward.halves());
        }
        if directions & BACKWARD != 0 {
            let mut later = Prediction::new();
            later.take(&self.references[1], self.mbw, col, row, slice.backward.halves());
            if directions & FORWARD != 0 {
                prediction.average(&later);
            } else {
                prediction = later;
            }
        }
        prediction
    }

    fn store(&mut self, address: usize, prediction: Option<&Prediction>, residuals: &[Option<[i16; 64]>; 6]) {
        let (col, row, width) = (address % self.mbw, address / self.mbw, self.mbw * 16);
        for (i, residual) in residuals[..4].iter().enumerate() {
            let (dx, dy) = (i % 2 * 8, i / 2 * 8);
            put(
                &mut self.current.planes[0],
                width,
                col * 16 + dx,
                row * 16 + dy,
                prediction.map(|p| (&p.y[dy * 16 + dx..], 16)),
                residual.as_ref(),
            );
        }
        for i in 0..2 {
            put(
                &mut self.current.planes[i + 1],
                width / 2,
                col * 8,
                row * 8,
                prediction.map(|p| (&p.c[i][..], 8)),
                residuals[4 + i].as_ref(),
            );
        }
    }

    /// Cuts a frame to the picture's size and gives it the next time.
    fn picture(&mut self, which: Option<usize>) -> Picture {
        let frame = match which {
            Some(i) => &self.references[i],
            None => &self.current,
        };
        let crop = |plane: &[u8], stride: usize, width: usize, height: usize| {
            let mut out = Vec::with_capacity(width * height);
            for row in plane.chunks_exact(stride).take(height) {
                out.extend_from_slice(&row[..width]);
            }
            out
        };
        let (stride, w, h) = (self.mbw * 16, self.width, self.height);
        let picture = Picture {
            y: crop(&frame.planes[0], stride, w, h),
            cb: crop(&frame.planes[1], stride / 2, w.div_ceil(2), h.div_ceil(2)),
            cr: crop(&frame.planes[2], stride / 2, w.div_ceil(2), h.div_ceil(2)),
            time: self.offset + self.shown as f64 / self.rate,
        };
        self.shown += 1;
        picture
    }
}

impl Iterator for Pictures {
    type Item = Picture;

    fn next(&mut self) -> Option<Picture> {
        while let Some((start, code)) = start_code(&self.es, self.at) {
            self.at = start + 4;
            match code {
                0xB3 => self.sequence_header(),
                0xB8 => {
                    let mut bits = Bits::new(&self.es, self.at);
                    bits.skip(25);
                    self.closed_group = bits.flag();
                    self.broken_link = bits.flag() && !self.closed_group;
                    self.references_in_group = 0;
                }
                0x00 => {
                    if !self.decode() {
                        // One that is left out keeps its time.
                        self.shown += (self.shown > 0) as u64;
                        continue;
                    }
                    if self.kind == 3 {
                        return Some(self.picture(None));
                    }
                    // A new reference: the one before it is now due.
                    let due = self.held;
                    self.references.swap(0, 1);
                    std::mem::swap(&mut self.references[1], &mut self.current);
                    self.count = (self.count + 1).min(2);
                    self.held = true;
                    self.references_in_group += 1;
                    if due {
                        return Some(self.picture(Some(0)));
                    }
                }
                _ => {}
            }
        }
        std::mem::take(&mut self.held).then(|| self.picture(Some(1)))
    }
}
