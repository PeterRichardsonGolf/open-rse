#!/usr/bin/env python3
"""Extract the original shell menus from the user's own R6BO.exe into data/menus.toml.

    python3 -I tools/menus_extract.py --exe "<game>/R6BO.exe" [--out data/menus.toml] [--check]

The original has no menu layout files: every screen is built by code. This tool reads that code from
the user's executable (nothing is shipped with the repository) and writes what it builds: the
widgets (kind, id, rectangle on the 640x480 grid, bitmaps, font, colour keys, text and tooltip keys
of the string table, click sound), the screen's background art, its music cue and its flow (which
button leads where). It only accepts the one build it was written against (Black Thorn 2.61 as
shipped by Black Ops 2.0) and refuses any other with a message saying so.

How: tools/menus/x86.py decodes the machine code, tools/menus/emu.py walks each screen's
constructor and its build functions with the values it can know (the static descriptor tables are
first filled by running the program's static initialisers the same way), and this file turns the
calls it saw into widgets. Every widget comes from a constructor call the walk saw; `--check`
compares those with the constructor calls counted in the code of each build function.

Standard library only. capstone is not needed (and `python3 -I` would not see a user-installed one).
The addresses below belong to that one build; re/menus.md (outside git) holds the evidence.
"""

import argparse
import hashlib
import os
import re
import sys

sys.dont_write_bytecode = True

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "menus"))

from emu import Emu, Image, Ptr, Str, VMethod, MASK  # noqa: E402
from x86 import Decoder, DecodeError  # noqa: E402

BUILD_SHA256 = "dc1e7bd74158c2b388d334d996f6b0146cb4efd0cc0769335fa76e6413e1a9a1"
BUILD_NAME = "R6BO.exe, Black Thorn 2.61 engine as shipped by Black Ops 2.0"

# ---- the build's API (VERIFIED in re/menus.md) ----
OP_NEW = 0x6DCD0D
STR_ASSIGN = 0x4337B0      # string::assign(const char*)
STR_ASSIGN2 = 0x433820
STR_COPY = 0x4337E0        # string::string(const string&)
STR_COPY2 = 0x433840       # string::operator=(const string&)
FILE_FIND = 0x4582C0       # R6FILENAME::FindFile(const string&): resolves a name over the search path
FONT_GET = 0x45D230        # font manager lookup by name
STRTAB = 0x419E30          # string table singleton; vtable +8 = lookup(key, out)
COLORS = 0x401000          # colour table singleton (RSC_* keys); vtable +8 = lookup
SURFACE_LOAD = 0x6AEE50    # loads a bitmap file into a surface (drawn by the screen itself)
CONTAINER = 0x61CDD0       # window/container base constructor (parent, id, flags)
APP = 0x86CDA4             # the application object: +4 the display (+0x14 width, +0x18 height)
REPLAY_RUNNING = 0x587C60  # is a replay playing? (the quick menu then says ABORT/RETURN TO REPLAY)

CTORS = {
    0x6205C0: "button",        # (parent, id, x, y, bitmap, frames, type)
    0x6204F0: "text_button",   # (parent, id, x, y, bitmap, frames, font, font2, text, ...colours, type)
    0x6201B0: "button_desc",   # (descriptor*)
    0x61D520: "label_desc",    # (descriptor*)
    0x61E7B0: "bitmap",        # (parent, id, x, y, w, h, bitmap, frames)
    0x61E2C0: "rect",          # (parent, id, x, y, w, h)
    0x626100: "frame",         # (parent, id, x, y, w, h)
    0x621D80: "list",          # (parent, id, x, y, w, h, font, font_selected)
    0x6265D0: "edit_box",      # (parent, id, flag): text entry (its key handler tests backspace)
    0x627AE0: "dropdown",      # (parent, id, visible rows)
}

METHODS = {
    0x621420: "sound",          # click sound (string&)
    0x61F500: "help",           # status-line help text (text, x, y, w, h)
    0x61F7F0: "tooltip",        # pop-up tooltip (parent, text, x, y, w, h): 500 ms delay, 5 s
    0x61FAE0: "focusable",
    0x620760: "text_offset",
    0x61EEA0: "fade_enable",
    0x61EEB0: "fade_ms",
    0x61EE80: "fade_from",
    0x61EF90: "fade_to",
    0x61EEE0: "fade_x",
    0x61EC10: "set_bitmap",
    0x621690: "set_text",       # (string&): a button's text after it is made (the quick menu's)
    0x622690: "list_text_inset",
    0x6226B0: "list_area",
    0x6226D0: "list_scroll_bitmaps",
    0x622780: "list_scrollbar_rect",
    0x6233E0: "list_background",
    0x623530: "list_highlight",
    0x625390: "list_colours",
    0x622D60: "list_text",
    0x623F60: "list_add",
    0x623F00: "list_add_data",
    0x627850: "edit_flag",
    0x628950: "dropdown_size",  # (w, h) of the closed box (FUN_00628950 stores them at +0xf8/+0xfc)
    0x628B00: "dropdown_font",  # (string& font name)
    0x6287D0: "dropdown_add",   # (char* text): one choice, looked up in the string table first
    0x6284A0: "dropdown_colours",       # (3 RSC colours: box, highlight, border; order not traced)
    0x628520: "dropdown_text_colours",  # (2 RSC colours: text, highlighted text; order not traced)
}

# The options window's page switch FUN_00533170 (VERIFIED, re/menus.md "Options pages"): it hides
# every widget it holds (vtable +0x18), shows the ones every page has, then jumps on the page number
# (this+0x40) through the table at 0x533c00 to a block that shows that page's widgets (vtable +0x14,
# each `mov ecx, [esi+field]` or `mov ecx, [ebp]` with ebp = esi+0x180) and puts the page's tab button
# text (field +0xf8 of the button) into the title label.
OPTIONS_PAGES = {"func": 0x533170, "always": (0x533394, 0x533420), "table": 0x533C00, "cases": 8,
                 "end": (0x533BC4, 0x533BC9), "ebp": 0x180}

