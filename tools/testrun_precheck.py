"""The precheck's own lines and reports, for tools/testrun-precheck.sh. Standard library only.

    python3 -I tools/testrun_precheck.py line --list L --test T --code N --log FILE --build B
                                              --seconds S [--frame REL] [--lists DIR] [--limit S] [--out FILE]
    python3 -I tools/testrun_precheck.py held --in DIR [--frames DIR]
    python3 -I tools/testrun_precheck.py promote --root DIR --refs DIR --build B [--lists DIR] < names

`line` builds one precheck line (see test-runs/README.md, "For the coordinator: a session") from a
check's log, which holds its `--json` line, and its exit code, and appends it to --out (or prints it).
`held` writes `held.md` in DIR from its `precheck.jsonl` and `logs/`. `promote` copies each named
card's new frame (`list/test` a line) from DIR's `frames/` to the references, with a `.txt` beside it.
"""

import fcntl
import glob
import json
import os
import shutil
import sys

sys.dont_write_bytecode = True
import tomllib

# What a check's exit code says (src/testrun_client.rs `check_exit`)
RESULTS = {0: "pass", 1: "fail", 3: "held"}
# What `timeout` ends a command with when its time is up
TIMED_OUT = 124


def card_rev(lists_dir, lid, tid):
    """The card's rev from the lists (1 when a card does not say), or None when no list has it."""
    for path in sorted(glob.glob(os.path.join(lists_dir, "*.toml"))):
        with open(path, "rb") as f:
            data = tomllib.loads(f.read().decode("utf-8"))
        if data.get("id", os.path.splitext(os.path.basename(path))[0]) != lid:
            continue
        for c in data.get("test", []):
            if c.get("id") == tid:
                return c.get("rev", 1)
    return None


def json_of(log_text):
    """The check's `{"testrun":..}` object from its log: the last such line, or {}."""
    found = {}
    for ln in log_text.splitlines():
        if ln.startswith('{"testrun":'):
            try:
                found = json.loads(ln).get("testrun") or {}
            except ValueError:
                pass
    return found


def held_line(log_text):
    """The reason on a `check L/T: HELD <reason>` line, if the log has one."""
    for ln in log_text.splitlines():
        if ln.startswith("check ") and ": HELD " in ln:
            return ln.split(": HELD ", 1)[1].split(" after ", 1)[0].strip()
    return ""


def precheck_line(lid, tid, rev, build, code, log_text, seconds, frame="", limit=300):
    """One precheck line as a dict: `result` from the exit code (anything but 0, 1 and 3 is held,
    with what happened as the reason), the checks and the held reason from the `--json` line."""
    tr = json_of(log_text)
    result = RESULTS.get(code, "held")
    reason = ""
    if result == "held":
        if code == 3:
            reason = tr.get("held") or held_line(log_text) or "held by the check"
        elif code == TIMED_OUT:
            reason = "the check did not end in %d s" % limit
        else:
            reason = "rr ended with exit code %d" % code
    return {"list": lid, "test": tid, "rev": rev, "build": build, "result": result, "reason": reason,
            "checks": tr.get("checks_text", ""), "frame": frame, "seconds": round(seconds, 1)}


def append_locked(path, line):
    """Append one line; parallel checks append to the same file."""
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    with open(path, "a", encoding="utf-8") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        f.write(line + "\n")
        f.flush()
        fcntl.flock(f, fcntl.LOCK_UN)


def read_jsonl(path):
    out = []
    if not os.path.exists(path):
        return out
    with open(path, encoding="utf-8") as f:
        for ln in f:
            try:
                d = json.loads(ln)
            except ValueError:
                continue
            if isinstance(d, dict):
                out.append(d)
    return out


def report_lines(log_text):
    """What a held check's log says about its scene: the command it ran (the log's first line), the
    lines that say why the scene is not the card's, and the check's report (its HELD line, its
    expect lines and the scene report under it), without the JSON."""
    out = []
    lines = log_text.splitlines()
    for ln in lines:
        if "could not be set up" in ln or "is not the card's" in ln or "panicked" in ln:
            out.append(ln)
    report = False
    for ln in lines:
        if ln.startswith("check "):
            report = True
        elif ln.startswith("{"):
            report = False
        if report:
            out.append(ln)
    return out


def command_of(log_text):
    """The command the check ran: the log's first line, `# <command>`."""
    first = log_text.splitlines()[0] if log_text else ""
    return first[2:] if first.startswith("# ") else ""


