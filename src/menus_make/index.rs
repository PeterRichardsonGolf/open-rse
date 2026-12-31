//! tools/menus/index.py, one to one: a program file's string literals, the code that points at
//! them, its functions and their calls.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::image::Image;
use super::sha1;
use super::x86::{self, Insn, Opd};

/// The most code the index reads (several times the games' own)
pub const MOST_CODE: usize = 16 << 20;
/// The most bytes of data sections searched for text
pub const MOST_DATA: usize = 32 << 20;

/// The texts kept at most: the real programs hold under 20,000
const MOST_TEXTS: usize = 1 << 18;
/// The instructions kept at most: a few times what a real program file holds
const MOST_INSNS: usize = 4 << 20;

pub struct Index<'i, 'a> {
    pub img: &'i Image<'a>,
    pub tv: u32,
    pub tend: u32,
    code: &'a [u8],
    strings: HashMap<String, Vec<u32>>,
    pub string_at: HashMap<u32, String>,
    pub starts: Vec<u32>,
    /// The instructions of every function, `bounds[k]..bounds[k + 1]` those of `starts[k]`
    insns: Vec<Insn>,
    bounds: Vec<usize>,
    callers: HashMap<u32, Vec<u32>>,
    refs: std::cell::OnceCell<HashMap<u32, Vec<u32>>>,
}

fn printable(c: u8) -> bool {
    (0x20..=0x7E).contains(&c) || c == 9
}

impl<'i, 'a> Index<'i, 'a> {
    pub fn new(img: &'i Image<'a>) -> Result<Index<'i, 'a>, String> {
        let first = &img.sections[0];
        if first.rsize > MOST_CODE || img.sections[1..].iter().map(|s| s.rsize).sum::<usize>() > MOST_DATA {
            return Err("the file is far larger than any build of the game".to_string());
        }
        let (tv, raw, rsize) = (first.va, first.raw, first.rsize);
        let mut ix = Index {
            img,
            tv,
            tend: tv.checked_add(rsize as u32).ok_or("not a PE file")?,
            code: &img.data[raw..raw + rsize],
            strings: HashMap::new(),
            string_at: HashMap::new(),
            starts: Vec::new(),
            insns: Vec::new(),
            bounds: Vec::new(),
            callers: HashMap::new(),
            refs: Default::default(),
        };
        ix.scan_strings()?;
        ix.sweep()?;
        Ok(ix)
    }

    fn scan_strings(&mut self) -> Result<(), String> {
        let mut kept = 0;
        for sec in &self.img.sections[1..] {
            if sec.name != ".rdata" && sec.name != ".data" {
                continue;
            }
            let blob = &self.img.data[sec.raw..sec.raw + sec.rsize];
            let mut start = 0;
            for (k, &c) in blob.iter().enumerate() {
                if printable(c) {
                    continue;
                }
                if c == 0 && k - start >= 2 {
                    kept += 1;
                    if kept > MOST_TEXTS {
                        return Err("it has far more texts than any build of the game".to_string());
                    }
                    let a = sec.va.wrapping_add(start as u32);
                    let t: String = blob[start..k].iter().map(|&c| c as char).collect();
                    self.strings.entry(t.clone()).or_default().push(a);
                    self.string_at.insert(a, t);
                }
                start = k + 1;
            }
        }
        Ok(())
    }

    /// The one address of a literal, or None when it is absent or appears more than once
    pub fn unique(&self, text: &str) -> Option<u32> {
        match self.strings.get(text).map(Vec::as_slice) {
            Some([a]) => Some(*a),
            _ => None,
        }
    }

    /// The first byte after a padding run that follows a ret or a jump
    fn padding_starts(&self) -> BTreeSet<u32> {
        let code = self.code;
        let pad = |c: u8| c == 0x90 || c == 0xCC;
        let mut out = BTreeSet::new();
        let mut s = 0;
        while s < code.len() {
            if !pad(code[s]) {
                s += 1;
                continue;
            }
            let mut e = s;
            while e < code.len() && pad(code[e]) {
                e += 1;
            }
            if e < code.len() && s >= 5 && (code[s - 1] == 0xC3 || code[s - 3] == 0xC2 || code[s - 5] == 0xE9 || code[s - 2] == 0xEB) {
                out.insert(self.tv + e as u32);
            }
            s = e;
        }
        out
    }

