"""Tests for tools/menus_extract.py and its x86 decoder/emulator.

    python3 -I tools/test_menus_extract.py

The decoder, TOML and build-check tests need nothing. The extraction tests need the user's own
R6BO.exe: set RR_R6BO_EXE to its path; they skip without it.
"""

import os
import sys

sys.dont_write_bytecode = True
import tomllib
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "menus"))

import menus_extract as mx  # noqa: E402
from x86 import Decoder  # noqa: E402

EXE = os.environ.get("RR_R6BO_EXE", "")


def dec(code, at=0x1000):
    buf = bytes(code) + b"\x90" * 16
    return Decoder(lambda a, n: buf[a - at:a - at + n]).decode(at)


class DecoderTest(unittest.TestCase):
    def test_lengths_and_operands(self):
        i = dec(b"\xc7\x05\x74\xf9\x82\x00\xae\x01\x00\x00")   # mov dword [0x82f974], 0x1ae
        self.assertEqual((i.size, i.op), (10, "mov"))
        self.assertEqual(i.ops[0], ("mem", None, None, 1, 0x82F974, 4))
        self.assertEqual(i.ops[1], ("imm", 0x1AE))
        i = dec(b"\x6a\xff")                                    # push -1
        self.assertEqual((i.size, i.op, i.ops[0][1]), (2, "push", 0xFFFFFFFF))
        i = dec(b"\x8d\x4c\x24\x18")                            # lea ecx, [esp+0x18]
        self.assertEqual(i.size, 4)
        self.assertEqual(i.ops[1][:5], ("mem", 4, None, 1, 0x18))
        i = dec(b"\xe8\x00\x00\x00\x00", at=0x2000)             # call next
        self.assertEqual((i.op, i.ops[0][1]), ("call", 0x2005))
        i = dec(b"\xff\x24\x85\x14\x44\x51\x00")                # jmp [eax*4+0x514414]
        self.assertEqual((i.size, i.op), (7, "jmp"))
        i = dec(b"\xf3\xab")                                    # rep stosd
        self.assertEqual((i.size, i.op, i.rep), (2, "stosd", "rep"))
        i = dec(b"\x66\xc7\x40\x10\xff\xff")                    # mov word [eax+0x10], 0xffff
        self.assertEqual(i.size, 6)
        i = dec(b"\xc2\x0c\x00")
        self.assertEqual((i.op, i.ops[0][1]), ("ret", 12))


class EmuTest(unittest.TestCase):
    """The walk over a few bytes of code at a fake address."""

    def walk(self, code, regs=None):
        import struct
        from emu import Emu

        class Img:
            def __init__(s, buf):
                s.buf = bytes(buf) + b"\xc3" + b"\x90" * 16
            def read(s, a, n):
                return s.buf[a - 0x1000:a - 0x1000 + n] if a >= 0x1000 else b""
            def mapped(s, a):
                return False
            def is_code(s, a):
                return 0x1000 <= a < 0x1000 + len(s.buf)

        e = Emu(Img(code))
        R = [None] * 8
        for k, v in (regs or {}).items():
            R[k] = v
        return e.run(0x1000, regs=R)

    def test_high_byte_registers_are_the_second_byte(self):
        # or bh, 1 ; and bh, 0xfe ; inc edi: bh is ebx's second byte, edi stays its own
        R = self.walk(b"\x80\xcf\x01\x80\xe7\xfe\x47", {3: 0x80, 7: 1})
        self.assertEqual((R[3], R[7]), (0x80, 2))
        # mov ah, 0x12 ; mov al, ah
        R = self.walk(b"\xb4\x12\x88\xe0", {0: 0})
        self.assertEqual(R[0], 0x1212)


