"""A small 32-bit x86 decoder: instruction lengths for everything a 1999-era MSVC build emits, and
operands for the instructions the menu emulator follows (mov, push, lea, alu, call, jumps).

Standard library only. It decodes; it does not judge. `Insn.op` is a short mnemonic, `Insn.ops` the
operands as tuples:
    ('reg', n, width)                      n = 0..7 (eax ecx edx ebx esp ebp esi edi), width 1/2/4
    ('imm', value)                         value already sign-extended where x86 does so
    ('mem', base, index, scale, disp, width)   base/index = register number or None
    ('rel', target)                        absolute branch target
"""

REG32 = ("eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi")
EAX, ECX, EDX, EBX, ESP, EBP, ESI, EDI = range(8)

ALU = ("add", "or", "adc", "sbb", "and", "sub", "xor", "cmp")
SHIFT = ("rol", "ror", "rcl", "rcr", "shl", "shr", "sal", "sar")
JCC = ("jo", "jno", "jb", "jae", "je", "jne", "jbe", "ja",
       "js", "jns", "jp", "jnp", "jl", "jge", "jle", "jg")


class DecodeError(Exception):
    pass


class Insn:
    __slots__ = ("addr", "size", "op", "ops", "rep", "opsize16")

    def __init__(self, addr, size, op, ops, rep=None, opsize16=False):
        self.addr, self.size, self.op, self.ops = addr, size, op, ops
        self.rep, self.opsize16 = rep, opsize16

    @property
    def next(self):
        return self.addr + self.size

    def __repr__(self):
        return "%#x %s %r" % (self.addr, self.op, self.ops)


def _s8(b):
    return b - 256 if b > 127 else b


def _s32(v):
    return v - (1 << 32) if v & 0x80000000 else v


