//! Minimal PNG writer: 8-bit RGB, Sub-filtered rows, deflate with fixed Huffman codes and a
//! simple LZ77 match finder, no dependencies.

use std::path::Path;

pub fn write_png(path: &Path, width: u32, height: u32, rgb: &[u8]) -> std::io::Result<()> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }

    // Each scanline is prefixed with its filter byte: 1, Sub (each byte less the one a pixel before)
    let stride = width as usize * 3;
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for row in rgb.chunks_exact(stride) {
        raw.push(1);
        for (i, &b) in row.iter().enumerate() {
            raw.push(b.wrapping_sub(if i >= 3 { row[i - 3] } else { 0 }));
        }
    }

    let mut z = vec![0x78, 0x01];
    z.extend_from_slice(&deflate(&raw));
    let (mut a, mut bsum) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65521;
        bsum = (bsum + a) % 65521;
    }
    z.extend_from_slice(&((bsum << 16) | a).to_be_bytes());

    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png)
}

/// Bits written least significant first, as deflate has them
struct Bits {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.acc |= value << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// A Huffman code, which goes most significant bit first
    fn code(&mut self, code: u32, len: u32) {
        let mut rev = 0;
        for i in 0..len {
            rev |= ((code >> i) & 1) << (len - 1 - i);
        }
        self.put(rev, len);
    }

    fn literal(&mut self, sym: u32) {
        match sym {
            0..=143 => self.code(0x30 + sym, 8),
            144..=255 => self.code(0x190 + sym - 144, 9),
            256..=279 => self.code(sym - 256, 7),
            _ => self.code(0xC0 + sym - 280, 8),
        }
    }
}

const LENGTH_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// A deflate stream in one block with the fixed Huffman codes, matching repeats within 32 KiB greedily
pub fn deflate(data: &[u8]) -> Vec<u8> {
    const HASH: usize = 1 << 15;
    let mut bits = Bits { out: Vec::new(), acc: 0, n: 0 };
    bits.put(1, 1);
    bits.put(1, 2);
    let mut head = vec![usize::MAX; HASH];
    let hash = |i: usize| ((data[i] as usize) << 10 ^ (data[i + 1] as usize) << 5 ^ data[i + 2] as usize) & (HASH - 1);
    let mut i = 0;
    while i < data.len() {
        let mut best = (0usize, 0usize);
        if i + 3 <= data.len() {
            let h = hash(i);
            let cand = head[h];
            head[h] = i;
            if cand != usize::MAX && i - cand <= 32768 {
                let max = (data.len() - i).min(258);
                let len = (0..max).take_while(|&k| data[cand + k] == data[i + k]).count();
                if len >= 3 {
                    best = (len, i - cand);
                }
            }
        }
        if best.0 >= 3 {
            let (len, dist) = best;
            let li = LENGTH_BASE.iter().rposition(|&b| b as usize <= len).unwrap();
            bits.literal(257 + li as u32);
            bits.put((len - LENGTH_BASE[li] as usize) as u32, LENGTH_EXTRA[li] as u32);
            let di = DIST_BASE.iter().rposition(|&b| b as usize <= dist).unwrap();
            bits.code(di as u32, 5);
            bits.put((dist - DIST_BASE[di] as usize) as u32, DIST_EXTRA[di] as u32);
            // The matched bytes enter the table too
            for k in 1..len {
                if i + k + 3 <= data.len() {
                    head[hash(i + k)] = i + k;
                }
            }
            i += len;
        } else {
            bits.literal(data[i] as u32);
            i += 1;
        }
    }
    bits.literal(256);
    bits.put(0, 7);
    bits.out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small inflater for what `deflate` writes, to read it back
    fn inflate(z: &[u8]) -> Vec<u8> {
        let (mut pos, mut out) = (0usize, Vec::new());
        let mut bit = || {
            let b = (z[pos / 8] >> (pos % 8)) & 1;
            pos += 1;
            u32::from(b)
        };
        let mut take = |n: u32, bit: &mut dyn FnMut() -> u32| (0..n).fold(0, |v, k| v | bit() << k);
        assert_eq!((take(1, &mut bit), take(2, &mut bit)), (1, 1), "one final block, fixed codes");
        loop {
            // Read a fixed code bit by bit, most significant first
            let mut code = 0u32;
            let mut len = 0;
            let sym = loop {
                code = code << 1 | bit();
                len += 1;
                match (len, code) {
                    (7, 0..=0x17) => break code + 256,
                    (8, 0x30..=0xBF) => break code - 0x30,
                    (8, 0xC0..=0xC7) => break code - 0xC0 + 280,
                    (9, 0x190..=0x1FF) => break code - 0x190 + 144,
                    _ => assert!(len < 9),
                }
            };
            match sym {
                256 => return out,
                0..=255 => out.push(sym as u8),
                _ => {
                    let li = (sym - 257) as usize;
                    let len = LENGTH_BASE[li] as usize + take(LENGTH_EXTRA[li] as u32, &mut bit) as usize;
                    let mut d = 0u32;
                    for _ in 0..5 {
                        d = d << 1 | bit();
                    }
                    let dist = DIST_BASE[d as usize] as usize + take(DIST_EXTRA[d as usize] as u32, &mut bit) as usize;
                    for _ in 0..len {
                        out.push(out[out.len() - dist]);
                    }
                }
            }
        }
    }

    #[test]
    fn deflate_reads_back_and_shrinks_what_repeats() {
        let mut data: Vec<u8> = (0..5000u32).map(|i| ((i * 7919) >> 3) as u8).collect();
        data.extend(std::iter::repeat_n(9u8, 3000));
        data.extend(b"abcabcabcabcabcabcabc".iter());
        for n in [0usize, 1, 2, 3, 100, data.len()] {
            let z = deflate(&data[..n]);
            assert_eq!(inflate(&z), &data[..n], "{n} bytes");
        }
        assert!(deflate(&vec![5u8; 100_000]).len() < 1000, "a flat picture is small");
    }
}