class WalkerTextTest(unittest.TestCase):
    """Texts the code copies and measures with string instructions, and the file search's object"""

    walk = EmuTest.walk

    def test_a_string_length_scan_is_carried_out(self):
        text = b"\xc6\x07\x61\xc6\x47\x01\x62\xc6\x47\x02\x00"   # "ab" at edi
        scan = b"\x83\xc9\xff\x33\xc0\xf2\xae"                       # or ecx, -1; xor eax, eax; repne scasb
        R = self.walk(text + scan, {7: 0x5000})
        self.assertEqual((R[1], R[7]), (0xFFFFFFFC, 0x5003))
        R = self.walk(scan, {7: 0x6000})
        self.assertEqual((R[1], R[7]), (None, None), "a text the walk cannot tell")

    def test_a_dword_copy_carries_a_text_stored_byte_by_byte(self):
        text = b"\xc6\x06\x61\xc6\x46\x01\x62\xc6\x46\x02\x63\xc6\x46\x03\x00"
        back = b"\x0f\xb6\x47\xfc\x0f\xb6\x5f\xfd\x0f\xb6\x57\xfe"
        for copy in (b"\xa5", b"\xb9\x01\x00\x00\x00\xf3\xa5"):   # movsd; mov ecx, 1; rep movsd
            R = self.walk(text + copy + back, {1: 1, 6: 0x5000, 7: 0x6000})
            self.assertEqual((R[0], R[3], R[2]), (0x61, 0x62, 0x63), copy)
        R = self.walk(b"\xc7\x06\x44\x33\x22\x11\xa5\x8b\x47\xfc", {6: 0x5000, 7: 0x6000})
        self.assertEqual(R[0], 0x11223344, "a dword stored whole is copied whole")

    def test_a_file_search_writes_only_its_small_object(self):
        from emu import Emu

        class Img:
            def read(s, a, n):
                return b""

            def mapped(s, a):
                return False

        ex = mx.Extractor.__new__(mx.Extractor)
        ex.img, ex.arena = Img(), mx.ARENA
        ex.emu = Emu(ex.img)
        ex._hooks()[mx.FILE_FIND][1](ex.emu, None, 0x5000, [None])
        self.assertEqual([0x5000 + 4 * k in ex.emu.mem for k in range(6)], [True] * 3 + [False] * 3)


class ThunkTest(unittest.TestCase):
    """A function that ends in a jump to another one is not swept into the code after it"""

    def body_callees(self, code):
        buf = bytes(code) + b"\x90" * 64

        class Img:
            def read(s, a, n):
                return buf[a - 0x1000:a - 0x1000 + n]

        return mx.own_callees(Img(), 0x1000)

    def test_a_thunk_ends_at_its_tail_jump(self):
        # push esi; mov esi, ecx; call 0x1100; mov ecx, esi; pop esi; jmp 0x5000; then another
        # function: call 0x1200; ret
        thunk = b"\x56\x8b\xf1\xe8\xf8\x00\x00\x00\x8b\xce\x5e\xe9\xf0\x3f\x00\x00"
        self.assertEqual(self.body_callees(thunk + b"\xe8\xeb\x01\x00\x00\xc3"), [0x1100, 0x5000])

    def test_a_jump_to_a_loop_test_is_not_an_end(self):
        # jmp +5 (no pop before it); call 0x1200; ret
        self.assertEqual(self.body_callees(b"\xeb\x00\xe8\xf9\x01\x00\x00\xc3"), [0x1200])


class GameTest(unittest.TestCase):
    """A description per game; needs no program"""

    def tearDown(self):
        mx.use_game("black_ops")

    def test_each_games_recipe_table_names_every_key_of_its_description(self):
        import recipes
        import recipes_rogue_spear
        for game, table in (("black_ops", recipes.RECIPES), ("rogue_spear", recipes_rogue_spear.RECIPES)):
            mx.use_game(game)
            self.assertEqual([k for k, _ in mx.slots() if k not in dict(table)], [], game)

    def test_rogue_spears_address_table_names_every_key_it_is_recorded_from(self):
        from rogue_spear_addresses import ADDRESSES
        mx.use_game("rogue_spear")
        self.assertEqual([k for k, _ in mx.slots() if k not in ADDRESSES], [])

    def test_rogue_spears_description_and_black_ops_untouched_after_it(self):
        before = (mx.slots(), mx.SHELL_MODES, mx.LIST_CENTRED, mx.OPTIONS_PAGES, [s["name"] for s in mx.SCREENS])
        mx.use_game("rogue_spear")
        names = [s["name"] for s in mx.SCREENS]
        self.assertEqual(len(names), 21)
        self.assertNotIn("custom_mission", names)
        self.assertNotIn("mission_rewards", names)
        keys = dict(mx.slots())
        self.assertNotIn("credits.slides.alt_names", keys)
        for k in ("training.paint.0", "training.places.title.0", "training.places.skill_sets.1",
                  "training.places.courses.0"):
            self.assertIn(k, keys)
        self.assertNotIn("options.build.7", keys)
        self.assertNotIn("options.inline.8", keys)
        self.assertIsNone(mx.LIST_CENTRED)
        by = {s["name"]: s for s in mx.SCREENS}
        self.assertEqual(by["main_menu"]["music"], {"cd_track": 2, "loop": True})
        self.assertEqual(by["credits"]["music"], {"settings_offset": 0x534, "cd_track": 6, "loop": True})
        self.assertIn("flow", by["results"])
        self.assertTrue(by["quick_menu"]["buttons"]["results"])
        self.assertEqual((mx.OPTIONS_PAGES["cases"], mx.OPTIONS_PAGES["ebp"]), (7, 0xD8))
        mx.use_game("black_ops")
        bo = {s["name"]: s for s in mx.SCREENS}
        self.assertEqual(bo["credits"]["music"]["settings_offset"], 0x554)
        self.assertNotIn("places", bo["training"])
        self.assertEqual((by["results"]["flow"], by["quick_menu"]["buttons"]["results"]),
                         (bo["results"]["flow"], bo["quick_menu"]["buttons"]["results"]))
        mx.use_game("black_ops")
        self.assertEqual((mx.slots(), mx.SHELL_MODES, mx.LIST_CENTRED, mx.OPTIONS_PAGES, [s["name"] for s in mx.SCREENS]), before)

    def test_a_call_site_whose_loop_is_not_read_counts_once(self):
        # mov esi, 0; top: call ctor; add esi, 4; cmp esi, 0x40; jl top; ret
        code = b"\xbe\x00\x00\x00\x00\xe8\xf6\x0f\x00\x00\x83\xc6\x04\x83\xfe\x40\x7c\xf3\xc3" + b"\x90" * 16

        class Img:
            def read(s, a, n):
                return code[a - 0x1000:a - 0x1000 + n]

        ctor = 0x2000
        kind = mx.CTORS.setdefault(ctor, "text_button")
        try:
            self.assertEqual(mx.count_ctor_calls(Img(), 0x1000), {kind: 16})
            self.assertEqual(mx.count_ctor_calls(Img(), 0x1000, once=("text_button",)), {kind: 1})
        finally:
            del mx.CTORS[ctor]


