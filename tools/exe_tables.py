#!/usr/bin/env python3
"""Read the small tables of the user's own game program into a cache file the engine reads.

    python3 -I tools/exe_tables.py --exe "<game>/R6BO.exe" [--out FILE] [--check]

Writes `$XDG_CACHE_HOME/open-rse/<sha256 of the program>/tables.toml` (beside the menus file
tools/menus_extract.py writes) with what the engine used to keep as constants:

  [splash]      the default loading, debrief-fail and debrief-win pictures, the default splash list
  [music]       the sound files of the music folder, and the track ranges of the three music calls
  [credits]     the credits slides and how long each stays
  [missions]    the custom mission types (string key and file extension)
  [tutorials]   the training groups' string keys, in the order the program lists them

Nothing here is a fixed address: every table is found by a string the program holds once (and the
code or the data that points at it) and checked by its structure. A table the tool cannot find in
a build is left out of the file (never guessed); the engine then keeps its own fallback for it.
Standard library only (`python3 -I` does not see user-installed packages).

This is the developer's second opinion: the game and the launcher make the same file themselves
(src/menus_make/tables.rs) and never run it. A change to a finder is made in both.
"""

import argparse
import hashlib
import os
import re
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "menus"))

from index import Index  # noqa: E402


def cache_path(sha):
    """`$XDG_CACHE_HOME/open-rse/<sha256>/tables.toml`, beside the menus file"""
    base = os.environ.get("XDG_CACHE_HOME", "")
    if not os.path.isabs(base):
        base = os.path.join(os.path.expanduser("~"), ".cache")
    return os.path.join(base, "open-rse", sha, "tables.toml")


# ---------------------------------------------------------------- finders (each takes an Index)

def literals(ix, pattern, flags=re.I):
    """The string literals matching `pattern`, as (address, text) in address order"""
    rx = re.compile(pattern, flags)
    return sorted((a, s) for a, s in ix.string_at.items() if rx.search(s))


def splash(ix):
    """The default picture names (the loading screen's, and the debrief's for a lost and a won
    mission) and the default splash list. A name found twice, or not at all, is left out."""
    out = {}

    def one(pattern, need_ref):
        hits = [(a, s) for a, s in literals(ix, pattern) if len(ix.strings.get(s, [])) == 1]
        if need_ref:
            # the picture the code loads by name, not one only a table of names points at
            hits = [(a, s) for a, s in hits if len(ix.code_refs(a)) == 1]
        return hits[0][1] if len(hits) == 1 else None

    loading = one(r"_loading\.bmp$", True)
    fail = one(r"_DbFail\.bmp$", True)
    win = one(r"_DbWin\.bmp$", True)
    # the debrief's two pictures are chosen in one function
    if fail and win:
        f1 = ix.funcs_using(fail)
        f2 = ix.funcs_using(win)
        if not f1 or f1 != f2:
            fail = win = None
    for k, v in (("loading", loading), ("fail", fail), ("win", win)):
        if v:
            out[k] = v
    lists = [s for _, s in literals(ix, r"^\w+\.spl$") if len(ix.strings.get(s, [])) == 1]
    default = [s for s in lists if re.match(r"default", s, re.I)]
    if len(default) == 1:
        out["default_list"] = default[0]
    test = [s for s in lists if re.match(r"test", s, re.I)]
    if len(test) == 1:
        out["test_list"] = test[0]
    return out


