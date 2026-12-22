"""Build the tester's session from what changed since their last session.

    python3 -I tools/testrun_pack.py --build B --in .superpowers/testrun/B [--lists test-runs]
                                     [--data ~/.local/share/rogue-reborn] [--write]
    python3 -I tools/testrun_pack.py --build B --in DIR --promote

Reads the precheck lines (`precheck.jsonl`), the frames table (`frames.tsv`) and the stale table
(`stale.tsv`) from --in, the tester's results files and the lists. Every card gets one kind: `serve`
(new, changed or recheck), `auto` (passed by the precheck alone), `held`, `skip` or `hidden` (a shell
card). A dry run writes only `pack.md` to --in. `--write` also writes `<data>/test-runs/pack.txt`, a
copy of it beside `pack.md`, and a pass record for each auto-passed card. `--promote` writes
`promote.txt`: `<list>/<test>` for each card whose newest pass at its rev was made on build B.
"""

import glob
import json
import os
import sys
import time

sys.dont_write_bytecode = True
import tomllib

DEFAULT_DATA = "~/.local/share/rogue-reborn"
FRESH_WORDS = {"new": "new", "changed": "changed since you passed it", "recheck": "re-check after a fix"}


def utc_stamp(secs=None):
    """`yyyymmdd-hhmmss`, UTC: the form of `Record.time`."""
    return time.strftime("%Y%m%d-%H%M%S", time.gmtime(time.time() if secs is None else secs))


# ---- reading -------------------------------------------------------------------------------------

def load_lists(lists_dir):
    """[(list id, [card dict])], top-level files only. A card's `judge` becomes its effective judge:
    its own, else the list's, else `eyes` (every card defaults to eyes; only `none` may auto-pass).
    The card also gets `list`, and `index`, its place in the list."""
    out = []
    for path in sorted(glob.glob(os.path.join(lists_dir, "*.toml"))):
        with open(path, "rb") as f:
            data = tomllib.loads(f.read().decode("utf-8"))
        lid = data.get("id", os.path.splitext(os.path.basename(path))[0])
        cards = []
        for i, c in enumerate(data.get("test", [])):
            c = dict(c)
            c["list"] = lid
            c["index"] = i
            c["judge"] = c.get("judge") or data.get("judge") or "eyes"
            c.setdefault("rev", 1)
            cards.append(c)
        out.append((lid, cards))
    return out


def read_jsonl(path):
    """Every line that parses as a JSON object; none if there is no file."""
    if not os.path.exists(path):
        return []
    out = []
    with open(path, encoding="utf-8") as f:
        for n, ln in enumerate(f, 1):
            try:
                d = json.loads(ln)
            except ValueError:
                if ln.strip():
                    print("%s: line %d is damaged and left out" % (path, n), file=sys.stderr)
                continue
            if isinstance(d, dict):
                out.append(d)
    return out


def results_path(data, lid):
    return os.path.join(os.path.expanduser(data), "test-runs", "results", lid + ".jsonl")


def last_at_rev(records, card):
    """The newest record of the card at its current rev that is not a note (v1 and v2 lines alike)."""
    found = None
    for d in records:
        if d.get("test") == card["id"] and d.get("rev") == card["rev"] and d.get("verdict") != "note":
            found = d
    return found


def read_precheck(in_dir, build):
    """{(list, test): newest line for this build}."""
    out = {}
    for d in read_jsonl(os.path.join(in_dir, "precheck.jsonl")):
        if d.get("build") == build:
            out[(d.get("list"), d.get("test"))] = d
    return out


def read_tsv(path):
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as f:
        return [ln.rstrip("\n").split("\t") for ln in f if ln.strip()]


def read_frames(in_dir):
    return {(r[0], r[1]): r[2] for r in read_tsv(os.path.join(in_dir, "frames.tsv")) if len(r) >= 3}


def read_stale(in_dir):
    out = {}
    for r in read_tsv(os.path.join(in_dir, "stale.tsv")):
        if len(r) >= 7:
            out[(r[0], r[1])] = dict(stale=r[4] == "1", since_pass=r[5], since_fail=r[6])
    return out