class OptionsPageTest(unittest.TestCase):
    def test_a_label_no_page_shows_is_on_none_and_the_frames_on_every_one(self):
        # the page switch hides every label and shows each page's own by name; the row frames it never hides
        self.assertEqual([mx.unshown_page({"kind": k}) for k in ("label", "frame", "button")], ["none", "all", "all"])


class BuildCheckTest(unittest.TestCase):
    def test_refuses_other_builds(self):
        with self.assertRaises(SystemExit) as cm:
            mx.check_build(b"not the game")
        self.assertIn("different build", str(cm.exception))
        self.assertIn(mx.BUILD_SHA256, str(cm.exception))


class CachePathTest(unittest.TestCase):
    def test_the_default_output_is_in_the_cache_under_the_programs_hash(self):
        old = os.environ.get("XDG_CACHE_HOME")
        try:
            os.environ["XDG_CACHE_HOME"] = "/x/cache"
            self.assertEqual(mx.cache_path("ab12"), "/x/cache/open-rse/ab12/menus.toml")
            del os.environ["XDG_CACHE_HOME"]
            self.assertTrue(mx.cache_path("ab12").endswith("/.cache/open-rse/ab12/menus.toml"))
        finally:
            if old is not None:
                os.environ["XDG_CACHE_HOME"] = old

    def test_a_relative_cache_variable_is_ignored(self):
        old = os.environ.get("XDG_CACHE_HOME")
        try:
            os.environ["XDG_CACHE_HOME"] = "relative"
            self.assertFalse(mx.cache_path("ab12").startswith("relative"))
        finally:
            if old is None:
                del os.environ["XDG_CACHE_HOME"]
            else:
                os.environ["XDG_CACHE_HOME"] = old


class TomlTest(unittest.TestCase):
    def test_round_trip(self):
        import tempfile
        screens = [{"name": "main_menu", "shell_mode": 2, "music": {"cd_track": 2, "loop": True},
                    "flow": {"0": "goto campaign"},
                    "widgets": [{"kind": "button", "id": 0, "x": 430, "y": 230,
                                 "text_key": 'MMW_"X"', "at": "0x1"}]}]
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "m.toml")
            mx.write_toml(p, screens, "ab")
            with open(p, "rb") as f:
                t = tomllib.load(f)
        mm = t["screens"]["main_menu"]
        self.assertEqual(mm["music"], {"cd_track": 2, "loop": True})
        self.assertEqual(mm["widgets"][0]["text_key"], 'MMW_"X"')
        self.assertNotIn("at", mm["widgets"][0])


