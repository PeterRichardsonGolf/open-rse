#!/usr/bin/env python3
"""Tests of tools/public-strip.py:  python3 -I tools/test_public_strip.py"""
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
RIG = '[[test]]\nid = "rig"\nsteps = ["console viewmodel_arms 1"]\n\n'
CARD = '[[test]]\nid = "{}"\nkeep_level = true\nsteps = ["wait 1"]\n\n'


class Strip(unittest.TestCase):
    def strip(self, cards):
        with tempfile.TemporaryDirectory() as d:
            os.mkdir(os.path.join(d, "test-runs"))
            with open(os.path.join(d, "Cargo.toml"), "w", encoding="utf-8") as f:
                f.write("[features]\n")
            p = os.path.join(d, "test-runs", "qa.toml")
            with open(p, "w", encoding="utf-8") as f:
                f.write('id = "qa"\n\n' + cards)
            subprocess.run([sys.executable, "-I", os.path.join(HERE, "public-strip.py"), d], check=True)
            with open(p, encoding="utf-8") as f:
                return f.read()

    def test_the_card_that_becomes_the_first_carries_no_level_over(self):
        out = self.strip(RIG + CARD.format("a") + CARD.format("b"))
        self.assertNotIn("rig", out)
        first, second = out.split("[[test]]")[1:]
        self.assertNotIn("keep_level", first)
        self.assertIn("keep_level = true", second)


if __name__ == "__main__":
    unittest.main()