    fn decode_range(img: &Image, mut a: u32, b: u32, sites: &mut Vec<Insn>) -> Result<(), String> {
        while a < b {
            match img.decode(a) {
                Ok(i) => {
                    if sites.len() >= MOST_INSNS {
                        return Err("it has far more code than any build of the game".to_string());
                    }
                    let next = i.next();
                    sites.push(i);
                    // the end of the address space
                    if next <= a {
                        break;
                    }
                    a = next;
                }
                Err(x86::Bad) => a = a.saturating_add(1),
            }
        }
        Ok(())
    }

    fn sweep(&mut self) -> Result<(), String> {
        let starts: Vec<u32> = self.padding_starts().into_iter().collect();
        let (tv, tend) = (self.tv, self.tend);
        let mut bounds = starts.clone();
        bounds.push(tend);
        if starts.first().is_none_or(|&s| s > tv) {
            bounds.insert(0, tv);
        }
        let mut insns = Vec::new();
        for pair in bounds.windows(2) {
            Self::decode_range(self.img, pair[0], pair[1], &mut insns)?;
        }
        // every decoded call target is a function start too
        let mut all: BTreeSet<u32> = starts.into_iter().collect();
        all.extend(insns.iter().filter(|i| i.op == "call").filter_map(Insn::rel).filter(|t| (tv..tend).contains(t)));
        all.insert(tv);
        self.starts = all.into_iter().collect();
        // decode again, function by function, so a body is exactly [start, next start)
        insns.clear();
        for (k, &f) in self.starts.iter().enumerate() {
            self.bounds.push(insns.len());
            let end = self.starts.get(k + 1).copied().unwrap_or(tend);
            Self::decode_range(self.img, f, end, &mut insns)?;
        }
        self.bounds.push(insns.len());
        self.insns = insns;
        for k in 0..self.starts.len() {
            let f = self.starts[k];
            let targets: Vec<u32> = self.body_at(k).iter().filter(|i| i.op == "call").filter_map(Insn::rel).collect();
            for t in targets {
                self.callers.entry(t).or_default().push(f);
            }
        }
        Ok(())
    }

    fn body_at(&self, k: usize) -> &[Insn] {
        &self.insns[self.bounds[k]..self.bounds[k + 1]]
    }

    pub fn func_of(&self, a: u32) -> Option<u32> {
        let k = self.starts.partition_point(|&s| s <= a);
        k.checked_sub(1).map(|k| self.starts[k])
    }

    pub fn body(&self, f: u32) -> &[Insn] {
        match self.starts.binary_search(&f) {
            Ok(k) => self.body_at(k),
            Err(_) => &[],
        }
    }

