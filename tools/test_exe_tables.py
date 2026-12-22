"""Tests for tools/exe_tables.py.

    python3 -I tools/test_exe_tables.py

The file-writing tests need nothing. The extraction tests need the user's own program file: set
RR_R6BO_EXE to R6BO.exe (every table must match what the engine keeps as its fallback), and
optionally RR_RETAIL_EXES to a folder holding other builds' program files (they report which tables
each holds); they skip without them.
"""

import os
import sys

sys.dont_write_bytecode = True
import tomllib
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "menus"))

import exe_tables as et  # noqa: E402

EXE = os.environ.get("RR_R6BO_EXE", "")
RETAIL = os.environ.get("RR_RETAIL_EXES", "")


class WriteTest(unittest.TestCase):
    def test_the_file_parses_back(self):
        import tempfile
        tables = {"splash": {"loading": "a.bmp"}, "music": {"sting": [31, 33], "wav_tracks": [31, 32, 33]},
                  "credits": {"short": [{"bitmap": "c0", "ms": 10000}]}}
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "x", "tables.toml")
            et.write_toml(path, "ab" * 32, "R6BO.exe", tables)
            got = tomllib.load(open(path, "rb"))
        self.assertEqual(got["splash"]["loading"], "a.bmp")
        self.assertEqual(got["music"]["sting"], [31, 33])
        self.assertEqual(got["credits"]["short"][0]["ms"], 10000)
        self.assertEqual(got["source"]["exe_sha256"], "ab" * 32)

    def test_control_characters_are_escaped(self):
        v = et.toml_value("a\nb\tc\x01\"\\")
        self.assertEqual(tomllib.loads("k = %s" % v)["k"], "a\nb\tc\x01\"\\")

    def test_the_file_is_written_whole_or_not_at_all(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "tables.toml")
            et.write_toml(path, "ab" * 32, "x.exe", {})
            self.assertEqual(sorted(os.listdir(d)), ["tables.toml"], "no temp file is left")
            with self.assertRaises(TypeError):
                et.write_toml(path, "ab" * 32, "x.exe", {"s": {"k": object()}})
            self.assertEqual(tomllib.load(open(path, "rb"))["source"]["build"], "x.exe", "the old file stays")
            self.assertEqual(sorted(os.listdir(d)), ["tables.toml"])

    def test_a_finder_that_fails_drops_only_its_table(self):
        def boom(ix):
            raise KeyError("x")
        old = et.FINDERS
        et.FINDERS = (("splash", boom), ("tutorials", lambda ix: {"groups": ["A"]}))
        et.Index = lambda data: object()
        try:
            self.assertEqual(et.extract(b""), {"tutorials": {"groups": ["A"]}})
        finally:
            et.FINDERS = old
            import index
            et.Index = index.Index

    def test_a_file_that_is_not_a_program_is_an_error_and_writes_nothing(self):
        import contextlib
        import io
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            exe = os.path.join(d, "x.exe")
            open(exe, "wb").write(b"not a program")
            out = os.path.join(d, "tables.toml")
            err = io.StringIO()
            with contextlib.redirect_stderr(err):
                code = et.main(["--exe", exe, "--out", out])
            self.assertNotEqual(code, 0)
            self.assertTrue(err.getvalue().strip(), "it says why on stderr")
            self.assertFalse(os.path.exists(out), "no stub is left to be taken for a finished cache")

    def test_the_file_goes_under_the_hash_of_the_bytes_read(self):
        import hashlib
        import tempfile
        old = et.extract
        et.extract = lambda data: {"tutorials": {"groups": ["A"]}}
        try:
            with tempfile.TemporaryDirectory() as d:
                exe = os.path.join(d, "x.exe")
                open(exe, "wb").write(b"program")
                cache = os.path.join(d, "cache")
                self.assertEqual(et.main(["--exe", exe, "--cache", cache]), 0)
                sha = hashlib.sha256(b"program").hexdigest()
                got = tomllib.load(open(os.path.join(cache, sha, "tables.toml"), "rb"))
        finally:
            et.extract = old
        self.assertEqual(got["source"]["exe_sha256"], sha)

    def test_a_program_name_that_is_not_utf8_is_written(self):
        import tempfile
        name = os.fsdecode(b"x\xff.exe")
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "tables.toml")
            et.write_toml(path, "ab" * 32, name, {})
            got = tomllib.load(open(path, "rb"))
        self.assertTrue(got["source"]["build"].startswith("x") and got["source"]["build"].endswith(".exe"))

    def test_a_write_that_fails_half_way_leaves_the_old_file_and_no_temp(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "tables.toml")
            et.write_toml(path, "ab" * 32, "old.exe", {})

            class Half:
                def __init__(self, f):
                    self.f = f

                def __enter__(self):
                    return self

                def __exit__(self, *a):
                    self.f.close()

                def write(self, text):
                    self.f.write(text[:10])
                    self.f.flush()
                    raise OSError("disk full")

            et.open = lambda p, m="r", **kw: Half(open(p, m, **kw))
            try:
                with self.assertRaises(OSError):
                    et.write_toml(path, "cd" * 32, "new.exe", {})
            finally:
                del et.open
            self.assertEqual(tomllib.load(open(path, "rb"))["source"]["build"], "old.exe")
            self.assertEqual(sorted(os.listdir(d)), ["tables.toml"])

    def test_credits_need_a_time_for_each_slide(self):
        class Img:
            def __init__(self, v):
                self.v = v

            def u32(self, va):
                return self.v.get(va)

        self.assertTrue(et._looks_like_times(Img({0: 10000, 4: 20000}), 0, 2))
        self.assertFalse(et._looks_like_times(Img({0: 10000, 4: None}), 0, 2), "a missing number is not a time")
        self.assertFalse(et._looks_like_times(Img({0: 10000, 4: 20000}), 0, 3))

    def test_the_cache_folder_is_beside_the_menus_file(self):
        old = os.environ.get("XDG_CACHE_HOME")
        os.environ["XDG_CACHE_HOME"] = "/tmp/cache-x"
        try:
            self.assertEqual(et.cache_path("abc"), "/tmp/cache-x/open-rse/abc/tables.toml")
        finally:
            if old is None:
                del os.environ["XDG_CACHE_HOME"]
            else:
                os.environ["XDG_CACHE_HOME"] = old

    def test_slide_times_are_whole_seconds(self):
        class Img:
            def __init__(self, vals):
                self.vals = vals

            def u32(self, va):
                return self.vals.get(va)

        self.assertTrue(et._looks_like_times(Img({0: 10000, 4: 20000, 8: 10000}), 0, 3))
        self.assertFalse(et._looks_like_times(Img({0: 0x7B7F50, 4: 3, 8: 5}), 0, 3))