@unittest.skipUnless(EXE and os.path.exists(EXE), "set RR_R6BO_EXE to the user's R6BO.exe")
class AnchoredTest(unittest.TestCase):
    """The run that finds its addresses in the executable gives the file the pinned run gives."""

    def run_tool(self, out, *extra):
        import subprocess
        r = subprocess.run([sys.executable, "-I", os.path.join(HERE, "menus_extract.py"), "--exe", EXE,
                            "--out", out, *extra], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_the_anchored_file_is_the_pinned_file_byte_for_byte(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            a, b = os.path.join(d, "anchored.toml"), os.path.join(d, "pinned.toml")
            self.run_tool(a)
            self.run_tool(b, "--pinned")
            with open(a, "rb") as fa, open(b, "rb") as fb:
                self.assertEqual(fa.read(), fb.read())

    def test_every_address_is_found_where_the_pinned_run_has_it(self):
        import anchors
        from index import Index
        with open(EXE, "rb") as f:
            ix = Index(f.read())
        values, why = anchors.resolve(ix)
        pinned = dict(mx.slots())
        self.assertEqual({k: why.get(k) for k in pinned if values.get(k) is None}, {})
        self.assertEqual([k for k, a in pinned.items() if values[k] != a], [])

    def test_a_program_that_is_not_the_game_is_reported_not_guessed(self):
        # the same code with its strings broken: the screens' anchors are gone, nothing is written
        import tempfile
        with open(EXE, "rb") as f:
            data = bytearray(f.read())
        at = data.find(b"MMW_QUIT\0")
        data[at:at + 3] = b"XXX"
        with tempfile.TemporaryDirectory() as d:
            exe = os.path.join(d, "Other.exe")
            with open(exe, "wb") as f:
                f.write(data)
            import subprocess
            out = os.path.join(d, "m.toml")
            r = subprocess.run([sys.executable, "-I", os.path.join(HERE, "menus_extract.py"), "--exe", exe,
                                "--out", out], capture_output=True, text=True)
            self.assertEqual(r.returncode, 2)
            self.assertIn("main_menu.ctor", r.stderr)
            self.assertFalse(os.path.exists(out))


@unittest.skipUnless(EXE and os.path.exists(EXE), "set RR_R6BO_EXE to the user's R6BO.exe")
class ExtractTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(EXE, "rb") as f:
            data = f.read()
        mx.check_build(data)
        cls.screens = {s["name"]: s for s in mx.extract(data)}

    def kinds(self, name):
        n = {}
        for w in self.screens[name]["widgets"]:
            n[w["kind"]] = n.get(w["kind"], 0) + 1
        return n

    def test_main_menu(self):
        mm = self.screens["main_menu"]
        buttons = [w for w in mm["widgets"] if w["kind"] == "button"]
        self.assertEqual([b["id"] for b in buttons], list(range(8)))
        self.assertEqual([(b["x"], b["y"]) for b in buttons], [(430, 230 + 30 * k) for k in range(8)])
        self.assertEqual([b.get("text_key") for b in buttons],
                         ["MMW_SINGLE_PLAYER", "MMW_CUSTOM_MISSION", "MMW_MULTIPLAYER", "MMW_TRAINING",
                          "MMW_OPTIONS", "MMW_REPLAYS", "MMW_CREDITS", "MMW_QUIT"])
        self.assertEqual(buttons[0].get("tooltip_key"), "MMW_SINGLE_PLAYER_TT")
        self.assertTrue(all(b.get("sound") == "I_Mode.wav" for b in buttons))
        self.assertTrue(all(b["font"] == "IMPACT24_A" for b in buttons))
        bitmaps = [(w["bitmap"], w["x"], w["y"]) for w in mm["widgets"] if w["kind"] == "bitmap"]
        self.assertEqual(bitmaps, [("mm_bg00", 0, 0), ("mm_logo", 224, 0), ("mm_rse", 19, 361),
                                   ("mm_ubi", 85, 410)])
        self.assertEqual(mm["flow"]["3"], "goto training")
        self.assertEqual(mm["flow"]["7"], "quit")

    def test_every_constructor_call_is_a_widget(self):
        # Two methods must agree: the emulator walk (one widget per constructor it saw run) and
        # the static count (each constructor call site times the trips of the loops around it).
        for name, s in self.screens.items():
            want = dict(s["counts"]["static_call_sites"])
            for k, n in s["counts"].get("made_in_loops", {}).items():
                want[k] = want.get(k, 0) + n
            self.assertEqual(self.kinds(name), want, name)

    def test_planning_plan_page(self):
        # the PLAN page: the team buttons, the orders (go codes, mode, speed, actions) and the
        # waypoint and map controls, by the ids its handler switches on
        ids = {w["id"]: w for w in self.screens["planning_plan"]["widgets"] if w["id"] >= 0}
        self.assertEqual([ids[i]["bitmap"] for i in (12, 13, 14, 15)],
                         ["pmw_team_b", "pmw_team_r", "pmw_team_g", "pmw_team_d"])
        self.assertEqual(sorted(i for i, w in ids.items() if w.get("bitmap") == "pmw_orders_bl"),
                         list(range(47, 59)))
        self.assertEqual(ids[68]["bitmap"], "wpc_delete_btn")
        self.assertEqual(ids[69]["bitmap"], "wpc_deleteall_btn")
        self.assertEqual((ids[6]["x"], ids[6]["y"]), (472, 435))

    def test_planning_kit_page(self):
        ids = {w["id"]: w for w in self.screens["planning_kit"]["widgets"] if w["id"] >= 0}
        self.assertEqual([ids[i]["bitmap"] for i in (3, 4, 13, 14)],
                         ["pmw_load_btn", "pmw_save_btn", "pmw_kit_accept_btn", "pmw_kit_cancel_btn"])
        self.assertEqual(sorted(i for i, w in ids.items() if w["kind"] == "list"), [11, 12, 15, 16])

    def test_kit_page_slots_are_composites_with_their_children(self):
        # the five slot widgets the KIT page makes (class 0x482aa0): id, kind index, place, size
        kit = self.screens["planning_kit"]
        slots = [(c["class"], c["id"], c["index"], c["x"], c["y"], c["w"], c["h"], c["layer"])
                 for c in kit["composites"] if c["class"] == "kit_slot"]
        self.assertEqual(slots, [("kit_slot", 0x13, 0, 376, 42, 241, 128, 2),
                                 ("kit_slot", 0x14, 1, 376, 173, 239, 101, 2),
                                 ("kit_slot", 0x15, 2, 376, 276, 122, 120, 2),
                                 ("kit_slot", 0x16, 3, 498, 276, 122, 120, 2),
                                 ("kit_slot", 0x17, 4, 184, 42, 187, 354, 2)])

    def test_kit_page_outline_buttons_match_the_measured_rects(self):
        # The kit page's outlines: seven 1 px outline-only buttons, drawn over the pictures
        kids = self.screens["planning_kit"]["children"]
        outl = [w for w in kids if w["kind"] == "button" and not w.get("bitmap")]
        self.assertEqual(sorted((w["x"], w["y"], w["w"], w["h"]) for w in outl),
                         sorted([(376, 85, 241, 77), (561, 66, 43, 17), (376, 192, 119, 73),
                                 (561, 192, 43, 17), (376, 314, 119, 73), (498, 314, 119, 73),
                                 (184, 66, 187, 321)]))
        for w in outl:
            self.assertEqual((w["colour_normal"], w["colour_disabled"], w["colour_pressed"],
                              w["colour_highlighted"], w["layer"]),
                             ("RSC_PMK_RECT_BUTTON", "RSC_PMK_RECT_BUTTON", "RSC_PMK_RECT_BUTTON_PRESSED",
                              "RSC_PMK_RECT_BUTTON_HIGHLIGHTED", 2))
            self.assertEqual(w["type"], 0)
            self.assertIn(w["slot_index"], (1, 2))

    def test_kit_page_slot_art_pictures_and_assign_buttons(self):
        kids = self.screens["planning_kit"]["children"]
        art = {(w["slot"], w["bitmap"]): w for w in kids if w["kind"] == "bitmap" and w.get("layer") == 0}
        self.assertEqual(sorted((s, b, w["x"], w["y"], w["frames"]) for (s, b), w in art.items()),
                         [(0x13, "pmw_kit_primarytop", 376, 42, 2), (0x14, "pmw_kit_secondarybg", 376, 173, 2),
                          (0x15, "pmw_kit_item1top", 376, 276, 2), (0x16, "pmw_kit_item2top", 498, 276, 2),
                          (0x17, "pmw_kit_uniformtop", 184, 42, 2)])
        pics = sorted((w["slot"], w["rel"][0], w["rel"][1]) for w in kids
                      if w["kind"] == "bitmap" and w.get("layer") == 1)
        self.assertEqual(pics, [(0x13, 1, 44), (0x13, 186, 25), (0x14, 1, 20), (0x14, 186, 20),
                                (0x15, 1, 39), (0x16, 1, 39), (0x17, 1, 25)])
        assign = sorted((w["slot"], w["rel"][0], w["rel"][1]) for w in kids
                        if w["kind"] == "button" and w.get("bitmap") == "pmw_kit_assign_item")
        self.assertEqual(assign, [(0x13, 185, 0), (0x14, 185, 0), (0x15, 13, 0), (0x16, 63, 0),
                                  (0x17, 131, 0)])

    def test_roster_list_rows(self):
        # the operatives list on the KIT page: at (25, 67), 8 rows stacked with a
        # gap of 5, each row's art kit_roster_select2, three text lines from x 46
        kit = self.screens["planning_kit"]
        lst = [c for c in kit["composites"] if c["class"] == "roster_list"]
        self.assertEqual([(c["x"], c["y"], c["row_gap"], c["children"]) for c in lst], [(25, 67, 5, 8)])
        rows = [w for w in kit["children"] if w.get("slot_class") == "roster_list"]
        self.assertEqual([w["index"] for w in rows], list(range(8)))
        self.assertEqual((rows[0]["x"], rows[0]["y"]), (25, 67))
        self.assertTrue(all(w["bitmap"] == "kit_roster_select2" and w["lines"] == 3 for w in rows))
        self.assertEqual(rows[0]["line_rects"], [46, 0, 143, 10, 46, 12, 143, 22, 46, 24, 143, 34])
        self.assertEqual(rows[0]["picture_at"], [7, 2])
        self.assertEqual(rows[0]["colour_line_2_disabled"], "RSC_ACTORSW_TEXT_2_DISABLED")

    def test_team_page_team_boxes(self):
        # the TEAM page's four team boxes, placed and coloured by the page
        team = self.screens["planning_team"]
        boxes = [c for c in team["composites"] if c["class"] == "team_list"]
        self.assertEqual([(c["x"], c["y"], c["w"], c["h"], c["header_bitmap"], c["frame_colour"])
                          for c in boxes],
                         [(186, 42, 211, 173, "pmw_team_list_b", "RSC_PMC_BLUE"),
                          (403, 42, 211, 173, "pmw_team_list_r", "RSC_PMC_RED"),
                          (186, 221, 211, 173, "pmw_team_list_g", "RSC_PMC_GREEN"),
                          (403, 221, 211, 173, "pmw_team_list_d", "RSC_PMC_GOLD")])
        rows = [w for w in team["children"] if w.get("slot_class") == "team_list" and w["index"] == 0]
        self.assertEqual([(w["x"], w["y"], w["bitmap"]) for w in rows],
                         [(216, 68, "pmw_roster_b"), (433, 68, "pmw_roster_r"), (216, 247, "pmw_roster_g"),
                          (433, 247, "pmw_roster_d")])

    def test_coverage_has_no_composite_without_children(self):
        # every widget class a screen makes is extracted with its children or is a window of its
        # own in the file (the --check table)
        for name, s in self.screens.items():
            for c in s.get("composites", []):
                # a painted widget (the plan map) makes no widgets: its place and size are written
                self.assertTrue(c["children"] > 0 or c.get("painted"), (name, c))
            self.assertEqual(s["coverage"]["missing"], [], name)
        self.assertEqual(self.screens["planning_kit"]["coverage"]["composites"],
                         {"kit_slot": 35, "roster_list": 8})
        # the two classes made only at run time say so, with why
        self.assertEqual(sorted(self.screens["planning_plan"]["coverage"]["run_time"]), ["0x41d2e0"])
        self.assertEqual(sorted(self.screens["results"]["coverage"]["run_time"]), ["0x4a33d0"])

    def test_execute_page(self):
        k = self.kinds("planning_execute")
        self.assertEqual((k.get("text_button"), k.get("button"), k.get("list")), (9, 8, 1))
        tb = [w for w in self.screens["planning_execute"]["widgets"] if w["kind"] == "text_button"]
        go = {(w["x"], w["y"], w["bitmap"]) for w in tb}
        self.assertIn((216, 46, "pmw_team_blue_gocodes_btn"), go)
        self.assertIn((531, 225, "pmw_team_gold_waypoints_btn"), go)
        rl = [c for c in self.screens["planning_execute"]["composites"] if c["class"] == "roster_list"]
        self.assertTrue(rl and rl[0].get("placed_later"))
        boxes = [(c["x"], c["y"], c["frame_colour"]) for c in self.screens["planning_execute"]["composites"]
                 if c["class"] == "team_list"]
        self.assertEqual(boxes, [(186, 42, "RSC_PMC_BLUE"), (403, 42, "RSC_PMC_RED"),
                                 (186, 221, "RSC_PMC_GREEN"), (403, 221, "RSC_PMC_GOLD")])

    def test_planning_windows(self):
        pw = self.screens["plan_window"]["widgets"]
        self.assertEqual([(w["x"], w["y"]) for w in pw if w["kind"] == "text_button"],
                         [(16, 273), (92, 273), (168, 273), (244, 273)])
        ed = [(w["x"], w["y"], w["w"], w["h"], w["max_chars"]) for w in pw if w["kind"] == "edit_box"]
        self.assertEqual(ed, [(17, 35, 287, 17, 50), (17, 253, 287, 17, 255)])
        kw = [w for w in self.screens["kit_window"]["widgets"] if w["kind"] == "text_button"]
        self.assertEqual(len(kw), 11)
        self.assertEqual(self.kinds("remap_keys").get("dropdown"), 20)
        self.assertEqual(self.kinds("mission_rewards"), {"bitmap": 1, "label": 3, "button": 2, "list": 2})
        rc = [c for c in self.screens["results"]["composites"] if c["class"] == "operative_card"]
        self.assertTrue(rc and all(c["children"] > 0 for c in rc))

    def test_training(self):
        k = self.kinds("training")
        self.assertEqual(k.get("text_button"), 3)
        self.assertEqual(k.get("list"), 2)
        surf = self.screens["training"].get("surfaces", [])
        self.assertIn({"bitmap": "shell_single_camp_list", "x": 177, "y": 61}, surf)

    def test_options_pages(self):
        # The page switch names each page by its tab and shows its widgets
        op = self.screens["options"]
        self.assertEqual([p["name"] for p in op["pages"]],
                         ["game", "mods", "sound", "graphics", "advanced", "mp_game", "mp_server", "joystick"])
        self.assertEqual(op["pages"][0]["tab"], 83)
        by_key = {w.get("text_key"): w for w in op["widgets"] if w.get("text_key")}
        self.assertEqual(by_key["OMW_ALWAYS_RUN"]["page"], "game")
        self.assertEqual(by_key["OMW_ACTION_MUSIC"]["page"], "sound")
        self.assertEqual(by_key["OMW_USE_ACTION_GAMMA"]["page"], "graphics")
        self.assertEqual(by_key["OMW_SHOW_SKY"]["page"], "advanced")
        self.assertEqual(by_key["OMW_EXIT"]["page"], "all")
        frames = [w for w in op["widgets"] if w["kind"] == "frame"]
        self.assertTrue(frames and all(w["page"] == "all" for w in frames), "the row frames are on every page")
        self.assertFalse([w for w in op["widgets"] if "page" not in w])

    def test_options_dropdowns(self):
        # Placed, then sized, then filled from the string table
        dd = {w["id"]: w for w in self.screens["options"]["widgets"] if w["kind"] == "dropdown"}
        self.assertEqual((dd[93]["x"], dd[93]["y"], dd[93]["w"], dd[93]["h"]), (461, 266, 142, 15))
        self.assertEqual(dd[93]["item_keys"][0], "OMW_MAP_ZOOM_MAX_ZOOMED_IN")
        self.assertEqual(len(dd[94]["item_keys"]), 4)
        self.assertEqual(dd[93]["arrow_bitmap"], "op_rez_btn")
        self.assertEqual(dd[93]["dropdown_colours"], ["RSC_OW_DDL_1", "RSC_OW_DDL_2", "RSC_OW_DDL_3"])

    def test_quick_menu(self):
        # The in-game menu (Esc): six buttons 23 apart on its centred background, texts set by a
        # switch after each is made, results read from its handler
        qm = self.screens["quick_menu"]
        self.assertTrue(qm["centred"])
        buttons = [w for w in qm["widgets"] if w["kind"] == "text_button"]
        self.assertEqual([(b["id"], b["x"], b["y"]) for b in buttons],
                         [(k, 13, 35 + 23 * k) for k in range(6)])
        self.assertEqual([b["text_key"] for b in buttons],
                         ["QMW_MAIN", "QMW_OPTIONS", "QMW_STATUS", "QMW_ABORT_MISSION",
                          "QMW_RETURN_TO_MISSION", "QMW_EXIT_TO_SYSTEM"])
        self.assertTrue(all(b["text_offset"] == [1, 1] and b["sound"] == "I_Select.wav" for b in buttons))
        title = [w for w in qm["widgets"] if w["kind"] == "label"][0]
        self.assertEqual((title["text_key"], title["x"], title["y"], title["w"]), ("QMW_TITLE", 13, 4, 213))
        self.assertEqual(qm["surfaces"], [{"bitmap": "haze", "tile": True},
                                          {"bitmap": "quick_menu_bg", "x": 0, "y": 0}])
        self.assertEqual(qm["flow"], {"0": "prompt PROMPT_MAIN_MENU main_menu", "1": "options",
                                      "2": "status", "3": "prompt PROMPT_ABORT_MISSION abort",
                                      "4": "resume", "5": "prompt PROMPT_EXIT_TO_SYSTEM quit"})
        self.assertEqual(qm["keys"], {"escape": 4})

    def test_prompt(self):
        pr = self.screens["prompt"]
        by_id = {w["id"]: w for w in pr["widgets"] if w["kind"] == "text_button"}
        self.assertEqual((by_id[0]["text_key"], by_id[0]["x"], by_id[0]["y"]), ("YNND_YES", 13, 139))
        self.assertEqual((by_id[1]["text_key"], by_id[1]["x"], by_id[1]["y"]), ("YNND_NO", 165, 139))
        self.assertEqual(by_id[2]["optional"], "never_show_box")
        self.assertEqual(pr["keys"], {"escape": 1, "return": 0})
        # Its message list centres each line
        msg = [w for w in pr["widgets"] if w["kind"] == "list"][0]
        self.assertTrue(msg.get("list_centred"))

    def test_results(self):
        # The mission's results: a PDA frame, the outcome's label, the objectives, four lines of
        # mission data, eight buttons named by their help line
        r = self.screens["results"]
        buttons = {w["id"]: w for w in r["widgets"] if w["kind"] == "button"}
        self.assertEqual([buttons[k]["help_key"] for k in range(8)],
                         ["EGSW_RETRY", "EGSW_CONTINUE", "EGSW_PDA_1", "EGSW_PDA_2", "EGSW_PDA_3",
                          "EGSW_VIEW_REPLAY", "EGSW_SAVE_REPLAY", "EGSW_SELECTION"])
        self.assertEqual((buttons[0]["bitmap"], buttons[0]["x"], buttons[0]["y"]), ("pmw_plan_leftarrow_g", 206, 427))
        self.assertEqual(r["texts"]["success"], "EGSW_SUCCESS")
        self.assertEqual(r["lists"]["selection"], ["EGSW_RETRY_ACTION", "EGSW_RETRY_PLAN", "EGSW_MAIN", "EGSW_EXIT"])
        bitmaps = [w["bitmap"] for w in r["widgets"] if w["kind"] == "bitmap"]
        self.assertEqual(bitmaps[:4], ["pda_top", "pda_left", "pda_right", "pda_btm"])
        sel = self.screens["select"]
        self.assertEqual([w["text_key"] for w in sel["widgets"] if w["kind"] == "text_button"][-1], "SDW_CANCEL")

    def test_campaign_screen(self):
        # the CAMPAIGN screen (shell mode 10): 15 buttons with the ids the handler switches on,
        # the GAME / CAMPAIGN / MISSIONS lists (0x10..0x12), the name box and the two prompts
        c = self.screens["campaign"]
        self.assertEqual(c["shell_mode"], 10)
        btn = {w["id"]: w for w in c["widgets"] if w["kind"] == "text_button"}
        self.assertEqual(sorted(btn), list(range(15)))
        keys = ["RESUME_CAMPAIGN", "NEW_CAMPAIGN", "DELETE_CAMPAIGN", "BRANCH_CAMPAIGN", "PRACTICE_MISSION",
                "VIEW_RESULTS", "LONE_WOLF", "TERRORIST_HUNT", "RECRUIT", "VETERAN", "ELITE", "ENTER",
                "CANCEL", "MAIN_MENU", "OPTIONS"]
        self.assertEqual([btn[i]["text_key"] for i in range(15)], ["SPM_" + k for k in keys])
        self.assertEqual([btn[i]["tooltip_key"] for i in range(15)], ["SPM_" + k + "_TT" for k in keys])
        self.assertEqual([(btn[i]["x"], btn[i]["y"]) for i in range(15)],
                         [(30, 226), (30, 258), (30, 290), (30, 322), (30, 354), (194, 354), (194, 397),
                          (194, 429), (227, 156), (227, 180), (227, 204), (200, 243), (283, 243),
                          (30, 397), (30, 429)])
        self.assertEqual([btn[i]["type"] for i in (8, 9, 10)], [1, 1, 1])      # the difficulty radio
        self.assertEqual([btn[i]["bitmap"] for i in (11, 12)], ["mps_teambtn"] * 2)
        lists = {w["id"]: w for w in c["widgets"] if w["kind"] == "list"}
        self.assertEqual(sorted(lists), [0x10, 0x11, 0x12])
        self.assertEqual([lists[i]["list_background"] for i in (0x10, 0x11, 0x12)],
                         ["shell_single_gametbbg", "shell_single_camptbbg", "shell_single_misstbbg"])
        box = [w for w in c["widgets"] if w["kind"] == "edit_box"]
        self.assertEqual(len(box), 1)
        self.assertEqual((box[0]["bitmap"], box[0]["font"], box[0]["max_chars"]), ("sp_edit1", "OCRB12", 32))
        self.assertEqual(box[0]["colours"], ["RSC_SP_EDIT_LIST"] * 2)
        self.assertEqual(c["prompts"], [{"id": 0x15, "type": 2, "text_key": "SPM_PROMPT_TEXT"},
                                         {"id": 0x16, "type": 1, "text_key": "SPM_STATUS_TEXT"}])
        self.assertEqual(c["texts"]["campaign_name"], "SPM_CAMPAIGN_NAME")
        self.assertEqual(c["texts"]["elite"], "SPM_ELITE")

    def test_other_screens_carry_no_campaign_only_keys(self):
        for name, s in self.screens.items():
            # the load/save plan window has edit boxes and opens a prompt of its own too
            if name not in ("campaign", "plan_window"):
                self.assertNotIn("prompts", s, name)
                self.assertNotIn("loaded", s, name)
                self.assertFalse(any("max_chars" in w for w in s["widgets"]), name)

    def test_credits(self):
        cr = self.screens["credits"]
        self.assertEqual(len(cr["slides"]["long"]), 12)
        self.assertEqual(cr["slides"]["long"][0]["bitmap"], "credits_01")
        self.assertEqual(cr["music"]["cd_track"], 6)


if __name__ == "__main__":
    unittest.main()
