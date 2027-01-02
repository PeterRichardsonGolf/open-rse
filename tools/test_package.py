#!/usr/bin/env python3
"""Tests of tools/package.py: python3 -I tools/test_package.py"""
import pathlib
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile

HERE = pathlib.Path(__file__).resolve().parent


def made(tmp, system, suffix):
    built = tmp / "built"
    built.mkdir()
    for name in ("rr", "rrlab", "rrlaunch", "rrsrv"):
        (built / (name + suffix)).write_text(name)
    out = tmp / "dist"
    subprocess.run([sys.executable, "-I", str(HERE / "package.py"), "lay", system, "1.2", str(built), str(out)], check=True, capture_output=True)
    return out / f"open-rse-1.2-{system}-x64"


class Package(unittest.TestCase):
    def check(self, system, suffix, archive, names):
        with tempfile.TemporaryDirectory() as t:
            tmp = pathlib.Path(t)
            folder = made(tmp, system, suffix)
            self.assertEqual(sorted(p.name for p in folder.iterdir() if p.is_file()),
                             sorted(["LICENSE", "THIRD_PARTY_NOTICES", "open-rse" + suffix, "portable.txt"]))
            self.assertEqual(sorted(p.name for p in (folder / "bin").iterdir()), [n + suffix for n in ("rr", "rrlab", "rrsrv")])
            self.assertEqual((folder / ("open-rse" + suffix)).read_text(), "rrlaunch")
            self.assertFalse((folder / "userdata").exists())
            if system == "linux":
                runnable = [p.relative_to(folder).as_posix() for p in folder.rglob("*") if p.is_file() and p.stat().st_mode & 0o111]
                self.assertEqual(sorted(runnable), ["bin/rr", "bin/rrlab", "bin/rrsrv", "open-rse"])
            (folder / "addons").mkdir()
            (folder / "addons" / "CREDITS.txt").write_text("c")
            subprocess.run([sys.executable, "-I", str(HERE / "package.py"), "archive", str(folder)], check=True, capture_output=True)
            path = tmp / "dist" / (folder.name + archive)
            self.assertEqual(sorted(names(path)), sorted(f"{folder.name}/{p.relative_to(folder).as_posix()}" for p in folder.rglob("*") if p.is_file()))

    def test_linux(self):
        def names(path):
            with tarfile.open(path) as t:
                return [m.name for m in t.getmembers() if m.isfile()]
        self.check("linux", "", ".tar.gz", names)

    def test_notices_name_the_art_built_into_the_programs(self):
        # assets/hud's stance figures are compiled in: CC BY 3.0 asks for the credit to travel with the program
        with tempfile.TemporaryDirectory() as t:
            notices = (made(pathlib.Path(t), "linux", "") / "THIRD_PARTY_NOTICES").read_text()
        for word in ("Delapouite", "https://game-icons.net", "CC BY 3.0"):
            self.assertIn(word, notices)

    def test_windows(self):
        def names(path):
            with zipfile.ZipFile(path) as z:
                return [n for n in z.namelist() if not n.endswith("/")]
        self.check("windows", ".exe", ".zip", names)


if __name__ == "__main__":
    unittest.main()