# ---- the rules -----------------------------------------------------------------------------------

def split_checks(text):
    """A checks string as [(line, state)]."""
    return [tuple(s.rsplit("=", 1)) if "=" in s else (s, "") for s in (text or "").split(";") if s]


def checks_differ(a, b):
    """Whether two checks strings differ, leaving out every line that is pending on either side: a
    precheck under silent sound has `voice=pending` where the tester's pass has `voice=pass`, and
    the two say nothing about each other."""
    x, y = split_checks(a), split_checks(b)
    pending = {k for k, v in x + y if v == "pending"}
    return [t for t in x if t[0] not in pending] != [t for t in y if t[0] not in pending]


def all_pass(text):
    """Every check line is `=pass`; a pending one never counts."""
    items = [s for s in (text or "").split(";") if s]
    return bool(items) and all(s.rsplit("=", 1)[-1] == "pass" for s in items)


def decide(card, last, pre, frame, stale, chain_held=False, build=None):
    """(kind, word) for one card. `last` is the card's newest non-note record at its rev, `pre` its
    precheck line for the build, `frame` the frames status, `stale` its stale row (all or None).
    `chain_held` says the card carries on a held card or follows a held head. `build` is only used
    to keep a pass this tool recorded on the same build an `auto`, so a second run lists it again.
    A stale card (covered code changed after the card) is held only if the tester failed or skipped it
    at this rev; one never played (no pass, fail or skip; notes do not count) is not held for it."""
    if "shell" in card:
        return "hidden", ""
    if card.get("hold"):
        return "held", "hold: %s" % card["hold"]
    done = bool(last) and last.get("verdict") == "pass"
    # a stale card is held only when the tester failed or skipped it at this rev: a done card is
    # decided by its frame and checks, a never-played one goes on through the rules below
    if stale and stale["stale"] and last and not done:
        return "held", "stale: covered code changed after the card"
    if pre is None:
        return "held", "not prechecked"
    if pre.get("result") == "held":
        return "held", pre.get("reason") or "held by the precheck"
    if chain_held:
        return "held", "carries on a held card"
    if done:
        if build and last.get("by") == "auto" and last.get("build") == build:
            return "auto", ""
        since = stale["since_pass"] if stale else "-"
        # a missing frame counts as changed, a new one (no reference) as unchanged
        changed = frame in ("changed", "missing", None) or checks_differ(pre.get("checks"), last.get("checks"))
        if since == "1" and changed:
            return "serve", "changed"
        return "skip", "passed, unchanged"
    # the tester's own fail or skip at this rev is never passed over by the precheck
    blocked = bool(last) and last.get("verdict") in ("fail", "skip")
    if (not blocked and card.get("judge", "eyes") == "none" and not card.get("same_scene") and card.get("expect")
            and pre.get("result") == "pass" and all_pass(pre.get("checks"))):
        return "auto", ""
    if last and last.get("verdict") == "fail":
        # a fail stays failed until a commit after the fail's build touches the card's covers
        since_fail = stale["since_fail"] if stale else "-"
        if since_fail == "1":
            return "serve", "recheck"
        return "skip", "unchanged since your fail"
    return "serve", "new"


def setup_key(card, cards):
    """What a card's level is staged with, as the game's `setup_key` has it: a follower's is its
    head's. Two cards with an equal key can share one loaded level."""
    head = card.get("same_scene")
    if head:
        card = next((c for c in cards if c["id"] == head and not c.get("same_scene")), card)
    plan = bool(card.get("plan_teams", False))
    return (str(card.get("level", "")).lower(), card.get("difficulty", "medium"), card.get("mission"), plan,
            card.get("team", 3 if plan else 0), card.get("terrorists"), card.get("hunt_safe_distance", 0),
            bool(card.get("hunt_uncapped", False)), tuple(card.get("rules_off", [])),
            "terrorists none" not in card.get("steps", []))


def carries_on(card, cards):
    """Whether a `keep_level` card carries on the card before it: only with the same setup (with
    another the level is loaded again, and nothing carries)."""
    i = card["index"]
    return bool(card.get("keep_level")) and i > 0 and setup_key(cards[i - 1], cards) == setup_key(card, cards)


