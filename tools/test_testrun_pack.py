"""Tests for tools/testrun_pack.py.

    python3 -I tools/test_testrun_pack.py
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

import testrun_pack as tp  # noqa: E402

B = "abc1234"
OK = "a=pass;b=pass"


def card(cid="c", **kw):
    c = {"id": cid, "list": "l", "rev": 1, "judge": "none", "expect": ["x"], "index": 0}
    c.update(kw)
    return c


def pre(result="pass", checks=OK, **kw):
    d = {"list": "l", "test": "c", "rev": 1, "build": B, "result": result, "reason": "", "checks": checks,
         "frame": "frames/l/c.png"}
    d.update(kw)
    return d


def rec(verdict="pass", checks=OK, **kw):
    d = {"list": "l", "test": "c", "rev": 1, "verdict": verdict, "note": "", "mark": "", "build": "old", "time": "20261201-000000",
         "checks": checks}
    d.update(kw)
    return d


def st(stale=False, since_pass="-", since_fail="-"):
    return dict(stale=stale, since_pass=since_pass, since_fail=since_fail)


class Rules(unittest.TestCase):
    def test_a_shell_card_is_hidden(self):
        self.assertEqual(tp.decide(card(shell="sh x"), None, pre(), "new", None)[0], "hidden")
        self.assertEqual(tp.decide(card(shell="sh x", hold="why"), None, None, None, None)[0], "hidden")

    def test_a_card_with_hold_is_held(self):
        self.assertEqual(tp.decide(card(hold="needs the map"), None, pre(), "new", None), ("held", "hold: needs the map"))

    def test_a_failed_or_skipped_stale_card_is_held(self):
        for verdict in ("fail", "skip"):
            self.assertEqual(tp.decide(card(), rec(verdict), pre(), "new", st(True)),
                             ("held", "stale: covered code changed after the card"))

    def test_a_never_played_stale_card_goes_on_through_the_rules(self):
        self.assertEqual(tp.decide(card(judge="eyes"), None, pre(), "new", st(True)), ("serve", "new"))
        # a note is not a play: `last` leaves notes out, so the card is still never played
        self.assertEqual(tp.decide(card(judge="eyes"), tp.last_at_rev([rec("note")], card()), pre(), "new", st(True)),
                         ("serve", "new"))
        self.assertEqual(tp.decide(card(), None, pre(), "new", st(True)), ("auto", ""))

    def test_a_never_played_stale_card_with_no_precheck_is_held(self):
        self.assertEqual(tp.decide(card(), None, None, "new", st(True)), ("held", "not prechecked"))

    def test_a_never_played_stale_card_keeps_its_precheck_hold(self):
        self.assertEqual(tp.decide(card(), None, pre("held", reason="no floor"), "new", st(True)), ("held", "no floor"))

    def test_a_never_played_stale_card_that_carries_on_a_held_card_is_held(self):
        self.assertEqual(tp.decide(card(), None, pre(), "new", st(True), chain_held=True),
                         ("held", "carries on a held card"))

    def test_a_passed_card_is_not_held_as_stale(self):
        kind = tp.decide(card(), rec(), pre(), "changed", st(True, since_pass="1"))
        self.assertEqual(kind, ("serve", "changed"))

    def test_a_card_with_no_precheck_is_held(self):
        self.assertEqual(tp.decide(card(), None, None, "new", None), ("held", "not prechecked"))

    def test_a_held_precheck_is_held_with_its_reason(self):
        self.assertEqual(tp.decide(card(), None, pre("held", reason="no floor"), "new", None), ("held", "no floor"))

    def test_a_card_that_carries_on_a_held_card_is_held(self):
        self.assertEqual(tp.decide(card(), None, pre(), "new", None, chain_held=True), ("held", "carries on a held card"))
        lists = [("l", [card("a", index=0), card("b", index=1, keep_level=True), card("c", index=2, same_scene="b"),
                        card("d", index=3)])]
        prechecks = {("l", t): pre(test=t) for t in "abcd"}
        prechecks[("l", "a")] = pre("held", reason="r")
        kinds = tp.decide_all(lists, lambda lid: [], prechecks, {}, {})
        self.assertEqual(kinds[("l", "a")][0], "held")
        self.assertEqual(kinds[("l", "b")], ("held", "carries on a held card"))
        self.assertEqual(kinds[("l", "c")], ("held", "carries on a held card"))
        self.assertNotEqual(kinds[("l", "d")][0], "held")

    def test_a_keep_level_card_of_another_setup_carries_on_nothing(self):
        # As the game has it: with another setup the level loads again, so a held card before it
        # does not hold it
        lists = [("l", [card("a", index=0, level="rm05"), card("b", index=1, level="rm05", keep_level=True, team=2),
                        card("c", index=2, level="RM05", keep_level=True, team=2)])]
        prechecks = {("l", t): pre(test=t) for t in "abc"}
        prechecks[("l", "a")] = pre("held", reason="r")
        kinds = tp.decide_all(lists, lambda lid: [], prechecks, {}, {})
        self.assertNotEqual(kinds[("l", "b")][0], "held")
        prechecks[("l", "b")] = pre("held", reason="r")
        kinds = tp.decide_all(lists, lambda lid: [], prechecks, {}, {})
        self.assertEqual(kinds[("l", "c")], ("held", "carries on a held card"))

    def test_a_done_card_is_served_changed_only_after_covered_code_changed(self):
        self.assertEqual(tp.decide(card(), rec(), pre(), "changed", st(since_pass="1")), ("serve", "changed"))
        self.assertEqual(tp.decide(card(), rec(), pre(), "changed", st(since_pass="0"))[0], "skip")
        self.assertEqual(tp.decide(card(), rec(), pre(), "changed", st(since_pass="-"))[0], "skip")
        self.assertEqual(tp.decide(card(), rec(), pre(), "same", st(since_pass="1"))[0], "skip")
        # the checks moved
        self.assertEqual(tp.decide(card(), rec(), pre(checks="a=pass;b=fail"), "same", st(since_pass="1")),
                         ("serve", "changed"))

    def test_a_missing_frame_counts_as_changed_and_pending_lines_are_ignored_in_the_compare(self):
        self.assertEqual(tp.decide(card(), rec(), pre(), "missing", st(since_pass="1")), ("serve", "changed"))
        self.assertEqual(tp.decide(card(), rec(), pre(), "new", st(since_pass="1"))[0], "skip")
        # a precheck under silent sound has voice=pending where the tester's pass has pass
        p = pre(checks="a=pass;voice=pending")
        r = rec(checks="a=pass;voice=pass")
        self.assertEqual(tp.decide(card(), r, p, "same", st(since_pass="1"))[0], "skip")
        self.assertEqual(tp.decide(card(), rec(checks="a=pass;b=pass;voice=pass"), p, "same", st(since_pass="1"))[0], "serve")

    def test_a_card_is_auto_passed_when_every_condition_holds(self):
        self.assertEqual(tp.decide(card(), None, pre(), "new", None), ("auto", ""))
        self.assertEqual(tp.decide(card(), rec("pass", by="auto", build="old"), pre(), "changed", st(since_pass="-"))[0], "skip")

    def test_each_missing_condition_stops_the_auto_pass(self):
        self.assertEqual(tp.decide(card(judge="eyes"), None, pre(), "new", None), ("serve", "new"))
        self.assertEqual(tp.decide(card(judge="ears"), None, pre(), "new", None), ("serve", "new"))
        self.assertEqual(tp.decide(card(same_scene="h"), None, pre(), "new", None), ("serve", "new"))
        self.assertEqual(tp.decide(card(expect=[]), None, pre(), "new", None), ("serve", "new"))
        c = card()
        del c["expect"]
        self.assertEqual(tp.decide(c, None, pre(), "new", None), ("serve", "new"))
        self.assertEqual(tp.decide(card(), None, pre("fail"), "new", None), ("serve", "new"))

    def test_a_tester_fail_or_skip_beats_an_auto_pass(self):
        for v in ("fail", "skip"):
            self.assertEqual(tp.decide(card(), rec(v), pre(), "changed", st(since_fail="1"))[0], "serve")
        self.assertEqual(tp.decide(card(), rec("fail"), pre(), "same", st(since_fail="0")), ("skip", "unchanged since your fail"))
        self.assertEqual(tp.decide(card(), rec("skip"), pre(), "same", st()), ("serve", "new"))

    def test_pending_lines_are_served_not_auto_passed(self):
        self.assertEqual(tp.decide(card(), None, pre(checks="a=pass;voice=pending"), "new", None), ("serve", "new"))
        self.assertEqual(tp.decide(card(), None, pre(checks=""), "new", None), ("serve", "new"))

    def test_a_failed_card_unchanged_since_its_fail_is_skipped(self):
        c = card(judge="eyes")
        self.assertEqual(tp.decide(c, rec("fail"), pre(), "same", st(since_fail="0")),
                         ("skip", "unchanged since your fail"))
        self.assertEqual(tp.decide(c, rec("fail"), pre(), "same", st(since_fail="1")), ("serve", "recheck"))
        # a fail stays failed until a covered commit lands after its build: a changed frame or an
        # unknown build alone does not serve it again
        self.assertEqual(tp.decide(c, rec("fail"), pre(), "same", st(since_fail="-")), ("skip", "unchanged since your fail"))
        self.assertEqual(tp.decide(c, rec("fail"), pre(), "changed", st(since_fail="0")), ("skip", "unchanged since your fail"))
        self.assertEqual(tp.decide(c, rec("fail"), pre(), "changed", st(since_fail="1")), ("serve", "recheck"))
        self.assertEqual(tp.decide(c, rec("fail"), pre(), "same", None), ("skip", "unchanged since your fail"))

    def test_anything_else_not_done_is_served_new(self):
        c = card(judge="eyes")
        self.assertEqual(tp.decide(c, None, pre(), "new", None), ("serve", "new"))
        self.assertEqual(tp.decide(c, rec("skip"), pre(), "same", st()), ("serve", "new"))

    def test_the_effective_judge_is_the_cards_else_the_lists_else_eyes(self):
        with Fixture() as fx:
            fx.write_list("l", 'judge = "none"\n', [("a", ""), ("b", 'judge = "eyes"\n')])
            fx.write_list("m", "", [("a", "")])
            lists = dict(tp.load_lists(fx.lists))
            self.assertEqual([c["judge"] for c in lists["l"]], ["none", "eyes"])
            self.assertEqual(lists["m"][0]["judge"], "eyes")


class Fixture:
    """A temp folder with lists, a data dir and an input dir. Removed by exact name."""

    def __enter__(self):
        base = os.path.join(os.path.expanduser("~"), ".cache", "rr-tmp")
        os.makedirs(base, exist_ok=True)
        self.dir = tempfile.mkdtemp(prefix="pack-test-", dir=base)
        self.lists = os.path.join(self.dir, "test-runs")
        self.data = os.path.join(self.dir, "data")
        self.inp = os.path.join(self.dir, "in")
        for d in (self.lists, self.inp, os.path.join(self.data, "test-runs", "results")):
            os.makedirs(d)
        return self

    def __exit__(self, *a):
        shutil.rmtree(self.dir)

    def write_list(self, lid, head, cards):
        text = 'id = "%s"\nfeature = "f"\n%s\n' % (lid, head)
        for cid, extra in cards:
            text += '[[test]]\nid = "%s"\nrev = 1\ntitle = "t"\nexpect = ["x"]\n%s\n' % (cid, extra)
        with open(os.path.join(self.lists, lid + ".toml"), "w", encoding="utf-8") as f:
            f.write(text)

    def results(self, lid, lines):
        with open(os.path.join(self.data, "test-runs", "results", lid + ".jsonl"), "w", encoding="utf-8") as f:
            for ln in lines:
                f.write((ln if isinstance(ln, str) else json.dumps(ln)) + "\n")

    def precheck(self, rows):
        with open(os.path.join(self.inp, "precheck.jsonl"), "w", encoding="utf-8") as f:
            for r in rows:
                f.write(json.dumps(r) + "\n")

    def run(self, *extra):
        tp.main(["--build", B, "--in", self.inp, "--lists", self.lists, "--data", self.data, *extra], now="20261208-120000")

    def read(self, *parts):
        with open(os.path.join(*parts), encoding="utf-8") as f:
            return f.read()

    def result_lines(self, lid):
        return [json.loads(x) for x in self.read(self.data, "test-runs", "results", lid + ".jsonl").splitlines()]


class Files(unittest.TestCase):
    def test_a_v1_results_file_reads(self):
        with Fixture() as fx:
            fx.write_list("l", "", [("c", 'judge = "eyes"\n')])
            fx.results("l", [
                '{"list":"l","test":"c","rev":1,"verdict":"fail","note":"bad","mark":"m","build":"old","time":"20261201-000000"}',
                '{"list":"l","test":"c","rev":1,"verdict":"note","note":"more","mark":"","build":"old","time":"20261201-000100"}',
                "not json",
            ])
            fx.precheck([pre()])
            fx.run()
            md = fx.read(fx.inp, "pack.md")
            # the note changes nothing: the last verdict is the fail, with no tags
            self.assertIn("untagged (1): l/c", md)
            # nothing covered changed after the fail: it stays failed and is not served again
            self.assertIn("serve recheck: 0", md)
            self.assertIn("skipped: 1", md)
            # a covered commit after the fail's build serves it for a re-check
            with open(os.path.join(fx.inp, "stale.tsv"), "w") as f:
                f.write("l\tc\t-\t-\t0\t-\t1\n")
            fx.run()
            self.assertIn("serve recheck: 1", fx.read(fx.inp, "pack.md"))

    def test_dry_run_writes_no_pack_and_no_record(self):
        with Fixture() as fx:
            fx.write_list("l", 'judge = "none"\n', [("c", "")])
            fx.precheck([pre()])
            fx.run()
            self.assertTrue(os.path.exists(os.path.join(fx.inp, "pack.md")))
            self.assertIn("auto-passed: 1", fx.read(fx.inp, "pack.md"))
            self.assertFalse(os.path.exists(os.path.join(fx.inp, "pack.txt")))
            self.assertFalse(os.path.exists(os.path.join(fx.data, "test-runs", "pack.txt")))
            self.assertEqual(os.listdir(os.path.join(fx.data, "test-runs", "results")), [])

    def test_write_makes_the_pack_and_the_auto_pass_record(self):
        with Fixture() as fx:
            fx.write_list("l", 'judge = "none"\n', [("c", ""), ("e", 'judge = "eyes"\n'), ("h", 'hold = "no"\n')])
            fx.precheck([pre(), pre(test="e"), pre(test="h")])
            fx.run("--write")
            txt = fx.read(fx.data, "test-runs", "pack.txt")
            self.assertEqual(txt.splitlines(), ["# pack %s 20261208-120000" % B, "auto l/c", "serve l/e new", "held l/h hold: no"])
            self.assertEqual(txt, fx.read(fx.inp, "pack.txt"))
            (r,) = fx.result_lines("l")
            self.assertEqual(r, {"list": "l", "test": "c", "rev": 1, "verdict": "pass", "note": "", "mark": "", "build": B,
                                 "time": "20261208-120000", "checks": OK, "by": "auto"})
            # a second run lists the same auto-pass and records nothing more
            fx.run("--write")
            self.assertEqual(len(fx.result_lines("l")), 1)
            self.assertIn("auto l/c", fx.read(fx.inp, "pack.txt"))

    def test_the_pack_md_lists_held_evidence_and_the_tags(self):
        with Fixture() as fx:
            fx.write_list("l", "", [("h", ""), ("f", "")])
            fx.precheck([pre("held", reason="no floor", test="h"), pre(test="f")])
            fx.results("l", [rec("fail", test="f", tags="setup,teammates")])
            fx.run()
            md = fx.read(fx.inp, "pack.md")
            self.assertIn("- l/h: no floor", md)
            self.assertIn("logs/l/h.txt", md)
            self.assertIn("frames/l/c.png", md)
            self.assertIn("`RUN_RR --testrun-check l h`", md)
            self.assertIn("setup (1): l/f", md)
            self.assertIn("teammates (1): l/f", md)

    def test_a_shell_card_is_listed_with_its_precheck_result(self):
        with Fixture() as fx:
            fx.write_list("l", "", [("s", 'shell = "sh x"\n')])
            fx.precheck([pre("fail", test="s")])
            fx.run()
            md = fx.read(fx.inp, "pack.md")
            self.assertIn("l/s: precheck fail", md)
            self.assertIn("hidden (shell): 1", md)

    def test_promote_lists_passes_on_this_build_only(self):
        with Fixture() as fx:
            fx.write_list("l", "", [("a", ""), ("b", ""), ("c", ""), ("d", "")])
            fx.results("l", [rec(test="a", build=B), rec(test="b", build="other"), rec(test="c", build=B, by="auto"),
                             rec("fail", test="d", build=B), rec(test="a", rev=0, build=B)])
            fx.run("--promote")
            self.assertEqual(fx.read(fx.inp, "promote.txt").splitlines(), ["l/a", "l/c"])

    def test_a_precheck_of_another_rev_does_not_count(self):
        with Fixture() as fx:
            fx.write_list("l", 'judge = "none"\n', [("c", "")])
            fx.precheck([pre(rev=2)])
            fx.run()
            self.assertIn("held: 1", fx.read(fx.inp, "pack.md"))

    def test_a_precheck_line_without_a_build_is_not_this_builds(self):
        with Fixture() as fx:
            fx.write_list("l", 'judge = "none"\n', [("c", "")])
            d = pre()
            del d["build"]
            fx.precheck([d])
            fx.run()
            self.assertIn("held: 1", fx.read(fx.inp, "pack.md"))

    def test_a_reason_with_a_newline_stays_on_one_pack_line(self):
        with Fixture() as fx:
            fx.write_list("l", "", [("c", "")])
            fx.precheck([pre("held", reason="a\nb\tc")])
            fx.run("--write")
            self.assertEqual(fx.read(fx.inp, "pack.txt").splitlines()[1], "held l/c a b c")

    def test_a_results_file_without_a_final_newline_keeps_its_records_apart(self):
        with Fixture() as fx:
            fx.write_list("l", 'judge = "none"\n', [("c", "")])
            fx.precheck([pre()])
            old = '{"list":"l","test":"z","rev":1,"verdict":"pass","note":"","mark":"","build":"o","time":"1"}'
            path = os.path.join(fx.data, "test-runs", "results", "l.jsonl")
            with open(path, "w") as f:
                f.write(old)
            fx.run("--write")
            lines = fx.read(path).splitlines()
            self.assertEqual(lines[0], old)
            self.assertEqual(json.loads(lines[1])["by"], "auto")

    def test_the_tables_are_read(self):
        with Fixture() as fx:
            with open(os.path.join(fx.inp, "frames.tsv"), "w") as f:
                f.write("l\tc\tchanged\t0.1200\n")
            with open(os.path.join(fx.inp, "stale.tsv"), "w") as f:
                f.write("l\tc\tabc\tdef\t1\t1\t-\n")
            self.assertEqual(tp.read_frames(fx.inp), {("l", "c"): "changed"})
            self.assertEqual(tp.read_stale(fx.inp), {("l", "c"): dict(stale=True, since_pass="1", since_fail="-")})


# ---- the pack's copy of the game's rules, against the game ---------------------------------------
#
# testrun_pack.py keeps its own copy of the game's setup key, of the carried and follower chains and
# of the judge rule. tests/testrun_pack_agrees.rs runs `rr --testrun order` on test-runs/, writes the
# game's own judge of each card, and runs `AgreesWithTheGame` below on them: the copy must say the
# same of every card.

def fnv(text):
    """The game's `testrun::fnv`: a card's seed when neither it nor its list gives one."""
    h = 0xcbf29ce484222325
    for b in text.encode("utf-8"):
        h = ((h ^ b) * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return h


def list_seeds(lists_dir):
    """{list id: its top-level seed or None}."""
    import glob
    import tomllib
    out = {}
    for path in sorted(glob.glob(os.path.join(lists_dir, "*.toml"))):
        with open(path, "rb") as f:
            data = tomllib.loads(f.read().decode("utf-8"))
        out[data.get("id", os.path.splitext(os.path.basename(path))[0])] = data.get("seed")
    return out


def pack_follow(before, card, cards_of, seeds):
    """How the pack's copy says `card` follows `before` (the game's `testrun_order::follow`)."""
    kb, kc = tp.setup_key(before, cards_of[before["list"]]), tp.setup_key(card, cards_of[card["list"]])
    if kb != kc:
        return "reload"
    head = card.get("same_scene")
    if head and (head == before["id"] or before.get("same_scene") == head):
        return "same"
    if card.get("keep_level"):
        return "carry"

    def seed(c):
        h = c.get("same_scene")
        if h:
            c = next((x for x in cards_of[c["list"]] if x["id"] == h and not x.get("same_scene")), c)
        s = c.get("seed", seeds.get(c["list"]))
        return fnv(c["id"]) if s is None else s
    # the last part of the key: the card keeps the level's terrorists
    if kc[-1] and seed(before) != seed(card):
        return "reload"
    return "reset"


def pack_held(lists):
    """{(list, test)} the pack's chain rules hold: a `hold`, or carrying on or following a held card."""
    held = set()
    for lid, cards in lists:
        for c in cards:
            if c.get("hold"):
                held.add((lid, c["id"]))
            elif tp.carries_on(c, cards) and (lid, cards[c["index"] - 1]["id"]) in held:
                held.add((lid, c["id"]))
            elif c.get("same_scene") and (lid, c["same_scene"]) in held:
                held.add((lid, c["id"]))
    return held


