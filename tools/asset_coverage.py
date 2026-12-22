#!/usr/bin/env python3 -I
"""Which of the original's asset files does the engine really use?

    python3 -I tools/asset_coverage.py                 summary table, full list under ~/.cache/rr-audit/
    python3 -I tools/asset_coverage.py --check         fail if UNUSED grew past tools/asset_coverage_baseline.txt
    python3 -I tools/asset_coverage.py --write-baseline   record the current UNUSED counts as the baseline
    python3 -I tools/asset_coverage.py --by-layer      also count each mod layer's files

Inventory: every file of the Black Ops install's data/ and mods/<name>/ (a mod mirrors data/), plus its
music/, matched by lower-cased path under the root. The layers are the engine's (src/gamedata.rs, the
menus' set): the mods ModsSettings.txt lists (by upper-case folder name, the last first: an unconfirmed
assumption), mods/Black Ops, mods/Take Down, mods/Rainbow Six, then data/. The topmost copy of a path is the
one classified below. Any other copy is SHADOWED when a higher layer overrides it, or INACTIVE_MOD when its
mod is not searched at all (UI #n, VA #n, Black Thorn US, MP extras...); neither counts as UNUSED.
--by-layer counts every layer's files by class. The winning files are classified:

  CODE    its name is a string literal in non-test code under src/ (a "{}" pattern counts when it
          keeps at least four fixed letters apart from its extension), or
  DATA    its name is inside another original file that the engine reads (maps' texture lists, kits'
          models, .ass/.stp sounds, menus.toml...), that file being itself CODE, DATA or a kind the
          engine lists from its folder, and its extension having a reader in src/, or
  UNUSED  neither.

DATA is an upper bound: a name matches a whole token of the referrer, compared without case and
extension, so a common word in a text file can claim a file by accident. The numbers err towards
"used". Test code, test cards (src/testrun*.rs) and src/bin/ do not count as use.

Needs only the standard library. Writes nothing inside the repo (except --write-baseline).
"""

import argparse
import json
import os
import re
import sys
import time

sys.dont_write_bytecode = True

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
DEFAULT_BASELINE = os.path.join(HERE, "asset_coverage_baseline.txt")
DEFAULT_INSTALL = os.path.expanduser("~/Games/R6BlackOps/pfx/drive_c/Games/Rainbow Six Black Ops")
DEFAULT_MENUS = os.path.expanduser("~/Games/R6BlackOps/rogue-reborn/data/menus.toml")
DEFAULT_OUT = os.path.expanduser("~/.cache/rr-audit")

CODE, DATA, UNUSED = "CODE", "DATA", "UNUSED"
# A file a higher layer overrides (the engine never reads it), and a file of a mod the engine does not
# search (not listed in ModsSettings.txt, not a campaign mod): neither is an original left unused
SHADOWED, INACTIVE_MOD = "SHADOWED", "INACTIVE_MOD"
CLASSES = [CODE, DATA, UNUSED, SHADOWED, INACTIVE_MOD]
CATEGORIES = ["textures", "shell art", "fonts", "sounds", "music", "video", "models",
              "animations", "string tables", "map data", "data tables"]

