"""Find what tools/menus_extract.py needs in any build of the engine, without fixed addresses.

Every address the extractor reads is described by a recipe: a short rule that finds it from
something that does not move when the code is linked elsewhere. The recipes:

    ("fp", fp, deep)        the function whose code, with address constants zeroed, hashes to fp
                            (deep tells apart two functions that hash alike: it adds the hashes
                            of the functions it calls and of its class's virtual functions)
    ("uses", text)          the function that loads a string literal found once in the image
    ("caller", key)         the one function that calls the function `key`
    ("seq", key, i)         the i-th local callee of `key` (see Index.local_callees)
    ("callee", key, i)      the i-th distinct callee of `key`, in code order
    ("vt", key, slot)       the slot-th virtual function of the class `key` constructs
    ("rel", key, delta)     delta bytes into the function `key` (a branch table, a switch)
    ("dref", key, k)        the k-th distinct data address `key` loads as a constant
    ("tbl", text)           the table of pointers to a family of strings (the credits slides)

`resolve` evaluates a table of recipes in order (a recipe names earlier keys) and reports, per
key, the address or why it was not found. Nothing is guessed: a recipe that finds no function, or
more than one, gives None. `record` writes the table from a build whose addresses are known (the
pinned ones in menus_extract.py); the tests resolve it again on that build and compare.
"""

import hashlib
import re
import struct

import index as ixm

# Two singleton accessors have the same code: told apart by what is looked up through them
# (the colour table takes RSC_ keys, the string table the other keys)
SINGLETON_PREFIX = {"COLORS": "RSC_", "STRTAB": "KEY"}


