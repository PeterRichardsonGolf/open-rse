#!/usr/bin/env python3
"""Tests of the release job's own shell steps: python3 -I tools/test_release.py"""
import pathlib
import subprocess
import tempfile
import textwrap
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent


def step(name):
    """The script of the step of this name in release.yml"""
    lines = (ROOT / ".github/workflows/release.yml").read_text().splitlines()
    start = lines.index(f"      - name: {name}") + 1
    run = next(i for i in range(start, len(lines)) if lines[i].strip() == "run: |") + 1
    body = []
    for line in lines[run:]:
        if line.strip() and not line.startswith("          "):
            break
        body.append(line)
    return textwrap.dedent("\n".join(body))


class ArchCheck(unittest.TestCase):
    def run_step(self, ldd_says):
        with tempfile.TemporaryDirectory() as t:
            tmp = pathlib.Path(t)
            (tmp / "tools").mkdir()
            (tmp / "opt/bin").mkdir(parents=True)
            for place, text in (("tools/pacman", ""), ("tools/ldd", f"echo '{ldd_says}'"), ("opt/bin/rr", ""), ("opt/open-rse", "")):
                (tmp / place).write_text(f"#!/bin/sh\n{text}\n")
                (tmp / place).chmod(0o755)
            script = step("It installs, and every library it names is there").replace("/opt/open-rse", str(tmp / "opt"))
            # as GitHub runs a step in a container: sh -e
            return subprocess.run(["sh", "-e", "-c", script], cwd=tmp, env={"PATH": f"{tmp}/tools:/usr/bin:/bin"}, capture_output=True).returncode

    def test_all_libraries_there(self):
        self.assertEqual(self.run_step("libc.so.6 => /usr/lib/libc.so.6"), 0)

    def test_a_missing_library_fails_the_job(self):
        self.assertNotEqual(self.run_step("libfoo.so => not found"), 0)


class Version(unittest.TestCase):
    """The version comes from the pushed tag, or from the Run workflow button's field"""

    def run_step(self, asked, ref_type, ref_name, notes="v0.1.0-pre.1"):
        with tempfile.TemporaryDirectory() as t:
            tmp = pathlib.Path(t)
            (tmp / "docs/release-notes").mkdir(parents=True)
            (tmp / f"docs/release-notes/{notes}.md").write_text("words\n")
            env = {"PATH": "/usr/bin:/bin", "ASKED": asked, "GITHUB_REF_TYPE": ref_type, "GITHUB_REF_NAME": ref_name, "GITHUB_OUTPUT": str(tmp / "out")}
            done = subprocess.run(["bash", "-e", "-c", step("The version and its notes")], cwd=tmp, env=env, capture_output=True)
            out = (tmp / "out").read_text() if (tmp / "out").exists() else ""
            return done.returncode, out

    def test_a_tag_names_it(self):
        self.assertEqual(self.run_step("", "tag", "v0.1.0-pre.1"), (0, "version=v0.1.0-pre.1\n"))

    def test_the_button_names_it(self):
        self.assertEqual(self.run_step("v0.1.0-pre.1", "branch", "main"), (0, "version=v0.1.0-pre.1\n"))

    def test_the_button_builds_main_only(self):
        self.assertNotEqual(self.run_step("v0.1.0-pre.1", "branch", "other")[0], 0)

    def test_no_notes_no_release(self):
        self.assertNotEqual(self.run_step("v0.2.0", "branch", "main")[0], 0)

    def test_only_a_version_is_taken(self):
        for bad in ("", "0.1.0", "v0.1", "v0.1.0 x", "v0.1.0;id", "v0.1.0\nversion=v9.9.9", "../v0.1.0"):
            self.assertNotEqual(self.run_step(bad, "branch", "main", notes="x")[0], 0, bad)
            self.assertEqual(self.run_step(bad, "branch", "main", notes="x")[1], "", bad)

    def run_tag_step(self, tagged):
        """The step in a clone of a repository of two commits, the tag on the first, the last or none"""
        with tempfile.TemporaryDirectory() as t:
            tmp = pathlib.Path(t)
            env = {"PATH": "/usr/bin:/bin", "HOME": t, "GIT_CONFIG_NOSYSTEM": "1"}
            def git(*words, at=tmp / "far"):
                return subprocess.run(["git", "-c", "user.name=a", "-c", "user.email=a@b", *words], cwd=at, env=env, check=True, capture_output=True, text=True).stdout.strip()
            (tmp / "far").mkdir()
            git("init", "-q")
            for k, name in enumerate(("first", "last")):
                git("commit", "-q", "--allow-empty", "-m", name)
                if tagged in (name, name + " noted"):
                    git("tag", *(["-a", "-m", "x"] if "noted" in tagged else []), "v0.1.0-pre.1")
            head = git("rev-parse", "HEAD")
            git("clone", "-q", "--no-tags", str(tmp / "far"), str(tmp / "here"), at=tmp)
            env |= {"VERSION": "v0.1.0-pre.1", "GITHUB_SHA": head}
            return subprocess.run(["bash", "-e", "-c", step("No other commit has the tag")], cwd=tmp / "here", env=env, capture_output=True).returncode

    def test_a_tag_on_another_commit_stops_it(self):
        for tagged, fine in (("", True), ("last", True), ("last noted", True), ("first", False), ("first noted", False)):
            self.assertEqual(self.run_tag_step(tagged) == 0, fine, tagged)

    def test_nothing_else_reads_the_ref_as_the_version(self):
        text = (ROOT / ".github/workflows/release.yml").read_text()
        jobs = text[text.index("\n  build:"):]
        self.assertNotIn("REF_NAME", jobs)
        self.assertNotIn("github.ref_name", jobs)
        self.assertIn('--target "$GITHUB_SHA"', jobs)


if __name__ == "__main__":
    unittest.main()
