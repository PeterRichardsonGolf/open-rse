#!/usr/bin/env python3
"""Take the 3D headphone sound's data set out of Black Ops' sound library, for addons/hrtf.

    python3 -I tools/hrtf_extract.py --lib "<game>/dsoal-aldrv.dll" [--out addons/hrtf/default-48000.mhr]

Black Ops plays the game's sound through a DirectSound wrapper on a software 3D mixer
(dsoal-aldrv.dll), set up by its alsoft.ini to hear 3D sounds through a set of measured ear
responses on stereo output. The set it uses is built into that library: this tool finds it (a
block that starts with the marker MinPHR03 and reads through as a whole data set) and writes it
out unchanged, so the engine hears 3D sounds through the same responses. Nothing is shipped with
the repository; the file it writes is never put into git.

It refuses a library with no such block, or with more than one that differ, and says so.
Standard library only.
"""

import argparse
import hashlib
import os
import struct
import sys

sys.dont_write_bytecode = True

MARKER = b"MinPHR03"


def data_set_length(buf, at):
    """The length of the data set that starts at `at`, or None when what is there does not read
    as one: the header, each field's rings and azimuths, then the responses and their delays."""
    try:
        if buf[at:at + 8] != MARKER:
            return None
        rate, ears, length, fields = struct.unpack_from("<IBBB", buf, at + 8)
        if not (8000 <= rate <= 384000) or ears not in (0, 1) or not (8 <= length <= 128) or not (1 <= fields <= 16):
            return None
        o = at + 15
        count = 0
        last = None
        for _ in range(fields):
            distance, rings = struct.unpack_from("<HB", buf, o)
            o += 3
            if not (5 <= rings <= 128) or (last is not None and distance >= last):
                return None
            last = distance
            azimuths = buf[o:o + rings]
            if len(azimuths) < rings or 0 in azimuths:
                return None
            count += sum(azimuths)
            o += rings
        channels = 1 + ears
        end = o + count * length * channels * 3 + count * channels
        if end > len(buf):
            return None
        delays = buf[end - count * channels:end]
        if max(delays) > 63 * 4:
            return None
        return end - at
    except struct.error:
        return None


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--lib", required=True, help="Black Ops' dsoal-aldrv.dll")
    ap.add_argument("--out", default="addons/hrtf/default-48000.mhr", help="where to write the data set")
    args = ap.parse_args()
    buf = open(args.lib, "rb").read()
    found = []
    at = buf.find(MARKER)
    while at >= 0:
        n = data_set_length(buf, at)
        if n:
            found.append(buf[at:at + n])
        at = buf.find(MARKER, at + 1)
    if not found:
        sys.exit(f"{args.lib}: no data set in it")
    if any(f != found[0] for f in found[1:]):
        sys.exit(f"{args.lib}: {len(found)} different data sets in it; not sure which is used")
    data = found[0]
    rate, ears, length, fields = struct.unpack_from("<IBBB", data, 8)
    os.makedirs(os.path.dirname(args.out) or ".", exist_ok=True)
    with open(args.out, "wb") as f:
        f.write(data)
    print(f"{args.out}: {len(data)} bytes, {rate} Hz, {'both ears' if ears else 'one ear, mirrored'}, "
          f"{length}-sample responses, {fields} field(s), sha256 {hashlib.sha256(data).hexdigest()[:16]}")


if __name__ == "__main__":
    main()
