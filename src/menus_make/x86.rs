//! The 32-bit x86 decoder of tools/menus/x86.py, one to one: instruction lengths for what the
//! game's compiler emits, and operands for the instructions the menu walk follows.

/// An operand
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opd {
    /// Register 0..7 (eax ecx edx ebx esp ebp esi edi), width 1, 2 or 4
    Reg(u8, u8),
    /// A value already sign-extended where x86 does so
    Imm(i64),
    Mem { base: Option<u8>, index: Option<u8>, scale: u8, disp: i64, width: u8 },
    /// An absolute branch target
    Rel(u32),
    None,
}

#[derive(Clone, Copy, Debug)]
pub struct Insn {
    pub addr: u32,
    pub size: u32,
    pub op: &'static str,
    ops: [Opd; 3],
    len: u8,
    /// A repeat prefix stood before it
    pub rep: bool,
}

impl Insn {
    pub fn ops(&self) -> &[Opd] {
        &self.ops[..usize::from(self.len)]
    }

    /// The operand at `k`, `Opd::None` past the last
    pub fn at(&self, k: usize) -> Opd {
        self.ops.get(k).copied().filter(|_| k < usize::from(self.len)).unwrap_or(Opd::None)
    }

    pub fn next(&self) -> u32 {
        self.addr.wrapping_add(self.size)
    }

    /// The immediate at operand `k`
    pub fn imm(&self, k: usize) -> Option<i64> {
        match self.at(k) {
            Opd::Imm(v) => Some(v),
            _ => None,
        }
    }

    /// The target of a relative branch or call
    pub fn rel(&self) -> Option<u32> {
        match self.at(0) {
            Opd::Rel(t) => Some(t),
            _ => None,
        }
    }
}

pub const EAX: u8 = 0;
pub const ECX: u8 = 1;
pub const EDX: u8 = 2;
pub const EBX: u8 = 3;
pub const ESP: u8 = 4;
pub const EBP: u8 = 5;
pub const ESI: u8 = 6;
pub const EDI: u8 = 7;

const ALU: [&str; 8] = ["add", "or", "adc", "sbb", "and", "sub", "xor", "cmp"];
const SHIFT: [&str; 8] = ["rol", "ror", "rcl", "rcr", "shl", "shr", "sal", "sar"];
const JCC: [&str; 16] = ["jo", "jno", "jb", "jae", "je", "jne", "jbe", "ja", "js", "jns", "jp", "jnp", "jl", "jge", "jle", "jg"];

/// No instruction could be read there
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bad;

struct Cursor<'a> {
    buf: &'a [u8],
    p: usize,
}

impl Cursor<'_> {
    fn byte(&mut self) -> Result<u8, Bad> {
        let b = *self.buf.get(self.p).ok_or(Bad)?;
        self.p += 1;
        Ok(b)
    }

    /// `n` bytes as a number; bytes past the end read as absent, as a short slice does
    fn take(&mut self, n: usize) -> u64 {
        let v = (0..n).fold(0u64, |v, k| v | u64::from(self.buf.get(self.p + k).copied().unwrap_or(0)) << (8 * k));
        self.p += n;
        v
    }

    fn imm(&mut self, n: usize, signed: bool) -> i64 {
        let v = self.take(n);
        match (signed, n) {
            (true, 1) => i64::from(v as u8 as i8),
            (true, 4) => i64::from(v as u32 as i32),
            _ => v as i64,
        }
    }

    /// The register field and the register or memory operand of a mod-r/m byte
    fn modrm(&mut self, width: u8) -> Result<(u8, Opd), Bad> {
        let m = self.byte()?;
        let (mode, reg, rm) = (m >> 6, (m >> 3) & 7, m & 7);
        if mode == 3 {
            return Ok((reg, Opd::Reg(rm, width)));
        }
        let (mut base, mut index, mut scale) = (Some(rm), None, 1u8);
        if rm == 4 {
            let sib = self.byte()?;
            scale = 1 << (sib >> 6);
            let idx = (sib >> 3) & 7;
            index = (idx != 4).then_some(idx);
            base = Some(sib & 7);
            if sib & 7 == 5 && mode == 0 {
                let disp = self.imm(4, true);
                return Ok((reg, Opd::Mem { base: None, index, scale, disp, width }));
            }
        } else if rm == 5 && mode == 0 {
            let disp = self.take(4) as i64;
            return Ok((reg, Opd::Mem { base: None, index: None, scale: 1, disp, width }));
        }
        let disp = match mode {
            1 => i64::from(self.byte()? as i8),
            2 => self.imm(4, true),
            _ => 0,
        };
        Ok((reg, Opd::Mem { base, index, scale, disp, width }))
    }
}

