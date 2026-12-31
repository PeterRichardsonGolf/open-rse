#!/usr/bin/env python3
"""Lays out and packs a release.

  python3 -I tools/package.py lay SYSTEM VERSION BUILT OUT   SYSTEM: windows or linux; BUILT: the folder the
                                                             programs were built into; prints the folder made
  python3 -I tools/package.py archive FOLDER                 packs a laid out folder beside it (.zip or .tar.gz)

The package: the launcher on top as the only program there (open-rse), the game, the lab and the server in bin/,
and portable.txt, so that everything is written to a userdata folder beside it. Add-on pictures, when a package
has them, go in addons/ on top; add them between the two steps. Strip the programs after `lay`.
"""
import pathlib
import shutil
import sys
import tarfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
LAUNCHER = ("rrlaunch", "open-rse")
BIN = ("rr", "rrlab", "rrsrv")
MARKER = """This file makes this copy of Open-RSE portable: settings, saves, plans, recordings and caches are all kept
in the userdata folder beside it, and nothing is written to your user folders. Delete this file to use your
user folders instead. To update, copy a newer release over this folder: userdata stays.
"""


def lay(system, version, built, out):
    suffix = {"windows": ".exe", "linux": ""}[system]
    built = pathlib.Path(built)
    folder = pathlib.Path(out) / f"open-rse-{version}-{system}-x64"
    if folder.exists():
        shutil.rmtree(folder)
    (folder / "bin").mkdir(parents=True)
    places = [(LAUNCHER[0], folder / (LAUNCHER[1] + suffix))] + [(n, folder / "bin" / (n + suffix)) for n in BIN]
    for name, place in places:
        shutil.copy(built / (name + suffix), place)
        place.chmod(0o755)
    for name in ("LICENSE", "THIRD_PARTY_NOTICES"):
        shutil.copy(ROOT / name, folder / name)
        (folder / name).chmod(0o644)
    (folder / "portable.txt").write_text(MARKER, newline="\r\n" if system == "windows" else "\n")
    return folder


def archive(folder):
    folder = pathlib.Path(folder)
    files = sorted(p for p in folder.rglob("*") if p.is_file())
    if "-windows-" in folder.name:
        path = folder.parent / (folder.name + ".zip")
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
            for f in files:
                z.write(f, f.relative_to(folder.parent).as_posix())
    else:
        def nobody(info):
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            return info
        path = folder.parent / (folder.name + ".tar.gz")
        with tarfile.open(path, "w:gz") as t:
            t.add(folder, folder.name, filter=nobody)
    return path


def main(args):
    if len(args) == 5 and args[0] == "lay" and args[1] in ("windows", "linux"):
        print(lay(*args[1:]))
    elif len(args) == 2 and args[0] == "archive":
        print(archive(args[1]))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