# Files the engine lists from a folder instead of naming (levels, missions, kit lists)
ENUMERATED = {"map", "mis", "mdf", "pln", "wpn", "eq"}
# Not referrers: media (their bytes hold no names) and the player's own state
MEDIA = {"rsb", "tga", "bmp", "wav", "ogg", "mpg", "bik", "avi", "png", "jpg"}
# Files that describe textures but do not use them (Rommel.CXP lists the properties of ~all of them)
NOT_REFERRERS = {"cxp"}
SKIP_DIRS = {"save", "temp", "replay"}
SKIP_EXT = {"sav", "bak", "log", "dll", "exe", "ini", "asi", "dat"}
# Folders the engine reads by listing them and parsing the names, not by literal: (path regex, the
# source file that does it, a word that must still be in that file). The tool checks the file.
# A regex with a group also needs that group (the template's name) to be a literal in the code.
FOLDER_READERS = [
    (r"^music/track\d+\.ogg$|^sound/music/track\d+\.wav$", "src/music.rs", "track"),
    (r"^sound/[^/]+/t[mf]_(.+)\.wav$", "src/voice.rs", "KINDS"),
]
# Files the engine reads by the name a mission, hunt roster or plan gives, so their extension is never a
# literal in src/: (extensions, [(source file, text that must still be in it)]). The tool checks the files.
# An actor (.ter, .hst, .act, .frs, .mrs, .rsv) names the textures of its parts (eyes, lips, chest, hair).
ACTOR_EXTENSIONS = {"ter", "hst", "act", "frs", "mrs", "rsv"}
NAMED_READERS = [
    (ACTOR_EXTENSIONS,
     [("src/actor.rs", "pub fn read("), ("src/sim/characters.rs", "actor::read")]),
]
MISSION_DEFINITIONS = ("mis", "hrc", "asl", "def", "rcn", "lwf", "tht")
MODEL = {"sob", "qob", "rob", "crp", "3ds", "skl", "poz", "mso"}
ANIM = {"dam", "mot"}
STRINGS = {"txt", "brf", "int", "bio", "prf", "mtd", "spl", "tbl"}
IMAGE = {"rsb", "tga", "cxp", "bmp"}
MAPDATA = {"map", "sht", "rlv", "dmp", "lwf", "asl", "tht"}


def category(rel):
    """The category of a file from its lower-cased path under the data root"""
    parts = rel.split("/")
    ext = parts[-1].rsplit(".", 1)[-1] if "." in parts[-1] else ""
    top = parts[0]
    if ext == "ogg" or top == "music":
        return "music"
    if ext in ("mpg", "bik", "avi") or top == "video":
        return "video"
    if ext == "fdf" or top == "font":
        return "fonts"
    if ext == "wav":
        return "music" if "music" in parts[:-1] else "sounds"
    if ext in IMAGE:
        return "shell art" if top in ("shell", "bitmap", "splash", "text") else "textures"
    if ext in MODEL:
        return "models"
    if ext in ANIM:
        return "animations"
    if ext in MAPDATA and top == "map":
        return "map data"
    if ext in STRINGS and top == "text":
        return "string tables"
    return "data tables"


def stem_of(name):
    return name.rsplit(".", 1)[0] if "." in name else name


def ext_of(rel):
    b = rel.rsplit("/", 1)[-1]
    return b.rsplit(".", 1)[-1] if "." in b else ""


# The campaign mods the menus' set turns on, as src/gamedata.rs lists them (searched first first), and
# every campaign mod's name (those are never "listed": the game turns them on by campaign)
MENUS_CAMPAIGN_MODS = ["Black Ops", "Take Down", "Rainbow Six"]
CAMPAIGN_MODS = ["Rainbow Six", "Take Down", "Clancy Novel", "Black Ops"]


def listed_mod_names(install):
    """The mods ModsSettings.txt names, in the file's order (one quoted \\mods\\NAME a line)"""
    path = os.path.join(install, "ModsSettings.txt")
    out = []
    if not os.path.isfile(path):
        return out
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            m = re.match(r'\s*"[\\/]?mods[\\/]([^\\/"]+)"\s*(//.*)?$', line, re.I)
            if m:
                out.append(m.group(1).strip())
    return out