# ---- the screens (addresses VERIFIED by static RE; see re/menus.md) ----
SCREENS = [
    {
        "name": "main_menu", "shell_mode": 2, "ctor": 0x513930, "size": 0xF0,
        "build": [0x514440, 0x5149B0, 0x514C10],
        "handler": {"switch": 0x51405A, "table": 0x514414, "cases": 8, "event": 7},
        "music": {"cd_track": 2, "loop": True},
    },
    {
        "name": "custom_mission", "shell_mode": 11, "ctor": 0x505980, "size": 0x204,
        "build": [0x506710, 0x506E70, 0x507060, 0x507130],
    },
    {
        "name": "training", "shell_mode": 13, "ctor": 0x502440, "size": 0xF4,
        "build": [0x5041C0], "paint": [0x503BC0],
    },
    {
        "name": "options", "overlay": True, "ctor": 0x524EE0, "size": 0x438,
        "build": [0x5253A0, 0x52B1B0, 0x527A20, 0x527D30, 0x527F90, 0x529B60, 0x52AB70,
                  0x52B060, 0x5276A0],
        # the dropdowns' fill functions, called from FUN_00527f90 after each one is made: walked for
        # their choices (string-table keys), not counted (they make no widgets)
        "inline": [0x531430, 0x531510, 0x5315F0, 0x531710, 0x531960, 0x531A70, 0x531C40, 0x531D70,
                   0x531FE0, 0x532250, 0x5324C0, 0x532660],
    },
    {
        "name": "credits", "shell_mode": 9, "ctor": 0x5122D0, "size": 0x50,
        "build": [0x512500, 0x512520],
        "slides": {"names": 0x82F694, "count": 6, "times": 0x7B7F50,
                   "alt_names": 0x82F6AC, "alt_count": 12, "alt_times": 0x7B7F68},
        "music": {"settings_offset": 0x554, "cd_track": 6, "loop": True},
    },
    {
        # The in-game QUICK MENU: the game screen (FUN_00544460) shows it on Esc (FUN_00547b70).
        # Its paint FUN_0074fce0 tiles `backdrop` over the whole display, then draws the background
        # surface centred; the buttons and title sit at offsets from that background's top-left
        # (`centred`). The text of each button is set after it is made, from a switch (walked).
        "name": "quick_menu", "overlay": True, "ctor": 0x74F280, "size": 0x108,
        "build": [0x7500A0], "args": [0],
        "centred": {"background": 0x48, "backdrop": 0x4C},
        "buttons": {"handler": 0x74FEA0, "switch": 0x74FED3, "table": 0x75007C, "end": 0x75007C,
                    "prompt_text": 0x5007F0,
                    # what the game screen does with each result it is posted (its switch at
                    # 0x546c43, table 0x547254; VERIFIED in re/menus.md)
                    "results": {0: "main_menu", 1: "options", 2: "status", 3: "abort",
                                4: "resume", 5: "quit"}},
        "prompt": "prompt",
    },
    {
        # The mission's RESULTS (end game stats) window, a PDA over the debriefing's picture; the
        # game shows it again for STATUS DISPLAY. Walked as the debriefing makes it (parent, id 0,
        # in the debriefing, not the campaign's end, flags 0x28).
        "name": "results", "overlay": True, "ctor": 0x422530, "size": 0x56C,
        "build": [0x4228D0, 0x423BC0, 0x423DB0, 0x423EA0, 0x423F30, 0x423FB0, 0x425070, 0x4252C0, 0x4255D0],
        "args": [0, 1, 0, 0x28],
        # its texts, by the string object's text pointer in the window
        "texts": {"title": 0xC8, "success": 0xD4, "failure": 0xE0, "aborted": 0xEC, "team_stats": 0xF8,
                  "objectives": 0x104, "obj_unknown": 0x110, "obj_success": 0x11C, "obj_failure": 0x128,
                  "label_1": 0x134, "label_2": 0x140, "label_3": 0x14C, "label_4": 0x158,
                  "status_prompt": 0x20C, "prompt_main_menu": 0x218, "prompt_exit": 0x230,
                  "game_in_progress": 0x23C, "mission_rating": 0x248},
        # the two choice windows it opens: the selection menu (id 0x10) and RETRY (0x11)
        "lists": {"selection": [0x1F4, 0x200, 0x1D0, 0x1DC], "retry": [0x1F4, 0x200]},
        # what its buttons do, by id
        "flow": {0: "open retry", 1: "continue", 5: "view_replay", 6: "save_replay", 7: "open selection"},
    },
    {
        # The selection window: the quick menu's art, up to five choices and CANCEL;
        # walked with all five
        "name": "select", "overlay": True, "ctor": 0x51A030, "size": 0xDC,
        "build": [0x51A560, 0x51A5F0, 0x51A7E0, 0x51A9C0, 0x51AEE0],
        "args": [0x10, 5], "centred": {},
    },
    {
        # The yes/no prompt (FUN_00500310) the quick menu makes as its child (parent, 6, type 2,
        # no "never show" box). Walked with the box on so every widget is seen; `optional` names it.
        # FUN_00501870 centres its background on the display; the rest sit at offsets from it.
        "name": "prompt", "overlay": True, "ctor": 0x500310, "size": 0xD4,
        "build": [0x500880, 0x500920, 0x500CB0, 0x500AD0, 0x500D60, 0x501440, 0x501870],
        "args": [6, 2, 1], "centred": {}, "optional": {2: "never_show_box"},
        "keys": {"handler": 0x5006E0, "end": 0x5007E4},
    },
]

# Shell modes set by the main menu (the game's mode switch FUN_0040db10, VERIFIED)
SHELL_MODES = {1: "intro", 2: "main_menu", 5: "game", 6: "game", 7: "debrief", 8: "replay_viewer",
               9: "credits", 10: "campaign", 11: "custom_mission", 12: "multiplayer",
               13: "training", 16: "planning", 22: "shell_22"}

ARENA = 0x60000000


