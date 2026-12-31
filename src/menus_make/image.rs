//! A PE program file as tools/menus/emu.py's `Image` reads it: virtual-address reads over its
//! sections. Every size the file states is held to what the file holds.

use super::x86::{self, Bad, Insn};

/// The most sections a program file may have (what Windows itself loads)
const MOST_SECTIONS: usize = 96;

pub struct Section {
    pub name: String,
    pub va: u32,
    pub vsize: u32,
    pub raw: usize,
    pub rsize: usize,
}

pub struct Image<'a> {
    pub data: &'a [u8],
    pub sections: Vec<Section>,
}

fn u16_at(data: &[u8], o: usize) -> Option<u16> {
    data.get(o..o.checked_add(2)?).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(data: &[u8], o: usize) -> Option<u32> {
    data.get(o..o.checked_add(4)?).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

impl<'a> Image<'a> {
    pub fn read_file(data: &'a [u8]) -> Result<Image<'a>, String> {
        let bad = || "not a PE file".to_string();
        let pe = u32_at(data, 0x3C).ok_or_else(bad)? as usize;
        if data.get(pe..pe.saturating_add(4)) != Some(b"PE\0\0") {
            return Err(bad());
        }
        let nsec = usize::from(u16_at(data, pe + 6).ok_or_else(bad)?);
        if nsec == 0 || nsec > MOST_SECTIONS {
            return Err(bad());
        }
        let opt = pe + 24;
        let base = u32_at(data, opt + 28).ok_or_else(bad)?;
        let optsize = usize::from(u16_at(data, pe + 20).ok_or_else(bad)?);
        let mut sections = Vec::new();
        for i in 0..nsec {
            let o = opt + optsize + 40 * i;
            let name = data.get(o..o + 8).ok_or_else(bad)?;
            let end = name.iter().rposition(|&b| b != 0).map_or(0, |k| k + 1);
            let field = |k: usize| u32_at(data, o + k).ok_or_else(bad);
            let (vsize, va, rsize, raw) = (field(8)?, field(12)?, field(16)?, field(20)?);
            let raw = (raw as usize).min(data.len());
            sections.push(Section {
                name: name[..end].iter().map(|&b| b as char).collect(),
                va: base.wrapping_add(va),
                vsize,
                raw,
                rsize: (rsize as usize).min(data.len() - raw),
            });
        }
        Ok(Image { data, sections })
    }

    fn offset(&self, va: u32) -> Option<usize> {
        self.sections.iter().find(|s| va >= s.va && u64::from(va) < u64::from(s.va) + s.rsize as u64).map(|s| s.raw + (va - s.va) as usize)
    }

    pub fn mapped(&self, va: u32) -> bool {
        self.sections.iter().any(|s| va >= s.va && u64::from(va) < u64::from(s.va) + u64::from(s.vsize).max(s.rsize as u64))
    }

    /// Inside the first section (the code of the builds read); address 0 never is
    pub fn is_code(&self, va: u32) -> bool {
        va != 0 && self.sections.first().is_some_and(|s| va >= s.va && u64::from(va) < u64::from(s.va) + u64::from(s.vsize).max(s.rsize as u64))
    }

    /// Up to `n` bytes at `va`; none where nothing of the file is
    pub fn read(&self, va: u32, n: usize) -> &'a [u8] {
        match self.offset(va) {
            Some(o) => &self.data[o..o.saturating_add(n).min(self.data.len())],
            None => &[],
        }
    }

    pub fn decode(&self, va: u32) -> Result<Insn, Bad> {
        x86::decode(self.read(va, 16), va)
    }

    pub fn u32(&self, va: u32) -> Option<u32> {
        match self.read(va, 4) {
            b if b.len() == 4 => Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            // inside a section's zero-filled tail (bss)
            _ => self.mapped(va).then_some(0),
        }
    }

    pub fn cstr(&self, va: u32) -> Option<String> {
        let o = self.offset(va)?;
        let window = &self.data[o..o.saturating_add(512).min(self.data.len())];
        let end = window.iter().position(|&b| b == 0)?;
        let s = &window[..end];
        s.iter().all(|&c| (32..127).contains(&c) || c == 9).then(|| s.iter().map(|&c| c as char).collect())
    }
}