def layer_order(install):
    """[(label, folder, active)]: the layers the menus' set searches, first first (src/gamedata.rs
    search_order: the listed mods, the campaign mods that are on, data/), then the mods it never
    searches. NOT SETTLED, as in the engine: the listed mods are ordered by upper-case folder name, the
    last first; the real order Windows lists the folders in is unconfirmed."""
    mods = os.path.join(install, "mods")
    folders = {}
    if os.path.isdir(mods):
        for m in os.listdir(mods):
            if os.path.isdir(os.path.join(mods, m)):
                folders[m.lower()] = m
    campaign = {c.lower() for c in CAMPAIGN_MODS}
    listed = []
    for name in listed_mod_names(install):
        real = folders.get(name.lower())
        if real and name.lower() not in campaign and real not in listed:
            listed.append(real)
    listed.sort(key=lambda n: n.upper(), reverse=True)
    active = list(listed)
    for c in MENUS_CAMPAIGN_MODS:
        if c.lower() in folders:
            active.append(folders[c.lower()])
    layers = [("mods/" + m, os.path.join(mods, m), True) for m in active]
    data = os.path.join(install, "data")
    if os.path.isdir(data):
        layers.append(("data", data, True))
    elif os.path.isdir(os.path.join(install, "actor")):
        layers.append(("data", install, True))
    off = sorted(m for m in folders.values() if m not in active)
    layers += [("mods/" + m, os.path.join(mods, m), False) for m in off]
    return layers


def inventory(install):
    """(inv, inactive, extra, layers). inv: {rel path (lower case): {"cat","size","from","path"}} for the
    file that wins in the active layers (the mods over data/, per layer_order), plus music/. inactive: the
    same for rel paths only an unsearched mod has. extra: [{"rel","from","winner","class",...}] for each
    further copy: SHADOWED under a higher active layer, INACTIVE_MOD in a mod that is off. layers:
    {label: {"active": bool}} in search order."""
    inv, inactive, extra, layers = {}, {}, [], {}
    roots = [(label, root, "", act) for label, root, act in layer_order(install)]
    music = os.path.join(install, "music")
    if os.path.isdir(music):
        roots.insert(len([r for r in roots if r[3]]), ("music", music, "music/", True))
    for label, root, prefix, active in roots:
        layers[label] = {"active": active}
        for dp, dns, fns in os.walk(root):
            relroot = os.path.relpath(dp, root).replace(os.sep, "/")
            if relroot.split("/")[0].lower() in SKIP_DIRS:
                dns[:] = []
                continue
            for fn in sorted(fns):
                full = os.path.join(dp, fn)
                if os.path.islink(full):
                    continue
                rel = (prefix + ("" if relroot == "." else relroot + "/") + fn).lower()
                if "/" not in rel and label.startswith("mods"):
                    continue  # ModsContents.txt and friends sit beside the folders, not in them
                if (fn.rsplit(".", 1)[-1].lower() if "." in fn else "") in SKIP_EXT:
                    continue
                rec = {"cat": category(rel), "size": os.path.getsize(full), "from": label, "path": full}
                win = inv.get(rel) or inactive.get(rel)
                if win is None:
                    (inv if active else inactive)[rel] = rec
                else:
                    rec.update({"rel": rel, "winner": win["from"], "class": SHADOWED if active else INACTIVE_MOD})
                    extra.append(rec)
    return inv, inactive, extra, layers


_TOK = re.compile(
    r"""//[^\n]*|/\*.*?\*/|r(?P<h>\#*)"(?P<raw>.*?)"(?P=h)|'(?:\\.|[^'\\\n])'|"(?P<s>(?:[^"\\]|\\.)*)" """.strip(),
    re.S)


def source_literals(text):
    """String literals of one Rust source, comments dropped"""
    out = []
    for m in _TOK.finditer(text):
        s = m.group("s")
        if s is None:
            s = m.group("raw")
        if s is not None:
            out.append(s)
    return out


def source_files(src, include_tests=False):
    for dp, dns, fns in os.walk(src):
        rel = os.path.relpath(dp, src)
        if not include_tests and (rel == "bin" or rel.startswith("bin" + os.sep)):
            dns[:] = []
            continue
        for fn in sorted(fns):
            if not fn.endswith(".rs"):
                continue
            if not include_tests and fn.startswith("testrun"):
                continue
            yield os.path.join(dp, fn)


