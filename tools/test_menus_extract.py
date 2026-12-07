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


class BuildCheckTest(unittest.TestCase):
    def test_refuses_other_builds(self):
        with self.assertRaises(SystemExit) as cm:
            mx.check_build(b"not the game")
        self.assertIn("different build", str(cm.exception))
        self.assertIn(mx.BUILD_SHA256, str(cm.exception))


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
            self.assertEqual(self.kinds(name), s["counts"]["static_call_sites"], name)

    def test_training(self):
        k = self.kinds("training")
        self.assertEqual(k.get("text_button"), 3)
        self.assertEqual(k.get("list"), 2)
        surf = self.screens["training"].get("surfaces", [])
        self.assertIn({"bitmap": "shell_single_camp_list", "x": 177, "y": 61}, surf)

    def test_options_pages(self):
        # The page switch FUN_00533170 names each page by its tab and shows its widgets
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
        # Placed through vtable +0xc, sized by FUN_00628950, filled from the string table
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

    def test_credits(self):
        cr = self.screens["credits"]
        self.assertEqual(len(cr["slides"]["long"]), 12)
        self.assertEqual(cr["slides"]["long"][0]["bitmap"], "credits_01")
        self.assertEqual(cr["music"]["cd_track"], 6)


if __name__ == "__main__":
    unittest.main()