def order_disagreements(lists, order_text, judges=None, seeds=None):
    """Where the pack's copy and the game's `rr --testrun order` (and the game's judges, `list/test`
    to `eyes|ears|none`) disagree, as lines; none when they agree on every card."""
    seeds = seeds or {}
    cards_of = {lid: cards for lid, cards in lists}
    by_name = {"%s/%s" % (lid, c["id"]): c for lid, cards in lists for c in cards}
    rows = [ln.split("\t") for ln in order_text.splitlines() if ln.count("\t") == 2]
    queue = [r for r in rows if r[2] != "shell"]
    shells = [r[0] for r in rows if r[2] == "shell"]
    out = []
    held = pack_held(lists)
    want_queue = {n for n, c in by_name.items() if "shell" not in c and (c["list"], c["id"]) not in held}
    want_shells = {n for n, c in by_name.items() if "shell" in c and not c.get("hold")}
    got_queue = [r[0] for r in queue]
    for n in sorted(want_queue - set(got_queue)):
        out.append("%s: the pack plays it, the game holds it back" % n)
    for n in sorted(set(got_queue) - want_queue):
        out.append("%s: the game plays it, the pack holds it back" % n)
    if len(got_queue) != len(set(got_queue)):
        out.append("the game's order has a card twice")
    if set(shells) != want_shells:
        out.append("shell cards differ: game %s, pack %s" % (sorted(set(shells)), sorted(want_shells)))
    for i, (name, after, how) in enumerate(queue):
        c = by_name.get(name)
        if c is None:
            out.append("%s: no such card in the lists" % name)
            continue
        if i == 0:
            want = "reload"
        else:
            b = by_name.get(queue[i - 1][0])
            want = pack_follow(b, c, cards_of, seeds) if b else "reload"
        if how != want:
            out.append("%s after %s: the game says %s, the pack's setup key says %s" % (name, queue[i - 1][0] if i else "-", how, want))
        want_after = queue[i - 1][0] if i and how != "reload" else "-"
        if after != want_after:
            out.append("%s: played after %s, not after %s" % (name, after, want_after))
        # A card the pack holds with the one before it must be carried on that card. (The game may
        # also carry a `keep_level` card that is first in its list on another list's card of the
        # same setup: nothing holds it with that card, so the pack has no chain to compare.)
        carried = tp.carries_on(c, cards_of[c["list"]]) and not c.get("same_scene")
        if carried and how != "carry":
            out.append("%s: the pack says it carries on the card before, the game says %s" % (name, how))
        if carried and how == "carry" and after != "%s/%s" % (c["list"], cards_of[c["list"]][c["index"] - 1]["id"]):
            out.append("%s: carried after %s, not after the card before it in its list" % (name, after))
    for name, judge in sorted((judges or {}).items()):
        c = by_name.get(name)
        if c is None:
            out.append("%s: the game has a card the pack does not" % name)
        elif c.get("judge") != judge:
            out.append("%s: judged by %s in the pack, %s in the game" % (name, c.get("judge"), judge))
    if judges is not None:
        for n in sorted(set(by_name) - set(judges)):
            out.append("%s: the pack has a card the game does not" % n)
    return out