@unittest.skipUnless(EXE and os.path.isfile(EXE), "RR_R6BO_EXE is not set")
class BlackOpsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.t = et.extract(open(EXE, "rb").read())

    def test_splash_defaults(self):
        self.assertEqual(self.t["splash"], {"loading": "r6bo_loading.bmp", "fail": "R6BO_DbFail.bmp",
                                            "win": "R6BO_DbWin.bmp", "default_list": "DefaultSplash.spl",
                                            "test_list": "test.spl"})

    def test_music_ranges(self):
        m = self.t["music"]
        self.assertEqual(m["sting"], [31, 33])
        self.assertEqual(m["game"], [6, 7])
        self.assertEqual(m["planning"], [26, 30])
        self.assertEqual(m["wav_tracks"], list(range(11, 37)))

    def test_credits_slides(self):
        c = self.t["credits"]
        self.assertEqual([s["bitmap"] for s in c["short"]], ["credits_%d" % k for k in range(6)])
        self.assertEqual([s["ms"] for s in c["short"]], [10000] * 3 + [20000] * 3)
        self.assertEqual([s["bitmap"] for s in c["long"]], ["credits_%02d" % k for k in range(1, 13)])
        self.assertEqual([s["ms"] for s in c["long"]], [10000] * 8 + [20000] * 4)

    def test_mission_types_in_list_order(self):
        self.assertEqual([(t["key"], t["ext"]) for t in self.t["missions"]["types"]],
                         [("CMW_ASSAULT", "asl"), ("CMW_LONE_WOLF", "lwf"), ("CMW_TERRORIST_HUNT", "tht"),
                          ("CMW_HOSTAGE_RESCUE", "hrc"), ("CMW_DEFEND", "def"), ("CMW_RECON", "rcn")])

    def test_training_groups(self):
        self.assertEqual(self.t["tutorials"]["groups"],
                         ["TUT_GRP_FIRE_AND_MOVEMENT", "TUT_GRP_ROOM_CLEARING", "TUT_GRP_HOSTAGE_RESCUE",
                          "TUT_GRP_OPEN_TRAINING", "TUT_GRP_TERRORIST_HUNT"])

    def test_no_campaign_names_table(self):
        self.assertNotIn("packs", self.t)

    def test_the_fixture_is_what_the_tool_writes(self):
        import tempfile
        fixture = os.path.join(HERE, "fixtures", "exe_tables.toml")
        with tempfile.TemporaryDirectory() as d:
            out = os.path.join(d, "t.toml")
            et.write_toml(out, "00" * 32, "fixture.exe", self.t)
            text = open(out).read()
        if os.environ.get("RR_REGEN_FIXTURE"):
            os.makedirs(os.path.dirname(fixture), exist_ok=True)
            open(fixture, "w").write(text)
        self.assertEqual(open(fixture).read(), text)