class Extractor:
    def __init__(self, data):
        self.img = Image(data)
        self.emu = Emu(self.img, self._hooks())
        self.emu.ctors = set(CTORS) | {CONTAINER}
        self.arena = ARENA
        self.events = []
        # the colour table: vtable +8 = lookup(key string) -> colour (callers push the constructor's
        # arguments in between, so the count matters); +0x14 = lookup(out, key).
        # The string table: +8 = lookup(key, out).
        colour = lambda e, ecx, a: Str(self.strobj(a[0]), "colour")
        self.emu.vmethods = {("colors", 8): (1, colour), ("colors", 0x14): (2, None),
                             ("strtab", 8): (2, None)}

    # -- strings live in an arena the emulator can read byte by byte --
    def put_string(self, s):
        a = self.arena
        for k, ch in enumerate(s.encode("latin1") + b"\0"):
            self.emu.store(a + k, ch, 1)
        self.arena += (len(s) + 16) & ~7
        return a

    def cstr(self, v):
        if isinstance(v, Str):
            return v.s
        if not isinstance(v, int):
            return None
        if ARENA <= v < self.arena or 0x7B3000 <= v < 0x890000:
            out = bytearray()
            while len(out) < 512:
                c = self.emu.load(v + len(out), 1)
                if not isinstance(c, int) or c == 0:
                    break
                out.append(c)
            if out and not all(32 <= c < 127 or c == 9 for c in out):
                return None
            return out.decode("latin1")
        return None

    def resolve(self, v):
        """A string argument as text: a char* or a string object; None if neither."""
        if isinstance(v, Str):
            return v.s
        s = self.cstr(v)
        if s:
            return s
        try:
            return self.strobj(v)
        except Exception:
            return None

    def strobj(self, obj):
        """The text a string object holds (its char* is at +4)."""
        if obj is None:
            return None
        return self.cstr(self.emu.load(obj + 4 if isinstance(obj, Ptr) else (obj + 4) & MASK))

    def _hooks(self):
        def h_new(e, i, ecx, a):
            return e.new_heap()

        def h_assign(e, i, ecx, a):
            if ecx is not None:
                p = a[0]
                s = self.cstr(p) if p else ""
                if s is not None and not (isinstance(p, int) and ARENA <= p < self.arena):
                    p = self.put_string(s)
                _store_obj(e, ecx, p)
            return ecx

        def h_copy(e, i, ecx, a):
            if ecx is not None and a[0] is not None:
                src = a[0]
                p = e.load(src + 4 if isinstance(src, Ptr) else (src + 4) & MASK)
                _store_obj(e, ecx, p)
            return ecx

        def h_find(e, i, ecx, a):
            name = self.strobj(a[0])
            if ecx is not None:
                p = self.put_string("FILE:" + (name or "?"))
                for off in range(0, 0x40, 4):
                    e.store(ecx + off if isinstance(ecx, Ptr) else (ecx + off) & MASK, p)
            return 1

        def h_font(e, i, ecx, a):
            return Str(self.strobj(a[0]), "font")

        def h_strtab(e, i, ecx, a):
            return Ptr("strtab")

        def h_colors(e, i, ecx, a):
            return Ptr("colors")

        def h_surface(e, i, ecx, a):
            if self.centred:
                # a screen placed around its centred background: the surface is an object whose
                # size reads as 0, so the centring offsets come out 0 and every position is the
                # offset from the background's top-left
                p = Ptr("surface%d" % len(self.surface_names))
                self.surface_names[p] = self._last_file
                for off in (8, 0xC, 0x4C, 0x50):
                    e.store(p + off, 0)
                return p
            return Str(self._last_file, "surface")

        def h_no(e, i, ecx, a):
            return 0

        hooks = {
            OP_NEW: (1, h_new), STR_ASSIGN: (1, h_assign), STR_ASSIGN2: (1, h_assign),
            STR_COPY: (1, h_copy), STR_COPY2: (1, h_copy), FILE_FIND: (1, h_find),
            FONT_GET: (1, h_font), STRTAB: (0, h_strtab), SURFACE_LOAD: (2, h_surface),
            COLORS: (0, h_colors), REPLAY_RUNNING: (0, h_no),
        }
        self._last_file = None
        self.centred = False
        self.surface_names = {}
        return hooks

    # -- string-table lookups: (*strtab->vtbl[2])(out, key) --
    def on_vcall(self, ev):
        _, pc, target, ecx, args = ev[:5]
        if isinstance(target, VMethod) and isinstance(target.obj, Ptr) and target.obj.base == "strtab" \
                and target.slot == 8 and len(args) >= 2:
            a0, a1 = self.strobj(args[0]), self.strobj(args[1])
            iskey = lambda t: bool(t) and re.match(r"^[A-Z][A-Z0-9_]+$", t) is not None
            if iskey(a0) and not iskey(a1):
                key, out = a0, args[1]
            elif iskey(a1) and not iskey(a0):
                key, out = a1, args[0]
            else:
                return
            _store_obj(self.emu, out, self.put_string("@" + key))

    def run_static_init(self):
        lo, hi = 0x7FC000, 0x80307C
        for a in range(lo + 4, hi, 4):
            f = self.img.u32(a)
            if f and 0x401000 <= f < 0x7B3000:
                self.emu.run(f, max_steps=20000)
        self.emu.events = []

    def run_screen(self, spec):
        e = self.emu
        build = set(spec.get("build", [])) | set(spec.get("inline", []))
        e.inline = lambda t, ecx: t in build and isinstance(ecx, Ptr) and ecx.base == "this"
        # a fresh stack and a fresh `this` for each screen
        for k in [k for k in e.mem if (isinstance(k, int) and 0x7E000000 <= k < 0x7F000100)
                  or (isinstance(k, Ptr) and k.base != "parent")]:
            del e.mem[k]
        e.events = []
        # run with a wrapper that resolves string-table lookups as they happen
        orig = e.events

        class Sink(list):
            def append(s, ev):
                if ev[0] in ("call", "vcall"):
                    # resolve string arguments now: stack memory is reused later
                    ev = ev + (tuple(self.resolve(a) for a in ev[4]),)
                list.append(s, ev)
                if ev[0] == "vcall":
                    self.on_vcall(ev)
                elif ev[0] == "call" and ev[2] == FILE_FIND:
                    self._last_file = self.strobj(ev[4][0])
        e.events = Sink()
        self.centred = "centred" in spec
        self.surface_names = {}
        if self.centred:
            # the display reads as 0 by 0 too (see h_surface)
            e.store(APP, Ptr("app"))
            e.store(Ptr("app") + 4, Ptr("display"))
            for off in (0x14, 0x18, 0x1C, 0x20):
                e.store(Ptr("display") + off, 0)
        try:
            e.run(spec["ctor"], this=Ptr("this"),
                  args=[Ptr("parent")] + list(spec.get("args", [spec.get("id", 0), 0x10])))
            for p in spec.get("paint", []):
                e.run(p, this=Ptr("this"))
        finally:
            e.mem.pop(APP, None)
            self.centred = False
        evs = list(e.events)
        e.events = orig
        return evs