def scan_source(src, include_tests=False):
    """(names, patterns, readers): lower-cased path segments of literals; (regex, text) for
    '{}' patterns; {ext: sorted src files that hold the extension as a literal}"""
    names, patterns, readers = set(), {}, {}
    for path in source_files(src, include_tests):
        with open(path, encoding="utf-8", errors="replace") as f:
            text = f.read()
        if not include_tests:
            m = re.search(r"^#\[cfg\(test\)\]", text, re.M)
            if m:
                text = text[:m.start()]
        fname = os.path.relpath(path, os.path.dirname(src)).replace(os.sep, "/")
        for lit in source_literals(text):
            low = lit.strip().lower()
            if not low or len(low) > 200:
                continue
            em = re.fullmatch(r"\*?\.?([a-z0-9]{2,4})", low) or re.fullmatch(r".*\.([a-z0-9]{2,4})", low)
            if em:
                readers.setdefault(em.group(1), set()).add(fname)
            if "{" in low:
                last = re.split(r"[/\\]", low)[-1]
                fixed = re.sub(r"\.[a-z0-9]{2,4}$", "", re.sub(r"\{[^}]*\}", "", last))
                if len(re.findall(r"[a-z0-9]", fixed)) >= 4:
                    rx = re.escape(last)
                    rx = re.sub(r"\\\{[^}]*\\\}", ".*", rx)
                    patterns[rx] = lit
                continue
            for seg in re.split(r"[/\\]", low):
                if seg:
                    names.add(seg)
            names.add(low)
    return names, [(re.compile(rx + "$"), lit) for rx, lit in patterns.items()], \
        {e: sorted(f) for e, f in readers.items()}


_RUN = re.compile(rb"[A-Za-z0-9_#()\-.\\/\[\]]{3,}")


# the same characters plus the space: file names such as "floor_x_05 .rsb" hold one inside
_RUN_SP = re.compile(rb"[A-Za-z0-9_#()\-.\\/\[\] ]{3,200}")


def tokens_of(data):
    """Whole-token names inside a file's bytes: lower-cased basenames, with and without extension"""
    out = set()
    for m in _RUN.finditer(data):
        t = m.group(0).decode("latin-1").lower()
        base = re.split(r"[/\\]", t)[-1]
        if len(base) >= 3:
            out.add(base)
            if "." in base:
                out.add(base.rsplit(".", 1)[0])
    for m in _RUN_SP.finditer(data):
        t = m.group(0).decode("latin-1").lower()
        if " " not in t.strip():
            continue
        base = re.split(r"[/\\]", t)[-1].strip()
        if len(base) >= 3 and " " in base:
            out.add(base)
            if "." in base:
                out.add(base.rsplit(".", 1)[0].strip())
    return out


def build_index(inv):
    by_name, by_stem = {}, {}
    for rel in inv:
        base = rel.rsplit("/", 1)[-1]
        by_name.setdefault(base, []).append(rel)
        stem = stem_of(base)
        trimmed = stem.strip()
        # tokens come trimmed: "name .rsb" is named as "name". Not for a plain word ("wall"),
        # which other files name (the analyze() rule for a literal)
        if " " in base and trimmed != stem and (len(trimmed) >= 8 or re.search(r"[_0-9]", trimmed)):
            by_stem.setdefault(trimmed, []).append(rel)
        if len(stem) >= 3:
            by_stem.setdefault(stem, []).append(rel)
            if stem.startswith("tga") and len(stem) > 5:
                by_stem.setdefault(stem[3:], []).append(rel)
    return by_name, by_stem


def match_tokens(toks, by_name, by_stem):
    hit = set()
    for t in toks:
        if t in by_name:
            hit.update(by_name[t])
        if t in by_stem:
            hit.update(by_stem[t])
    return hit


