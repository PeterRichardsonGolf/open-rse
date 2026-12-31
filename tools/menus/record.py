"""Write the recipe table (tools/menus/recipes.py) from the build whose addresses menus_extract.py
carries. A maintainer's tool: run it when the extractor learns a new address, then commit the
table. Each address gets the first recipe that finds it again in the same executable.

    python3 -I tools/menus/record.py --exe "<R6BO.exe>" --out tools/menus/recipes.py
    python3 -I tools/menus/record.py --game rogue_spear --exe "<RogueSpear.exe>" \\
        --out tools/menus/recipes_rogue_spear.py
"""

import argparse
import os
import pprint
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.dirname(HERE))

import menus_extract as mx  # noqa: E402
import index as ixm  # noqa: E402
from anchors import Resolver, SINGLETON_PREFIX  # noqa: E402

# One string literal per screen, found once in the image, that only the screen's code loads, and
# whether the function that loads it is the screen's constructor ("ctor") or a function the
# constructor calls ("build": the constructor is its one caller).
SCREEN_ANCHORS = {
    "main_menu": ("MMW_QUIT", "build"),
    "custom_mission": ("CMW_ELITE", "build"),
    "training": ("TRAIN_COURSES", "build"),
    "options": ("OMW_JOYSTICK_HELP", "code"),
    "planning_briefing": ("PMBW_CANCEL_PROMPT", "build"),
    "planning_intel": ("PMIW_CANCEL_PROMPT", "build"),
    "planning_roster": ("PMRW_MEDICAL_HELP", "build"),
    "planning_team": ("PMTW_PROMOTE_HELP", "build"),
    "planning_kit": ("PMKW_UNIFORM_ACCEPT", "build"),
    "planning_plan": ("LOAD_PP_INITIATE", "ctor"),
    "quick_menu": ("QMW_EXIT_TO_SYSTEM", "build"),
    "results": ("EGSW_STATUS_PROMPT", "build"),
    "select": ("SDW_CANCEL", "build"),
    "prompt": ("YNND_YES", "build"),
    "campaign": ("SPM_PROMPT_TEXT", "build"),
}


class Recorder:
    def __init__(self, exe):
        self.ix = ixm.Index(open(exe, "rb").read())
        self.R = Resolver(self.ix)
        self.pinned = dict(mx.slots())
        self.recipes = []             # [(key, recipe)] in resolution order
        self.byaddr = {}              # pinned address -> key
        self.fails = []
        self.hidden = {}
        self.deferred = []

    def add(self, key, recipe, addr=None):
        self.recipes.append((key, recipe))
        a = self.pinned.get(key) if addr is None else addr
        self.R.values[key] = a
        if a is not None and a in self.ix._insns_by_start:
            self.byaddr.setdefault(a, key)

    def fname(self, f, depth=0):
        """A key naming the function `f` of the pinned build by a recipe that finds it again."""
        if f in self.byaddr:
            return self.byaddr[f]
        ix, R = self.ix, self.R
        cands = []
        ctors = [k for k in R.values if k.endswith(".ctor") and R.values[k]]
        for ck in ctors:
            q = R.local_callees(R.values[ck])
            if f in q:
                cands.append(("seq", ck, q.index(f)))
        for ck in ctors:
            vt = R.vtable_of(R.values[ck])
            es = R.vt_entries(vt) if vt else []
            if f in es:
                cands.append(("vt", ck, es.index(f)))
        if depth < 2:
            for g in ix.callers_of(f):
                gk = self.fname(g, depth + 1)
                if gk:
                    seen = []
                    for t in ix.calls_of(g):
                        if t not in seen:
                            seen.append(t)
                    cands.append(("callee", gk, seen.index(f)))
        for rec in cands:
            got, _ = R.one(rec)
            if got == f:
                key = "%s:%s/%d" % rec
                if key not in self.hidden:
                    self.hidden[key] = f
                    self.add(key, rec, f)
                return key
        fp, _ = ixm.fingerprint(ix, f)
        if len(R.fp_map().get(fp, [])) == 1:
            key = "fp:%s" % fp
            if key not in self.hidden:
                self.hidden[key] = f
                self.add(key, ("fp", fp, ""), f)
            return key
        return None

    def function_slot(self, key, f):
        k = self.fname(f)
        if k is None:
            self.fails.append((key, "no recipe for the function at %#x" % f))
        elif k != key:
            self.add(key, ("same", k))

    def inner_slot(self, key, a):
        f = self.ix.func_of(a)
        k = self.fname(f)
        if k is None:
            self.fails.append((key, "no recipe for the function holding %#x" % a))
            return
        self.add(key, ("rel", k, a - f, ixm.fingerprint(self.ix, f)[0]))

    def data_slot(self, key, a):
        scr = key.split(".")[0]
        # the screen's own functions first: its named ones, then its class's virtual functions
        order = [k for k in self.R.values if k.startswith(scr + ".")]
        ck = scr + ".ctor"
        if ck in self.R.values and self.R.values[ck]:
            vt = self.R.vtable_of(self.R.values[ck])
            entries = self.R.vt_entries(vt) if vt else []
            near = [t for e in entries for t in self.ix.calls_of(e) if self.ix.tv <= t < self.ix.tend and abs(t - e) < 0x10000]
            for f in entries + near:
                k = self.fname(f)
                if k and k not in order:
                    order.append(k)
        order += list(self.R.values)
        for exact in (True, False):
            if not exact and ".site." not in key:
                break
            for k in order:
                f = self.R.values.get(k)
                if f is None or f not in self.ix._insns_by_start:
                    continue
                refs = self.R.data_refs(f)
                if exact and a in refs:
                    self.add(key, ("dref", k, refs.index(a)))
                    return
                if not exact:
                    near = [(a - r, r) for r in refs if 0 < a - r <= 0x40]
                    if near:
                        d, r = min(near)
                        self.add(key, ("dref", k, refs.index(r), d))
                        return
        # a helper the screen's paint calls, which no walk reads
        for pk in [k for k in self.R.values if k.startswith(scr + ".paint.") and self.R.values[k]]:
            for f in self.ix.calls_of(self.R.values[pk]):
                if not self.ix.tv <= f < self.ix.tend or a not in self.R.data_refs(f):
                    continue
                k = self.fname(f)
                if k:
                    self.add(key, ("dref", k, self.R.data_refs(f).index(a)))
                    return
        self.fails.append((key, "no function loads %#x" % a))