def held_md(in_dir, frames_root=None):
    """`held.md`: each held card of the newest precheck line per card, with its reason, the scene
    report from its log, its frame and the command that reproduces it."""
    newest = {}
    for d in read_jsonl(os.path.join(in_dir, "precheck.jsonl")):
        newest[(d.get("list"), d.get("test"))] = d
    held = [d for d in newest.values() if d.get("result") == "held"]
    held.sort(key=lambda d: (d.get("list") or "", d.get("test") or ""))
    counts = {}
    for d in newest.values():
        counts[d.get("result")] = counts.get(d.get("result"), 0) + 1
    out = ["# Held cards of the precheck", "",
           "pass %d, fail %d, held %d" % (counts.get("pass", 0), counts.get("fail", 0), counts.get("held", 0)), ""]
    for d in held:
        lid, tid = d.get("list"), d.get("test")
        log = os.path.join(in_dir, "logs", lid, tid + ".txt")
        text = ""
        if os.path.exists(log):
            with open(log, encoding="utf-8", errors="replace") as f:
                text = f.read()
        out.append("## %s/%s" % (lid, tid))
        out.append("")
        out.append("- reason: %s" % (d.get("reason") or "-"))
        out.append("- log: logs/%s/%s.txt" % (lid, tid))
        frame = d.get("frame") or ""
        if frame and frames_root:
            frame = os.path.join(frames_root, frame)
        out.append("- frame: %s" % (frame or "none"))
        cmd = command_of(text)
        out.append("- reproduce (in the build folder): `%s`" % (cmd or "rr --testrun test-runs --testrun-check %s %s --json" % (lid, tid)))
        report = report_lines(text)
        if report:
            out.append("")
            out.append("```text")
            out.extend(report)
            out.append("```")
        out.append("")
    # Cards that were not held but whose log carries a `setup warning:` line (a look point behind a wall)
    warned = []
    for (lid, tid), d in sorted(newest.items(), key=lambda kv: (kv[0][0] or "", kv[0][1] or "")):
        log = os.path.join(in_dir, "logs", lid or "", (tid or "") + ".txt")
        if not os.path.exists(log):
            continue
        with open(log, encoding="utf-8", errors="replace") as f:
            lines = [ln.strip() for ln in f if ln.startswith("setup warning:")]
        if lines:
            warned.append((lid, tid, lines[0]))
    if warned:
        out.append("# Setup warnings (the card is not held)")
        out.append("")
        for lid, tid, line in warned:
            out.append("- %s/%s: %s" % (lid, tid, line))
        out.append("")
    return "\n".join(out) + "\n"


def promote(root, refs, build, names, lists_dir="test-runs"):
    """Copy `frames/L/T.png` under root to `refs/L/T.png` for each name, and write `T.txt` beside it
    (build, rev, seed). Returns the names copied and the names that had no frame."""
    copied, missing = [], []
    for name in names:
        name = name.strip()
        if not name or name.startswith("#") or "/" not in name:
            continue
        lid, tid = name.split("/", 1)
        src = os.path.join(root, "frames", lid, tid + ".png")
        if not os.path.isfile(src):
            missing.append(name)
            continue
        os.makedirs(os.path.join(refs, lid), exist_ok=True)
        shutil.copyfile(src, os.path.join(refs, lid, tid + ".png"))
        seed = ""
        log = os.path.join(root, "logs", lid, tid + ".txt")
        if os.path.exists(log):
            with open(log, encoding="utf-8", errors="replace") as f:
                seed = json_of(f.read()).get("seed", "")
        rev = card_rev(lists_dir, lid, tid)
        with open(os.path.join(refs, lid, tid + ".txt"), "w", encoding="utf-8") as f:
            f.write("build %s\nrev %s\nseed %s\n" % (build, "" if rev is None else rev, seed))
        copied.append(name)
    return copied, missing


def main(argv=None):
    import argparse
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    ln = sub.add_parser("line")
    ln.add_argument("--list", required=True)
    ln.add_argument("--test", required=True)
    ln.add_argument("--code", type=int, required=True)
    ln.add_argument("--log", required=True)
    ln.add_argument("--build", required=True)
    ln.add_argument("--seconds", type=float, required=True)
    ln.add_argument("--frame", default="")
    ln.add_argument("--lists", default="test-runs")
    ln.add_argument("--limit", type=int, default=300)
    ln.add_argument("--out")
    hd = sub.add_parser("held")
    hd.add_argument("--in", dest="in_dir", required=True)
    hd.add_argument("--frames", help="where the frame paths are, to name them in full")
    pr = sub.add_parser("promote")
    pr.add_argument("--root", required=True)
    pr.add_argument("--refs", required=True)
    pr.add_argument("--build", required=True)
    pr.add_argument("--lists", default="test-runs")
    a = ap.parse_args(argv)
    if a.cmd == "line":
        text = ""
        if os.path.exists(a.log):
            with open(a.log, encoding="utf-8", errors="replace") as f:
                text = f.read()
        d = precheck_line(a.list, a.test, card_rev(a.lists, a.list, a.test), a.build, a.code, text, a.seconds, a.frame, a.limit)
        line = json.dumps(d, separators=(",", ":"))
        if a.out:
            append_locked(a.out, line)
        else:
            print(line)
    elif a.cmd == "held":
        with open(os.path.join(a.in_dir, "held.md"), "w", encoding="utf-8") as f:
            f.write(held_md(a.in_dir, a.frames))
    elif a.cmd == "promote":
        copied, missing = promote(a.root, a.refs, a.build, sys.stdin.read().splitlines(), a.lists)
        print("promoted %d frames" % len(copied))
        for name in missing:
            print("no frame for %s" % name)


if __name__ == "__main__":
    main(sys.argv[1:])