def decide_all(lists, records_of, pre, frames, stale, build=None):
    """{(list, test): (kind, word)}, in list order so a held card holds the ones that follow it."""
    out = {}
    for lid, cards in lists:
        recs = records_of(lid)
        for c in cards:
            key = (lid, c["id"])
            chain_held = False
            if carries_on(c, cards):
                chain_held = out[(lid, cards[c["index"] - 1]["id"])][0] == "held"
            head = c.get("same_scene")
            if head and out.get((lid, head), ("", ""))[0] == "held":
                chain_held = True
            out[key] = decide(c, last_at_rev(recs, c), pre.get(key), frames.get(key), stale.get(key), chain_held, build)
    return out


# ---- writing -------------------------------------------------------------------------------------

def json_string(s):
    """A JSON string the way the game writes one (`json_string` in testrun.rs)."""
    out = ['"']
    for ch in s:
        if ch == '"':
            out.append('\\"')
        elif ch == "\\":
            out.append("\\\\")
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\t":
            out.append("\\t")
        elif ord(ch) < 0x20:
            out.append("\\u%04x" % ord(ch))
        else:
            out.append(ch)
    out.append('"')
    return "".join(out)


def auto_record_line(card, build, checks, now):
    """The results line of an auto-passed card, key order as `Record::to_line`."""
    return ('{"list":%s,"test":%s,"rev":%d,"verdict":"pass","note":"","mark":"","build":%s,"time":%s,"checks":%s,"by":"auto"}'
            % (json_string(card["list"]), json_string(card["id"]), card["rev"], json_string(build),
               json_string(now), json_string(checks)))


def append_line(path, line):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    lead = ""
    if os.path.exists(path) and os.path.getsize(path):
        with open(path, "rb") as f:
            f.seek(-1, 2)
            lead = "" if f.read(1) == b"\n" else "\n"
    with open(path, "a", encoding="utf-8") as f:
        f.write(lead + line + "\n")
        f.flush()
        os.fsync(f.fileno())


def pack_txt(build, stamp, lists, kinds, pre):
    lines = ["# pack %s %s" % (build, stamp)]
    for lid, cards in lists:
        for c in cards:
            kind, word = kinds[(lid, c["id"])]
            name = "%s/%s" % (lid, c["id"])
            word = " ".join(word.split())
            if kind == "serve":
                lines.append("serve %s %s" % (name, word))
            elif kind == "auto":
                lines.append("auto " + name)
            elif kind == "held":
                lines.append("held %s %s" % (name, word))
    return "\n".join(lines) + "\n"


def pack_md(build, lists, kinds, pre, records_of):
    names = {}
    for lid, cards in lists:
        for c in cards:
            names[(lid, c["id"])] = c
    by = {}
    for key, (kind, word) in kinds.items():
        by.setdefault(kind if kind != "serve" else "serve " + word, []).append((key, word))
    n = lambda k: len(by.get(k, []))
    out = ["# Session pack for %s" % build, "", "## Counts", ""]
    out += ["- serve new: %d" % n("serve new"), "- serve changed: %d" % n("serve changed"),
            "- serve recheck: %d" % n("serve recheck"), "- auto-passed: %d" % n("auto"),
            "- held: %d" % n("held"), "- skipped: %d" % n("skip"), "- hidden (shell): %d" % n("hidden"), ""]
    out += ["## Served cards", ""]
    for word in ("new", "changed", "recheck"):
        out.append("### %s (%d)" % (FRESH_WORDS[word], n("serve " + word)))
        out += ["- %s/%s" % key for key, _ in by.get("serve " + word, [])]
        out.append("")
    out += ["## Auto-passed cards (%d)" % n("auto"), ""]
    out += ["- %s/%s" % key for key, _ in by.get("auto", [])]
    out += ["", "## Held cards (%d)" % n("held"), ""]
    for (lid, tid), word in by.get("held", []):
        p = pre.get((lid, tid)) or {}
        out.append("- %s/%s: %s" % (lid, tid, word))
        out.append("  - log: logs/%s/%s.txt" % (lid, tid))
        out.append("  - frame: %s" % (p.get("frame") or "frames/%s/%s.png" % (lid, tid)))
        out.append("  - reproduce: `RUN_RR --testrun-check %s %s`" % (lid, tid))
    out += ["", "## Shell cards (%d)" % n("hidden"), ""]
    for (lid, tid), _ in by.get("hidden", []):
        out.append("- %s/%s: precheck %s" % (lid, tid, (pre.get((lid, tid)) or {}).get("result", "none")))
    tags = {}
    for lid, cards in lists:
        recs = records_of(lid)
        for c in cards:
            last = last_at_rev(recs, c)
            if last and last.get("verdict") == "fail":
                for t in [t for t in (last.get("tags") or "").split(",") if t] or ["untagged"]:
                    tags.setdefault(t, []).append("%s/%s" % (lid, c["id"]))
    out += ["", "## Fails by tag", ""]
    for t in sorted(tags):
        out.append("- %s (%d): %s" % (t, len(tags[t]), ", ".join(tags[t])))
    return "\n".join(out) + "\n"