def _store_obj(e, obj, p):
    for off, v in ((0, p), (4, p)):
        e.store(obj + off if isinstance(obj, Ptr) else (obj + off) & MASK, v)


# ---------------------------------------------------------------- interpretation

def _int(v):
    if isinstance(v, int):
        return v - (1 << 32) if v & 0x80000000 else v
    return None


class Screen:
    def __init__(self, ex, spec, events):
        self.ex, self.spec, self.events = ex, spec, events
        self.widgets = []
        self.by_obj = {}
        self.surfaces = []
        self.ctor_calls = 0

    def text(self, v):
        """A string argument: a char* (image or arena) or a string object."""
        s = self.ex.cstr(v)
        if s is None and v is not None:
            s = self.ex.strobj(v)
        return s

    def file(self, v):
        s = self.text(v)
        if s and s.startswith("FILE:"):
            return s[5:]
        return s

    def key(self, v):
        s = self.text(v)
        if s and s.startswith("@"):
            return s[1:]
        return None

    def interpret(self):
        rsc = []      # RSC_* colour keys named since the last widget
        files = []
        for ev in self.events:
            if ev[0] == "call":
                _, pc, t, ecx, args, ret, rs = ev
                if t in (STR_ASSIGN, STR_ASSIGN2):
                    if rs[0] and rs[0].startswith("RSC_"):
                        rsc.append(rs[0])
                    # a dropdown's arrow button: its bitmap name is set after the colours
                    if rs[0] and rs[0].lower().endswith(".bmp") and self.widgets \
                            and self.widgets[-1]["kind"] == "dropdown":
                        self.widgets[-1]["arrow_bitmap"] = _bmp(rs[0])
                    continue
                if t == FILE_FIND:
                    continue
                if t == SURFACE_LOAD:
                    continue
                if t in CTORS:
                    self.ctor_calls += 1
                    w = self.make(CTORS[t], pc, ecx, args, rs, rsc)
                    if w is not None:
                        self.widgets.append(w)
                        self.by_obj[ecx] = w
                    rsc = []
                    continue
                w = self.by_obj.get(ecx)
                if w is not None and t in METHODS:
                    self.method(w, METHODS[t], args, rs)
            elif ev[0] == "vcall":
                _, pc, target, ecx, args, rs = ev
                if isinstance(target, VMethod) and isinstance(target.obj, Str) \
                        and target.obj.kind == "surface" and target.slot == 4 and len(args) >= 2:
                    self.surfaces.append({"bitmap": _bmp(target.obj.s), "x": _int(args[0]),
                                          "y": _int(args[1])})
                elif isinstance(target, VMethod) and target.slot == 0x10 and args:
                    w = self.by_obj.get(target.obj)
                    if w is not None and _int(args[0]) is not None:
                        w["layer"] = _int(args[0])   # vtable +0x10 stores it at widget +0x18 (INFERRED: draw layer)
                elif isinstance(target, VMethod) and target.slot == 0xC and len(args) >= 2:
                    # vtable +0xc moves a widget (x, y): how the options window places its
                    # dropdowns and edit boxes, whose constructors take no position
                    w = self.by_obj.get(target.obj)
                    if w is not None and w["kind"] in ("dropdown", "edit_box") \
                            and _int(args[0]) is not None and _int(args[1]) is not None:
                        w["x"], w["y"] = _int(args[0]), _int(args[1])
        return self

    def make(self, kind, pc, obj, a, rs, rsc):
        w = {"kind": kind, "at": "%#x" % pc}
        if kind in ("button_desc", "label_desc"):
            return self.descriptor(kind, w, a[0])
        if kind == "button":
            w.update(id=_int(a[1]), x=_int(a[2]), y=_int(a[3]), bitmap=_bmp(_file(rs[4])),
                     frames=_int(a[5]), type=_int(a[6]))
        elif kind == "text_button":
            w.update(id=_int(a[1]), x=_int(a[2]), y=_int(a[3]), bitmap=_bmp(_file(rs[4])),
                     frames=_int(a[5]), font=_font(a[6]), text_key=_key(rs[8]),
                     colour_normal=_colour(a[9]), colour_highlighted=_colour(a[10]),
                     colour_pressed=_colour(a[11]), type=_int(a[12]))
        elif kind == "bitmap":
            w.update(id=_int(a[1]), x=_int(a[2]), y=_int(a[3]), w=_int(a[4]), h=_int(a[5]),
                     bitmap=_bmp(_file(rs[6])), frames=_int(a[7]))
        elif kind in ("rect", "frame"):
            w.update(id=_int(a[1]), x=_int(a[2]), y=_int(a[3]), w=_int(a[4]), h=_int(a[5]))
        elif kind == "list":
            w.update(id=_int(a[1]), x=_int(a[2]), y=_int(a[3]), w=_int(a[4]), h=_int(a[5]),
                     font=_font(a[6]), font_selected=_font(a[7]))
        elif kind == "edit_box":
            w.update(id=_int(a[1]), arg=_int(a[2]))
        elif kind == "dropdown":
            w.update(id=_int(a[1]), rows=_int(a[2]))
        return w

    def descriptor(self, kind, w, d):
        """Decode a widget descriptor (layout VERIFIED from FUN_006201b0 / FUN_0061d520)."""
        if not isinstance(d, int):
            return None
        L = lambda k: self.ex.emu.load((d + 4 * k) & MASK)
        flags = L(0)
        w.update(kind="button" if kind == "button_desc" else "label", descriptor="%#x" % d,
                 flags="%#x" % flags, id=_int(L(2)))
        if flags & 4 or (kind == "button_desc" and flags & 0x80):
            # 0x80 places the widget too: the bitmap setter takes the same x, y
            w.update(x=_int(L(3)), y=_int(L(4)))
        if flags & 8:
            w.update(w=_int(L(5)), h=_int(L(6)))
        if flags & 0x10:
            k = self.key(L(7))
            if k:
                w["text_key"] = k
            elif self.text(L(7)):
                w["text"] = self.text(L(7))
        if kind == "button_desc":
            if flags & 0x20:
                w["font"] = self.ex.cstr(L(8))
            if flags & 0x80:
                w["bitmap"] = _bmp(self.ex.cstr(L(10)))
                w["frames"] = _int(L(11))
            if flags & 0x100:
                w["type"] = _int(L(12))
            if flags & 0x400:
                w["colour_normal"] = self.ex.cstr(L(14))
            if flags & 0x800:
                w["colour_pressed"] = self.ex.cstr(L(15))
            if flags & 0x1000:
                w["colour_highlighted"] = self.ex.cstr(L(16))
            if flags & 0x4000:
                # FUN_00620760(dx, dy): where the text sits from the button's left and top
                w["text_offset"] = [_int(L(19)), _int(L(20))]
            if flags & 0x8000:
                k = self.key(L(21))
                if k:
                    w["tooltip_key"] = k
        else:
            if flags & 0x20:
                w["font"] = self.ex.cstr(L(8))
            if flags & 0x100:
                w["style_d4"] = _int(L(12))     # widget +0xd4 (meaning not traced)
            if flags & 0x200:
                w["style_d8"] = _int(L(13))     # widget +0xd8 (meaning not traced)
            if flags & 0x400:
                w["colour"] = self.ex.cstr(L(14))
            if flags & 0x800:
                w["colour2"] = self.ex.cstr(L(15))
            if flags & 0x1000:
                w["colour3"] = self.ex.cstr(L(16))
            if flags & 0x2000:
                w["colour4"] = self.ex.cstr(L(17))
        if flags & 0x40:
            # FUN_0061dd40 / FUN_00620990 store it into the font object's +0x40: the gap between
            # characters (the training screen sets IMPACT24_A's to 10 for its title)
            w["char_gap"] = _int(L(9))
        return w

    def method(self, w, name, a, rs):
        if name == "sound":
            if rs[0]:
                w["sound"] = rs[0]
        elif name in ("help", "tooltip"):
            k = _key(rs[1] if name == "tooltip" else rs[0])
            if name == "help" and not k:
                # some windows pass themselves first: (window, text, x, y, w, h)
                k = next((_key(r) for r in rs if _key(r)), None)
                if k:
                    a = a[1:]
            if k:
                w[name + "_key"] = k
            if name == "help":
                w["help_rect"] = [_int(x) for x in a[1:5]]
        elif name in ("list_background", "list_highlight"):
            w[name] = _bmp(rs[0])
            if name == "list_highlight":
                w["list_highlight_args"] = [_int(x) for x in a[1:4]]
        elif name == "list_scroll_bitmaps":
            w[name] = [_bmp(x) for x in rs[:3]]
        elif name in ("list_scrollbar_rect", "list_area", "list_text_inset"):
            w[name] = [_int(x) for x in a]
        elif name.startswith("fade"):
            w.setdefault("fade", {})[name[5:]] = _int(a[0])
        elif name == "set_bitmap":
            w["bitmap"] = _bmp(_file(rs[0]))
        elif name == "text_offset":
            # FUN_00620760(dx, dy), as the descriptor's flag 0x4000 sets it
            if _int(a[0]) is not None and _int(a[1]) is not None:
                w["text_offset"] = [_int(a[0]), _int(a[1])]
        elif name in ("list_text", "set_text"):
            k = _key(rs[0])
            if k:
                w["text_key"] = k
        elif name == "dropdown_size":
            w["w"], w["h"] = _int(a[0]), _int(a[1])
        elif name == "dropdown_font":
            if rs[0]:
                w["font"] = rs[0]
        elif name == "dropdown_add":
            k = _key(rs[0])
            if k:
                w.setdefault("item_keys", []).append(k)
            elif rs[0]:
                w.setdefault("items", []).append(rs[0])
        elif name == "list_colours":
            # FUN_00625390(3 RSC colours): the list's text (the prompt's message takes
            # RSC_DIAL1_MESSAGE_TEXT for all three; their roles are not traced)
            cs = [_colour(x) for x in a[:3]]
            if all(cs):
                w[name] = cs
        elif name in ("dropdown_colours", "dropdown_text_colours"):
            cs = [_colour(x) for x in a[:3 if name == "dropdown_colours" else 2]]
            if all(cs):
                w[name] = cs


