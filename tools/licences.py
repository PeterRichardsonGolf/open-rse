#!/usr/bin/env python3
"""Writes the licences of every library linked into the programs of a release, as their authors ask for.

  python3 -I tools/licences.py TARGET FEATURES OUT [FOLDER...]

TARGET: the Rust target, FEATURES: those the release is built with, OUT: the file to write. FOLDER: more licence files,
for what the compiler itself links in. A library nothing can be found for stops it: then its text goes in tools/licence-texts.
"""
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
TEXTS = ROOT / "tools/licence-texts"
NAMES = re.compile(r"(licen[cs]e|copying|copyright|notice|unlicense|ofl|ufl)", re.I)
# Licences whose text is a file of its own, by a part of the file's name
OWN_FILE = {"OFL-1.1": "ofl", "Ubuntu-font-1.0": "ufl"}
# Linked in, though Cargo only builds them on the way
LINKED_BUILDS = {"sdl3-src"}
# A file for the whole library, whatever its parts
PLAIN = re.compile(r"(licen[cs]e|copying|copyright|unlicense)(\.txt|\.md)?", re.I)
CODE = {".rs", ".c", ".h", ".py", ".toml", ".html", ".json", ".svg", ".png"}
HEAD = """Libraries in Open-RSE

The programs of this release contain the libraries below. Each keeps its own licence, given here; where a library lets its
user choose between licences and brings no text, it is used under the first one printed for it. The source of every library
is on crates.io, at the address https://crates.io/crates/NAME/VERSION. The Rust standard library, Copyright (c) The Rust
Project Contributors, is in them too, used under the Apache License 2.0, which is printed below.
"""


def linked(meta):
    """The libraries in the programs: what is needed to run, without what only builds, tests or writes code"""
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen, todo = set(), [root]
    while todo:
        one = todo.pop()
        if one in seen:
            continue
        seen.add(one)
        for d in nodes[one]["deps"]:
            p = packages[d["pkg"]]
            runs = any(k["kind"] is None for k in d["dep_kinds"]) and not any("proc-macro" in t["kind"] for t in p["targets"])
            if runs or p["name"] in LINKED_BUILDS:
                todo.append(d["pkg"])
    return sorted((packages[i] for i in seen - {root}), key=lambda p: (p["name"], p["version"]))


def files_of(package):
    """Its own licence files, those at its top first; the GPL text of a library that is not used under it is left out"""
    top = pathlib.Path(package["manifest_path"]).parent
    found = [f for f in top.rglob("*") if f.is_file() and NAMES.match(f.name) and f.suffix.lower() not in CODE and "gpl" not in f.name.lower()]
    return top, sorted(found, key=lambda f: (len(f.relative_to(top).parts), str(f)))


def texts_of(package):
    top, files = files_of(package)
    texts = [read(f) for f in files]
    tops = [f for f in files if f.parent == top]
    own = {f for f in files if any(name in f.name.lower() for name in OWN_FILE.values())}
    general = [f for f in tops if f not in own]
    if any(PLAIN.fullmatch(f.name) for f in tops) or package["name"] in LINKED_BUILDS and files:
        return texts
    # None for the whole: each part of its licence needs a file of its own or the licence's standard words. A file at
    # its top answers for every part but those that always have their own, and such an own file for no other part
    for part in re.split(r"\s+AND\s+", package["license"] or ""):
        choices = re.split(r"\s+OR\s+|/", part.strip("() "))
        if any(OWN_FILE[c] in f.name.lower() if c in OWN_FILE else "-" in f.name and f not in own for c in choices for f in files):
            continue
        if general and not any(c in OWN_FILE for c in choices):
            continue
        standard = next((TEXTS / f"{c}.txt" for c in choices if (TEXTS / f"{c}.txt").exists()), None)
        if standard is None:
            sys.exit(f"no licence text for {package['name']} {package['version']} ({package['license']})")
        texts.append(read(standard))
    return texts


def read(path):
    lines = path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").split("\n")
    return "\n".join(line.rstrip() for line in lines).strip("\n")


def text(meta, more=()):
    users = {}
    for p in linked(meta):
        name = f"{p['name']} {p['version']} ({p['license']})"
        if "MPL" in (p["license"] or ""):
            name += f", source: https://crates.io/crates/{p['name']}/{p['version']}"
        for t in texts_of(p):
            users.setdefault(t, []).append(name)
    for folder in map(pathlib.Path, more):
        found = sorted(x for x in folder.rglob("*") if x.is_file())
        if not found:
            sys.exit(f"no licence text in {folder}")
        for f in found:
            users.setdefault(read(f), []).append(f"{folder.name} (part of the compiler's own libraries)")
    rule = "=" * 78
    parts = [HEAD]
    for t, names in sorted(users.items(), key=lambda u: (-len(u[1]), u[1])):
        parts.append("\n".join([rule, *dict.fromkeys(names), "-" * 78, "", t, ""]))
    return "\n".join(parts)


def main(args):
    if len(args) < 3:
        sys.exit(__doc__)
    target, features, out, *more = args
    meta = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--no-default-features", "--features", features, "--filter-platform", target], cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout
    meta = json.loads(meta)
    pathlib.Path(out).write_text(text(meta, more), encoding="utf-8", newline="\n")
    print(f"{out}: {len(linked(meta))} libraries")


if __name__ == "__main__":
    main(sys.argv[1:])
