"""Run with python3 -I tools/test_kenney_shapes.py. Set RR_KENNEY_PACK to the pack's folder to check the whole pack."""

import os
from pathlib import Path
import sys
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).parent))
from kenney_shapes import family, parse_path, read_svg, shapes_text, parse_text


class KenneyShapes(unittest.TestCase):
    def test_lines_and_implicit_repeats_make_one_polygon_per_subpath(self):
        polys, curved = parse_path("M34 0 L34 22 30 22 30 0 34 0 M42 30 L64 30 64 34 42 34 42 30")
        self.assertFalse(curved)
        self.assertEqual(polys, [[(34, 0), (34, 22), (30, 22), (30, 0)], [(42, 30), (64, 30), (64, 34), (42, 34)]])

    def test_a_quadratic_is_eight_segments(self):
        polys, curved = parse_path("M0 0 Q32 64 64 0 L0 0")
        self.assertTrue(curved)
        self.assertEqual(len(polys[0]), 1 + 8)
        self.assertEqual(polys[0][-1], (64, 0))
        mid = polys[0][4]
        self.assertAlmostEqual(mid[0], 32)
        self.assertAlmostEqual(mid[1], 32)

    def test_families_by_the_written_rule(self):
        square = [[(30, 30), (34, 30), (34, 34), (30, 34)]]
        self.assertEqual(family(square, False), "DOTS")
        bar = [[(0, 30), (64, 30), (64, 34), (0, 34)]]
        self.assertEqual(family(bar, True), "RINGS")
        self.assertEqual(family(bar, False), "LINES")
        chevron = [[(0, 0), (10, 10), (0, 20), (4, 10)]] + bar
        self.assertEqual(family(chevron, False), "CHEVRONS")

    def test_the_text_reads_back(self):
        shapes = [("crosshair-000", "LINES", [[(0, 0), (1.5, 0), (1.5, 2.25)]])]
        self.assertEqual(parse_text(shapes_text(shapes, "test")), shapes)

    def test_the_pack(self):
        pack = os.environ.get("RR_KENNEY_PACK")
        if not pack:
            self.skipTest("RR_KENNEY_PACK is unset")
        svgs = sorted((Path(pack) / "Vector" / "Light").glob("*.svg"))
        self.assertEqual(len(svgs), 200)
        counts = {}
        for p in svgs:
            polys, curved = read_svg(p)
            f = family(polys, curved)
            counts[f] = counts.get(f, 0) + 1
        self.assertEqual(counts, {"DOTS": 19, "RINGS": 133, "CHEVRONS": 27, "LINES": 21})


if __name__ == "__main__":
    unittest.main()
