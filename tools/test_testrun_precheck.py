"""Tests for tools/testrun_precheck.py.

    python3 -I tools/test_testrun_precheck.py
"""

import json
import os
import shutil
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import testrun_precheck as tp  # noqa: E402

PASSED = ('# rr --testrun test-runs --testrun-check l t --json\n'
          'check l/t: PASS after 3.0 s, seed 7\n  pass    no_stuck\n'
          '{"testrun":{"list":"l","test":"t","mode":"check","pass":true,"held":null,"seed":7,"t":3.00,'
          '"checks":[{"line":"no_stuck","state":"pass"}],"checks_text":"no_stuck=pass;voice=pending","perf":""},"state":{}}\n')

HELD = ('# rr --testrun test-runs --testrun-check l t --after l:s --json\n'
        'the scene of t could not be set up: member 5 is not on the team\n'
        'check l/t: HELD member 5 is not on the team after 0.4 s, seed 7\n  pending no_stuck\n'
        '  scene at t=1.2: player (slot 0) feet (1, 2, 3), looking yaw 180\n'
        '{"testrun":{"list":"l","test":"t","mode":"check","pass":false,"held":"member 5 is not on the team","seed":7,'
        '"t":0.40,"checks":[],"checks_text":"no_stuck=pending","perf":""},"state":{}}\n')


class Line(unittest.TestCase):
    def test_a_pass_takes_its_checks_from_the_json_line(self):
        d = tp.precheck_line("l", "t", 2, "b1", 0, PASSED, 12.34, "frames/l/t.png")
        self.assertEqual(d, {"list": "l", "test": "t", "rev": 2, "build": "b1", "result": "pass", "reason": "",
                             "checks": "no_stuck=pass;voice=pending", "frame": "frames/l/t.png", "seconds": 12.3})

    def test_exit_1_is_a_fail_and_3_is_held_with_the_reason(self):
        self.assertEqual(tp.precheck_line("l", "t", 1, "b", 1, PASSED, 1)["result"], "fail")
        d = tp.precheck_line("l", "t", 1, "b", 3, HELD, 1)
        self.assertEqual((d["result"], d["reason"], d["checks"]), ("held", "member 5 is not on the team", "no_stuck=pending"))
        # without a JSON line the HELD line gives the reason
        no_json = "\n".join(ln for ln in HELD.splitlines() if not ln.startswith("{"))
        self.assertEqual(tp.precheck_line("l", "t", 1, "b", 3, no_json, 1)["reason"], "member 5 is not on the team")

    def test_a_timeout_or_a_crash_is_held(self):
        self.assertEqual(tp.precheck_line("l", "t", 1, "b", 124, "", 300, limit=300)["reason"], "the check did not end in 300 s")
        d = tp.precheck_line("l", "t", 1, "b", 101, "", 3)
        self.assertEqual((d["result"], d["reason"], d["checks"]), ("held", "rr ended with exit code 101", ""))

    def test_the_line_reads_as_the_pack_reads_it(self):
        d = tp.precheck_line("l", "t", 1, "b", 0, PASSED, 1)
        line = json.dumps(d, separators=(",", ":"))
        self.assertEqual(set(json.loads(line)), {"list", "test", "rev", "build", "result", "reason", "checks", "frame", "seconds"})


class Files(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()

    def tearDown(self):
        shutil.rmtree(self.dir)

    def put(self, rel, text):
        p = os.path.join(self.dir, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", encoding="utf-8") as f:
            f.write(text)
        return p

    def test_the_rev_comes_from_the_lists(self):
        self.put("lists/a.toml", 'id = "l"\nfeature = "f"\n[[test]]\nid = "t"\nrev = 4\n[[test]]\nid = "u"\n')
        lists = os.path.join(self.dir, "lists")
        self.assertEqual((tp.card_rev(lists, "l", "t"), tp.card_rev(lists, "l", "u"), tp.card_rev(lists, "l", "x")), (4, 1, None))

    def test_held_md_lists_each_held_card_with_its_evidence(self):
        held = tp.precheck_line("l", "t", 1, "b", 3, HELD, 1, "frames/l/t.png")
        passed = tp.precheck_line("l", "p", 1, "b", 0, PASSED, 1)
        for d in (held, passed):
            tp.append_locked(os.path.join(self.dir, "precheck.jsonl"), json.dumps(d))
        self.put("logs/l/t.txt", HELD)
        md = tp.held_md(self.dir, "/build/rr-precheck/b")
        self.assertIn("pass 1, fail 0, held 1", md)
        self.assertIn("## l/t", md)
        self.assertNotIn("## l/p", md)
        self.assertIn("- reason: member 5 is not on the team", md)
        self.assertIn("- frame: /build/rr-precheck/b/frames/l/t.png", md)
        self.assertIn("`rr --testrun test-runs --testrun-check l t --after l:s --json`", md)
        self.assertIn("the scene of t could not be set up: member 5 is not on the team", md)
        self.assertIn("  scene at t=1.2: player (slot 0) feet (1, 2, 3), looking yaw 180", md)
        self.assertNotIn('{"testrun"', md)

    def test_a_setup_warning_in_a_log_is_listed_and_the_card_is_not_held(self):
        passed = tp.precheck_line("l", "p", 1, "b", 0, PASSED, 1)
        tp.append_locked(os.path.join(self.dir, "precheck.jsonl"), json.dumps(passed))
        self.put("logs/l/p.txt", "# rr x\nsetup warning: look point 1,2,3 behind a wall at the start\n" + PASSED)
        md = tp.held_md(self.dir)
        self.assertIn("pass 1, fail 0, held 0", md)
        self.assertIn("- l/p: setup warning: look point 1,2,3 behind a wall at the start", md)

    def test_the_newest_line_of_a_card_counts(self):
        p = os.path.join(self.dir, "precheck.jsonl")
        tp.append_locked(p, json.dumps(tp.precheck_line("l", "t", 1, "b", 3, HELD, 1)))
        tp.append_locked(p, json.dumps(tp.precheck_line("l", "t", 1, "b", 0, PASSED, 1)))
        self.assertIn("pass 1, fail 0, held 0", tp.held_md(self.dir))

    def test_promote_copies_the_frame_and_writes_build_rev_and_seed(self):
        root, refs = os.path.join(self.dir, "pre"), os.path.join(self.dir, "refs")
        self.put("pre/frames/l/t.png", "png")
        self.put("pre/logs/l/t.txt", PASSED)
        self.put("lists/a.toml", 'id = "l"\nfeature = "f"\n[[test]]\nid = "t"\nrev = 3\n')
        copied, missing = tp.promote(root, refs, "b9", ["l/t", "l/gone", "", "# note"], os.path.join(self.dir, "lists"))
        self.assertEqual((copied, missing), (["l/t"], ["l/gone"]))
        with open(os.path.join(refs, "l", "t.png")) as f:
            self.assertEqual(f.read(), "png")
        with open(os.path.join(refs, "l", "t.txt")) as f:
            self.assertEqual(f.read(), "build b9\nrev 3\nseed 7\n")


if __name__ == "__main__":
    unittest.main()