BUILDS = ("RogueSpear.exe", "TakeDown.exe", "UrbanOperations.exe", "CovertOperations.exe", "BlackThorn.exe")


@unittest.skipUnless(RETAIL and os.path.isdir(RETAIL), "RR_RETAIL_EXES is not set")
class RetailTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.got = {f: et.extract(open(os.path.join(RETAIL, f), "rb").read()) for f in BUILDS if os.path.isfile(os.path.join(RETAIL, f))}

    def test_every_build_is_there(self):
        self.assertEqual(sorted(set(BUILDS) - set(self.got)), [], "RR_RETAIL_EXES must hold all five builds")

    def test_rogue_spear_has_its_own_tables(self):
        t = self.got["RogueSpear.exe"]
        self.assertEqual((t["splash"]["loading"], t["splash"]["fail"], t["splash"]["win"]), ("rmxx_loading.bmp", "RMxx_DbFail.bmp", "RMxx_DbWin.bmp"))
        self.assertEqual(len(t["credits"]["short"]), 6)
        self.assertEqual([(m["key"], m["ext"]) for m in t["missions"]["types"]], [("SPM_TERRORIST_HUNT", "tht")])
        self.assertEqual(len(t["tutorials"]["groups"]), 5)
        self.assertNotIn("sting", t["music"], "its music ranges are set at run time: none is read, none is guessed")

    def test_take_down_has_its_own_tables(self):
        t = self.got["TakeDown.exe"]
        self.assertEqual(t["splash"]["loading"], "tmxx_loading.bmp")
        self.assertEqual(len(t["credits"]["short"]), 8)
        self.assertEqual([(m["key"], m["ext"]) for m in t["missions"]["types"]], [("SPM_TERRORIST_HUNT", "tht")])
        self.assertEqual(t["tutorials"]["groups"][3], "TUT_GRP_LONE_WOLF")

    def test_the_later_builds_have_the_six_types_and_the_sting(self):
        for f in ("UrbanOperations.exe", "CovertOperations.exe", "BlackThorn.exe"):
            t = self.got[f]
            self.assertEqual(t["splash"]["win"], "RMxx_DbWin.bmp", f)
            self.assertEqual(t["music"]["sting"], [31, 33], f)
            self.assertEqual([m["ext"] for m in t["missions"]["types"]], ["asl", "lwf", "tht", "hrc", "def", "rcn"], f)
            self.assertEqual((len(t["credits"]["short"]), len(t["credits"]["long"])), (6, 12), f)

    def test_a_broken_name_pointer_does_not_shorten_the_credits(self):
        import index
        ix = index.Index(open(os.path.join(RETAIL, "RogueSpear.exe"), "rb").read())
        whole = et.credits(ix)["short"]
        first = [a for a, s in et.literals(ix, r"^credits_0\.bmp$")][0]
        third = ix.data_pointers(first)[0] + 8
        real = ix.img.u32
        ix.img.u32 = lambda va: 0 if va == third else real(va)
        got = et.credits(ix)["short"]
        self.assertEqual(len(got), len(whole))
        self.assertEqual(got[2]["bitmap"], "", "the slide with the broken name is left neutral")
        self.assertEqual([s["ms"] for s in got], [s["ms"] for s in whole])
        self.assertEqual([s["bitmap"] for s in got if s["bitmap"]], [s["bitmap"] for k, s in enumerate(whole) if k != 2])


if __name__ == "__main__":
    unittest.main()