def _file(s):
    if s and s.startswith("FILE:"):
        return s[5:]
    return s


def _key(s):
    if s and s.startswith("@"):
        return s[1:]
    return None


def _bmp(s):
    if not s:
        return s
    return s[:-4] if s.lower().endswith(".bmp") else s


def _colour(v):
    if isinstance(v, Str) and v.kind == "colour":
        return v.s
    return None


def _font(v):
    if isinstance(v, Str):
        return v.s
    return None


# ---------------------------------------------------------------- flow

def main_menu_flow(img, spec):
    """Decode each case of the main menu's button switch: the mode it sets or what it opens."""
    dec = Decoder(img.read)
    h = spec["handler"]
    flow = {}
    for k in range(h["cases"]):
        a = img.u32(h["table"] + 4 * k)
        act = None
        for _ in range(200):
            i = dec.decode(a)
            if i.op == "mov" and i.ops[0][0] == "mem" and i.ops[0][4] == 0xD0 and i.ops[1][0] == "imm":
                m = i.ops[1][1]
                act = ("goto", SHELL_MODES.get(m, "mode_%d" % m))
            if i.op == "call" and i.ops[0][1] == 0x524EE0:
                act = ("open", "options")
            if i.op == "call" and i.ops[0][1] == 0x53A060:
                act = ("open", "replays")
            if i.op == "call" and i.ops[0][1] == 0x40B980:
                act = ("quit", "")
            if i.op == "ret" or act:
                break
            a = i.next
        flow[k] = act
    return flow


