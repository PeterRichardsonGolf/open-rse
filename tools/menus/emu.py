"""A path-following emulator for the menu build code of the original executable.

It is not a CPU. It walks one function from its entry, keeps the values it can know (immediates,
pointers into the image, pointers to `this` and to objects the code allocates, strings handed to the
string class), skips every call it has no hook for (popping that callee's arguments by reading the
callee's `ret N`), and records each call with its arguments. Branches it cannot decide fall through,
which in this compiler's code means "the object was created" and "the if-body runs". Loops whose
counters it knows run for real, so a loop over a table of widget descriptors creates every widget.

Values:
    int          a known 32-bit value
    Ptr(b, off)  a pointer into a symbolic object b ('this', 'heap3', 'stack' is concrete)
    Str(s, kind) a string the code built (kind: 'text' from the string class, 'file' after the
                 file finder resolved it, 'font')
    None         unknown
"""

import struct

from x86 import Decoder, DecodeError, EAX, ECX, EDX, EBX, ESP, EBP, ESI, EDI

MASK = 0xFFFFFFFF
STACK_TOP = 0x7F000000


class Ptr:
    __slots__ = ("base", "off")

    def __init__(self, base, off=0):
        self.base, self.off = base, off

    def __add__(self, k):
        return Ptr(self.base, self.off + k)

    def __eq__(self, o):
        return isinstance(o, Ptr) and o.base == self.base and o.off == self.off

    def __hash__(self):
        return hash((self.base, self.off))

    def __repr__(self):
        return "Ptr(%s%+#x)" % (self.base, self.off)


class Str:
    __slots__ = ("s", "kind")

    def __init__(self, s, kind="text"):
        self.s, self.kind = s, kind

    def __repr__(self):
        return "Str(%r,%s)" % (self.s, self.kind)


class VT:
    """The vtable pointer read from an object's first dword."""
    __slots__ = ("obj",)

    def __init__(self, obj):
        self.obj = obj

    def __repr__(self):
        return "VT(%r)" % (self.obj,)


class VMethod:
    __slots__ = ("obj", "slot")

    def __init__(self, obj, slot):
        self.obj, self.slot = obj, slot

    def __repr__(self):
        return "VMethod(%r,+%#x)" % (self.obj, self.slot)


class Image:
    """A PE image: virtual-address reads over its sections."""

    def __init__(self, data):
        self.data = data
        pe = struct.unpack_from("<I", data, 0x3C)[0]
        if data[pe:pe + 4] != b"PE\0\0":
            raise ValueError("not a PE file")
        nsec = struct.unpack_from("<H", data, pe + 6)[0]
        opt = pe + 24
        self.base = struct.unpack_from("<I", data, opt + 28)[0]
        optsize = struct.unpack_from("<H", data, pe + 20)[0]
        self.opt = opt
        self.sections = []
        for i in range(nsec):
            o = opt + optsize + 40 * i
            name = data[o:o + 8].rstrip(b"\0").decode("latin1")
            vsize, va, rsize, raw = struct.unpack_from("<IIII", data, o + 8)
            self.sections.append((name, self.base + va, vsize, raw, rsize))

    def section(self, name):
        for s in self.sections:
            if s[0] == name:
                return s
        raise KeyError(name)

    def offset(self, va):
        for _, v, vs, raw, rs in self.sections:
            if v <= va < v + rs:
                return raw + va - v
        return None

    def mapped(self, va):
        for _, v, vs, raw, rs in self.sections:
            if v <= va < v + max(vs, rs):
                return True
        return False

    def is_code(self, va):
        """Inside the first section (the code of the builds we read)."""
        _, v, vs, _, rs = self.sections[0]
        return v <= va < v + max(vs, rs)

    def read(self, va, n):
        o = self.offset(va)
        if o is None:
            return b""
        return self.data[o:o + n]

    def u32(self, va):
        b = self.read(va, 4)
        if len(b) < 4:
            # inside a section's zero-filled tail (bss)
            return 0 if self.mapped(va) else None
        return struct.unpack("<I", b)[0]

    def cstr(self, va, limit=512):
        o = self.offset(va)
        if o is None:
            return None
        end = self.data.find(b"\0", o, o + limit)
        if end < 0:
            return None
        s = self.data[o:end]
        if not all(32 <= c < 127 or c in (9,) for c in s):
            return None
        return s.decode("latin1")


