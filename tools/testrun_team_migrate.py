"""Write `team = 3` into the test cards that need teammates; the rest now get none.

    python3 -I tools/testrun_team_migrate.py [--check] test-runs/*.toml test-runs/regress/*.toml

A card with no `team` key used to have a team of 3; now it has none. For each `[[test]]` with no
`team =` line, no `shell`, no `same_scene` and no `plan_teams = true`, this writes `team = 3` after the
`level =` line when its steps, its expect lines, or its title and check words need a team.
Any other card is left as it is, and printed as `list/test: team 3 -> 0` for review. Running it again
changes nothing. With --check, nothing is written and the exit status is 1 if a write is still needed.
"""

import re
import sys

sys.dont_write_bytecode = True
import tomllib

STEP_WORDS = {"team", "member", "down", "order"}
EXPECT_KINDS = {"team_inside", "stack_both_sides", "no_team_hurt", "team_action", "team_within", "team_still",
                "team_crouched", "members_alive", "order", "voice", "facing_ladder"}
WORDS = re.compile(r"\b(team|teammate|member|squad)s?\b", re.I)


def first_word(line):
    parts = line.split()
    return parts[0] if parts else ""


def needs_team(t):
    if any(first_word(s) in STEP_WORDS for s in t.get("steps", [])):
        return True
    if any(first_word(e) in EXPECT_KINDS for e in t.get("expect", [])):
        return True
    return any(WORDS.search(w) for w in [t.get("title", "")] + list(t.get("check", [])))


def migrate_text(list_id, text):
    """Returns the new text and the lines to print for the cards that stay without a team"""
    tests = tomllib.loads(text).get("test", [])
    lines = text.split("\n")
    starts = [i for i, l in enumerate(lines) if l.strip() == "[[test]]"]
    assert len(starts) == len(tests), "%s: a [[test]] line is not a plain line" % list_id
    notes = []
    inserts = []
    for n, t in enumerate(tests):
        if "team" in t or "shell" in t or "same_scene" in t or t.get("plan_teams"):
            continue
        if needs_team(t):
            end = starts[n + 1] if n + 1 < len(starts) else len(lines)
            at = next((i for i in range(starts[n], end) if lines[i].startswith("level =")), None)
            if at is None:
                notes.append("%s/%s: no level line to write team after" % (list_id, t.get("id")))
            else:
                inserts.append(at + 1)
        else:
            notes.append("%s/%s: team 3 -> 0" % (list_id, t.get("id")))
    for at in sorted(inserts, reverse=True):
        lines.insert(at, "team = 3")
    return "\n".join(lines), notes


def main(argv):
    check = "--check" in argv
    paths = [a for a in argv if a != "--check"]
    needed = False
    for path in paths:
        with open(path, encoding="utf-8") as f:
            text = f.read()
        list_id = tomllib.loads(text).get("id", path)
        new, notes = migrate_text(list_id, text)
        for note in notes:
            print(note)
        if new != text:
            needed = True
            if not check:
                with open(path, "w", encoding="utf-8") as f:
                    f.write(new)
    return 1 if check and needed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