def _shown_fields(dec, start, stop_at, ebp_field):
    """The widget fields a block of the page switch shows, and the tab whose text it takes as the
    title: `mov ecx, [esi+f]` (or `mov ecx, [ebp]`) then a call through the vtable, until the jump
    to the common tail (or `stop_at` for the block every page runs)."""
    shown, title = [], None
    a = start
    held = {}        # register -> field loaded into it
    for _ in range(400):
        i = dec.decode(a)
        if i.op == "mov" and i.ops[0][0] == "reg" and i.ops[1][0] == "mem" and i.ops[1][2] is None:
            dst, base, disp = i.ops[0][1], i.ops[1][1], i.ops[1][4]
            if base == 6:                                     # [esi + field]
                held[dst] = disp
            elif base == 5 and disp == 0:                     # [ebp]: ebp = esi + 0x180
                held[dst] = ebp_field
            elif base in held and disp == 0xF8:               # [tab + 0xf8]: the tab's text
                title = held[base]
                held.pop(dst, None)
            elif base in held and disp == 0:                  # the vtable of the widget held
                held[("vt", dst)] = held[base]
            else:
                held.pop(dst, None)
        elif i.op == "calli" and i.ops[0][0] == "mem" and i.ops[0][4] == 0x14 and ("vt", i.ops[0][1]) in held:
            shown.append(held[("vt", i.ops[0][1])])
        if i.op == "jmp" and i.ops[0][0] == "rel" and i.ops[0][1] in stop_at:
            # a block that ends `mov ecx, [esi+f]; jmp tail` shows f in the tail
            if i.ops[0][1] == stop_at[0] and 1 in held:
                shown.append(held[1])
            break
        if i.addr >= stop_at[-1] or i.op == "ret":
            break
        a = i.next
    return shown, title


def options_pages(img, emu, screen):
    """Which page of the options window each widget belongs to.

    The fields of the window object hold its widgets: the walk of the constructor stored each new
    widget at `this+field`, so a field names a widget. The page switch then lists, per page, the
    fields it shows. A widget on no page and never hidden (the row frames) is on every page."""
    dec = Decoder(img.read)
    p = OPTIONS_PAGES
    field_of = {}
    for k, (v, _w) in list(emu.mem.items()):
        if isinstance(k, Ptr) and k.base == "this" and not isinstance(v, int):
            w = screen.by_obj.get(v)
            if w is not None:
                field_of[k.off] = w
    always, _ = _shown_fields(dec, p["always"][0], (p["always"][1],), p["ebp"])
    pages = []
    for case in range(p["cases"]):
        start = img.u32(p["table"] + 4 * case)
        shown, title = _shown_fields(dec, start, p["end"], p["ebp"])
        tab = field_of.get(title)
        name = (tab.get("text_key") or "page_%d" % case) if tab else "page_%d" % case
        pages.append({"number": case, "name": name.replace("OMW_", "").lower(), "title_key": tab.get("text_key") if tab else None,
                      "tab": tab.get("id") if tab else None, "fields": shown})
    for f in always:
        if f in field_of:
            field_of[f]["page"] = "all"
    for pg in pages:
        for f in pg["fields"]:
            w = field_of.get(f)
            if w is not None and w.get("page") is None:
                w["page"] = pg["name"]
    for w in field_of.values():
        # shown by no page block: the row frames, which the switch never hides either, so on every page
        w.setdefault("page", "all")
    return [{"number": pg["number"], "name": pg["name"], "title_key": pg["title_key"], "tab": pg["tab"],
             "widgets": len([f for f in pg["fields"] if f in field_of])} for pg in pages], len(field_of)


# Key codes of the build's input (its key-name table FUN_0040fcf0 pushes each code with its name)
KEY_NAMES = {0x80: "escape", 0x98: "return"}


def this_text_key(ex, field):
    """The string-table key a string object of the walked window holds (its char* at field)."""
    s = ex.cstr(ex.emu.load(Ptr("this") + field))
    return s[1:] if s and s.startswith("@") else None


def button_flow(ex, spec, ids):
    """What each button of a window like the quick menu does, read from its event handler.

    Its switch on the pressed button's id (event 7) either posts a result to the owner
    (`mov [esi+0x40], n` then the post) or opens the yes/no prompt with a text
    (`mov eax, [esi+field]; push eax; call prompt_text`) and a mode (`mov [ecx+0x4c], n`) that
    the prompt's YES turns into the result n. `results` names what the owner does with n."""
    img, b = ex.img, spec["buttons"]
    dec = Decoder(img.read)
    # registers the handler sets before its switch (it keeps `mov ebx, 3` for the cases)
    regs0 = {}
    a = b["handler"]
    while a < b["switch"]:
        i = dec.decode(a)
        if i.op == "mov" and i.ops[0][0] == "reg" and i.ops[1][0] == "imm":
            regs0[i.ops[0][1]] = i.ops[1][1]
        a = i.next
    flow = {}
    for k in ids:
        a = img.u32(b["table"] + 4 * k)
        regs, field, result, mode, prompt = dict(regs0), None, None, None, None
        for _ in range(60):
            i = dec.decode(a)
            if i.op == "mov" and i.ops[0][0] == "reg" and i.ops[1][0] == "imm":
                regs[i.ops[0][1]] = i.ops[1][1]
            elif i.op == "mov" and i.ops[0][0] == "reg" and i.ops[1][0] == "mem" and i.ops[1][1] == 6:
                field = i.ops[1][4]
            elif i.op == "mov" and i.ops[0][0] == "mem" and i.ops[0][4] in (0x40, 0x4C):
                v = i.ops[1][1] if i.ops[1][0] == "imm" else regs.get(i.ops[1][1])
                if i.ops[0][4] == 0x40 and i.ops[0][1] == 6:
                    result = v
                elif i.ops[0][4] == 0x4C:
                    mode = v
            elif i.op == "call" and i.ops[0][1] == b["prompt_text"]:
                prompt = field          # the text pushed is the last field read
            if i.op == "ret" or (i.op == "jmp" and result is not None):
                break
            a = i.next
        name = b["results"]
        if prompt is not None and mode is not None:
            flow[str(k)] = "prompt %s %s" % (this_text_key(ex, prompt), name.get(mode, mode))
        elif result is not None:
            flow[str(k)] = name.get(result, str(result))
        else:
            flow[str(k)] = "none"
    return flow