class Resolver:
    def __init__(self, ix):
        self.ix = ix
        self.img = ix.img
        self.values = {}
        self.why = {}
        self._fp = None
        self._deep = {}

    # ---- fingerprints ----
    def fp_map(self):
        if self._fp is None:
            self._fp = {}
            for f in self.ix.starts:
                fp, n = ixm.fingerprint(self.ix, f)
                self._fp.setdefault(fp, []).append(f)
        return self._fp

    def vtable_of(self, f):
        """The address of the last virtual table a function stores into its object (the class's
        own, after any base class constructor stored theirs)."""
        img, last = self.img, None
        for i in self.ix.body(f):
            if i.op == "mov" and i.ops[0][0] == "mem" and i.ops[1][0] == "imm" and i.ops[0][4] == 0 \
                    and i.ops[0][1] is not None and img.mapped(i.ops[1][1]) and not img.is_code(i.ops[1][1]):
                v = img.u32(i.ops[1][1])
                if v and img.is_code(v):
                    last = i.ops[1][1]
        return last

    def vt_entries(self, vt, limit=64):
        out = []
        for k in range(limit):
            v = self.img.u32(vt + 4 * k)
            if not v or not self.img.is_code(v):
                break
            out.append(v)
        return out

    def deep(self, f):
        if f in self._deep:
            return self._deep[f]
        ix = self.ix
        h = hashlib.sha1()
        h.update(ixm.fingerprint(ix, f)[0].encode())
        for t in ix.calls_of(f):
            if ix.tv <= t < ix.tend:
                h.update(ixm.fingerprint(ix, t)[0].encode())
        vt = self.vtable_of(f)
        if vt:
            for e in self.vt_entries(vt):
                h.update(ixm.fingerprint(ix, e)[0].encode())
        self._deep[f] = h.hexdigest()[:16]
        return self._deep[f]

    # ---- helpers ----
    def local_callees(self, f, window=0x10000, max_callers=6):
        """The distinct callees of a function in code order that sit near it and have few callers:
        the functions of the same source file, not the library."""
        out = []
        for t in self.ix.calls_of(f):
            if t in out or t == f:
                continue
            if abs(t - f) < window and len(self.ix.callers_of(t)) <= max_callers and t not in self.library:
                out.append(t)
        return out

    library = frozenset()

    def data_refs(self, f):
        """The distinct data-section addresses a function loads as constants, in code order."""
        seen = []
        for i in self.ix.body(f):
            for o in i.ops:
                v = o[1] if o[0] == "imm" else (o[4] & 0xFFFFFFFF if o[0] == "mem" and o[1] is None else None)
                if v is not None and v not in seen and self.img.mapped(v) and not self.img.is_code(v):
                    seen.append(v)
        return seen

    def table_users(self, p, reach=0x40):
        """The functions that load a constant in [p - reach, p]."""
        if getattr(self, "_consts", None) is None:
            self._consts = {}
            for f in self.ix._insns_by_start:
                for r in self.data_refs(f):
                    self._consts.setdefault(r, set()).add(f)
        return sorted({f for r, fs in self._consts.items() if 0 <= p - r <= reach for f in fs})

    def singleton(self, fp, kind):
        """Among functions with the same code, the accessor whose result is used to look up RSC_
        keys (kind "RSC_") or other keys (kind "KEY"): the one called right before such a push."""
        ix = self.ix
        cands = self.fp_map().get(fp, [])
        score = {c: 0 for c in cands}
        for f, body in ix._insns_by_start.items():
            for k, i in enumerate(body):
                if i.op == "call" and i.ops[0][0] == "rel" and i.ops[0][1] in score:
                    for j in body[k + 1:k + 8]:
                        if j.op == "push" and j.ops[0][0] == "imm":
                            t = ix.string_at.get(j.ops[0][1])
                            if t and re.match(r"^[A-Z][A-Z0-9_]+$", t):
                                if t.startswith("RSC_") == (kind == "RSC_"):
                                    score[i.ops[0][1]] += 1
                                break
        ranked = sorted(score.items(), key=lambda kv: -kv[1])
        if len(ranked) >= 2 and ranked[0][1] > 0 and ranked[0][1] >= 3 * max(ranked[1][1], 1):
            return ranked[0][0], None
        return None, "no accessor stands out (%s)" % ranked[:3]

    # ---- one recipe ----
    def one(self, recipe):
        kind = recipe[0]
        ix = self.ix
        if kind == "fp":
            cands = self.fp_map().get(recipe[1], [])
            if len(cands) > 1 and len(recipe) > 2 and recipe[2]:
                cands = [c for c in cands if self.deep(c) == recipe[2]]
            if len(cands) == 1:
                return cands[0], None
            return None, "%d functions match" % len(cands)
        if kind == "fpnear":
            cands = self.fp_map().get(recipe[1], [])
            near = self.values.get(recipe[2])
            if near is None:
                return None, "needs %s" % recipe[2]
            cands = sorted(cands, key=lambda c: abs(c - near))
            if len(cands) >= 2 and abs(cands[0] - near) * 4 < abs(cands[1] - near):
                return cands[0], None
            return None, "%d functions match, none clearly next to %s" % (len(cands), recipe[2])
        if kind == "fpuse":
            return self.singleton(recipe[1], recipe[2])
        if kind == "uses":
            fs = ix.funcs_using(recipe[1])
            if len(fs) == 1:
                return fs[0], None
            return None, "literal %r: %s" % (recipe[1], "not unique in the image" if not ix.unique(recipe[1])
                                              else "%d functions use it" % len(fs))
        if kind == "tableuse":
            # a literal that only a table of name pointers holds: the one function that loads
            # the table's address (a constant at most 0x40 bytes before the pointer)
            va = ix.unique(recipe[1])
            ptrs = ix.data_pointers(va) if va else []
            if len(ptrs) != 1:
                return None, "literal %r: %d table entries" % (recipe[1], len(ptrs))
            fs = self.table_users(ptrs[0])
            if len(fs) == 1:
                return fs[0], None
            return None, "literal %r: %d functions load its table" % (recipe[1], len(fs))
        if kind == "secbase":
            for sec in self.img.sections:
                if sec[0] == recipe[1]:
                    return sec[1], None
            return None, "no section %s" % recipe[1]
        key = recipe[1]
        base = self.values.get(key)
        if base is None:
            return None, "needs %s" % key
        if kind == "caller":
            cs = ix.callers_of(base)
            return (cs[0], None) if len(cs) == 1 else (None, "%d callers" % len(cs))
        if kind == "seq":
            q = self.local_callees(base)
            return (q[recipe[2]], None) if recipe[2] < len(q) else (None, "only %d local callees" % len(q))
        if kind == "callee":
            q = []
            for t in ix.calls_of(base):
                if t not in q:
                    q.append(t)
            return (q[recipe[2]], None) if recipe[2] < len(q) else (None, "only %d callees" % len(q))
        if kind == "vt":
            vt = self.vtable_of(base)
            es = self.vt_entries(vt) if vt else []
            return (es[recipe[2]], None) if recipe[2] < len(es) else (None, "class has %d virtual functions" % len(es))
        if kind == "initend":
            a = base + 4
            while self.img.is_code(self.img.u32(a) or 0):
                a += 4
            return a, None
        if kind == "same":
            return base, None
        if kind == "rel":
            if len(recipe) > 3 and ixm.fingerprint(ix, base)[0] != recipe[3]:
                return None, "the function differs from the one the offset was taken in"
            return base + recipe[2], None
        if kind == "dref":
            d = self.data_refs(base)
            if recipe[2] >= len(d):
                return None, "only %d data references" % len(d)
            return d[recipe[2]] + (recipe[3] if len(recipe) > 3 else 0), None
        return None, "unknown recipe %r" % (kind,)

    def run(self, recipes):
        for key, recipe in recipes:
            v, why = self.one(recipe)
            self.values[key] = v
            if why:
                self.why[key] = why
        return self.values


def resolve(ix, recipes=None):
    """Resolve the recorded recipes on an indexed executable: (values, why), key -> address or
    None with the reason it was not found."""
    if recipes is None:
        from recipes import RECIPES as recipes
    r = Resolver(ix)
    # the library first (its recipes are the fingerprints), so local callees can leave it out
    lib = [(k, rc) for k, rc in recipes if k.startswith(("api.", "ctor.", "method."))]
    r.run(lib)
    r.library = frozenset(v for k, v in r.values.items() if v is not None)
    r.run([(k, rc) for k, rc in recipes if (k, rc) not in lib])
    return r.values, r.why
