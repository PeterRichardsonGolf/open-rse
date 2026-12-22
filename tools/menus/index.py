"""A searchable index of one executable: its string literals, the code that points at them, its
functions and their calls. Standard library only.

What it finds, with no address of any build written down:
  - string literals of the data sections (a literal is a whole NUL-terminated run of printable text);
  - references to a literal from code: `push imm32`, `mov reg, imm32`, `mov [mem], imm32`;
  - pointers to a literal from the data sections (tables of names);
  - function starts and the call sites of each function, in code order.

Function starts are the targets of decoded calls plus the first byte after a run of padding that
follows a return or a jump. Code is decoded linearly from each start; an undecodable byte skips
one byte (data between functions).
"""

import bisect
import re
import struct

from emu import Image
from x86 import Decoder, DecodeError

PAD = (0x90, 0xCC)
_TEXT = re.compile(rb"[\x20-\x7e\t]{2,}\0")


class Index:
    def __init__(self, data):
        self.data = data
        self.img = Image(data)
        name, self.tv, self.tsize, raw, rsize = self.img.sections[0]
        self.tend = self.tv + rsize
        self.code = data[raw:raw + rsize]
        self.strings = {}          # text -> [va]
        self.string_at = {}        # va -> text
        self._scan_strings()
        self._sweep()

    # ---- strings ----
    def _scan_strings(self):
        for sec in self.img.sections[1:]:
            name, va, vsize, raw, rsize = sec
            if name not in (".rdata", ".data"):
                continue
            blob = self.data[raw:raw + rsize]
            for m in _TEXT.finditer(blob):
                a = va + m.start()
                t = m.group()[:-1].decode("latin1")
                self.strings.setdefault(t, []).append(a)
                self.string_at[a] = t

    def unique(self, text):
        """The one address of a literal, or None when it is absent or appears more than once."""
        v = self.strings.get(text)
        return v[0] if v and len(v) == 1 else None

    # ---- code ----
    def _padding_starts(self):
        """The first byte after a padding run that follows a ret or a jump."""
        code, tv = self.code, self.tv
        out = set()
        for m in re.finditer(rb"[\x90\xcc]+", code):
            s, e = m.start(), m.end()
            if e >= len(code) or s < 5:
                continue
            ends_flow = code[s - 1] == 0xC3 or code[s - 3] == 0xC2 or code[s - 5] == 0xE9 \
                or code[s - 2] == 0xEB
            if ends_flow:
                out.add(tv + e)
        return out

    def _decode_range(self, a, b, sites):
        dec = Decoder(self.img.read)
        while a < b:
            try:
                i = dec.decode(a)
            except (DecodeError, IndexError):
                a += 1
                continue
            sites.append(i)
            a = i.next

    def _sweep(self):
        starts = sorted(self._padding_starts())
        tv, tend = self.tv, self.tend
        insns = []
        bounds = starts + [tend]
        if not starts or starts[0] > tv:
            bounds = [tv] + bounds
        for k in range(len(bounds) - 1):
            self._decode_range(bounds[k], bounds[k + 1], insns)
        calls = {}
        for i in insns:
            if i.op == "call" and i.ops[0][0] == "rel" and tv <= i.ops[0][1] < tend:
                calls[i.ops[0][1]] = calls.get(i.ops[0][1], 0) + 1
        # a decoded call target is a function start, but not when it falls inside a longer
        # straight run of code that a padding start already owns: both are kept (a target
        # inside the body of a function is rare and harmless: it only ends that body early)
        self.starts = sorted(set(starts) | set(calls) | {tv})
        self._insns_by_start = {}
        # re-decode per function so a body is exactly [start, next start)
        bounds = self.starts + [tend]
        for k in range(len(self.starts)):
            body = []
            self._decode_range(bounds[k], bounds[k + 1], body)
            self._insns_by_start[self.starts[k]] = body
        self.callers = {}
        self.callees = {}
        for f, body in self._insns_by_start.items():
            cs = [(i.addr, i.ops[0][1]) for i in body if i.op == "call" and i.ops[0][0] == "rel"]
            self.callees[f] = cs
            for _, t in cs:
                self.callers.setdefault(t, []).append(f)
        self._refs = None

    def func_of(self, a):
        k = bisect.bisect_right(self.starts, a) - 1
        return self.starts[k] if k >= 0 else None

    def body(self, f):
        return self._insns_by_start.get(f, [])

    def end_of(self, f):
        k = bisect.bisect_right(self.starts, f)
        return self.starts[k] if k < len(self.starts) else self.tend

    def calls_of(self, f):
        """The call targets of a function in code order (a target repeats as often as it is called)."""
        return [t for _, t in self.callees.get(f, [])]

    def callers_of(self, f):
        return sorted(set(self.callers.get(f, [])))

    # ---- references ----
    def _build_refs(self):
        self._refs = {}
        for f, body in self._insns_by_start.items():
            for i in body:
                for o in i.ops:
                    if o[0] == "imm" and o[1] in self.string_at and i.op in ("push", "mov"):
                        self._refs.setdefault(o[1], []).append(i.addr)

    def code_refs(self, va):
        """The code addresses that load the address `va` as a constant."""
        if self._refs is None:
            self._build_refs()
        return self._refs.get(va, [])

    def funcs_using(self, text):
        """The functions that load a string literal, when the literal is unique; else []."""
        va = self.unique(text)
        if va is None:
            return []
        return sorted({self.func_of(a) for a in self.code_refs(va)})

    def data_pointers(self, va):
        """Data-section addresses that hold the 32-bit value `va`."""
        out = []
        pat = struct.pack("<I", va)
        for name, base, vsize, raw, rsize in self.img.sections[1:]:
            if name not in (".rdata", ".data"):
                continue
            blob = self.data[raw:raw + rsize]
            p = blob.find(pat)
            while p >= 0:
                if p % 4 == 0:
                    out.append(base + p)
                p = blob.find(pat, p + 1)
        return out


def _mask_insn(ix, i, raw):
    """The bytes of one instruction with every address-like constant zeroed (call and jump
    displacements, and 32-bit constants that point into the image)."""
    b = bytearray(raw)
    spots = []
    if i.op in ("call", "jmp") and i.ops and i.ops[0][0] == "rel" and i.size in (5,):
        spots.append(i.size - 4)
    elif i.op.startswith("j") and i.ops and i.ops[0][0] == "rel" and i.size == 6:
        spots.append(2)
    for o in i.ops:
        v = None
        if o[0] == "imm":
            v = o[1]
        elif o[0] == "mem":
            v = o[4]
        if v is None:
            continue
        v &= 0xFFFFFFFF
        if 0x400000 <= v < 0x1000000:
            pat = struct.pack("<I", v)
            p = bytes(raw).find(pat)
            if p >= 0:
                spots.append(p)
    for p in spots:
        b[p:p + 4] = b"\0\0\0\0"
    return bytes(b)


def fingerprint(ix, f):
    """A hash of a function's code that does not change when the code is linked at other
    addresses: the bytes up to the first `ret` past its furthest forward branch, address
    constants zeroed. Two builds that compile the same source give the same value."""
    import hashlib
    h = hashlib.sha1()
    last = f
    n = 0
    for i in ix.body(f):
        raw = ix.img.read(i.addr, i.size)
        h.update(_mask_insn(ix, i, raw))
        n += 1
        if i.op.startswith("j") and i.ops and i.ops[0][0] == "rel" and i.ops[0][1] > last:
            last = i.ops[0][1]
        if i.op == "ret" and i.next > last:
            break
    return h.hexdigest()[:16], n