def source_has(src, source, needle):
    path = os.path.join(os.path.dirname(src), source)
    if not os.path.isfile(path):
        return False
    with open(path, encoding="utf-8", errors="replace") as f:
        return needle in f.read()


def mission_definition(rel, inv):
    """Follow mission::definition's difficulty suffix and ordered filename lookup."""
    name = re.sub(r"(?:easy|med|hard)$", "", stem_of(rel))
    for stem in (name, name.removesuffix("_mis")):
        for ext in MISSION_DEFINITIONS:
            candidate = stem + "." + ext
            if candidate in inv:
                return candidate
    return None


_HEADER_TOKEN = re.compile(rb'//[^\r\n]*|/\*.*?\*/|"([^"]*)"|([^\s"]+)', re.S)


def playable_catalog_roster(data, inv):
    """The catalog reads the header. A standalone launch also needs its level and teams."""
    tokens = (m.group(1) if m.group(1) is not None else m.group(2)
              for m in _HEADER_TOKEN.finditer(data) if m.lastindex)
    file, folder, key = (next(tokens, None) for _ in range(3))
    if file is None or folder is None or key is None:
        return False
    map_rel = b"/".join((b"map", folder, file)).decode("latin-1").lower()
    return map_rel in inv and any(line.strip() == b"BeginTeams" for line in data.splitlines())


def mission_actors(data, inv):
    """Actor filenames in the teams block, keyed to the actor folder."""
    lines = (line.partition(b"//")[0].strip() for line in data.splitlines())
    if not any(line == b"BeginTeams" for line in lines):
        return set()
    block = []
    for line in lines:
        if line == b"EndTeams":
            names = tokens_of(b"\n".join(block))
            return {"actor/" + name for name in names
                    if ext_of(name) in ACTOR_EXTENSIONS and "actor/" + name in inv}
        block.append(line)
    return set()


def roster_preview(data, inv):
    """The renderer loads the first face slot and its blink image for each listed actor."""
    for line in data.decode("latin-1").splitlines():
        value, _, comment = line.partition("//")
        if "face texture" in comment.lower():
            name = value.strip().strip('"').replace("\\", "/").rsplit("/", 1)[-1].lower()
            if name:
                stem = "texture/faces/" + stem_of(name)
                main = stem + ".rsb"
                if main in inv:
                    return {main, stem + "_blink.rsb"} & inv.keys()
            break
    return set()