class Decoder:
    """`read(addr, n)` must return n bytes of the image at a virtual address."""

    def __init__(self, read):
        self.read = read

    def decode(self, addr):
        buf = self.read(addr, 16)
        if len(buf) < 1:
            raise DecodeError("no bytes at %#x" % addr)
        p = 0
        rep = None
        opsize16 = False
        seg = None
        while True:
            b = buf[p]
            if b in (0xF2, 0xF3):
                rep = "repne" if b == 0xF2 else "rep"
            elif b == 0x66:
                opsize16 = True
            elif b in (0x26, 0x2E, 0x36, 0x3E, 0x64, 0x65):
                seg = b
            elif b in (0xF0, 0x67):
                if b == 0x67:
                    raise DecodeError("address-size prefix at %#x" % addr)
            else:
                break
            p += 1
        op = buf[p]
        p += 1
        immw = 2 if opsize16 else 4
        w = 2 if opsize16 else 4

        def modrm(p, width):
            m = buf[p]
            mod, reg, rm = m >> 6, (m >> 3) & 7, m & 7
            p += 1
            if mod == 3:
                return p, reg, ("reg", rm, width)
            base = rm
            index = None
            scale = 1
            if rm == 4:
                sib = buf[p]
                p += 1
                scale = 1 << (sib >> 6)
                idx = (sib >> 3) & 7
                index = None if idx == 4 else idx
                base = sib & 7
                if base == 5 and mod == 0:
                    base = None
                    disp = int.from_bytes(buf[p:p + 4], "little")
                    p += 4
                    return p, reg, ("mem", base, index, scale, _s32(disp), width)
            elif rm == 5 and mod == 0:
                disp = int.from_bytes(buf[p:p + 4], "little")
                p += 4
                return p, reg, ("mem", None, None, 1, disp, width)
            if mod == 1:
                disp = _s8(buf[p])
                p += 1
            elif mod == 2:
                disp = _s32(int.from_bytes(buf[p:p + 4], "little"))
                p += 4
            else:
                disp = 0
            return p, reg, ("mem", base, index, scale, disp, width)

        def imm(p, n, signed=False):
            v = int.from_bytes(buf[p:p + n], "little")
            if signed and n == 1:
                v = _s8(v)
            elif signed and n == 4:
                v = _s32(v)
            return p + n, v

        def done(p, mnem, ops):
            return Insn(addr, p, mnem, ops, rep, opsize16)

        # --- two-byte opcodes ---
        if op == 0x0F:
            op2 = buf[p]
            p += 1
            if 0x80 <= op2 <= 0x8F:
                p, rel = imm(p, 4, True)
                return done(p, JCC[op2 - 0x80], [("rel", (addr + p + rel) & 0xFFFFFFFF)])
            if 0x90 <= op2 <= 0x9F:
                p, _, rm = modrm(p, 1)
                return done(p, "setcc", [rm])
            if op2 in (0xB6, 0xB7, 0xBE, 0xBF):
                p, reg, rm = modrm(p, 1 if op2 in (0xB6, 0xBE) else 2)
                return done(p, "movzx" if op2 < 0xBE else "movsx", [("reg", reg, 4), rm])
            if op2 == 0xAF:
                p, reg, rm = modrm(p, w)
                return done(p, "imul", [("reg", reg, w), rm])
            if op2 in (0xA4, 0xAC, 0xBA):
                p, reg, rm = modrm(p, w)
                p, _ = imm(p, 1)
                return done(p, "other", [rm])
            if op2 in (0x31, 0xA2) or 0xC8 <= op2 <= 0xCF:
                return done(p, "other", [])
            if op2 in (0xA3, 0xA5, 0xAB, 0xAD, 0xB0, 0xB1, 0xB3, 0xBB, 0xBC, 0xBD, 0xC0, 0xC1) \
                    or 0x40 <= op2 <= 0x4F or op2 in (0x00, 0x01):
                p, reg, rm = modrm(p, w)
                return done(p, "other", [rm])
            raise DecodeError("0f %02x at %#x" % (op2, addr))

        # --- one-byte opcodes ---
        if op < 0x40 and (op & 7) < 6:
            mnem = ALU[op >> 3]
            k = op & 7
            if k in (0, 1, 2, 3):
                width = 1 if k in (0, 2) else w
                p, reg, rm = modrm(p, width)
                r = ("reg", reg, width)
                return done(p, mnem, [rm, r] if k < 2 else [r, rm])
            if k == 4:
                p, v = imm(p, 1)
                return done(p, mnem, [("reg", EAX, 1), ("imm", v)])
            p, v = imm(p, immw)
            return done(p, mnem, [("reg", EAX, w), ("imm", v)])
        if op < 0x40:  # push/pop seg, daa & co
            return done(p, "other", [])
        if 0x40 <= op <= 0x47:
            return done(p, "inc", [("reg", op - 0x40, w)])
        if 0x48 <= op <= 0x4F:
            return done(p, "dec", [("reg", op - 0x48, w)])
        if 0x50 <= op <= 0x57:
            return done(p, "push", [("reg", op - 0x50, 4)])
        if 0x58 <= op <= 0x5F:
            return done(p, "pop", [("reg", op - 0x58, 4)])
        if op in (0x60, 0x61):
            return done(p, "pusha" if op == 0x60 else "popa", [])
        if op == 0x68:
            p, v = imm(p, immw)
            return done(p, "push", [("imm", v)])
        if op == 0x6A:
            p, v = imm(p, 1, True)
            return done(p, "push", [("imm", v & 0xFFFFFFFF)])
        if op in (0x69, 0x6B):
            p, reg, rm = modrm(p, w)
            p, v = imm(p, immw if op == 0x69 else 1, True)
            return done(p, "imul3", [("reg", reg, w), rm, ("imm", v)])
        if 0x70 <= op <= 0x7F:
            p, rel = imm(p, 1, True)
            return done(p, JCC[op - 0x70], [("rel", (addr + p + rel) & 0xFFFFFFFF)])
        if op in (0x80, 0x81, 0x82, 0x83):
            width = 1 if op in (0x80, 0x82) else w
            p, reg, rm = modrm(p, width)
            if op == 0x81:
                p, v = imm(p, immw)
            else:
                p, v = imm(p, 1, op == 0x83)
                v &= 0xFFFFFFFF
            return done(p, ALU[reg], [rm, ("imm", v)])
        if op in (0x84, 0x85):
            width = 1 if op == 0x84 else w
            p, reg, rm = modrm(p, width)
            return done(p, "test", [rm, ("reg", reg, width)])
        if op in (0x86, 0x87):
            p, reg, rm = modrm(p, 1 if op == 0x86 else w)
            return done(p, "xchg", [rm, ("reg", reg, w)])
        if 0x88 <= op <= 0x8B:
            width = 1 if op in (0x88, 0x8A) else w
            p, reg, rm = modrm(p, width)
            r = ("reg", reg, width)
            return done(p, "mov", [rm, r] if op < 0x8A else [r, rm])
        if op in (0x8C, 0x8E):
            p, reg, rm = modrm(p, 2)
            return done(p, "other", [rm])
        if op == 0x8D:
            p, reg, rm = modrm(p, 4)
            return done(p, "lea", [("reg", reg, 4), rm])
        if op == 0x8F:
            p, reg, rm = modrm(p, 4)
            return done(p, "pop", [rm])
        if 0x90 <= op <= 0x97:
            return done(p, "nop" if op == 0x90 else "xchg", [])
        if op in (0x98, 0x99, 0x9B, 0x9C, 0x9D, 0x9E, 0x9F):
            return done(p, "cdq" if op == 0x99 else "other", [])
        if op in (0x9A, 0xEA):
            return done(p + 6, "other", [])
        if op in (0xA0, 0xA1, 0xA2, 0xA3):
            p, a = imm(p, 4)
            width = 1 if op in (0xA0, 0xA2) else w
            m = ("mem", None, None, 1, a, width)
            r = ("reg", EAX, width)
            return done(p, "mov", [r, m] if op < 0xA2 else [m, r])
        if 0xA4 <= op <= 0xAF and op not in (0xA8, 0xA9):
            names = {0xA4: "movsb", 0xA5: "movsd", 0xAA: "stosb", 0xAB: "stosd", 0xAE: "scasb"}
            return done(p, names.get(op, "other"), [])
        if op == 0xA8:
            p, v = imm(p, 1)
            return done(p, "test", [("reg", EAX, 1), ("imm", v)])
        if op == 0xA9:
            p, v = imm(p, immw)
            return done(p, "test", [("reg", EAX, w), ("imm", v)])
        if 0xB0 <= op <= 0xB7:
            p, v = imm(p, 1)
            return done(p, "mov", [("reg", op - 0xB0, 1), ("imm", v)])
        if 0xB8 <= op <= 0xBF:
            p, v = imm(p, immw)
            return done(p, "mov", [("reg", op - 0xB8, w), ("imm", v)])
        if op in (0xC0, 0xC1, 0xD0, 0xD1, 0xD2, 0xD3):
            width = 1 if op in (0xC0, 0xD0, 0xD2) else w
            p, reg, rm = modrm(p, width)
            if op in (0xC0, 0xC1):
                p, v = imm(p, 1)
                return done(p, SHIFT[reg], [rm, ("imm", v)])
            return done(p, SHIFT[reg], [rm, ("imm", 1) if op < 0xD2 else ("reg", ECX, 1)])
        if op == 0xC2:
            p, v = imm(p, 2)
            return done(p, "ret", [("imm", v)])
        if op == 0xC3:
            return done(p, "ret", [("imm", 0)])
        if op in (0xC4, 0xC5):
            p, reg, rm = modrm(p, 4)
            return done(p, "other", [rm])
        if op in (0xC6, 0xC7):
            width = 1 if op == 0xC6 else w
            p, reg, rm = modrm(p, width)
            p, v = imm(p, 1 if op == 0xC6 else immw)
            return done(p, "mov", [rm, ("imm", v)])
        if op == 0xC8:
            return done(p + 3, "other", [])
        if op in (0xC9, 0xCB, 0xCC, 0xCE, 0xCF):
            return done(p, "leave" if op == 0xC9 else ("int3" if op == 0xCC else "other"), [])
        if op == 0xCA:
            return done(p + 2, "other", [])
        if op == 0xCD:
            return done(p + 1, "other", [])
        if op in (0xD4, 0xD5):
            return done(p + 1, "other", [])
        if op in (0xD6, 0xD7):
            return done(p, "other", [])
        if 0xD8 <= op <= 0xDF:
            m = buf[p]
            if m >= 0xC0:
                return done(p + 1, "fpu", [])
            p, reg, rm = modrm(p, 4)
            return done(p, "fpu", [rm])
        if 0xE0 <= op <= 0xE3 or op == 0xEB:
            p, rel = imm(p, 1, True)
            t = (addr + p + rel) & 0xFFFFFFFF
            return done(p, "jmp" if op == 0xEB else "loop", [("rel", t)])
        if 0xE4 <= op <= 0xE7:
            return done(p + 1, "other", [])
        if op in (0xE8, 0xE9):
            p, rel = imm(p, 4, True)
            t = (addr + p + rel) & 0xFFFFFFFF
            return done(p, "call" if op == 0xE8 else "jmp", [("rel", t)])
        if 0xEC <= op <= 0xEF or op in (0xF4, 0xF5) or 0xF8 <= op <= 0xFD:
            return done(p, "other", [])
        if op in (0xF6, 0xF7):
            width = 1 if op == 0xF6 else w
            p, reg, rm = modrm(p, width)
            if reg in (0, 1):
                p, v = imm(p, 1 if op == 0xF6 else immw)
                return done(p, "test", [rm, ("imm", v)])
            return done(p, ("", "", "not", "neg", "mul", "imul1", "div", "idiv")[reg], [rm])
        if op in (0xFE, 0xFF):
            width = 1 if op == 0xFE else w
            p, reg, rm = modrm(p, width)
            name = ("inc", "dec", "call", "callf", "jmp", "jmpf", "push", "bad")[reg]
            return done(p, name if name != "call" else "calli", [rm])
        raise DecodeError("opcode %02x at %#x" % (op, addr))