def key_buttons(img, handler, end):
    """Which button a key acts as in a window's handler (event 3, the key going up): a compare of
    the key code (`cmp [reg+0xc], code` or `sub reg, code` steps), then `je` to a block that
    re-sends the event as button X (push 0; push X; push 7; call [vtable+0x24])."""
    dec = Decoder(img.read)
    keys = {}
    a, code = handler, 0
    # a linear sweep over the handler's code (its switch blocks end in `ret`s along the way)
    for _ in range(end - handler):
        if a >= end:
            break
        i = dec.decode(a)
        if i.op == "cmp" and i.ops[1][0] == "imm" and i.ops[1][1] in KEY_NAMES:
            code = i.ops[1][1]
        elif i.op == "sub" and i.ops[0][0] == "reg" and i.ops[1][0] == "imm" and i.ops[1][1] >= 0x18:
            code = (code + i.ops[1][1]) if code else i.ops[1][1]
        elif i.op == "je" and code in KEY_NAMES and KEY_NAMES[code] not in keys:
            t, pushed = i.ops[0][1], []
            for _ in range(8):
                j = dec.decode(t)
                if j.op == "push" and j.ops[0][0] == "imm":
                    pushed.append(j.ops[0][1])
                if j.op == "calli" and j.ops[0][0] == "mem" and j.ops[0][4] == 0x24:
                    if len(pushed) == 3 and pushed[2] == 7:
                        keys[KEY_NAMES[code]] = pushed[1]
                    break
                t = j.next
        a = i.next
    return keys


# ---------------------------------------------------------------- counting (the --check)

def function_body(img, fn):
    """The instructions of one function: a linear sweep to the ret past its furthest forward branch."""
    dec = Decoder(img.read)
    body = []
    a = fn
    last = fn
    for _ in range(20000):
        try:
            i = dec.decode(a)
        except DecodeError:
            break
        body.append(i)
        if i.op.startswith("j") and i.ops and i.ops[0][0] == "rel" and i.ops[0][1] > last:
            last = i.ops[0][1]
        if i.op == "ret" and i.next > last:
            break
        a = i.next
    return body


