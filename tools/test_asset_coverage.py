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
        put(d, "map/m1/m1.map", b"\0\0wall01\0\0m1_tex.rsb\0m1.stp\0floor_sp 7 .rsb\0wall.rsb\0")
        put(d, "map/m1/wall01.RSB")
        put(d, "map/m1/m1_tex.rsb")
        put(d, "map/m1/m1.stp", "gravel1 ")
        put(d, "map/m1/wall .rsb")                      # a plain word with a space: "wall.rsb" is not it
        put(d, "map/m1/floor_sp 7 .rsb")                # a name with spaces, named by the map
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

    def test_names_with_spaces_are_found(self):
        f = self.run_it()
        self.assertEqual(f["map/m1/floor_sp 7 .rsb"]["class"], ac.DATA)
        self.assertEqual(f["map/m1/wall .rsb"]["class"], ac.UNUSED)   # "wall.rsb" is another file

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


class Actors(unittest.TestCase):
    """The engine reads an actor by the name a mission gives, so the extension (.ter, .hst, .act,
    .frs, .mrs, .rsv) is never a literal in src/. A mission or roster that names an actor reaches it,
    and the actor reaches the textures it names; an actor nothing names, and its textures, stay unused."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.install = os.path.join(self.tmp.name, "game")
        self.src = os.path.join(self.tmp.name, "repo", "src")
        d = os.path.join(self.install, "data")
        put(d, "mission/m1.mdf", '"TER_named.ter" "Hostage Two.hst" "Hunt Roster.rsv" "m1.lwf"')
        put(d, "mission/m1.lwf", '"TER_lone.ter"')
        put(d, "actor/TER_named.ter", '"fatigue" "named_teyes_1.bmp" "named hair 2.bmp"')
        put(d, "actor/Hostage Two.hst", '"hostage_hlips_1.bmp"')
        put(d, "actor/Hunt Roster.rsv", '"roster_face.bmp"')
        put(d, "actor/TER_lone.ter", '"lone_tchest_1.bmp"')
        put(d, "actor/TER_orphan.ter", '"orphan_teyes_1.bmp"')
        for t in ("named_teyes_1", "named hair 2", "hostage_hlips_1", "roster_face", "lone_tchest_1", "orphan_teyes_1"):
            put(d, "character/ter_x/" + t + ".rsb")
        put(self.src, "sim/characters.rs", "fn d() { let _ = actor::read(&a); }\n")
        put(self.src, "actor.rs", "pub fn read(path: &Path) {}\n")
        put(self.src, "mission.rs", 'fn f() { read(".mdf"); read(".lwf"); }\n')

    def tearDown(self):
        self.tmp.cleanup()

    def test_a_named_actor_and_its_textures_are_used(self):
        f = ac.analyze(self.install, self.src, None)["files"]
        for rel in ("actor/ter_named.ter", "actor/hostage two.hst", "actor/hunt roster.rsv", "actor/ter_lone.ter"):
            self.assertEqual(f[rel]["class"], ac.DATA, rel)
        for rel in ("named_teyes_1", "named hair 2", "hostage_hlips_1", "roster_face", "lone_tchest_1"):
            self.assertEqual(f["character/ter_x/" + rel + ".rsb"]["class"], ac.DATA, rel)

    def test_an_actor_nothing_names_stays_unused_with_its_textures(self):
        f = ac.analyze(self.install, self.src, None)["files"]
        self.assertEqual(f["actor/ter_orphan.ter"]["class"], ac.UNUSED)
        self.assertEqual(f["character/ter_x/orphan_teyes_1.rsb"]["class"], ac.UNUSED)
        self.assertNotIn("reads", f["actor/ter_orphan.ter"]["why"])

    def test_without_the_actor_reader_in_src_the_actors_are_not_read(self):
        os.remove(os.path.join(self.src, "sim", "characters.rs"))
        f = ac.analyze(self.install, self.src, None)["files"]
        self.assertEqual(f["actor/ter_named.ter"]["class"], ac.UNUSED)
        self.assertEqual(f["character/ter_x/named_teyes_1.rsb"]["class"], ac.UNUSED)

    def test_the_list_keeps_a_file_name_with_spaces_whole(self):
        res = ac.analyze(self.install, self.src, None)
        line = ac.list_line(res["files"]["actor/hunt roster.rsv"], "actor/hunt roster.rsv")
        self.assertEqual(line.split("\t")[-2], "actor/hunt roster.rsv")

    def test_difficulty_file_reaches_the_definition_selected_by_filename(self):
        d = os.path.join(self.install, "data")
        put(self.src, "mission.rs", 'pub fn definition() { read("mdf"); read("lwf"); read("hrc"); read("mtd"); }')
        put(d, "mission/raid_lwfMed.mdf")
        put(d, "mission/raid_lwf.lwf", '"raid_lwf"\nBeginTeams\n"definition.ter"\nEndTeams')
        put(d, "actor/definition.ter")
        put(d, "text/mission/english/raid_lwf.mtd")
        put(d, "mission/rescue_misHard.mdf")
        put(d, "mission/rescue.hrc")
        put(d, "mission/old.lwf")
        f = ac.analyze(self.install, self.src)["files"]
        self.assertEqual(f["mission/raid_lwf.lwf"]["why"], "definition for mission/raid_lwfmed.mdf")
        self.assertEqual(f["actor/definition.ter"]["class"], ac.DATA)
        self.assertEqual(f["text/mission/english/raid_lwf.mtd"]["class"], ac.UNUSED)
        self.assertEqual(f["mission/rescue.hrc"]["class"], ac.DATA)
        self.assertEqual(f["mission/old.lwf"]["class"], ac.UNUSED)

    def test_custom_mission_catalog_reads_headers_and_reaches_playable_rosters(self):
        d = os.path.join(self.install, "data")
        put(self.src, "shell/content.rs", 'fn mission_files() { list_from("data/mission"); read("tht"); }')
        put(d, "map/trial/trial.map")
        put(d, "mission/trial.tht", '// description\n"trial.map"\n"Trial"\nNAME\nBeginTeams\n"catalog.ter"\nEndTeams')
        put(d, "mission/missing.tht", '"missing.map"\n"Missing"\nNAME\nBeginTeams\n"blocked.ter"\nEndTeams')
        put(d, "mission/header.tht", '"trial.map"\n"Trial"\nNAME\n"header.ter"')
        for actor in ("catalog", "blocked", "header"):
            put(d, "actor/" + actor + ".ter")
        f = ac.analyze(self.install, self.src)["files"]
        self.assertEqual(f["mission/trial.tht"]["class"], ac.DATA)
        self.assertEqual(f["actor/catalog.ter"]["class"], ac.DATA)
        self.assertEqual(f["mission/missing.tht"]["class"], ac.DATA)
        self.assertEqual(f["actor/blocked.ter"]["class"], ac.UNUSED)
        self.assertEqual(f["actor/header.ter"]["class"], ac.UNUSED)

    def test_renderer_reads_roster_actors_and_their_preview_faces(self):
        d = os.path.join(self.install, "data")
        put(self.src, "render/assets.rs",
            'fn load() { actor::read_all(Path::new("data/actor")); actor::find_face_textures(); }')
        put(d, "actor/unlisted.act", '"preview.bmp" // HRT Face Texture\n"other.bmp" // Camo Face Texture')
        for face in ("preview", "preview_blink", "other"):
            put(d, "texture/faces/" + face + ".rsb")
        f = ac.analyze(self.install, self.src)["files"]
        self.assertEqual(f["actor/unlisted.act"]["class"], ac.DATA)
        for face in ("preview", "preview_blink"):
            self.assertEqual(f["texture/faces/" + face + ".rsb"]["class"], ac.DATA)
        self.assertEqual(f["texture/faces/other.rsb"]["class"], ac.UNUSED)


class Layers(unittest.TestCase):
    """data/ + mods/Rainbow Six (a campaign mod, on) + mods/Listed (on) + mods/UI #3 (not listed, off)"""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.install = os.path.join(self.tmp.name, "game")
        self.src = os.path.join(self.tmp.name, "repo", "src")
        d = os.path.join(self.install, "data")
        put(d, "kit/stub.itm", "data")                  # shadowed by the campaign mod
        put(d, "kit/plain.itm", "data")                 # only in data (the off mod has one too)
        put(d, "kit/both.itm", "data")                  # shadowed by the listed mod and the campaign mod
        put(self.install, "mods/Rainbow Six/kit/stub.itm", "rs")
        put(self.install, "mods/Rainbow Six/kit/both.itm", "rs")
        put(self.install, "mods/Rainbow Six/kit/only_rs.itm", "rs")
        put(self.install, "mods/Listed/kit/both.itm", "listed")
        put(self.install, "mods/UI #3/bitmap/ui3.rsb", "ui")        # off: not searched
        put(self.install, "mods/UI #3/kit/plain.itm", "ui")
        put(self.install, "mods/UI #3/kit/stub.itm", "ui")
        put(self.install, "ModsSettings.txt", '// MODS SETTINGS\r\n"\\mods\\Listed"\r\n"\\mods\\Gone"\r\n')
        put(self.src, "kit.rs", 'fn f() { load("stub.itm"); load("both.itm"); load("only_rs.itm"); load("plain.itm"); load("ui3.rsb"); }\n')

    def tearDown(self):
        self.tmp.cleanup()

    def test_counts_each_mod_layer_separately(self):
        res = ac.analyze(self.install, self.src, None)
        f, lay = res["files"], res["layers"]
        # the search order: listed mod, campaign mods, data
        self.assertEqual([l for l in lay if lay[l]["active"]], ["mods/Listed", "mods/Rainbow Six", "data"])
        self.assertEqual(f["kit/both.itm"]["from"], "mods/Listed")
        self.assertEqual(f["kit/stub.itm"]["from"], "mods/Rainbow Six")
        self.assertEqual(f["kit/plain.itm"]["from"], "data")        # the off mod's copy does not win
        self.assertEqual(f["bitmap/ui3.rsb"]["class"], ac.INACTIVE_MOD)
        self.assertEqual(lay["mods/Listed"][ac.CODE], 1)
        self.assertEqual(lay["mods/Rainbow Six"][ac.CODE], 2)        # stub, only_rs; both is shadowed
        self.assertEqual(lay["mods/Rainbow Six"][ac.SHADOWED], 1)
        self.assertEqual(lay["data"][ac.CODE], 1)                    # plain
        self.assertEqual(lay["data"][ac.SHADOWED], 2)                # stub, both
        self.assertEqual(lay["mods/UI #3"][ac.INACTIVE_MOD], 3)
        self.assertEqual(lay["mods/UI #3"]["total"], 3)
        self.assertEqual(sum(l["total"] for l in lay.values()), 10)  # every file once, in its own layer

    def test_shadowed_and_inactive_files_never_count_as_unused(self):
        put(self.install, "mods/UI #3/kit/lonely.itm", "ui")
        put(self.install, "data/kit/lonely2.itm", "data")
        put(self.install, "mods/Rainbow Six/kit/lonely2.itm", "rs")
        res = ac.analyze(self.install, self.src, None)
        tab = ac.summarize(res)
        # lonely2 is named by nothing: its winner (Rainbow Six) is UNUSED, data's copy is SHADOWED
        self.assertEqual(res["files"]["kit/lonely2.itm"]["class"], ac.UNUSED)
        self.assertEqual(tab["data tables"][ac.UNUSED], 1)
        self.assertEqual(res["files"]["kit/lonely.itm"]["class"], ac.INACTIVE_MOD)
        self.assertEqual(tab["data tables"][ac.INACTIVE_MOD], 3)    # lonely, plain, stub of UI #3
        self.assertEqual(res["layers"]["data"][ac.SHADOWED], 3)


if __name__ == "__main__":
    unittest.main()