def music(ix):
    """The sound files of the music folder and the three music calls' ranges.

    The music folder's files are named by a table of pointers to `\\trackNN.wav`, entry NN at
    base + 4 * NN. The one function that loads that base is the music director; the functions that
    call it are the three music calls, each loading two settings (the first and the last track it
    picks from) and pushing a priority. The settings' values are the stores of the settings
    constructor. The call the planning screen's function makes is the planning music; of the other
    two, the one whose range lies in the sound files is the sting, the other the game's music."""
    out = {}
    wavs = {}
    for a, s in literals(ix, r"^\\track(\d+)\.wav$"):
        if len(ix.strings.get(s, [])) == 1:
            wavs[int(re.search(r"\d+", s).group())] = a
    if not wavs:
        return out
    out["wav_tracks"] = sorted(wavs)
    bases = set()
    for n, a in wavs.items():
        ptrs = ix.data_pointers(a)
        if len(ptrs) == 1:
            bases.add(ptrs[0] - 4 * n)
    if len(bases) != 1:
        return out
    base = bases.pop()
    directors = set()
    for f, body in ix._insns_by_start.items():
        for i in body:
            for o in i.ops:
                v = o[1] if o[0] == "imm" else (o[4] & 0xFFFFFFFF if o[0] == "mem" else None)
                if v == base:
                    directors.add(f)
    if len(directors) != 1:
        return out
    calls = {}
    for w in ix.callers_of(directors.copy().pop()):
        body = ix.body(w)
        disps = [i.ops[1][4] for i in body if i.op == "mov" and i.ops[0][0] == "reg" and i.ops[1][0] == "mem"
                 and i.ops[1][1] == 0 and i.ops[1][4] >= 0x100 and i.ops[1][5] == 4]
        prio = [i.ops[0][1] for i in body if i.op == "push" and i.ops[0][0] == "imm"]
        if len(disps) == 2 and len(prio) == 1:
            calls[w] = (sorted(disps), prio[0])
    if len(calls) != 3:
        return out
    wanted = {d for ds, _ in calls.values() for d in ds}
    stores = settings_stores(ix, wanted)
    if stores is None:
        return out
    ranges = {w: (stores[ds[0]], stores[ds[1]]) for w, (ds, _) in calls.items()}
    # the planning screen's own function (it names its plan file) calls the planning music
    planning = []
    for w in calls:
        for c in ix.callers_of(w):
            names = {ix.string_at[o[1]] for i in ix.body(c) for o in i.ops if o[0] == "imm" and o[1] in ix.string_at}
            if any(re.search(r"\.pln$", s, re.I) for s in names):
                planning.append(w)
                break
    if len(planning) != 1:
        return out
    # of the other two, the sting picks from sound files, the game's music from the disc
    rest = [w for w in calls if w != planning[0]]
    sting = [w for w in rest if all(n in wavs for n in range(ranges[w][0], ranges[w][1] + 1))]
    if len(sting) != 1:
        return out
    game = [w for w in rest if w != sting[0]][0]
    out["sting"] = list(ranges[sting[0]])
    out["planning"] = list(ranges[planning[0]])
    out["game"] = list(ranges[game])
    return out


def settings_stores(ix, disps):
    """The value each of `disps` is set to by the one function that sets all of them (the
    settings constructor), as {disp: value}; None when no function or several do. The values are
    the immediates stored, or the constant a register was given a few instructions before (the
    constructor is straight-line code)."""
    found = []
    for f, body in ix._insns_by_start.items():
        got = {}
        regs = {}
        for i in body:
            if i.op == "call":
                for r in (0, 1, 2):
                    regs.pop(r, None)
                continue
            if i.op == "mov" and i.ops[0][0] == "mem" and i.ops[0][4] in disps and i.ops[0][5] == 4:
                v = i.ops[1][1] if i.ops[1][0] == "imm" else (regs.get(i.ops[1][1]) if i.ops[1][0] == "reg" else None)
                got.setdefault(i.ops[0][4], []).append(v)
            if i.ops and i.ops[0][0] == "reg":
                r = i.ops[0][1]
                if i.op == "mov" and i.ops[1][0] == "imm":
                    regs[r] = i.ops[1][1]
                elif i.op == "xor" and i.ops[1] == i.ops[0]:
                    regs[r] = 0
                elif i.op in ("push", "cmp", "test"):
                    pass
                else:
                    regs.pop(r, None)
        if set(got) == set(disps) and all(len(v) == 1 and v[0] is not None for v in got.values()):
            found.append({d: v[0] for d, v in got.items()})
    return found[0] if len(found) == 1 else None


def _slide_count(ix, table):
    """How many names a table of slide pictures holds: pointers to names alike but for their digits"""
    img = ix.img
    first = img.cstr(img.u32(table) or 0) or ""
    shape = re.sub(r"\d", "#", first)
    n = 0
    while True:
        name = img.cstr(img.u32(table + 4 * n) or 0)
        if not name or re.sub(r"\d", "#", name) != shape:
            return n
        n += 1


def _times_run(img, va):
    """How many durations follow one another from `va`"""
    n = 0
    while _looks_like_times(img, va + 4 * n, 1):
        n += 1
    return n