class Emu:
    def __init__(self, image, hooks=None):
        self.img = image
        self.dec = Decoder(image.read)
        self.mem = {}           # address (int or Ptr) -> (value, width)
        self.hooks = hooks or {}  # call target -> function(emu, insn, args) -> eax
        self.argcount = {}      # call target -> stack bytes the callee pops (cached)
        self.cdecl_args = {}    # call target -> arg count for cdecl callees we know
        self.heap_n = 0
        self.events = []
        self.ctors = set()      # callees that return their `this` (constructors)
        self.inline = None      # predicate(target, ecx) -> walk into this callee too
        self.vmethods = {}      # (object name, vtable slot) -> (arg count, fn(emu, ecx, args) or None)
        self.depth = 0
        self.max_depth = 3      # how deep inlined callees may nest
        self.returns_this = set()  # inlined callees that return their `this` (composite constructors)
        self.real_vtables = False
        self.trace = set()        # addresses at which the registers are recorded (debugging)  # count a virtual call's arguments from its method's `ret N`

    # ---- memory ----
    def addr(self, op, regs):
        _, base, index, scale, disp, width = op
        a = disp & MASK if base is None else regs[base]
        if isinstance(a, VT) and index is None:
            return VMethod(a.obj, disp)
        if isinstance(a, Str):
            return a if disp == 0 and index is None else None
        if base is not None:
            if a is None:
                return None
            a = a + disp if isinstance(a, Ptr) else (a + disp) & MASK if isinstance(a, int) else None
        if index is not None:
            i = regs[index]
            if not isinstance(i, int) or a is None:
                return None
            a = a + i * scale if isinstance(a, Ptr) else (a + i * scale) & MASK
        return a

    def load(self, a, width=4):
        if a is None:
            return None
        if isinstance(a, VMethod):
            return a
        if isinstance(a, Str):
            return VT(a)       # an object we only know by name: its vtable
        hit = self.mem.get(a)
        if hit is not None:
            v, w = hit
            if w == width:
                return v
            if isinstance(v, int):
                return v & ((1 << (8 * width)) - 1)
            return None
        if isinstance(a, Ptr):
            if a.off == 0 and a.base != "stack":
                return VT(a)
            return None
        if isinstance(a, int) and self.img.mapped(a):
            b = self.img.read(a, width)
            if len(b) == width:
                return int.from_bytes(b, "little")
            return 0
        if isinstance(a, VT):
            return None
        return None

    def store(self, a, v, width=4):
        if a is None or isinstance(a, VMethod):
            return
        if isinstance(v, int):
            v &= (1 << (8 * width)) - 1
        self.mem[a] = (v, width)

    def new_heap(self):
        self.heap_n += 1
        return Ptr("heap%d" % self.heap_n)

    # ---- callee argument bytes ----
    def callee_pops(self, target):
        if target in self.argcount:
            return self.argcount[target]
        pops = 0
        a = target
        for _ in range(4000):
            try:
                i = self.dec.decode(a)
            except DecodeError:
                break
            if i.op == "ret":
                pops = i.ops[0][1]
                break
            if i.op == "jmp" and i.ops[0][0] == "rel":
                a = i.ops[0][1]      # a tail jump: the callee's ret is there
                continue
            a = i.next
        self.argcount[target] = pops
        return pops

    # ---- the walk ----
    def run(self, entry, this=None, args=(), max_steps=200000, regs=None, stop_at=None,
            stack_top=STACK_TOP):
        R = regs if regs is not None else [None] * 8
        R[ESP] = stack_top
        R[ECX] = this
        # arguments as pushed by a caller, then the return address
        for v in reversed(list(args)):
            R[ESP] -= 4
            self.store(R[ESP], v)
        R[ESP] -= 4
        self.store(R[ESP], 0xDEADBEEF)
        flags = None
        carry = None            # the carry a `neg` left, for an `sbb r, r` after it
        pc = entry
        last_call_esp = R[ESP]
        steps = 0
        while steps < max_steps:
            steps += 1
            if stop_at is not None and pc in stop_at:
                return R
            if pc in self.trace:
                self.events.append(("trace", pc, list(R)))
            try:
                i = self.dec.decode(pc)
            except DecodeError:
                self.events.append(("stop", pc, "decode"))
                return R
            op, ops = i.op, i.ops
            nxt = i.next

            def val(o):
                t = o[0]
                if t == "imm":
                    return o[1]
                if t == "reg":
                    if o[2] == 1 and o[1] >= 4:
                        # ah, ch, dh, bh: the second byte of eax..ebx
                        v = R[o[1] - 4]
                        return (v >> 8) & 0xFF if isinstance(v, int) else None
                    v = R[o[1]]
                    if o[2] == 1 and isinstance(v, int):
                        return v & 0xFF
                    if o[2] == 2 and isinstance(v, int):
                        return v & 0xFFFF
                    return v
                if t == "mem":
                    return self.load(self.addr(o, R), o[5])
                return None

            def put(o, v):
                if o[0] == "reg" and o[2] == 1 and o[1] >= 4:
                    r = o[1] - 4
                    if isinstance(R[r], int) and isinstance(v, int):
                        R[r] = (R[r] & ~0xFF00 & MASK) | ((v & 0xFF) << 8)
                    else:
                        R[r] = None
                elif o[0] == "reg":
                    if o[2] == 4:
                        R[o[1]] = v
                    elif isinstance(R[o[1]], int) and isinstance(v, int):
                        m = 0xFF if o[2] == 1 else 0xFFFF
                        R[o[1]] = (R[o[1]] & ~m & MASK) | (v & m)
                    elif isinstance(v, int):
                        # the upper bits are unknown; byte and word reads only see the low part
                        R[o[1]] = v & (0xFF if o[2] == 1 else 0xFFFF)
                    else:
                        R[o[1]] = None
                elif o[0] == "mem":
                    self.store(self.addr(o, R), v, o[5])

            if op == "mov":
                put(ops[0], val(ops[1]))
            elif op in ("movzx", "movsx"):
                v = val(ops[1])
                if isinstance(v, int) and op == "movsx":
                    bits = 8 * ops[1][-1] if ops[1][0] == "mem" else 8 * ops[1][2]
                    if v & (1 << (bits - 1)):
                        v = (v - (1 << bits)) & MASK
                put(ops[0], v)
            elif op == "lea":
                put(ops[0], self.addr(ops[1], R))
            elif op == "push":
                v = val(ops[0])
                R[ESP] -= 4
                self.store(R[ESP], v)
            elif op == "pop":
                v = self.load(R[ESP])
                R[ESP] += 4
                put(ops[0], v)
            elif op in ("add", "sub", "and", "or", "xor", "adc", "sbb"):
                a, b = val(ops[0]), val(ops[1])
                same = ops[0] == ops[1]
                r = None
                if op == "xor" and same:
                    r = 0
                elif op == "sbb" and same and carry is not None:
                    # `neg r; sbb r, r`: all ones when the value negated was not 0
                    r = MASK if carry else 0
                elif op == "sub" and same:
                    r = 0
                elif op == "or" and b == MASK and ops[0][0] == "reg":
                    r = MASK
                elif op == "and" and b == 0:
                    r = 0
                elif isinstance(a, int) and isinstance(b, int):
                    r = {"add": a + b, "sub": a - b, "and": a & b, "or": a | b,
                         "xor": a ^ b}.get(op)
                    if r is not None:
                        r &= MASK
                elif isinstance(a, Ptr) and isinstance(b, int) and op in ("add", "sub"):
                    r = a + (b if op == "add" else -_signed(b))
                put(ops[0], r)
                flags = ("res", r)
                carry = None
            elif op == "cmp":
                flags = ("cmp", val(ops[0]), val(ops[1]))
                carry = None
            elif op == "test":
                a, b = val(ops[0]), val(ops[1])
                if isinstance(a, int) and isinstance(b, int):
                    flags = ("res", a & b)
                elif ops[0] == ops[1] and a is not None and not isinstance(a, int):
                    flags = ("res", 1)   # a pointer or object we made: not null
                else:
                    flags = None
            elif op in ("inc", "dec"):
                a = val(ops[0])
                r = None
                if isinstance(a, int):
                    r = (a + (1 if op == "inc" else -1)) & MASK
                elif isinstance(a, Ptr):
                    r = a + (1 if op == "inc" else -1)
                put(ops[0], r)
                flags = ("res", r)
            elif op in ("neg", "not"):
                a = val(ops[0])
                put(ops[0], ((-a if op == "neg" else ~a) & MASK) if isinstance(a, int) else None)
                if op == "neg":
                    carry = (a != 0) if isinstance(a, int) else None
            elif op in ("shl", "sal", "shr", "sar"):
                a, b = val(ops[0]), val(ops[1])
                r = None
                if isinstance(a, int) and isinstance(b, int):
                    b &= 31
                    if op in ("shl", "sal"):
                        r = (a << b) & MASK
                    elif op == "shr":
                        r = a >> b
                    else:
                        r = (_signed(a) >> b) & MASK
                put(ops[0], r)
                flags = ("res", r)
            elif op in ("imul", "imul3"):
                if op == "imul3":
                    a, b = val(ops[1]), ops[2][1]
                else:
                    a, b = val(ops[0]), val(ops[1])
                put(ops[0], (a * b) & MASK if isinstance(a, int) and isinstance(b, int) else None)
            elif op == "cdq":
                a = R[EAX]
                R[EDX] = (MASK if a & 0x80000000 else 0) if isinstance(a, int) else None
            elif op in ("stosd", "stosb"):
                width = 4 if op == "stosd" else 1
                n = R[ECX] if i.rep else 1
                d = R[EDI]
                if isinstance(n, int) and d is not None and n < 0x10000:
                    for _ in range(n):
                        self.store(d, R[EAX] if width == 4 else (R[EAX] & 0xFF if isinstance(R[EAX], int) else None), width)
                        d = d + width if isinstance(d, Ptr) else (d + width) & MASK
                    R[EDI] = d
                    if i.rep:
                        R[ECX] = 0
                else:
                    R[EDI] = None
                    if i.rep:
                        R[ECX] = 0
            elif op in ("movsd", "movsb"):
                width = 4 if op == "movsd" else 1
                n = R[ECX] if i.rep else 1
                s, d = R[ESI], R[EDI]
                if isinstance(n, int) and s is not None and d is not None and n < 0x10000:
                    for _ in range(n):
                        v = self.load(s, width)
                        # a text stored byte by byte is copied byte by byte
                        if width == 4 and (v is None or self.mem.get(s, (0, 4))[1] == 1):
                            for q in range(4):
                                self.store(d + q, self.load(s + q, 1), 1)
                        else:
                            self.store(d, v, width)
                        s = s + width if isinstance(s, Ptr) else (s + width) & MASK
                        d = d + width if isinstance(d, Ptr) else (d + width) & MASK
                    R[ESI], R[EDI] = s, d
                else:
                    R[ESI] = R[EDI] = None
                if i.rep:
                    R[ECX] = 0
            elif op == "scasb" and i.rep == "repne":
                # a string's length: find the 0 from edi (al is 0), ecx counting down
                d, n = R[EDI], 0
                while n < 4096 and d is not None and self.load(d, 1) not in (0, None):
                    d = d + 1 if isinstance(d, Ptr) else (d + 1) & MASK
                    n += 1
                if d is not None and self.load(d, 1) == 0 and isinstance(R[ECX], int):
                    R[ECX] = (R[ECX] - n - 1) & MASK
                    R[EDI] = d + 1 if isinstance(d, Ptr) else (d + 1) & MASK
                else:
                    R[ECX] = R[EDI] = None
            elif op == "setcc" or op == "xchg" or op == "other" or op == "fpu":
                if ops and ops[0][0] == "reg":
                    put(ops[0], None)
                if op == "xchg":
                    R[EAX] = None
            elif op in ("nop", "int3", "leave"):
                if op == "leave":
                    R[ESP] = R[EBP]
                    R[EBP] = self.load(R[ESP])
                    R[ESP] = R[ESP] + 4 if isinstance(R[ESP], int) else None
            elif op.startswith("j") and op != "jmp" and op != "jmpf":
                taken = _cond(op, flags)
                if taken is True:
                    nxt = ops[0][1]
                # unknown or False: fall through
            elif op == "loop":
                pass
            elif op == "jmp":
                if ops[0][0] == "rel":
                    t = ops[0][1]
                    if t in self.hooks:
                        self._call(t, i, R, last_call_esp)
                        return R
                    nxt = t
                else:
                    # a switch's jump table (`jmp [reg*4 + table]`) whose index we know
                    t = val(ops[0]) if ops[0][0] == "mem" else None
                    if not (isinstance(t, int) and self.img.is_code(t)):
                        self.events.append(("stop", pc, "indirect jmp"))
                        return R
                    nxt = t
            elif op == "call":
                t = ops[0][1]
                self._call(t, i, R, last_call_esp)
                last_call_esp = R[ESP]
                flags = None
            elif op == "calli":
                target = val(ops[0])
                known = None
                if isinstance(target, VMethod) and isinstance(target.obj, Ptr):
                    known = self.vmethods.get((target.obj.base, target.slot))
                if known is not None:
                    n = known[0]
                elif isinstance(target, int) and self.img.is_code(target) and self.real_vtables:
                    # an object whose real vtable its constructor stored: the method's own `ret N`
                    n = self.callee_pops(target) // 4
                else:
                    # unknown method: it pops what was pushed since the last call
                    pushed = (last_call_esp - R[ESP]) if isinstance(R[ESP], int) and isinstance(last_call_esp, int) else 0
                    n = max(0, pushed // 4)
                args = [self.load(R[ESP] + 4 * k) for k in range(n)]
                ecx = R[ECX]
                self.events.append(("vcall", pc, target, ecx, args))
                R[ESP] += 4 * n
                R[EAX] = known[1](self, ecx, args) if known is not None and known[1] else None
                R[ECX] = R[EDX] = None
                last_call_esp = R[ESP]
                flags = None
            elif op == "ret":
                return R
            else:
                if ops and ops[0][0] == "reg":
                    put(ops[0], None)
            # keep VT arithmetic: [VT(obj)+slot] read becomes a method
            pc = nxt
        self.events.append(("stop", pc, "steps"))
        return R

    def _call(self, t, insn, R, last_call_esp):
        hook = self.hooks.get(t)
        if hook is not None:
            nargs, fn = hook
            args = [self.load(R[ESP] + 4 * k) for k in range(nargs)]
            ecx = R[ECX]
            ret = fn(self, insn, ecx, args)
            self.events.append(("call", insn.addr, t, ecx, args, ret))
            pops = self.callee_pops(t)
            R[ESP] += pops
            R[EAX] = ret
            R[ECX] = R[EDX] = None
            return
        pops = self.callee_pops(t)
        if self.inline is not None and self.depth < self.max_depth and self.inline(t, R[ECX]):
            args = [self.load(R[ESP] + 4 * k) for k in range(pops // 4)]
            self.events.append(("enter", insn.addr, t, R[ECX], args))
            saved = list(R)
            self.depth += 1
            try:
                sub = [None] * 8
                sub[EBX], sub[EBP], sub[ESI], sub[EDI] = R[EBX], R[EBP], R[ESI], R[EDI]
                # the callee's stack sits below ours
                self.run(t, this=R[ECX], args=args, regs=sub, stack_top=R[ESP] - 0x40)
            finally:
                self.depth -= 1
            R[:] = saved
            R[ESP] += pops
            R[EAX] = saved[ECX] if t in self.returns_this else None
            R[ECX] = R[EDX] = None
            self.events.append(("leave", insn.addr, t))
            return
        n = pops // 4
        if pops == 0 and t in self.cdecl_args:
            n = self.cdecl_args[t]
        args = [self.load(R[ESP] + 4 * k) for k in range(n)]
        self.events.append(("call", insn.addr, t, R[ECX], args, None))
        R[ESP] += pops
        R[EAX] = R[ECX] if t in self.ctors else None
        R[ECX] = R[EDX] = None


def _signed(v):
    return v - (1 << 32) if v & 0x80000000 else v


def _cond(op, flags):
    if flags is None:
        return None
    if flags[0] == "res":
        r = flags[1]
        if not isinstance(r, int):
            if r is not None and op in ("je", "jne"):
                return op == "jne"   # a pointer: non-zero
            return None
        z = r == 0
        s = bool(r & 0x80000000)
        return {"je": z, "jne": not z, "js": s, "jns": not s,
                "jle": z or s, "jg": not z and not s, "jl": s, "jge": not s}.get(op)
    _, a, b = flags
    if isinstance(a, Ptr) and isinstance(b, Ptr) and a.base == b.base:
        a, b = a.off & MASK, b.off & MASK
    if not (isinstance(a, int) and isinstance(b, int)):
        if op in ("je", "jne") and b == 0 and a is not None and not isinstance(a, int):
            return op == "jne"
        return None
    sa, sb = _signed(a), _signed(b)
    return {"je": a == b, "jne": a != b, "jb": a < b, "jae": a >= b, "jbe": a <= b, "ja": a > b,
            "jl": sa < sb, "jge": sa >= sb, "jle": sa <= sb, "jg": sa > sb}.get(op)