/// The instruction at `addr`; `buf` holds the image's bytes from there (up to 16 of them)
pub fn decode(buf: &[u8], addr: u32) -> Result<Insn, Bad> {
    let mut c = Cursor { buf, p: 0 };
    let mut rep = false;
    let mut repne = false;
    let mut opsize16 = false;
    let op = loop {
        let b = c.byte()?;
        match b {
            0xF2 | 0xF3 => {
                rep = true;
                repne = b == 0xF2;
            }
            0x66 => opsize16 = true,
            0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 | 0xF0 => {}
            0x67 => return Err(Bad),
            _ => break b,
        }
    };
    let immw = if opsize16 { 2 } else { 4 };
    let w: u8 = if opsize16 { 2 } else { 4 };
    let done = |p: usize, mnem: &'static str, list: &[Opd]| {
        let mut ops = [Opd::None; 3];
        ops[..list.len()].copy_from_slice(list);
        Ok(Insn { addr, size: p as u32, op: mnem, ops, len: list.len() as u8, rep })
    };
    let target = |p: usize, rel: i64| Opd::Rel((i64::from(addr) + p as i64 + rel) as u32);

    // two-byte opcodes
    if op == 0x0F {
        let op2 = c.byte()?;
        return match op2 {
            0x80..=0x8F => {
                let rel = c.imm(4, true);
                done(c.p, JCC[usize::from(op2 - 0x80)], &[target(c.p, rel)])
            }
            0x90..=0x9F => {
                let (_, rm) = c.modrm(1)?;
                done(c.p, "setcc", &[rm])
            }
            0xB6 | 0xB7 | 0xBE | 0xBF => {
                let (reg, rm) = c.modrm(if op2 == 0xB6 || op2 == 0xBE { 1 } else { 2 })?;
                done(c.p, if op2 < 0xBE { "movzx" } else { "movsx" }, &[Opd::Reg(reg, 4), rm])
            }
            0xAF => {
                let (reg, rm) = c.modrm(w)?;
                done(c.p, "imul", &[Opd::Reg(reg, w), rm])
            }
            0xA4 | 0xAC | 0xBA => {
                let (_, rm) = c.modrm(w)?;
                c.take(1);
                done(c.p, "other", &[rm])
            }
            0x31 | 0xA2 | 0xC8..=0xCF => done(c.p, "other", &[]),
            0xA3 | 0xA5 | 0xAB | 0xAD | 0xB0 | 0xB1 | 0xB3 | 0xBB | 0xBC | 0xBD | 0xC0 | 0xC1 | 0x40..=0x4F | 0x00 | 0x01 => {
                let (_, rm) = c.modrm(w)?;
                done(c.p, "other", &[rm])
            }
            _ => Err(Bad),
        };
    }

    // one-byte opcodes
    if op < 0x40 && (op & 7) < 6 {
        let mnem = ALU[usize::from(op >> 3)];
        let k = op & 7;
        return match k {
            0..=3 => {
                let width = if k == 0 || k == 2 { 1 } else { w };
                let (reg, rm) = c.modrm(width)?;
                let r = Opd::Reg(reg, width);
                done(c.p, mnem, &if k < 2 { [rm, r] } else { [r, rm] })
            }
            4 => {
                let v = c.imm(1, false);
                done(c.p, mnem, &[Opd::Reg(EAX, 1), Opd::Imm(v)])
            }
            _ => {
                let v = c.imm(immw, false);
                done(c.p, mnem, &[Opd::Reg(EAX, w), Opd::Imm(v)])
            }
        };
    }
    match op {
        // push/pop of a segment register, daa and company
        0x00..=0x3F => done(c.p, "other", &[]),
        0x40..=0x47 => done(c.p, "inc", &[Opd::Reg(op - 0x40, w)]),
        0x48..=0x4F => done(c.p, "dec", &[Opd::Reg(op - 0x48, w)]),
        0x50..=0x57 => done(c.p, "push", &[Opd::Reg(op - 0x50, 4)]),
        0x58..=0x5F => done(c.p, "pop", &[Opd::Reg(op - 0x58, 4)]),
        0x60 => done(c.p, "pusha", &[]),
        0x61 => done(c.p, "popa", &[]),
        0x68 => {
            let v = c.imm(immw, false);
            done(c.p, "push", &[Opd::Imm(v)])
        }
        0x6A => {
            let v = c.imm(1, true);
            done(c.p, "push", &[Opd::Imm(v & 0xFFFF_FFFF)])
        }
        0x69 | 0x6B => {
            let (reg, rm) = c.modrm(w)?;
            let v = c.imm(if op == 0x69 { immw } else { 1 }, true);
            done(c.p, "imul3", &[Opd::Reg(reg, w), rm, Opd::Imm(v)])
        }
        0x70..=0x7F => {
            let rel = c.imm(1, true);
            done(c.p, JCC[usize::from(op - 0x70)], &[target(c.p, rel)])
        }
        0x80..=0x83 => {
            let width = if op == 0x80 || op == 0x82 { 1 } else { w };
            let (reg, rm) = c.modrm(width)?;
            let v = if op == 0x81 { c.imm(immw, false) } else { c.imm(1, op == 0x83) & 0xFFFF_FFFF };
            done(c.p, ALU[usize::from(reg)], &[rm, Opd::Imm(v)])
        }
        0x84 | 0x85 => {
            let width = if op == 0x84 { 1 } else { w };
            let (reg, rm) = c.modrm(width)?;
            done(c.p, "test", &[rm, Opd::Reg(reg, width)])
        }
        0x86 | 0x87 => {
            let (reg, rm) = c.modrm(if op == 0x86 { 1 } else { w })?;
            done(c.p, "xchg", &[rm, Opd::Reg(reg, w)])
        }
        0x88..=0x8B => {
            let width = if op == 0x88 || op == 0x8A { 1 } else { w };
            let (reg, rm) = c.modrm(width)?;
            let r = Opd::Reg(reg, width);
            done(c.p, "mov", &if op < 0x8A { [rm, r] } else { [r, rm] })
        }
        0x8C | 0x8E => {
            let (_, rm) = c.modrm(2)?;
            done(c.p, "other", &[rm])
        }
        0x8D => {
            let (reg, rm) = c.modrm(4)?;
            done(c.p, "lea", &[Opd::Reg(reg, 4), rm])
        }
        0x8F => {
            let (_, rm) = c.modrm(4)?;
            done(c.p, "pop", &[rm])
        }
        0x90 => done(c.p, "nop", &[]),
        0x91..=0x97 => done(c.p, "xchg", &[]),
        0x99 => done(c.p, "cdq", &[]),
        0x98 | 0x9B..=0x9F => done(c.p, "other", &[]),
        0x9A | 0xEA => done(c.p + 6, "other", &[]),
        0xA0..=0xA3 => {
            let a = c.imm(4, false);
            let width = if op == 0xA0 || op == 0xA2 { 1 } else { w };
            let m = Opd::Mem { base: None, index: None, scale: 1, disp: a, width };
            let r = Opd::Reg(EAX, width);
            done(c.p, "mov", &if op < 0xA2 { [r, m] } else { [m, r] })
        }
        0xA4 => done(c.p, "movsb", &[]),
        0xA5 => done(c.p, "movsd", &[]),
        0xAA => done(c.p, "stosb", &[]),
        0xAB => done(c.p, "stosd", &[]),
        0xAE if repne => done(c.p, "repne_scasb", &[]),
        0xA6 | 0xA7 | 0xAC..=0xAF => done(c.p, "other", &[]),
        0xA8 => {
            let v = c.imm(1, false);
            done(c.p, "test", &[Opd::Reg(EAX, 1), Opd::Imm(v)])
        }
        0xA9 => {
            let v = c.imm(immw, false);
            done(c.p, "test", &[Opd::Reg(EAX, w), Opd::Imm(v)])
        }
        0xB0..=0xB7 => {
            let v = c.imm(1, false);
            done(c.p, "mov", &[Opd::Reg(op - 0xB0, 1), Opd::Imm(v)])
        }
        0xB8..=0xBF => {
            let v = c.imm(immw, false);
            done(c.p, "mov", &[Opd::Reg(op - 0xB8, w), Opd::Imm(v)])
        }
        0xC0 | 0xC1 | 0xD0..=0xD3 => {
            let width = if op == 0xC0 || op == 0xD0 || op == 0xD2 { 1 } else { w };
            let (reg, rm) = c.modrm(width)?;
            let by = match op {
                0xC0 | 0xC1 => Opd::Imm(c.imm(1, false)),
                0xD0 | 0xD1 => Opd::Imm(1),
                _ => Opd::Reg(ECX, 1),
            };
            done(c.p, SHIFT[usize::from(reg)], &[rm, by])
        }
        0xC2 => {
            let v = c.imm(2, false);
            done(c.p, "ret", &[Opd::Imm(v)])
        }
        0xC3 => done(c.p, "ret", &[Opd::Imm(0)]),
        0xC4 | 0xC5 => {
            let (_, rm) = c.modrm(4)?;
            done(c.p, "other", &[rm])
        }
        0xC6 | 0xC7 => {
            let width = if op == 0xC6 { 1 } else { w };
            let (_, rm) = c.modrm(width)?;
            let v = c.imm(if op == 0xC6 { 1 } else { immw }, false);
            done(c.p, "mov", &[rm, Opd::Imm(v)])
        }
        0xC8 => done(c.p + 3, "other", &[]),
        0xC9 => done(c.p, "leave", &[]),
        0xCC => done(c.p, "int3", &[]),
        0xCB | 0xCE | 0xCF => done(c.p, "other", &[]),
        0xCA => done(c.p + 2, "other", &[]),
        0xCD | 0xD4 | 0xD5 => done(c.p + 1, "other", &[]),
        0xD6 | 0xD7 => done(c.p, "other", &[]),
        0xD8..=0xDF => {
            if *c.buf.get(c.p).ok_or(Bad)? >= 0xC0 {
                return done(c.p + 1, "fpu", &[]);
            }
            let (_, rm) = c.modrm(4)?;
            done(c.p, "fpu", &[rm])
        }
        0xE0..=0xE3 | 0xEB => {
            let rel = c.imm(1, true);
            done(c.p, if op == 0xEB { "jmp" } else { "loop" }, &[target(c.p, rel)])
        }
        0xE4..=0xE7 => done(c.p + 1, "other", &[]),
        0xE8 | 0xE9 => {
            let rel = c.imm(4, true);
            done(c.p, if op == 0xE8 { "call" } else { "jmp" }, &[target(c.p, rel)])
        }
        0xEC..=0xEF | 0xF4 | 0xF5 | 0xF8..=0xFD => done(c.p, "other", &[]),
        0xF6 | 0xF7 => {
            let width = if op == 0xF6 { 1 } else { w };
            let (reg, rm) = c.modrm(width)?;
            if reg < 2 {
                let v = c.imm(if op == 0xF6 { 1 } else { immw }, false);
                return done(c.p, "test", &[rm, Opd::Imm(v)]);
            }
            done(c.p, ["", "", "not", "neg", "mul", "imul1", "div", "idiv"][usize::from(reg)], &[rm])
        }
        0xFE | 0xFF => {
            let width = if op == 0xFE { 1 } else { w };
            let (reg, rm) = c.modrm(width)?;
            done(c.p, ["inc", "dec", "calli", "callf", "jmp", "jmpf", "push", "bad"][usize::from(reg)], &[rm])
        }
        _ => Err(Bad),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(code: &[u8], at: u32) -> Insn {
        let mut buf = code.to_vec();
        buf.extend([0x90; 16]);
        decode(&buf[..16], at).unwrap()
    }

    #[test]
    fn lengths_and_operands() {
        let i = dec(b"\xc7\x05\x74\xf9\x82\x00\xae\x01\x00\x00", 0x1000); // mov dword [a global], 0x1ae
        assert_eq!((i.size, i.op), (10, "mov"));
        assert_eq!(i.at(0), Opd::Mem { base: None, index: None, scale: 1, disp: 0x82F974, width: 4 });
        assert_eq!(i.at(1), Opd::Imm(0x1AE));
        let i = dec(b"\x6a\xff", 0x1000); // push -1
        assert_eq!((i.size, i.op, i.imm(0)), (2, "push", Some(0xFFFF_FFFF)));
        let i = dec(b"\x8d\x4c\x24\x18", 0x1000); // lea ecx with a stack offset
        assert_eq!(i.size, 4);
        assert_eq!(i.at(1), Opd::Mem { base: Some(4), index: None, scale: 1, disp: 0x18, width: 4 });
        let i = dec(b"\xe8\x00\x00\x00\x00", 0x2000); // call next
        assert_eq!((i.op, i.rel()), ("call", Some(0x2005)));
        let i = dec(b"\xff\x24\x85\x14\x44\x51\x00", 0x1000); // a jump through a table
        assert_eq!((i.size, i.op), (7, "jmp"));
        let i = dec(b"\xf3\xab", 0x1000); // rep stosd
        assert_eq!((i.size, i.op, i.rep), (2, "stosd", true));
        assert_eq!(dec(b"\x66\xc7\x40\x10\xff\xff", 0x1000).size, 6); // a two-byte store
        let i = dec(b"\xc2\x0c\x00", 0x1000);
        assert_eq!((i.op, i.imm(0)), ("ret", Some(12)));
    }

    #[test]
    fn bytes_that_run_out_are_refused_and_never_read_past() {
        assert_eq!(decode(b"", 0).unwrap_err(), Bad);
        assert_eq!(decode(b"\x66\x66", 0).unwrap_err(), Bad);
        assert_eq!(decode(b"\x8b", 0).unwrap_err(), Bad);
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let _ = decode(&[a, b], 0x1000);
                let _ = decode(&[0x0F, a, b], 0x1000);
            }
        }
    }
}