ORDER_LIST = '''id = "l"
feature = "f"
[[test]]
id = "one"
level = "rm05"
steps = ["terrorists none", "pos 1,2,3 0"]
[[test]]
id = "kept"
level = "rm05"
keep_level = true
judge = "none"
steps = ["terrorists none", "wait 1"]
[[test]]
id = "far"
level = "cl01"
[[test]]
id = "menu"
shell = "main_menu"
[[test]]
id = "two"
level = "rm05"
steps = ["terrorists none", "pos 4,5,6 90"]
[[test]]
id = "tail"
same_scene = "two"
[[test]]
id = "later"
level = "rm05"
hold = "waiting on art"
steps = ["terrorists none"]
[[test]]
id = "after-later"
level = "rm05"
keep_level = true
steps = ["terrorists none"]
'''

# What the game prints for ORDER_LIST (src/testrun_client.rs `order_lines`, which has the same list)
ORDER_TEXT = "l/one\t-\treload\nl/kept\tl/one\tcarry\nl/two\tl/kept\treset\nl/tail\tl/two\tsame\nl/far\t-\treload\nl/menu\t-\tshell\n"


class Agreement(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        with open(os.path.join(self.dir, "l.toml"), "w", encoding="utf-8") as f:
            f.write(ORDER_LIST)
        self.lists = tp.load_lists(self.dir)

    def tearDown(self):
        shutil.rmtree(self.dir)

    def test_the_games_order_of_the_same_list_agrees(self):
        judges = {"l/" + c["id"]: ("none" if c["id"] == "kept" else "eyes") for _, cs in self.lists for c in cs}
        self.assertEqual(order_disagreements(self.lists, "reading the game from x\n" + ORDER_TEXT, judges), [])

    def test_a_card_the_pack_would_carry_but_the_game_resets_disagrees(self):
        bad = ORDER_TEXT.replace("l/kept\tl/one\tcarry", "l/kept\tl/one\treset")
        self.assertTrue(any("l/kept" in d for d in order_disagreements(self.lists, bad)))

    def test_a_held_chain_the_game_plays_disagrees(self):
        bad = ORDER_TEXT.replace("l/far\t-\treload\n", "l/far\t-\treload\nl/after-later\t-\treload\n")
        self.assertIn("l/after-later: the game plays it, the pack holds it back", order_disagreements(self.lists, bad))

    def test_another_setup_key_disagrees(self):
        # the pack would say `two` follows `kept` by a reset; a game that reloads has another key
        bad = ORDER_TEXT.replace("l/two\tl/kept\treset", "l/two\t-\treload")
        self.assertTrue(any("l/two after l/kept" in d for d in order_disagreements(self.lists, bad)))

    def test_another_judge_disagrees(self):
        judges = {"l/" + c["id"]: "eyes" for _, cs in self.lists for c in cs}
        self.assertIn("l/kept: judged by none in the pack, eyes in the game", order_disagreements(self.lists, ORDER_TEXT, judges))


@unittest.skipUnless(os.environ.get("RR_ORDER_FILE"), "run by tests/testrun_pack_agrees.rs with the game's own order")
class AgreesWithTheGame(unittest.TestCase):
    def test_every_card_in_the_lists(self):
        lists_dir = os.environ.get("RR_ORDER_LISTS", "test-runs")
        with open(os.environ["RR_ORDER_FILE"], encoding="utf-8") as f:
            order = f.read()
        judges = None
        if os.environ.get("RR_JUDGE_FILE"):
            with open(os.environ["RR_JUDGE_FILE"], encoding="utf-8") as f:
                judges = dict(ln.rstrip("\n").split("\t") for ln in f if ln.count("\t") == 1)
        found = order_disagreements(tp.load_lists(lists_dir), order, judges, list_seeds(lists_dir))
        self.assertEqual(found, [], "\n".join(found))


if __name__ == "__main__":
    unittest.main()
