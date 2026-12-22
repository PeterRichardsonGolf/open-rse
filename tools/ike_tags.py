"""Print the sorted opening XML tag literals in a later-engine executable.

With --tag NAME, also check for NAME as a whole NUL-delimited string. Some
builds store field names without brackets. Presence is vocabulary evidence.
"""

import argparse
from pathlib import Path
import re


TAG = re.compile(rb"<([A-Za-z_][A-Za-z0-9_.:-]*)>")


def tags(data, names=()):
    found = {name.decode("ascii") for name in TAG.findall(data)}
    for name in names:
        word = name.encode("ascii")
        if b"\0" + word + b"\0" in data or data.startswith(word + b"\0"):
            found.add(name)
    return sorted(found)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--tag", action="append", default=[], metavar="NAME",
                        help="also check for this field name without brackets")
    args = parser.parse_args()
    if any(not name.isascii() or not TAG.fullmatch(f"<{name}>".encode("ascii")) for name in args.tag):
        parser.error("--tag expects an ASCII XML name")
    try:
        for tag in tags(args.exe.read_bytes(), args.tag):
            print(tag)
    except OSError as error:
        parser.exit(2, f"{error}\n")


if __name__ == "__main__":
    main()