def promote_list(build, lists, records_of):
    """`list/test` for each card whose newest pass at its rev was made on this build."""
    out = []
    for lid, cards in lists:
        recs = records_of(lid)
        for c in cards:
            last = last_at_rev(recs, c)
            if last and last.get("verdict") == "pass" and last.get("build") == build:
                out.append("%s/%s" % (lid, c["id"]))
    return out


def main(argv=None, now=None):
    import argparse
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--build", required=True)
    ap.add_argument("--in", dest="in_dir", required=True)
    ap.add_argument("--lists", default="test-runs")
    ap.add_argument("--data", default=DEFAULT_DATA)
    ap.add_argument("--write", action="store_true")
    ap.add_argument("--promote", action="store_true")
    a = ap.parse_args(argv)
    lists = load_lists(a.lists)
    records_of = lambda lid: read_jsonl(results_path(a.data, lid))
    os.makedirs(a.in_dir, exist_ok=True)
    if a.promote:
        names = promote_list(a.build, lists, records_of)
        with open(os.path.join(a.in_dir, "promote.txt"), "w", encoding="utf-8") as f:
            f.write("".join(n + "\n" for n in names))
        print("promote: %d cards" % len(names))
        return
    pre = read_precheck(a.in_dir, a.build)
    # a precheck line of another rev says nothing about this card
    cards = {(lid, c["id"]): c for lid, cs in lists for c in cs}
    pre = {k: v for k, v in pre.items() if k in cards and v.get("rev", cards[k]["rev"]) == cards[k]["rev"]}
    kinds = decide_all(lists, records_of, pre, read_frames(a.in_dir), read_stale(a.in_dir), a.build)
    stamp = now or utc_stamp()
    md = pack_md(a.build, lists, kinds, pre, records_of)
    with open(os.path.join(a.in_dir, "pack.md"), "w", encoding="utf-8") as f:
        f.write(md)
    autos = [k for k, (kind, _) in kinds.items() if kind == "auto"]
    if a.write:
        txt = pack_txt(a.build, stamp, lists, kinds, pre)
        os.makedirs(os.path.join(os.path.expanduser(a.data), "test-runs"), exist_ok=True)
        for p in (os.path.join(os.path.expanduser(a.data), "test-runs", "pack.txt"), os.path.join(a.in_dir, "pack.txt")):
            with open(p, "w", encoding="utf-8") as f:
                f.write(txt)
        for key in autos:
            c = cards[key]
            if last_at_rev(records_of(key[0]), c) is None or last_at_rev(records_of(key[0]), c).get("verdict") != "pass":
                append_line(results_path(a.data, key[0]), auto_record_line(c, a.build, pre[key].get("checks", ""), stamp))
    print("%s: %d serve, %d auto, %d held" % ("wrote" if a.write else "dry run", sum(k == "serve" for k, _ in kinds.values()),
                                              len(autos), sum(k == "held" for k, _ in kinds.values())))


if __name__ == "__main__":
    main(sys.argv[1:])