def count_ctor_calls(img, fn):
    """Widgets a function creates, counted from its code without running it.

    A constructor call outside a loop counts once. A call inside a counted loop (a backward branch
    after `cmp reg, imm`, the register stepped by `add reg, imm` and set by `mov reg, imm` before
    the loop) counts once per trip. This is a second method, independent of the emulator walk; the
    two must agree (`--check`, and the tests).
    """
    body = function_body(img, fn)
    loops = []
    for k, i in enumerate(body):
        if not (i.op.startswith("j") and i.op != "jmp" and i.ops and i.ops[0][0] == "rel"
                and i.ops[0][1] < i.addr and k > 0):
            continue
        # the compare, with only moves (which leave the flags) between it and the branch
        c = None
        for back in range(1, 4):
            j = body[k - back] if k - back >= 0 else None
            if j is None:
                break
            if j.op == "cmp":
                c = j
                break
            if j.op not in ("mov", "lea", "push", "pop"):
                break
        if c is None or c.ops[0][0] != "reg" or c.ops[1][0] != "imm":
            continue
        reg, end, top = c.ops[0][1], c.ops[1][1], i.ops[0][1]
        step = init = None
        for j in body:
            if top <= j.addr < i.addr and j.op == "add" and j.ops[0] == ("reg", reg, 4) \
                    and j.ops[1][0] == "imm":
                step = j.ops[1][1]
            if top <= j.addr < i.addr and j.op == "inc" and j.ops[0] == ("reg", reg, 4):
                step = 1
        for j in body:
            if j.addr < top and j.op == "mov" and j.ops[0] == ("reg", reg, 4) and j.ops[1][0] == "imm":
                init = j.ops[1][1]
            if j.addr < top and j.op == "xor" and j.ops[0] == ("reg", reg, 4) and j.ops[1] == j.ops[0]:
                init = 0
        if step and init is not None and end > init:
            if i.op in ("jle", "jbe"):
                trips = (end - init) // step + 1
            else:
                trips = -(-(end - init) // step)
            loops.append((top, i.addr, trips))
    n = {}
    for i in body:
        if i.op == "call" and i.ops[0][1] in CTORS:
            trips = 1
            for top, bottom, t in loops:
                if top <= i.addr <= bottom:
                    trips *= t
            kind = CTORS[i.ops[0][1]]
            kind = {"button_desc": "button", "label_desc": "label"}.get(kind, kind)
            n[kind] = n.get(kind, 0) + trips
    return n


# ---------------------------------------------------------------- toml

def toml_value(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, str):
        return '"' + v.replace("\\", "\\\\").replace('"', '\\"') + '"'
    if isinstance(v, list):
        return "[" + ", ".join(toml_value(x) for x in v if x is not None) + "]"
    if isinstance(v, dict):
        return "{ " + ", ".join("%s = %s" % (k, toml_value(x)) for k, x in v.items()
                                 if x is not None) + " }"
    raise TypeError(v)


def write_toml(out, screens, exe_sha):
    lines = ["# Generated by tools/menus_extract.py from the user's own R6BO.exe. Do not commit.",
             "# Coordinates are the original's 640x480 grid.",
             "", "[source]", "exe_sha256 = %s" % toml_value(exe_sha),
             "build = %s" % toml_value(BUILD_NAME), "grid = [640, 480]", ""]
    for s in screens:
        lines.append("[screens.%s]" % s["name"])
        for k in ("shell_mode", "overlay", "centred", "prompt", "keys", "music", "slides", "surfaces",
                  "pages", "texts", "lists", "counts"):
            if s.get(k) is not None:
                lines.append("%s = %s" % (k, toml_value(s[k])))
        if s.get("flow"):
            lines.append("flow = %s" % toml_value(s["flow"]))
        lines.append("")
        for w in s["widgets"]:
            lines.append("[[screens.%s.widgets]]" % s["name"])
            for k, v in w.items():
                if v is None or k == "at":
                    continue
                lines.append("%s = %s" % (k, toml_value(v)))
            lines.append("")
    with open(out, "w") as f:
        f.write("\n".join(lines))


# ---------------------------------------------------------------- main

def extract(data):
    ex = Extractor(data)
    ex.run_static_init()
    out = []
    for spec in SCREENS:
        evs = ex.run_screen(spec)
        sc = Screen(ex, spec, evs).interpret()
        entry = {"name": spec["name"], "widgets": sc.widgets, "ctor_calls_seen": sc.ctor_calls}
        if spec.get("shell_mode") is not None:
            entry["shell_mode"] = spec["shell_mode"]
        if spec.get("overlay"):
            entry["overlay"] = True
        if spec.get("music"):
            entry["music"] = dict(spec["music"])
        if sc.surfaces:
            entry["surfaces"] = sc.surfaces
        if spec["name"] == "options":
            # the emulator's memory still holds this screen's object (the next run clears it)
            entry["pages"], _ = options_pages(ex.img, ex.emu, sc)
        if "handler" in spec:
            fl = main_menu_flow(ex.img, spec)
            entry["flow"] = {str(k): ("%s %s" % v).strip() if v else "none" for k, v in fl.items()}
        if "centred" in spec:
            # positions are offsets from the background's top-left; the window centres that
            # background on the display (the emulator's memory still holds this window)
            entry["centred"] = True
            surf = []
            for role in ("backdrop", "background"):
                f = spec["centred"].get(role)
                p = ex.emu.load(Ptr("this") + f) if f is not None else None
                name = ex.surface_names.get(p) if isinstance(p, Ptr) else None
                if name:
                    surf.append({"bitmap": _bmp(name), "tile": True} if role == "backdrop"
                                else {"bitmap": _bmp(name), "x": 0, "y": 0})
            if surf:
                entry["surfaces"] = surf
        if "buttons" in spec:
            ids = sorted(w["id"] for w in sc.widgets if w["kind"] == "text_button")
            entry["flow"] = button_flow(ex, spec, ids)
            entry["keys"] = key_buttons(ex.img, spec["buttons"]["handler"], spec["buttons"]["end"])
            entry["prompt"] = spec["prompt"]
        if "keys" in spec:
            entry["keys"] = key_buttons(ex.img, spec["keys"]["handler"], spec["keys"]["end"])
        if "texts" in spec:
            entry["texts"] = {k: this_text_key(ex, f) for k, f in spec["texts"].items()}
        if "lists" in spec:
            entry["lists"] = {k: [this_text_key(ex, f) for f in fs] for k, fs in spec["lists"].items()}
        if isinstance(spec.get("flow"), dict):
            entry["flow"] = {str(k): v for k, v in spec["flow"].items()}
        for w in sc.widgets:
            if w.get("id") in spec.get("optional", {}):
                w["optional"] = spec["optional"][w["id"]]
        if "slides" in spec:
            sl = spec["slides"]
            entry["slides"] = {
                "short": [{"bitmap": _bmp(ex.img.cstr(ex.img.u32(sl["names"] + 4 * k))),
                           "ms": ex.img.u32(sl["times"] + 4 * k)} for k in range(sl["count"])],
                "long": [{"bitmap": _bmp(ex.img.cstr(ex.img.u32(sl["alt_names"] + 4 * k))),
                          "ms": ex.img.u32(sl["alt_times"] + 4 * k)} for k in range(sl["alt_count"])],
            }
        static = {}
        for fn in [spec["ctor"]] + spec.get("build", []):
            for k, n in count_ctor_calls(ex.img, fn).items():
                static[k] = static.get(k, 0) + n
        entry["counts"] = {"static_call_sites": static}
        out.append(entry)
    return out


def check_build(data):
    h = hashlib.sha256(data).hexdigest()
    if h != BUILD_SHA256:
        raise SystemExit(
            "This R6BO.exe is a different build (sha256 %s).\n"
            "menus_extract.py reads one build only: %s (sha256 %s).\n"
            "Point --exe at the R6BO.exe that Black Ops 2.0 installs." % (h, BUILD_NAME, BUILD_SHA256))
    return h


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--exe", required=True, help="the game's R6BO.exe")
    ap.add_argument("--out", default="data/menus.toml")
    ap.add_argument("--check", action="store_true",
                    help="print widget counts against the constructor calls in the code")
    args = ap.parse_args(argv)
    with open(args.exe, "rb") as f:
        data = f.read()
    sha = check_build(data)
    screens = extract(data)
    write_toml(args.out, screens, sha)
    print("wrote %s: %s" % (args.out, ", ".join("%s %d widgets" % (s["name"], len(s["widgets"]))
                                               for s in screens)))
    if args.check:
        ok = True
        for s in screens:
            seen = {}
            for w in s["widgets"]:
                seen[w["kind"]] = seen.get(w["kind"], 0) + 1
            static = s["counts"]["static_call_sites"]
            same = seen == static
            ok = ok and same
            print("%-16s %s  extracted %s  counted in the code %s" % (
                s["name"], "OK  " if same else "DIFF", seen, static))
        return 0 if ok else 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