def analyze(install, src, menus=None, include_tests=False, progress=None):
    """Classify every inventory file: {"files": {rel: {...}}, "readers", "unread_exts"}"""
    inv, inactive, extra, layers = inventory(install)
    names, patterns, readers = scan_source(src, include_tests)
    by_name, by_stem = build_index(inv)
    for exts, needs in NAMED_READERS:
        if all(source_has(src, f, n) for f, n in needs):
            for e in exts:
                readers[e] = sorted(set(readers.get(e, ())) | {f for f, _ in needs})

    mission_lookup = source_has(src, "src/mission.rs", "pub fn definition(")
    catalog = source_has(src, "src/shell/content.rs", "fn mission_files(")
    roster = source_has(src, "src/render/assets.rs", 'actor::read_all(Path::new("data/actor"))')
    code = {}
    for rel in inv:
        base = rel.rsplit("/", 1)[-1]
        stem = stem_of(base)
        if base in names:
            code[rel] = "literal " + base
        elif stem in names and (len(stem) >= 8 or re.search(r"[_0-9]", stem)):  # not a plain word: "shell", "smoke"
            code[rel] = "literal " + stem
        else:
            for rx, lit in patterns:
                if rx.match(base) or rx.match(stem):
                    code[rel] = "pattern " + lit
                    break

    referrers = sorted(rel for rel in inv if ext_of(rel) not in MEDIA and ext_of(rel) in readers
                        and ext_of(rel) not in NOT_REFERRERS)
    refs, reader_roots, definitions, teams = {}, {}, {}, {}
    t0 = time.time()
    for i, rel in enumerate(referrers):
        if progress and i % 1000 == 0:
            progress("scanning referrers %d/%d (%.0fs)" % (i, len(referrers), time.time() - t0))
        try:
            with open(inv[rel]["path"], "rb") as f:
                data = f.read()
        except OSError:
            continue
        refs[rel] = match_tokens(tokens_of(data), by_name, by_stem) - {rel}
        if rel.count("/") == 1 and rel.startswith("mission/"):
            ext = ext_of(rel)
            if mission_lookup and ext == "mdf":
                definition = mission_definition(rel, inv)
                if definition is not None:
                    definitions[rel] = definition
            if (catalog or mission_lookup) and ext in MISSION_DEFINITIONS:
                teams[rel] = mission_actors(data, inv)
                if catalog and ext != "mis":
                    targets = teams[rel] if playable_catalog_roster(data, inv) else set()
                    reader_roots[rel] = ("read by custom mission catalog", targets)
        if roster and rel.count("/") == 1 and rel.startswith("actor/") and ext_of(rel) == "act":
            reader_roots[rel] = ("listed by actor roster", roster_preview(data, inv))
    menu_hits = set()
    if menus and os.path.isfile(menus):
        with open(menus, "rb") as f:
            menu_hits = match_tokens(tokens_of(f.read()), by_name, by_stem)

    for rx, srcfile, needle in FOLDER_READERS:
        if source_has(src, srcfile, needle):
            for rel in inv:
                m = re.match(rx, rel) if rel not in code else None
                if m and (not m.groups() or m.group(1) in names):
                    code[rel] = "folder reader " + srcfile

    reached, work = {}, []
    for rel, why in code.items():
        reached[rel] = (CODE, why)
        work.append(rel)
    for rel in referrers:
        if ext_of(rel) in ENUMERATED and rel not in reached:
            reached[rel] = (DATA, "listed from its folder (." + ext_of(rel) + ")")
            work.append(rel)
    for rel in sorted(menu_hits):
        if rel not in reached:
            reached[rel] = (DATA, "menus.toml")
            work.append(rel)
    def reach_targets(rel, targets):
        for t in sorted(targets):
            if t not in reached:
                reached[t] = (DATA, "named in " + rel)
                work.append(t)

    def follow_refs():
        while work:
            rel = work.pop()
            reach_targets(rel, refs.get(rel, ()))

    follow_refs()
    # Follow the selected definition and its actors by filename.
    for rel, definition in definitions.items():
        if rel in reached and definition not in reached:
            reader_roots[definition] = ("definition for " + rel, teams.get(definition, ()))
    # Propagate through the dependencies of the reader that supplied each additional root.
    for rel, (why, targets) in reader_roots.items():
        if rel not in reached:
            reached[rel] = (DATA, why)
            reach_targets(rel, targets)
            follow_refs()

    files = {}
    unread = {}
    for rel, a in inactive.items():
        files[rel] = {"class": INACTIVE_MOD, "cat": a["cat"], "size": a["size"], "from": a["from"],
                      "why": "mod is not searched (not listed, not a campaign mod)"}
    for rel, a in inv.items():
        cls, why = reached.get(rel, (UNUSED, ""))
        if cls == DATA and ext_of(rel) not in MEDIA and ext_of(rel) not in readers:
            cls, why = UNUSED, "named, but nothing in src/ reads ." + ext_of(rel)
        files[rel] = {"class": cls, "cat": a["cat"], "size": a["size"], "from": a["from"], "why": why}
        e = ext_of(rel)
        if e not in MEDIA and e not in readers:
            unread[e] = unread.get(e, 0) + 1
    for x in extra:
        x["why"] = "overridden by " + x["winner"] if x["class"] == SHADOWED else "mod is not searched"
    for label, l in layers.items():
        l.update({c: 0 for c in CLASSES})
        l["total"] = 0
    for x in list(files.values()) + extra:
        l = layers[x["from"]]
        l[x["class"]] += 1
        l["total"] += 1
    return {"files": files, "extra": extra, "layers": layers, "readers": readers, "unread_exts": unread}


