"""Tests for tools/asset_coverage.py on a small fake tree.

    python3 -I tools/test_asset_coverage.py
"""

import os
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import asset_coverage as ac  # noqa: E402


def put(root, rel, data=b"x"):
    p = os.path.join(root, rel)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "wb") as f:
        f.write(data if isinstance(data, bytes) else data.encode())


class Fake(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.install = os.path.join(self.tmp.name, "game")
        self.src = os.path.join(self.tmp.name, "repo", "src")
        d = os.path.join(self.install, "data")
        put(d, "sound/Boom.WAV")                        # named by a literal, mixed case
        put(d, "sound/gravel1.wav")                     # named by a .stp the engine reads
        put(d, "sound/lonely.wav")                      # named by nothing
        put(d, "sound/ghost.wav")                       # named only by a file with no reader
        put(d, "map/m1/m1.map", b"\0\0wall01\0\0m1_tex.rsb\0m1.stp\0")
        put(d, "map/m1/wall01.RSB")
        put(d, "map/m1/m1_tex.rsb")
        put(d, "map/m1/m1.stp", "gravel1 ")
        put(d, "map/m1/m1.xyz", "ghost.wav")            # extension nothing reads
        put(d, "texture/unused_tex.rsb")
        put(d, "texture/blink_a.rsb")                   # pattern literal
        put(d, "texture/tga_only.rsb")
        put(d, "shell/menu_art.rsb")                    # menus.toml
        put(d, "save/game1.sav")                        # player state: skipped
        put(self.install, "music/track02.ogg")
        put(self.install, "mods/Mod A/texture/mod_only.rsb")
        put(self.install, "mods/Mod A/sound/boom.wav")  # same file as data's: one entry
        put(self.install, "mods/Mod A/ModsContents.txt")
        put(self.src, "audio.rs", '// "commented.wav" is not use\n'
            'fn f() { play("Boom.wav"); load("map/{}/{}.map"); load("blink_{}.rsb"); read("stp"); read(".map"); }\n'
            '#[cfg(test)]\nmod tests { fn t() { play("tga_only.rsb"); } }\n')
        put(self.src, "testrun_card.rs", 'fn c() { x("unused_tex.rsb"); }')
        put(self.src, "music.rs", 'fn m() { let _ = "track"; }')
        self.menus = os.path.join(self.tmp.name, "menus.toml")
        put(self.tmp.name, "menus.toml", 'art = "menu_art"')

    def tearDown(self):
        self.tmp.cleanup()

    def run_it(self, **kw):
        return ac.analyze(self.install, self.src, self.menus, **kw)["files"]

    def test_literal_is_code_case_insensitive_and_deduped(self):
        f = self.run_it()
        self.assertEqual(f["sound/boom.wav"]["class"], ac.CODE)
        self.assertEqual(len([r for r in f if r.endswith("boom.wav")]), 1)

    def test_data_reference_needs_a_reader_and_a_reached_referrer(self):
        f = self.run_it()
        self.assertEqual(f["sound/gravel1.wav"]["class"], ac.DATA)   # named in m1.stp, listed via the map
        self.assertEqual(f["map/m1/wall01.rsb"]["class"], ac.DATA)   # named inside the binary map
        self.assertEqual(f["map/m1/m1_tex.rsb"]["class"], ac.DATA)
        self.assertEqual(f["sound/ghost.wav"]["class"], ac.UNUSED)   # .xyz has no reader
        self.assertEqual(f["sound/lonely.wav"]["class"], ac.UNUSED)

    def test_patterns_tests_and_cards_do_not_overclaim(self):
        f = self.run_it()
        self.assertEqual(f["texture/blink_a.rsb"]["class"], ac.CODE)       # "blink_{}.rsb"
        self.assertEqual(f["texture/tga_only.rsb"]["class"], ac.UNUSED)    # only a test names it
        self.assertEqual(f["texture/unused_tex.rsb"]["class"], ac.UNUSED)  # only a test card names it
        self.assertEqual(self.run_it(include_tests=True)["texture/tga_only.rsb"]["class"], ac.CODE)

    def test_menus_toml_and_folder_readers(self):
        f = self.run_it()
        self.assertEqual(f["shell/menu_art.rsb"]["class"], ac.DATA)
        self.assertEqual(f["music/track02.ogg"]["class"], ac.CODE)

    def test_skips_and_categories(self):
        f = self.run_it()
        self.assertNotIn("save/game1.sav", f)
        self.assertNotIn("modscontents.txt", f)
        self.assertEqual(f["texture/mod_only.rsb"]["from"], "mods/Mod A")
        self.assertEqual(f["shell/menu_art.rsb"]["cat"], "shell art")
        self.assertEqual(f["sound/boom.wav"]["cat"], "sounds")
        self.assertEqual(f["music/track02.ogg"]["cat"], "music")
        self.assertEqual(f["map/m1/m1.map"]["cat"], "map data")

    def test_check_fails_only_when_unused_grows(self):
        tab = ac.summarize({"files": self.run_it()})
        base = {c: tab[c][ac.UNUSED] for c in ac.CATEGORIES}
        self.assertEqual(ac.check(tab, base), [])
        base["sounds"] -= 1
        bad = ac.check(tab, base)
        self.assertEqual(len(bad), 1)
        self.assertIn("sounds", bad[0])

    def test_baseline_round_trip(self):
        tab = ac.summarize({"files": self.run_it()})
        p = os.path.join(self.tmp.name, "b.txt")
        ac.write_baseline(p, tab)
        self.assertEqual(ac.read_baseline(p)["sounds"], tab["sounds"][ac.UNUSED])
        self.assertEqual(ac.check(tab, ac.read_baseline(p)), [])


if __name__ == "__main__":
    unittest.main()
