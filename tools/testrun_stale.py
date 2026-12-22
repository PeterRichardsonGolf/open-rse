"""Report the test cards whose covered code changed after the card did.

    python3 -I tools/testrun_stale.py [--lists test-runs] [--results DIR] [--out DIR] [--suggest]

A card may name the code it checks in `covers` (patterns over `git ls-files` paths). A card is stale
when the newest commit touching a covered file is newer than the newest commit touching the card's
own lines. Writes `stale.tsv` (list, test, card_commit, code_commit, stale, since_pass, since_fail)
and `stale.md` to --out. With --suggest, prints for each card without covers the `src/` files that
the commits touching the card's lines changed.
"""

import glob
import json
import os
import re
import subprocess
import sys

sys.dont_write_bytecode = True
import tomllib

DEFAULT_RESULTS = "~/.local/share/rogue-reborn/test-runs/results"
ZERO = "0" * 40


def git(repo, *args, check=True):
    r = subprocess.run(["git", "--literal-pathspecs", "-C", repo, *args], capture_output=True, text=True)
    if check and r.returncode != 0:
        raise SystemExit("git %s failed: %s" % (" ".join(args), r.stderr.strip()))
    return r


def glob_to_re(pat):
    """`*` stays in one path segment, `**` crosses segments, a trailing `/` covers the folder."""
    out, i = "", 0
    while i < len(pat):
        if pat.startswith("**/", i):
            out += "(?:.*/)?"
            i += 3
        elif pat.startswith("**", i):
            out += ".*"
            i += 2
        elif pat[i] == "*":
            out += "[^/]*"
            i += 1
        elif pat[i] == "?":
            out += "[^/]"
            i += 1
        else:
            out += re.escape(pat[i])
            i += 1
    if pat.endswith("/"):
        out += ".*"
    return re.compile(out + r"\Z")


def match_paths(patterns, files):
    """Tracked files matched by any pattern, in `files` order."""
    res = [glob_to_re(p) for p in patterns]
    return [f for f in files if any(r.match(f) for r in res)]


def read_list(path):
    """(list id, cards). Each card is its TOML table plus `line`: the `[[test]]` header's line."""
    with open(path, "rb") as f:
        raw = f.read()
    data = tomllib.loads(raw.decode("utf-8"))
    heads = [n for n, ln in enumerate(raw.decode("utf-8").split("\n"), 1) if ln.strip() == "[[test]]"]
    cards = []
    for card, line in zip(data.get("test", []), heads):
        card = dict(card)
        card["line"] = line
        cards.append(card)
    return data.get("id", os.path.splitext(os.path.basename(path))[0]), cards


def blame_lines(repo, relpath):
    """[(sha, committer time)] for every line; None when the file is not tracked."""
    r = git(repo, "blame", "--line-porcelain", "--", relpath, check=False)
    if r.returncode != 0:
        return None
    times, rows, cur = {}, [], None
    for ln in r.stdout.split("\n"):
        if ln.startswith("\t"):
            rows.append((cur, times.get(cur, 0)))
            cur = None
        elif cur is None:
            cur = ln.split(" ", 1)[0]
        elif ln.startswith("committer-time "):
            times[cur] = int(ln.split()[1])
    return rows


def card_span(card, cards, nlines):
    """First and last line (1-based, inclusive) of a card's block."""
    i = cards.index(card)
    end = cards[i + 1]["line"] - 1 if i + 1 < len(cards) else nlines
    return card["line"], end


def card_commit(rows, first, last):
    """(sha, time) of the newest commit on the card's lines; sha None when any line is uncommitted."""
    if rows is None:
        return None, None
    block = rows[first - 1:last]
    if any(s is None or s == ZERO for s, _ in block):
        return None, None
    return max(block, key=lambda r: r[1])


def code_commit(repo, paths):
    if not paths:
        return None, 0
    r = git(repo, "log", "-1", "--format=%H%x09%ct%x09%s", "--", *paths)
    if not r.stdout.strip():
        return None, 0
    sha, t, subject = r.stdout.strip().split("\t", 2)
    return (sha, subject), int(t)


def last_result(path, test, rev, verdict):
    """The last results line for this card at this rev with this verdict, or None."""
    found = None
    if not os.path.exists(path):
        return None
    with open(path, encoding="utf-8") as f:
        for ln in f:
            try:
                d = json.loads(ln)
            except ValueError:
                continue
            if d.get("test") == test and d.get("rev") == rev and d.get("verdict") == verdict:
                found = d
    return found


