"""Makes the modern HUD's stance figures from the game-icons.net SVGs in assets/hud/.

Each SVG is rasterised by rsvg-convert to 256x256 and shrunk to a 128x128 alpha mask, written as
hex text (`stance_stand.hex`, `stance_crouch.hex`: 16384 bytes, one line of 128 bytes a row, top
first) that the game includes at build time (a text file, so that a patch carries it). The shapes are the artists' own, unchanged; the game draws them in
its text colour. Credits are in README.md.

    python3 -I scripts/make_hud_icons.py
"""
import os
import subprocess
import sys
import tempfile

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, '..', 'assets', 'hud')
SIZE = 128

for svg, name in [('person.svg', 'stance_stand.hex'), ('kneeling.svg', 'stance_crouch.hex')]:
    with tempfile.TemporaryDirectory() as tmp:
        png = os.path.join(tmp, 'icon.png')
        subprocess.run(['rsvg-convert', '-w', '256', '-h', '256', '-o', png, os.path.join(OUT, svg)], check=True)
        alpha = Image.open(png).convert('RGBA').getchannel('A').resize((SIZE, SIZE), Image.LANCZOS)
    data = alpha.tobytes()
    assert len(data) == SIZE * SIZE
    with open(os.path.join(OUT, name), 'w') as f:
        for y in range(SIZE):
            f.write(data[y * SIZE:(y + 1) * SIZE].hex() + '\n')
    print(name, len(data), file=sys.stderr)