def prune(recipes, wanted):
    """Keep the recipes a wanted key needs, directly or through the keys they name."""
    by = dict(recipes)
    need = set()

    def want(k):
        if k in need or k not in by:
            return
        need.add(k)
        r = by[k]
        if r[0] in ("caller", "seq", "callee", "vt", "rel", "dref", "same", "fpnear", "initend"):
            want(r[1] if r[0] != "fpnear" else r[2])

    for k in wanted:
        want(k)
    # the library is read before the screens: every one of its recipes stays
    return [(k, r) for k, r in recipes if k in need or k.startswith(("api.", "ctor.", "method."))]


def record(exe, game="black_ops"):
    mx.use_game(game)
    if game == "rogue_spear":
        from rogue_spear_addresses import ADDRESSES
        mx.configure(ADDRESSES)
    rc = Recorder(exe)
    ix, R, pinned = rc.ix, rc.R, rc.pinned
    fpm = R.fp_map()
    api_keys = [k for k, _ in mx.slots() if k.startswith(("api.", "ctor.", "method.")) and k != "api.APP"]
    for k in api_keys:
        a = pinned[k]
        fp, _ = ixm.fingerprint(ix, a)
        same = fpm[fp]
        if len(same) == 1:
            rc.add(k, ("fp", fp, ""))
            continue
        deep = R.deep(a)
        if len([f for f in same if R.deep(f) == deep]) == 1:
            rc.add(k, ("fp", fp, deep))
        elif k == "method.fade_enable":
            rc.deferred.append(k)
        elif k[4:] in SINGLETON_PREFIX:
            rc.add(k, ("fpuse", fp, SINGLETON_PREFIX[k[4:]]))
        else:
            rc.fails.append((k, "%d functions share its code" % len(same)))
            R.values[k] = a
    for k in rc.deferred:
        # trivial setters next to the others of their group: the one nearest a sibling found by its code
        fp, _ = ixm.fingerprint(ix, pinned[k])
        rc.add(k, ("fpnear", fp, "method.fade_ms"))
    R.library = frozenset(pinned[k] for k in api_keys)
    for sc in mx.SCREENS:
        n, c = sc["name"], sc["ctor"]
        if n not in SCREEN_ANCHORS:
            continue
        text, role = SCREEN_ANCHORS[n]
        if role == "code":
            # found by its own code: a later build's options text builder reads as two functions,
            # so what calls it cannot be told there
            rc.add(n + ".ctor", ("fp", ixm.fingerprint(ix, c)[0], ""))
            continue
        hosts = ix.funcs_using(text)
        kind = "uses"
        if not hosts:
            hosts = R.table_users(ix.data_pointers(ix.unique(text))[0]) if ix.unique(text) and len(ix.data_pointers(ix.unique(text))) == 1 else []
            kind = "tableuse"
        if len(hosts) != 1:
            rc.fails.append((n + ".ctor", "anchor %r: %d functions" % (text, len(hosts))))
            continue
        if role == "ctor":
            assert hosts[0] == c, (n, hex(hosts[0]))
            rc.add(n + ".ctor", (kind, text))
        else:
            assert ix.callers_of(hosts[0]) == [c], (n, [hex(x) for x in ix.callers_of(hosts[0])])
            rc.add(n + ".host", (kind, text), hosts[0])
            rc.add(n + ".ctor", ("caller", n + ".host"))
    rc.add("static.lo", ("secbase", ".data"))
    rc.add("static.hi", ("initend", "static.lo"))
    done = {k for k, _ in rc.recipes}
    for key, a in mx.slots():
        if key in done or key in api_keys or key.startswith("static."):
            continue
        if key == "options.table":
            # by its place after the options page's own function, for the same reason
            rc.add(key, ("rel", "options.func", a - pinned["options.func"], ixm.fingerprint(ix, pinned["options.func"])[0]))
        elif key == "api.APP" or ".places." in key or ".table." in key or ".slides." in key:
            rc.data_slot(key, a)
        elif a in ix._insns_by_start:
            rc.function_slot(key, a)
        elif ix.img.is_code(a):
            rc.inner_slot(key, a)
        else:
            rc.data_slot(key, a)
    return rc


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--out")
    ap.add_argument("--game", default="black_ops", choices=mx.GAMES)
    a = ap.parse_args()
    rc = record(a.exe, a.game)
    print("%d recipes, %d unrecorded" % (len(rc.recipes), len(rc.fails)))
    for k, why in rc.fails:
        print("  unrecorded", k, why)
    rc.recipes = prune(rc.recipes, [k for k, _ in mx.slots()])
    print("%d recipes kept" % len(rc.recipes))
    if a.out:
        with open(a.out, "w") as f:
            of = "" if a.game == "black_ops" else " (%s)" % a.game
            f.write('"""The recipes tools/menus/anchors.py resolves%s, written by tools/menus/record.py. Do not edit."""\n\n' % of)
            f.write("RECIPES = ")
            f.write(pprint.pformat(rc.recipes, width=110, compact=True))
            f.write("\n")
