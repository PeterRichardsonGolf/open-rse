"""Tests for tools/testrun_stale.py.

    python3 -I tools/test_testrun_stale.py
"""

import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import testrun_stale as ts  # noqa: E402

CARD = '[[test]]\nid = "%s"\nrev = 1\ntitle = "t"\n%s\n'


def card(cid, covers=None, extra=""):
    c = 'covers = [%s]\n' % ", ".join('"%s"' % p for p in covers) if covers is not None else ""
    return CARD % (cid, c + extra)


class Repo(unittest.TestCase):
    def setUp(self):
        base = os.path.join(os.path.expanduser("~"), ".cache", "rr-tmp")
        os.makedirs(base, exist_ok=True)
        self.dir = tempfile.mkdtemp(prefix="stale-test-", dir=base)
        self.t = 1_700_000_000
        self.git("init", "-q")
        self.git("config", "user.name", "t")
        self.git("config", "user.email", "nobody")
        os.makedirs(os.path.join(self.dir, "test-runs"))
        os.makedirs(os.path.join(self.dir, "results"))

    def tearDown(self):
        shutil.rmtree(self.dir)

    def git(self, *a):
        env = dict(os.environ, GIT_COMMITTER_DATE="%d +0000" % self.t, GIT_AUTHOR_DATE="%d +0000" % self.t)
        return subprocess.run(["git", "-C", self.dir, *a], check=True, capture_output=True, text=True, env=env).stdout.strip()

    def write(self, rel, text):
        p = os.path.join(self.dir, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w") as f:
            f.write(text)

    def commit(self, msg, days):
        self.t = 1_700_000_000 + days * 86400
        self.git("add", "-A")
        self.git("commit", "-q", "-m", msg)
        return self.git("rev-parse", "HEAD")

    def list_text(self, *cards):
        return 'id = "demo"\nfeature = "Demo"\n\n' + "\n".join(cards)

    def run_tool(self, *extra):
        buf = io.StringIO()
        with redirect_stdout(buf):
            ts.main(["--results", os.path.join(self.dir, "results"), "--out", os.path.join(self.dir, "out"), *extra],
                    repo=self.dir)
        return buf.getvalue()

    def rows(self):
        with open(os.path.join(self.dir, "out", "stale.tsv")) as f:
            return {l.split("\t")[1]: l.rstrip("\n").split("\t") for l in f}

    def md(self):
        with open(os.path.join(self.dir, "out", "stale.md")) as f:
            return f.read()


class StaleTest(Repo):
    def test_a_card_older_than_its_code_is_stale(self):
        self.write("test-runs/demo.toml", self.list_text(card("a", ["src/*.rs"])))
        self.write("src/a.rs", "1\n")
        self.commit("card", 1)
        self.write("src/a.rs", "2\n")
        self.commit("change code", 2)
        self.run_tool()
        self.assertEqual(self.rows()["a"][4], "1")
        self.assertIn("change code", self.md())

    def test_a_card_changed_after_its_code_is_fresh(self):
        self.write("src/a.rs", "1\n")
        self.commit("code", 1)
        self.write("test-runs/demo.toml", self.list_text(card("a", ["src/*.rs"])))
        self.commit("card", 2)
        self.run_tool()
        self.assertEqual(self.rows()["a"][4], "0")

    def test_an_uncommitted_card_is_never_stale(self):
        self.write("src/a.rs", "1\n")
        self.commit("code", 1)
        self.write("test-runs/demo.toml", self.list_text(card("a", ["src/*.rs"])))
        self.run_tool()
        self.assertEqual(self.rows()["a"][4], "0")

    def test_the_cards_own_block_decides_not_its_neighbours(self):
        self.write("test-runs/demo.toml", self.list_text(card("a", ["src/*.rs"]), card("b", ["src/*.rs"])))
        self.write("src/a.rs", "1\n")
        self.commit("both", 1)
        self.write("test-runs/demo.toml", self.list_text(card("a", ["src/*.rs"]), card("b", ["src/*.rs"], 'level = "x"')))
        self.commit("b only", 3)
        self.write("src/a.rs", "2\n")
        self.commit("code", 2)
        self.run_tool()
        rows = self.rows()
        self.assertEqual((rows["a"][4], rows["b"][4]), ("1", "0"))

    def test_globs_match_one_segment_or_many(self):
        files = ["src/a.rs", "src/a/b.rs", "docs/x.md"]
        self.assertEqual(ts.match_paths(["src/*.rs"], files), ["src/a.rs"])
        self.assertEqual(ts.match_paths(["src/**"], files), ["src/a.rs", "src/a/b.rs"])
        self.assertEqual(ts.match_paths(["src/"], files), ["src/a.rs", "src/a/b.rs"])
        self.assertEqual(ts.match_paths(["src/**/b.rs"], files), ["src/a/b.rs"])

    def test_since_pass_follows_the_pass_build(self):
        self.write("test-runs/demo.toml", self.list_text(card("a", ["src/*.rs"])))
        self.write("src/a.rs", "1\n")
        built = self.commit("card and code", 1)
        self.write("src/a.rs", "2\n")
        self.commit("later code", 2)
        lines = [{"test": "a", "rev": 1, "verdict": "pass", "build": built[:7] + "-dirty.abc123"},
                 {"test": "a", "rev": 1, "verdict": "fail", "build": "unknown"}]
        self.write("results/demo.jsonl", "".join(json.dumps(d) + "\n" for d in lines))
        self.run_tool()
        r = self.rows()["a"]
        self.assertEqual((r[5], r[6]), ("1", "-"))

    def test_a_pass_after_the_code_is_zero(self):
        self.write("test-runs/demo.toml", self.list_text(card("a", ["src/*.rs"])))
        self.write("src/a.rs", "1\n")
        self.commit("x", 1)
        self.write("README.md", "y\n")
        built = self.commit("unrelated", 2)
        self.write("results/demo.jsonl", json.dumps({"test": "a", "rev": 1, "verdict": "pass", "build": built[:7]}) + "\n")
        self.run_tool()
        self.assertEqual(self.rows()["a"][5], "0")

    def test_an_unknown_build_is_unknown(self):
        self.write("test-runs/demo.toml", self.list_text(card("a", ["src/*.rs"])))
        self.write("src/a.rs", "1\n")
        self.commit("x", 1)
        self.write("results/demo.jsonl",
                   json.dumps({"test": "a", "rev": 1, "verdict": "pass", "build": "deadbee-dirty.1"}) + "\n")
        self.run_tool()
        self.assertEqual(self.rows()["a"][5], "-")

    def test_a_card_without_covers_is_listed_and_never_stale(self):
        self.write("test-runs/demo.toml", self.list_text(card("a"), card("s", None, 'shell = "main_menu"')))
        self.write("src/a.rs", "1\n")
        self.commit("card", 1)
        self.write("src/a.rs", "2\n")
        self.commit("code", 2)
        self.run_tool()
        r = self.rows()["a"]
        self.assertEqual((r[3], r[4], r[5], r[6]), ("-", "0", "-", "-"))
        md = self.md()
        self.assertIn("demo/a", md.split("## Cards without covers")[1])
        self.assertNotIn("demo/s", md)

    def test_patterns_matching_nothing_are_listed(self):
        self.write("test-runs/demo.toml", self.list_text(card("a", ["src/nope.rs"])))
        self.commit("card", 1)
        self.run_tool()
        self.assertIn("src/nope.rs", self.md())

    def test_suggest_names_the_files_of_the_cards_commits(self):
        self.write("src/a.rs", "1\n")
        self.write("src/b.rs", "1\n")
        self.write("docs/x.md", "1\n")
        self.commit("base", 1)
        self.write("test-runs/demo.toml", self.list_text(card("a")))
        self.write("src/b.rs", "2\n")
        self.write("docs/x.md", "2\n")
        self.commit("card with b", 2)
        out = self.run_tool("--suggest")
        self.assertIn("demo/a: src/b.rs\n", out)


if __name__ == "__main__":
    unittest.main()