def credits(ix):
    """The credits slides. The program keeps its slide pictures as tables of pointers to names
    `credits_N.bmp` (a short list and a longer one, laid one after the other) and the times, in
    milliseconds, as tables of numbers; the one function that loads the tables holds both.

    The number of slides of a list is the length of its table of times (a list's names end where the
    next list's begin), so a name whose pointer is broken does not cut the list short: that slide
    keeps its time and has no name (it shows no picture)."""
    img = ix.img
    names = set()
    for a, s in literals(ix, r"^credits_\d+\.bmp$"):
        names.update(ix.data_pointers(a))
    if not names:
        return {}
    best = []
    for f, body in ix._insns_by_start.items():
        seen = []
        for i in body:
            for o in i.ops:
                v = o[1] if o[0] == "imm" else (o[4] & 0xFFFFFFFF if o[0] == "mem" and o[1] is None else None)
                if v is not None and v not in seen and img.mapped(v) and not img.is_code(v):
                    seen.append(v)
        mine = [v for v in seen if v in names]
        if mine:
            best.append((len(mine), f, seen))
    best.sort(reverse=True)
    if not best or (len(best) > 1 and best[1][0] == best[0][0]):
        return {}
    seen = best[0][2]
    starts = sorted(v for v in seen if v in names)
    # one table of times for each list of names, and no other table of numbers
    times = sorted(v for v in seen if v not in names and img.u32(v) is not None and not img.cstr(img.u32(v) or 0)
                   and _looks_like_times(img, v, 1))
    if len(starts) > 2 or not starts or len(times) != len(starts):
        return {}
    counts = []
    for k, (st, tt) in enumerate(zip(starts, times)):
        have = _slide_count(ix, st)
        n = _times_run(img, tt)
        if k + 1 < len(starts):
            n = min(n, (starts[k + 1] - st) // 4)
        if have == 0 or n < have:
            return {}
        counts.append(n)
    out = {}
    for key, st, tt, n in zip(("short", "long"), starts, times, counts):
        slides = []
        for k in range(n):
            name = img.cstr(img.u32(st + 4 * k) or 0)
            slides.append({"bitmap": re.sub(r"\.bmp$", "", name, flags=re.I) if name and re.match(r"^credits_\d+\.bmp$", name, re.I) else "",
                           "ms": img.u32(tt + 4 * k)})
        out[key] = slides
    return out


def _looks_like_times(img, va, n):
    """A table of `n` durations: each number is whole tenths of a second, in milliseconds"""
    vals = [img.u32(va + 4 * k) for k in range(n)]
    return all(v is not None and 1000 <= v <= 600000 and v % 100 == 0 for v in vals)


def missions(ix):
    """The custom mission types. Two forms are known.

    Later builds hold a search pattern for each type's mission files (`*_asl.asl`) in a run of the
    pool, and a string key for each type (`CMW_ASSAULT`) in another, both in the order of the list
    the screen shows (the last first). A key belongs to a pattern when the extension's letters are
    among its letters, in order; the types are the one way of pairing patterns with keys that keeps
    both runs in the same order.

    Rogue Spear holds a plain pattern (`*.tht`) next to `*.mis`, and its keys are `SPM_*`: a pattern
    belongs to the one key (not a tooltip's or a help's) the extension's letters fit.

    Anything less certain is left out."""
    found = missions_later(ix)
    return found or missions_plain(ix)


def _fits(ext, word):
    it = iter(re.sub(r"[^a-z]", "", word.lower()))
    return all(c in it for c in ext)


def missions_later(ix):
    exts = []
    for a, s in literals(ix, r"^\*_\w+\.\w+$"):
        m = re.match(r"^\*_(\w+)\.\1$", s)
        if m and len(ix.strings.get(s, [])) == 1:
            exts.append((a, m.group(1)))
    keys = [(a, s) for a, s in literals(ix, r"^CMW_[A-Z_]+$", 0) if len(ix.strings.get(s, [])) == 1]
    found = []

    def pick(k, last, chosen):
        if k == len(exts):
            found.append(list(chosen))
            return
        for a, key in keys:
            if a > last and _fits(exts[k][1], key[4:]):
                chosen.append(key)
                pick(k + 1, a, chosen)
                chosen.pop()

    pick(0, 0, [])
    if not exts or len(found) != 1:
        return {}
    pairs = list(zip(found[0], (e for _, e in exts)))
    return {"types": [{"key": k, "ext": e} for k, e in reversed(pairs)]}


def missions_plain(ix):
    order = sorted(ix.string_at)
    keys = [s for _, s in literals(ix, r"^SPM_[A-Z_]+$", 0)
            if len(ix.strings.get(s, [])) == 1 and not re.search(r"_(TT|HELP)$", s)]
    types = []
    for k, a in enumerate(order):
        m = re.match(r"^\*\.([a-z]{3})$", ix.string_at[a])
        if not m or m.group(1) == "mis" or len(ix.strings.get(ix.string_at[a], [])) != 1:
            continue
        near = [ix.string_at[order[j]] for j in (k - 1, k + 1) if 0 <= j < len(order)]
        if "*.mis" not in near:
            continue
        fit = [key for key in keys if _fits(m.group(1), key[4:])]
        if len(fit) == 1:
            types.append({"key": fit[0], "ext": m.group(1)})
    return {"types": types} if types else {}


def tutorials(ix):
    """The training groups' string keys, as the program lists them (the pool holds them last
    group first)"""
    keys = [s for _, s in literals(ix, r"^TUT_GRP_[A-Z_]+$", 0) if len(ix.strings.get(s, [])) == 1]
    return {"groups": list(reversed(keys))} if keys else {}


FINDERS = (("splash", splash), ("music", music), ("credits", credits), ("missions", missions),
           ("tutorials", tutorials))


# ---------------------------------------------------------------- toml

def toml_value(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, str):
        esc = v.replace("\\", "\\\\").replace('"', '\\"')
        esc = "".join(c if ord(c) >= 0x20 and ord(c) != 0x7F else "\\u%04x" % ord(c) for c in esc)
        return '"' + esc + '"'
    if isinstance(v, list):
        return "[" + ", ".join(toml_value(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{ " + ", ".join("%s = %s" % (k, toml_value(x)) for k, x in v.items()) + " }"
    raise TypeError(v)


def write_toml(path, sha, name, tables):
    lines = ["# Generated from the user's own program file. Do not commit.", "",
             "[source]", "exe_sha256 = %s" % toml_value(sha), "build = %s" % toml_value(name), ""]
    for sec, body in tables.items():
        lines.append("[%s]" % sec)
        for k, v in body.items():
            lines.append("%s = %s" % (k, toml_value(v)))
        lines.append("")
    text = "\n".join(lines)
    text = text.encode("utf-8", "replace").decode("utf-8")
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    tmp = "%s.%d.tmp" % (path, os.getpid())
    try:
        with open(tmp, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        os.replace(tmp, path)
    finally:
        if os.path.exists(tmp):
            os.remove(tmp)


class Unreadable(Exception):
    """The file is not a program the tool can walk"""


def extract(data):
    """Every table found in this program: {section: {key: value}}. A finder that fails drops only
    its own table; a file the reader cannot walk raises `Unreadable` (no table is made from it)."""
    try:
        ix = Index(data)
    except Exception as e:  # not a PE file, or one the reader cannot walk
        raise Unreadable("the program cannot be read (%s: %s)" % (type(e).__name__, e)) from e
    out = {}
    for name, fn in FINDERS:
        try:
            got = fn(ix)
        except Exception as e:
            print("%s: not read (%s: %s)" % (name, type(e).__name__, e), file=sys.stderr)
            continue
        if got:
            out[name] = got
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--exe", required=True, help="the game's program file (R6BO.exe, RogueSpear.exe, ...)")
    where = ap.add_mutually_exclusive_group()
    where.add_argument("--out", help="the file to write (default: $XDG_CACHE_HOME/open-rse/<sha256 of the program>/tables.toml)")
    where.add_argument("--cache", help="the cache folder to write <sha256 of the bytes read>/tables.toml in")
    ap.add_argument("--check", action="store_true", help="print which tables were found")
    args = ap.parse_args(argv)
    with open(args.exe, "rb") as f:
        data = f.read()
    sha = hashlib.sha256(data).hexdigest()
    try:
        tables = extract(data)
    except Unreadable as e:
        print("%s: %s" % (os.path.basename(args.exe).encode("utf-8", "replace").decode("utf-8"), e), file=sys.stderr)
        return 2
    out = args.out or (os.path.join(args.cache, sha, "tables.toml") if args.cache else cache_path(sha))
    write_toml(out, sha, os.fsencode(os.path.basename(args.exe)).decode("utf-8", "replace"), tables)
    print("wrote %s" % out)
    if args.check:
        for name, _ in FINDERS:
            print("%-10s %s" % (name, ", ".join(tables[name]) if name in tables else "not found"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
