#!/usr/bin/env python3
"""Turns a copy of the tree into its public form: the first-person rig is left out.

  public-strip.py DIR

DIR is a plain folder holding a copy of the tree (not a git checkout you want to keep). Removes the
paths in tools/public-exclude.txt, the `viewmodel` feature from Cargo.toml (the code behind it is
then not built), the test cards that use the rig, its documentation, and the lines of the hook installer
that run the checks left out. Used by tools/publish.sh.
"""
import os
import re
import shutil
import sys


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def write(path, text):
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def main(root):
    here = os.path.dirname(os.path.abspath(__file__))
    for line in read(os.path.join(here, "public-exclude.txt")).split("\n"):
        p = line.strip()
        if not p or p.startswith("#"):
            continue
        full = os.path.join(root, p)
        if os.path.isdir(full):
            shutil.rmtree(full)
        elif os.path.exists(full):
            os.remove(full)

    cargo = os.path.join(root, "Cargo.toml")
    t = read(cargo)
    t = t.replace('default = ["viewmodel"]', "default = []")
    t = re.sub(r"# The first-person arms and gun view models[^\n]*\nviewmodel = \[\]\n", "", t)
    write(cargo, t)

    # Test cards: drop every [[test]] that uses the rig; a list left with no card goes too
    runs = os.path.join(root, "test-runs")
    for dirpath, _, names in os.walk(runs):
        for n in names:
            if not n.endswith(".toml"):
                continue
            p = os.path.join(dirpath, n)
            text = read(p)
            if "viewmodel" not in text and "[[test]]" not in text:
                continue
            head, *cards = re.split(r"(?m)^(?=\[\[test\]\])", text)
            kept = [c for c in cards if "viewmodel" not in c and "arm file" not in c]
            if len(kept) != len(cards):
                # A list's first card has no card before it whose level it could keep
                kept[:1] = [re.sub(r"(?m)^keep_level = true\n", "", c) for c in kept[:1]]
                if not kept:
                    os.remove(p)
                else:
                    write(p, head + "".join(kept))

    dev = os.path.join(root, "docs", "development.md")
    if os.path.exists(dev):
        t = read(dev)
        t = re.sub(r"(?m)^\| `--viewmodel`[^\n]*\n", "", t)
        t = re.sub(r"(?m)^\| `--exec \"viewmodel_arms 1\"`[^\n]*\n", "", t)
        t = re.sub(r"(?ms)^## Optional first-person arms.*?(?=^## )", "", t)
        write(dev, t)

    shots = os.path.join(root, "scripts", "shots.sh")
    if os.path.exists(shots):
        write(shots, read(shots).replace(" --viewmodel", ""))

    # The public copy has no private notes, so its hooks run the guard only
    hooks = os.path.join(root, "tools", "install-hooks.sh")
    if os.path.exists(hooks):
        t = read(hooks)
        t = re.sub(r"(?m)^# pre-commit also refuses new numbers[^\n]*\n#[^\n]*\n", "", t)
        t = re.sub(r"""(?ms)^install_hook pre-commit '.*?'$""", """install_hook pre-commit 'exec "$guard" --staged'""", t, count=1)
        write(hooks, t)

    todo = os.path.join(root, "TODO")
    if os.path.exists(todo):
        write(todo, read(todo).replace("Bullet-hole decals, glass panes and the viewmodel ignore rooms", "Bullet-hole decals and glass panes ignore rooms"))
    return 0


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print(__doc__)
        sys.exit(2)
    sys.exit(main(sys.argv[1]))
