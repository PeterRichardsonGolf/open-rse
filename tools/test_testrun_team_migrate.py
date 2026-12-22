"""Tests for tools/testrun_team_migrate.py.

    python3 -I tools/test_testrun_team_migrate.py
"""

import io
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import testrun_team_migrate as tm  # noqa: E402

HEAD = 'id = "l"\nfeature = "F"\n\n'


def card(cid, extra="", steps='"wait 1"', expect="", title="A scene", check='"Look at it"'):
    e = 'expect = [%s]\n' % expect if expect else ""
    return '[[test]]\nid = "%s"\nrev = 1\ntitle = "%s"\ncheck = [%s]\nlevel = "rm05"\n%ssteps = [%s]\n%s\n' % (cid, title, check, extra, steps, e)


class Migrate(unittest.TestCase):
    def run_one(self, text):
        return tm.migrate_text("l", HEAD + text)

    def test_a_card_with_team_steps_keeps_three(self):
        new, notes = self.run_one(card("a", steps='"pos 1,2,3 0", "team 3", "wait 1"'))
        self.assertIn('level = "rm05"\nteam = 3\n', new)
        self.assertEqual(notes, [])
        # an expect line that needs a team, a word in the title: the same
        new, _ = self.run_one(card("b", expect='"team_still after 2"'))
        self.assertIn("team = 3", new)
        new, _ = self.run_one(card("c", title="The squad enters"))
        self.assertIn("team = 3", new)
        new, _ = self.run_one(card("d", check='"Your teammate waits"'))
        self.assertIn("team = 3", new)
        new, _ = self.run_one(card("e", expect='"voice go"'))
        self.assertIn("team = 3", new)

    def test_a_card_without_team_needs_goes_to_none_and_is_printed(self):
        text = card("a", expect='"no_deaths"')
        new, notes = self.run_one(text)
        self.assertEqual(new, HEAD + text)
        self.assertEqual(notes, ["l/a: team 3 -> 0"])

    def test_running_twice_changes_nothing(self):
        once, _ = self.run_one(card("a", steps='"member 1 1,2,3"') + card("b"))
        twice, _ = tm.migrate_text("l", once)
        self.assertEqual(once, twice)
        self.assertEqual(once.count("team = 3"), 1)

    def test_shell_and_plan_teams_cards_are_left_alone(self):
        for extra in ("plan_teams = true\n", "team = 2\n"):
            text = card("a", extra=extra, steps='"team 1"')
            new, notes = self.run_one(text)
            self.assertEqual((new, notes), (HEAD + text, []))
        shell = '[[test]]\nid = "s"\nrev = 1\ntitle = "Menu team"\ncheck = ["x"]\nshell = "main_menu"\nsteps = ["wait 1"]\n'
        new, notes = self.run_one(shell)
        self.assertEqual((new, notes), (HEAD + shell, []))

    def test_check_exits_1_while_a_write_is_needed(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "l.toml")
            with open(path, "w") as f:
                f.write(HEAD + card("a", steps='"team 2"'))
            with redirect_stdout(io.StringIO()):
                self.assertEqual(tm.main(["--check", path]), 1)
                self.assertEqual(tm.main([path]), 0)
                self.assertEqual(tm.main(["--check", path]), 0)


if __name__ == "__main__":
    unittest.main()