def changed_since(repo, build, paths):
    """'1' / '0' for code changed since that build; '-' when the build is unknown."""
    m = re.match(r"[0-9a-f]{4,40}", build or "")
    if not m or not paths:
        return "-" if not m else "0"
    hexid = m.group(0)
    if git(repo, "rev-parse", "--verify", "--quiet", hexid + "^{commit}", check=False).returncode != 0:
        return "-"
    r = git(repo, "log", "--format=%H", hexid + "..HEAD", "--", *paths)
    return "1" if r.stdout.strip() else "0"


def suggest_files(repo, rows, first, last):
    shas = {s for s, _ in rows[first - 1:last] if s and s != ZERO}
    files = set()
    for s in shas:
        for f in git(repo, "show", "--name-only", "--format=", s).stdout.split("\n"):
            if f.startswith("src/"):
                files.add(f)
    return sorted(files)


def analyse(repo, lists_dir, results_dir):
    """One row dict per card, in list order."""
    tracked = git(repo, "ls-files").stdout.split("\n")
    tracked = [f for f in tracked if f]
    paths = sorted(glob.glob(os.path.join(lists_dir, "*.toml")))
    out = []
    for p in paths:
        lid, cards = read_list(p)
        rel = os.path.relpath(os.path.abspath(p), os.path.abspath(repo))
        rows = blame_lines(repo, rel)
        with open(p, encoding="utf-8") as f:
            nlines = f.read().count("\n") + 1
        for c in cards:
            first, last = card_span(c, cards, nlines)
            covers = c.get("covers") or []
            matched = match_paths(covers, tracked)
            csha, ctime = card_commit(rows, first, last)
            code, ttime = code_commit(repo, matched)
            fresh = csha is None
            stale = bool(covers) and code is not None and not fresh and ttime > ctime
            res = os.path.join(results_dir, lid + ".jsonl")
            since = {}
            for v in ("pass", "fail"):
                d = last_result(res, c["id"], c.get("rev", 1), v)
                since[v] = changed_since(repo, d.get("build"), matched) if d and covers else "-"
            out.append(dict(list=lid, test=c["id"], shell="shell" in c, covers=covers, matched=matched,
                            dead=[p for p in covers if not match_paths([p], tracked)],
                            first=first, last=last, rows=rows, card_commit=csha or "-",
                            code_commit=code[0] if code else "-", subject=code[1] if code else "",
                            stale=stale, since_pass=since["pass"], since_fail=since["fail"], file=rel,
                            line=c["line"]))
    return out


def write_reports(rows, out_dir):
    os.makedirs(out_dir, exist_ok=True)
    with open(os.path.join(out_dir, "stale.tsv"), "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join([r["list"], r["test"], r["card_commit"], r["code_commit"], "1" if r["stale"] else "0",
                               r["since_pass"], r["since_fail"]]) + "\n")
    stale = [r for r in rows if r["stale"]]
    bare = [r for r in rows if not r["covers"] and not r["shell"]]
    dead = [(r, p) for r in rows for p in r["dead"]]
    with open(os.path.join(out_dir, "stale.md"), "w", encoding="utf-8") as f:
        f.write("# Stale cards and covers\n\n## Stale cards (%d)\n\n" % len(stale))
        for r in stale:
            f.write("- %s/%s: newest covering commit: %s\n" % (r["list"], r["test"], r["subject"]))
        f.write("\n## Cards without covers (%d)\n\n" % len(bare))
        for r in bare:
            f.write("- %s/%s\n" % (r["list"], r["test"]))
        f.write("\n## Patterns that match no tracked file (%d)\n\n" % len(dead))
        for r, p in dead:
            f.write("- %s/%s: `%s`\n" % (r["list"], r["test"], p))


def main(argv=None, repo="."):
    import argparse
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--lists", default="test-runs")
    ap.add_argument("--results", default=DEFAULT_RESULTS)
    ap.add_argument("--out")
    ap.add_argument("--suggest", action="store_true")
    a = ap.parse_args(argv)
    head = git(repo, "rev-parse", "--short", "HEAD").stdout.strip()
    out = a.out or os.path.join(repo, ".superpowers", "testrun", head)
    rows = analyse(repo, os.path.join(repo, a.lists), os.path.expanduser(a.results))
    write_reports(rows, out)
    if a.suggest:
        for r in rows:
            if not r["covers"] and not r["shell"] and r["rows"]:
                files = suggest_files(repo, r["rows"], r["first"], r["last"])
                print("%s/%s: %s" % (r["list"], r["test"], " ".join(files) if files else "-"))
    print("wrote %s: %d cards, %d stale" % (out, len(rows), sum(r["stale"] for r in rows)))


if __name__ == "__main__":
    main(sys.argv[1:])
