//! SHA-256 of a byte string (FIPS 180-4), for naming a game's program file in the menu cache.
//! The round constants are not written out: they are the first 32 bits of the fractional parts of
//! the cube roots (and the starting state of the square roots) of the first primes, worked out
//! once with integer arithmetic.

use std::sync::OnceLock;

fn primes(n: usize) -> Vec<u128> {
    let mut out: Vec<u128> = Vec::new();
    let mut k: u128 = 2;
    while out.len() < n {
        if out.iter().all(|p| k % p != 0) {
            out.push(k);
        }
        k += 1;
    }
    out
}

/// The largest r with r^power <= v
fn int_root(v: u128, power: u32) -> u128 {
    let (mut lo, mut hi) = (0u128, 1u128 << 40);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if mid.checked_pow(power).is_some_and(|m| m <= v) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

fn tables() -> &'static ([u32; 64], [u32; 8]) {
    static T: OnceLock<([u32; 64], [u32; 8])> = OnceLock::new();
    T.get_or_init(|| {
        let p = primes(64);
        let mut k = [0u32; 64];
        for (i, q) in p.iter().enumerate() {
            k[i] = int_root(q << 96, 3) as u32;
        }
        let mut h = [0u32; 8];
        for (i, q) in p.iter().take(8).enumerate() {
            h[i] = int_root(q << 64, 2) as u32;
        }
        (k, h)
    })
}

/// The digest of `data`
pub fn digest(data: &[u8]) -> [u8; 32] {
    let (k, init) = tables();
    let mut h = *init;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(k[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// The digest as 64 lower-case hex digits
pub fn hex(data: &[u8]) -> String {
    digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_digests() {
        assert_eq!(hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let long = vec![b'a'; 1000];
        assert_eq!(hex(&long), "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3");
    }
}