def list_line(x, rel):
    """One line of the full list. The fields are tab-separated, so a file name with spaces stays whole:
    class, category, size, path, why."""
    return "%s\t%s\t%d\t%s\t%s\n" % (x["class"], x["cat"], x["size"], rel, x["why"])


def summarize(res):
    tab = {c: {k: 0 for k in CLASSES + ["bytes_unused", "mods_only_unused"]} for c in CATEGORIES}
    for f in list(res["files"].values()) + res.get("extra", []):
        t = tab[f["cat"]]
        t[f["class"]] += 1
        if f["class"] == UNUSED:
            t["bytes_unused"] += f["size"]
            if f["from"].startswith("mods/"):
                t["mods_only_unused"] += 1
    return tab


def format_table(tab):
    """The searched files (code, data, unused) per category; unused% is of those. SHADOWED and
    INACTIVE_MOD files are listed apart: the engine never reads them, so they are not unused originals."""
    lines = ["%-14s %7s %7s %7s %7s %8s %10s %9s %9s" % ("category", "searched", "code", "data", "unused", "unused%",
                                                       "unused MB", "shadowed", "mod off") + "  (unused in mods)"]
    tot = {k: 0 for k in CLASSES + ["bytes_unused"]}
    for c in CATEGORIES:
        t = tab[c]
        n = t[CODE] + t[DATA] + t[UNUSED]
        if n + t[SHADOWED] + t[INACTIVE_MOD] == 0:
            continue
        lines.append("%-14s %7d %7d %7d %7d %7.1f%% %10.1f %9d %9d  (%d)" % (
            c, n, t[CODE], t[DATA], t[UNUSED], 100.0 * t[UNUSED] / max(n, 1), t["bytes_unused"] / 1e6,
            t[SHADOWED], t[INACTIVE_MOD], t["mods_only_unused"]))
        for k in tot:
            tot[k] += t[k]
    n = tot[CODE] + tot[DATA] + tot[UNUSED]
    if n:
        lines.append("%-14s %7d %7d %7d %7d %7.1f%% %10.1f %9d %9d" % (
            "ALL", n, tot[CODE], tot[DATA], tot[UNUSED], 100.0 * tot[UNUSED] / n, tot["bytes_unused"] / 1e6,
            tot[SHADOWED], tot[INACTIVE_MOD]))
    return "\n".join(lines)


def format_layers(layers):
    """One line per layer, in search order (the active ones first), then the mods that are off"""
    lines = ["%-28s %-6s %7s %7s %7s %7s %9s %8s" % ("layer", "state", "files", "code", "data", "unused", "shadowed", "mod off")]
    for label, l in layers.items():
        lines.append("%-28s %-6s %7d %7d %7d %7d %9d %8d" % (
            label, "on" if l["active"] else "off", l["total"], l[CODE], l[DATA], l[UNUSED], l[SHADOWED], l[INACTIVE_MOD]))
    return "\n".join(lines)


def write_baseline(path, tab):
    with open(path, "w") as f:
        f.write("# UNUSED original assets per category (tools/asset_coverage.py --check fails if one grows).\n"
                "# Searched layers only (the menus set: listed mods, campaign mods, data/, music/); shadowed and\n"
                "# unsearched-mod files are not counted. Lower a number when files\n"
                "# get wired in: python3 -I tools/asset_coverage.py --write-baseline\n")
        for c in CATEGORIES:
            f.write("%s = %d\n" % (c, tab[c][UNUSED]))


