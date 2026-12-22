"""The tester's findings not yet filed: every result with a note, tags, a mark or a fail.

    python3 -I tools/testrun_inbox.py [--data DIR] [--filed FILE]          list what is still open
    python3 -I tools/testrun_inbox.py --file KEY WHERE [--filed FILE]      file one (KEY as listed)
    python3 -I tools/testrun_inbox.py --check                              exit 1 when anything is open

A finding is any results line that carries a note, tags or a mark, or whose verdict is a fail, a
pass with a note included. Each is filed by its key, `<list>/<test>@<time>`, against where it went
(a ROADMAP heading, a commit, a helper, "held", "dropped: why"). The filed table is a TSV:
key, where, when filed. Nothing is ever removed from it.
"""
import argparse
import glob
import json
import os
import sys
import time

sys.dont_write_bytecode = True
DEFAULT_DATA = "~/.local/share/rogue-reborn"
DEFAULT_FILED = ".superpowers/testrun/filed.tsv"


def findings(data):
    out = []
    for path in sorted(glob.glob(os.path.join(os.path.expanduser(data), "test-runs", "results", "*.jsonl"))):
        with open(path, encoding="utf-8") as f:
            for line in f:
                try:
                    r = json.loads(line)
                except ValueError:
                    continue
                if r.get("note") or r.get("tags") or r.get("mark") or r.get("verdict") == "fail":
                    r["key"] = f"{r.get('list')}/{r.get('test')}@{r.get('time')}"
                    out.append(r)
    out.sort(key=lambda r: r.get("time", ""))
    return out


def filed(path):
    keys = set()
    if os.path.exists(path):
        with open(path, encoding="utf-8") as f:
            for line in f:
                if line.strip():
                    keys.add(line.split("\t", 1)[0])
    return keys


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", default=DEFAULT_DATA)
    ap.add_argument("--filed", default=DEFAULT_FILED)
    ap.add_argument("--file", nargs=2, metavar=("KEY", "WHERE"))
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    if a.file:
        key, where = a.file
        if key not in {r["key"] for r in findings(a.data)}:
            sys.exit(f"no finding {key}")
        os.makedirs(os.path.dirname(a.filed) or ".", exist_ok=True)
        with open(a.filed, "a", encoding="utf-8") as f:
            f.write(f"{key}\t{where}\t{time.strftime('%Y-%m-%d %H:%M')}\n")
        return
    done = filed(a.filed)
    open_ = [r for r in findings(a.data) if r["key"] not in done]
    for r in open_:
        tags = r.get("tags")
        tags = tags if isinstance(tags, str) else ",".join(tags or [])
        print(f"{r['key']}\trev {r.get('rev', 1)}\t{r.get('verdict')}\t{tags}\t{r.get('mark', '')}\t{r.get('note', '')}")
    print(f"{len(open_)} open", file=sys.stderr)
    if a.check and open_:
        sys.exit(1)


if __name__ == "__main__":
    main()
