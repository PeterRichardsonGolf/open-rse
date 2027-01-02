//! Bits, variable-length codes and start codes.

/// Reads bits, most significant first. Past the end every bit is zero.
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    /// Starts at byte `byte` of `data`.
    pub(crate) fn new(data: &'a [u8], byte: usize) -> Bits<'a> {
        Bits { data, at: byte * 8 }
    }

    /// The next `n` bits (1..=32) without taking them.
    pub(crate) fn peek(&self, n: u32) -> u32 {
        let byte = self.at / 8;
        let word = match self.data.get(byte..byte + 8) {
            Some(eight) => u64::from_be_bytes(eight.try_into().unwrap()),
            None => {
                let mut eight = [0; 8];
                let rest = self.data.get(byte..).unwrap_or(&[]);
                eight[..rest.len()].copy_from_slice(rest);
                u64::from_be_bytes(eight)
            }
        };
        ((word << (self.at % 8)) >> (64 - n)) as u32
    }

    pub(crate) fn skip(&mut self, n: u32) {
        self.at += n as usize;
    }

    pub(crate) fn take(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.skip(n);
        v
    }

    pub(crate) fn flag(&mut self) -> bool {
        self.take(1) == 1
    }

    pub(crate) fn ended(&self) -> bool {
        self.at >= self.data.len() * 8
    }

    /// More was read than there is.
    pub(crate) fn overrun(&self) -> bool {
        self.at > self.data.len() * 8
    }

    /// The byte the next bit is in.
    pub(crate) fn byte(&self) -> usize {
        self.at / 8
    }
}

/// A variable-length code, looked up by the longest code's number of bits.
pub(crate) struct Vlc {
    longest: u32,
    table: Vec<(u16, u8)>,
}

impl Vlc {
    /// Each code is a string of `0` and `1` (spaces are ignored) and its value.
    pub(crate) fn new(codes: &[(&str, u16)]) -> Vlc {
        let length = |code: &str| code.bytes().filter(|c| *c != b' ').count() as u32;
        let longest = codes.iter().map(|(c, _)| length(c)).max().unwrap_or(1);
        let mut table = vec![(0, 0); 1 << longest];
        for (code, value) in codes {
            let n = length(code);
            let bits = code.bytes().filter(|c| *c != b' ').fold(0, |v, c| v << 1 | (c == b'1') as usize);
            let free = longest - n;
            table[bits << free..(bits + 1) << free].fill((*value, n as u8));
        }
        Vlc { longest, table }
    }

    /// The value of the code that comes next, or None when no code does.
    pub(crate) fn read(&self, bits: &mut Bits) -> Option<u16> {
        let (value, n) = self.table[bits.peek(self.longest) as usize];
        bits.skip(n as u32);
        (n > 0).then_some(value)
    }
}

/// Where the next start code prefix (0 0 1) at or after `from` begins, with its code byte.
pub(crate) fn start_code(data: &[u8], from: usize) -> Option<(usize, u8)> {
    let mut at = from;
    while at + 3 < data.len() {
        match data[at + 2] {
            0 => at += 1,
            1 if data[at] == 0 && data[at + 1] == 0 => return Some((at, data[at + 3])),
            _ => at += 3,
        }
    }
    None
}