def read_baseline(path):
    out = {}
    with open(path) as f:
        for line in f:
            line = line.split("#", 1)[0].strip()
            if "=" in line:
                k, v = line.split("=", 1)
                out[k.strip()] = int(v)
    return out


def check(tab, baseline):
    """Messages for each category whose UNUSED count is above the baseline; empty when fine"""
    bad = []
    for c in CATEGORIES:
        n = tab[c][UNUSED]
        if c in baseline and n > baseline[c]:
            bad.append("%s: %d unused originals, baseline %d (+%d)" % (c, n, baseline[c], n - baseline[c]))
    return bad


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--install", default=os.environ.get("RR_BO_INSTALL", DEFAULT_INSTALL),
                    help="the Black Ops install (folder holding data/, mods/, music/)")
    ap.add_argument("--src", default=os.path.join(REPO, "src"))
    ap.add_argument("--menus", default=os.environ.get("RR_MENUS_TOML", DEFAULT_MENUS),
                    help="data/menus.toml made by tools/menus_extract.py (names the shell art)")
    ap.add_argument("--out", default=DEFAULT_OUT, help="folder for the full lists (outside the repo)")
    ap.add_argument("--baseline", default=DEFAULT_BASELINE)
    ap.add_argument("--check", action="store_true", help="exit 1 if UNUSED grew past the baseline")
    ap.add_argument("--write-baseline", action="store_true")
    ap.add_argument("--include-tests", action="store_true", help="count test code as use")
    ap.add_argument("--by-layer", action="store_true", help="also count the files of each mod layer")
    ap.add_argument("--list", metavar="CATEGORY", help="print the UNUSED files of one category")
    a = ap.parse_args(argv)

    if not os.path.isdir(a.install):
        print("asset_coverage: install not found: %s (set --install or RR_BO_INSTALL)" % a.install, file=sys.stderr)
        return 2
    res = analyze(a.install, a.src, a.menus, a.include_tests, progress=lambda m: print(m, file=sys.stderr))
    tab = summarize(res)
    print(format_table(tab))
    if a.by_layer:
        print("\n" + format_layers(res["layers"]))
    unread = sorted(res["unread_exts"].items(), key=lambda kv: -kv[1])
    print("\nextensions with no reader in src/ (their files name nothing): " +
          ", ".join("%s(%d)" % kv for kv in unread[:20]))

    os.makedirs(a.out, exist_ok=True)
    with open(os.path.join(a.out, "asset_coverage.json"), "w") as f:
        json.dump({"table": tab, "layers": res["layers"], "readers": res["readers"], "files": res["files"]}, f, indent=1, sort_keys=True)
    with open(os.path.join(a.out, "asset_coverage.txt"), "w") as f:
        for rel in sorted(res["files"], key=lambda r: (res["files"][r]["cat"], res["files"][r]["class"], r)):
            f.write(list_line(res["files"][rel], rel))
        for x in sorted(res["extra"], key=lambda x: (x["cat"], x["class"], x["rel"], x["from"])):
            f.write(list_line(dict(x, why="[%s] %s" % (x["from"], x["why"])), x["rel"]))
    print("full list: %s" % os.path.join(a.out, "asset_coverage.txt"))

    if a.list:
        for rel, x in sorted(res["files"].items()):
            if x["cat"] == a.list and x["class"] == UNUSED:
                print(rel)
    if a.write_baseline:
        write_baseline(a.baseline, tab)
        print("baseline written: %s" % a.baseline)
    if a.check:
        if not os.path.isfile(a.baseline):
            print("asset_coverage: no baseline at %s (run --write-baseline)" % a.baseline, file=sys.stderr)
            return 2
        bad = check(tab, read_baseline(a.baseline))
        if bad:
            print("\nFAIL: unused originals grew:\n  " + "\n  ".join(bad))
            return 1
        print("\nOK: no category above its baseline")
    return 0


if __name__ == "__main__":
    sys.exit(main())