    /// The call targets of a function in code order
    pub fn calls_of(&self, f: u32) -> impl Iterator<Item = u32> + '_ {
        self.body(f).iter().filter(|i| i.op == "call").filter_map(Insn::rel)
    }

    pub fn callers_of(&self, f: u32) -> Vec<u32> {
        self.callers.get(&f).map(|c| c.iter().copied().collect::<BTreeSet<_>>().into_iter().collect()).unwrap_or_default()
    }

    /// The code addresses that load the address `va` as a constant
    pub(super) fn code_refs(&self, va: u32) -> &[u32] {
        let refs = self.refs.get_or_init(|| {
            let mut refs: HashMap<u32, Vec<u32>> = HashMap::new();
            for i in &self.insns {
                if i.op != "push" && i.op != "mov" {
                    continue;
                }
                for o in i.ops() {
                    if let Opd::Imm(v) = *o {
                        if let Ok(v) = u32::try_from(v) {
                            if self.string_at.contains_key(&v) {
                                refs.entry(v).or_default().push(i.addr);
                            }
                        }
                    }
                }
            }
            refs
        });
        refs.get(&va).map_or(&[], Vec::as_slice)
    }

    /// The functions that load a string literal, when the literal is unique; else none
    pub fn funcs_using(&self, text: &str) -> Vec<u32> {
        let Some(va) = self.unique(text) else { return Vec::new() };
        self.code_refs(va).iter().filter_map(|&a| self.func_of(a)).collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// Data-section addresses that hold the 32-bit value `va`
    pub fn data_pointers(&self, va: u32) -> Vec<u32> {
        let pat = va.to_le_bytes();
        let mut out = Vec::new();
        for sec in &self.img.sections[1..] {
            if sec.name != ".rdata" && sec.name != ".data" {
                continue;
            }
            let blob = &self.img.data[sec.raw..sec.raw + sec.rsize];
            out.extend(blob.chunks_exact(4).enumerate().filter(|(_, w)| *w == pat).map(|(k, _)| sec.va.wrapping_add(4 * k as u32)));
        }
        out
    }

    /// `data_pointers` of each of `wanted`, in one pass over the data
    pub fn data_pointers_of(&self, wanted: &HashSet<u32>) -> HashMap<u32, Vec<u32>> {
        let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
        for sec in &self.img.sections[1..] {
            if sec.name != ".rdata" && sec.name != ".data" {
                continue;
            }
            let blob = &self.img.data[sec.raw..sec.raw + sec.rsize];
            for (k, w) in blob.chunks_exact(4).enumerate() {
                let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                if wanted.contains(&v) {
                    out.entry(v).or_default().push(sec.va.wrapping_add(4 * k as u32));
                }
            }
        }
        out
    }

    /// Every function's start with its instructions
    pub fn functions(&self) -> impl Iterator<Item = (u32, &[Insn])> + '_ {
        (0..self.starts.len()).map(|k| (self.starts[k], self.body_at(k)))
    }

    /// A hash of a function's code that does not change when the code is linked at other
    /// addresses: the bytes up to the first `ret` past its furthest forward branch, address
    /// constants zeroed
    pub fn fingerprint(&self, f: u32) -> String {
        let mut h = Vec::new();
        let mut last = f;
        for i in self.body(f) {
            h.extend(mask_insn(i, self.img.read(i.addr, i.size as usize)));
            if i.op.starts_with('j') {
                if let Some(t) = i.rel() {
                    last = last.max(t);
                }
            }
            if i.op == "ret" && i.next() > last {
                break;
            }
        }
        sha1::short(&h)
    }

    /// The distinct data-section addresses a function loads as constants, in code order
    pub fn data_refs(&self, f: u32) -> Vec<u32> {
        let mut seen = Vec::new();
        let mut have = HashSet::new();
        for i in self.body(f) {
            for o in i.ops() {
                let v = match *o {
                    Opd::Imm(v) => u32::try_from(v).ok(),
                    Opd::Mem { base: None, disp, .. } => Some(disp as u32),
                    _ => None,
                };
                if let Some(v) = v {
                    if self.img.mapped(v) && !self.img.is_code(v) && have.insert(v) {
                        seen.push(v);
                    }
                }
            }
        }
        seen
    }

    /// Constant -> the functions that load it
    pub fn constants(&self) -> BTreeMap<u32, BTreeSet<u32>> {
        let mut out: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for &f in &self.starts {
            for r in self.data_refs(f) {
                out.entry(r).or_default().insert(f);
            }
        }
        out
    }
}

/// The bytes of one instruction with every address-like constant zeroed (call and jump
/// displacements, and 32-bit constants that point into the image)
fn mask_insn(i: &Insn, raw: &[u8]) -> Vec<u8> {
    let mut b = raw.to_vec();
    let mut spots = Vec::new();
    let rel = matches!(i.at(0), Opd::Rel(_));
    if (i.op == "call" || i.op == "jmp") && rel && i.size == 5 {
        spots.push(i.size as usize - 4);
    } else if i.op.starts_with('j') && rel && i.size == 6 {
        spots.push(2);
    }
    for o in i.ops() {
        let v = match *o {
            Opd::Imm(v) => v as u32,
            Opd::Mem { disp, .. } => disp as u32,
            _ => continue,
        };
        if (0x40_0000..0x100_0000).contains(&v) {
            if let Some(p) = raw.windows(4).position(|w| w == v.to_le_bytes()) {
                spots.push(p);
            }
        }
    }
    for p in spots {
        let p = p.min(b.len());
        let end = (p + 4).min(b.len());
        b.splice(p..end, [0; 4]);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menus_make::image::Section;

    #[test]
    fn more_texts_than_any_build_has_are_refused() {
        let texts = |n: usize| {
            let mut data = vec![0xC3u8; 0x1000];
            data.extend(b"ab\0".repeat(n));
            let section = |name: &str, va, raw, size| Section { name: name.to_string(), va, vsize: size as u32, raw, rsize: size };
            let img = Image { data: &data, sections: vec![section(".text", 0x40_1000, 0, 0x1000), section(".data", 0x200_0000, 0x1000, data.len() - 0x1000)] };
            Index::new(&img).map(|_| ())
        };
        assert!(texts(1 << 18).is_ok());
        assert!(texts((1 << 18) + 1).is_err());
    }

    #[test]
    fn more_instructions_than_any_build_has_are_refused() {
        let data = vec![0x40u8; MOST_CODE + 0x1000];
        let section = |name: &str, va, raw, size| Section { name: name.to_string(), va, vsize: size as u32, raw, rsize: size };
        let img = Image { data: &data, sections: vec![section(".text", 0x40_1000, 0, MOST_CODE), section(".data", 0x200_0000, MOST_CODE, 0x1000)] };
        assert!(Index::new(&img).is_err());
    }
}
