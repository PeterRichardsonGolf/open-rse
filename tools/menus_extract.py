#!/usr/bin/env python3
"""Extract the original shell menus from the user's own R6BO.exe or RogueSpear.exe into data/menus.toml.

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
WIDGET_BASE = 0x61D220     # the plain widget base constructor (a widget that paints itself)
APP = 0x86CDA4             # the application object: +4 the display (+0x14 width, +0x18 height)
REPLAY_RUNNING = 0x587C60  # is a replay playing? (the quick menu then says ABORT/RETURN TO REPLAY)
COLOUR_STORE = 0x408EC0    # (rgb*, short* dst): a colour from the colour table into a 16-bit pixel word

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

# A list's "centre each line" flag: a byte at +0x2a4, 0 from its constructor (0x62233a)
LIST_CENTRED = 0x2A4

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
    # a button's colour words, set after it is made (the KIT slots' outline buttons, 0x484f40):
    # +0x104 normal, +0x10a disabled (the colour halved), +0x106 pressed, +0x108 highlighted
    0x621590: "button_colour_normal",
    0x6215B0: "button_colour_disabled",
    0x621600: "button_colour_pressed",
    0x621620: "button_colour_highlighted",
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
    0x626B80: "edit_bitmap",    # (bitmap file): the box's background picture
    0x627880: "edit_colours",   # (2 RSC colours)
    0x6278F0: "edit_font",      # (string& font name)
    0x627830: "edit_max",       # (n): the most characters it takes (0..255)
    0x628950: "dropdown_size",  # (w, h) of the closed box (FUN_00628950 stores them at +0xf8/+0xfc)
    0x628B00: "dropdown_font",  # (string& font name)
    0x6287D0: "dropdown_add",   # (char* text): one choice, looked up in the string table first
    0x6284A0: "dropdown_colours",       # (3 RSC colours: box, highlight, border; order not traced)
    0x628520: "dropdown_text_colours",  # (2 RSC colours: text, highlighted text; order not traced)
}

# Composite widgets: classes of the game's own (a container, made with the container base
# constructor) that make widgets of their own inside them. The walk goes into the constructor
# wherever a screen makes one, and into the functions it calls that make widgets
# (composite_builders); their widgets are written as the screen's `children`, placed from the
# composite's corner. Traced in re/menus.md ("Kit page outlines", "Composite widgets").
COMPOSITES = {
    0x482AA0: {"class": "kit_slot",        # (page, id, kind 0..4) the KIT page's five equipment slots
               "args": {2: "index"}},
    0x4B5F40: {"class": "roster_list",     # (parent, id, x, y, row gap): the operatives list, 8 rows
               "place": (2, 3), "args": {4: "row_gap"}},
    0x4BB530: {"class": "team_button",     # (parent, id, x, y): the ROSTER page's team picker (team_button art)
               "place": (2, 3)},
    0x4A4910: {"class": "operative_card",  # (parent, id, x, y): the RESULTS window's operative card
               "place": (2, 3)},
    # widgets that paint themselves and make no widgets: their place, size and layer are
    # written (`painted`); what they draw comes from the game's state when they are shown
    0x4A8740: {"class": "plan_map", "painted": True},        # the PLAN page's map view
    0x4B8B90: {"class": "team_list",       # (parent, id, ?, lines): one team's box, 4 member rows
               # its paint (vtable 0x7b6910 +0x28): the frame rect (+0xc0, its size set by
               # FUN_004b98e0) filled and outlined in frame_colour; the art +0x74 at
               # header_at and +0x78 at art2_at; the title (+0x80, font +0x54) centred on
               # title_centre in title_colour; then its four rows from row_origin down
               "fields": {"row_origin": (0xA0, 2), "title_centre": (0x98, 2), "frame": (0xC0, 4),
                          "header_at": (0x88, 2), "art2_at": (0x90, 2)},
               "colours": {"title_colour": 0xB8, "frame_colour": 0xD0},
               "names": {"header_bitmap": 0x74, "art2_bitmap": 0x78, "title_font": 0x54,
                         "row_font": 0x58},
               # setters whose value the walk cannot carry into the object (a 16-bit store)
               "setters": {0x4B9930: "frame_colour"}},
}

# Widget classes a screen can reach that are made only at run time, with why (the --check table
# lists them apart; nothing of theirs is in the build code the walk reads)
RUN_TIME = {
    0x41D2E0: "the model view FUN_00409c50 makes when a 3D picture is shown (its kind argument "
              "picks this class or one built on it); sized to the display at that time",
    0x4A33D0: "the team stat sheet the RESULTS window makes in FUN_004a0df0 at places.team_table; "
              "its columns and sort art are set from the mission's results",
}

# Parts: widgets of a class of the game's own that are not containers (they paint themselves).
# Their constructor is walked (it returns its object), its arguments and the fields its paint
# reads are read back from the object after the screen is walked, and its setters are recorded.
PARTS = {
    # one row of the operative lists (FUN_004bbd30 (parent, index, x, y, lines)); its paint
    # (vtable 0x7b6a14 +0x28): the art (+0x40, frame 0 normal / 1 under the pointer / 3 disabled),
    # a picture (+0x44) at picture_at, a centred text at label_centre, then up to `lines` text
    # lines, each left at its rect's left, centred in its height, clipped to its width
    0x4BBD30: {"kind": "list_row", "args": {1: "index", 2: "x", 3: "y", 4: "lines"},
               "fields": {"picture_at": (0x64, 2), "label_centre": (0x6C, 2),
                          "line_rects": (0x74, 12)},
               # the nine text colours its paint picks from (normal, under the pointer, disabled
               # for lines 1..3), as the constructor sets them; the setters below change them
               "colours": {"colour_line_1": 0x228, "colour_line_2": 0x22A, "colour_line_3": 0x22C,
                           "colour_line_1_highlighted": 0x22E, "colour_line_2_highlighted": 0x230,
                           "colour_line_3_highlighted": 0x232, "colour_line_1_disabled": 0x234,
                           "colour_line_2_disabled": 0x236, "colour_line_3_disabled": 0x238},
               "setters": {0x4BD030: "bitmap",
                           0x4BCD70: "colour_line_1", 0x4BCD90: "colour_line_2", 0x4BCDB0: "colour_line_3",
                           0x4BCDD0: "colour_line_1_highlighted", 0x4BCDF0: "colour_line_2_highlighted",
                           0x4BCE10: "colour_line_3_highlighted", 0x4BCE30: "colour_line_1_disabled",
                           0x4BCE50: "colour_line_2_disabled", 0x4BCE70: "colour_line_3_disabled"}},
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
        "slides": {"names": 0x82F694, "times": 0x7B7F50, "alt_names": 0x82F6AC, "alt_times": 0x7B7F68},
        "music": {"settings_offset": 0x554, "cd_track": 6, "loop": True},
    },
    # The planning pages (the planning core makes each with (core, page id, ...); the page arrows walk
    # them in id order). Each page builds its frame, its bottom bar and its own controls; the
    # functions under "after" are made when the page is first shown, not by its constructor.
    {"name": "planning_briefing", "overlay": True, "strings": 0x49C2D0, "ctor": 0x49B230, "size": 0x2000,
     "build": [0x49C830, 0x49D180, 0x49DF60], "args": [1, 0, 4],
     "loops": {"bitmap": 6, "label": 4}},
    {"name": "planning_intel", "overlay": True, "strings": 0x497B80, "ctor": 0x496AC0, "size": 0x2000,
     "build": [0x4980E0, 0x498BE0, 0x499660], "args": [2, 0, 0x3C],
     "loops": {"bitmap": 6, "label": 4, "text_button": 3}},
    {"name": "planning_roster", "overlay": True, "strings": 0x488B30, "ctor": 0x487680, "size": 0x2000,
     "build": [0x489390, 0x48AFA0, 0x48BE10], "args": [3, 0x6C],
     "loops": {"label": 31, "text_button": 2}},
    {"name": "planning_team", "overlay": True, "strings": 0x474E60, "ctor": 0x473D10, "size": 0x2000,
     "build": [0x475440, 0x475950], "args": [4, 0x34], "loops": {"bitmap": 2, "label": 1}},
    {"name": "planning_kit", "overlay": True, "strings": 0x47C870, "ctor": 0x479580, "size": 0x2000,
     "build": [0x47CFA0, 0x47D640, 0x47DDB0, 0x47E9F0], "args": [5, 0x34], "loops": {"bitmap": 2, "label": 3},
     # FUN_0047e9f0 makes the five equipment slots (class FUN_00482aa0 (page, id, kind), placed by
     # vtable +0xc from the globals the static init fills, sized by +8, layer by +0x10); each slot
     # makes its art and labels in FUN_004845c0 and its three buttons in FUN_00484f40 (found from
     # its constructor: composite_builders), at places from the tables at 0x7b5ad8.. / 0x7b5af0..
     # by its kind (re/menus.md "Kit page outlines")
     },
    {"name": "planning_plan", "overlay": True, "strings": 0x466600, "ctor": 0x464C40, "size": 0xF64,
     "build": [0x46B470, 0x46C4D0, 0x471040, 0x472C70],
     "after": [0x46CEB0, 0x46D0D0, 0x46D450, 0x46DF90], "args": [6, 0, 0, 0x94],
     "loops": {"label": 13, "text_button": 37},
     # Which of the page's panels each widget belongs to: the open tab's (recon, orders,
     # roster), the map controls', or "all". The stock pictures and labels the page makes at
     # (0,0) are placed by the panels from these position tables when shown; "rule" says how a
     # panel picks the frame or whether it is drawn (VERIFIED, planning notes 8.10).
     "panels": {"default": "orders",
                "sites": {0x46BFA4: {5: ("map_controls", 0x8737E8, None),
                                     6: ("map_controls", 0x873888, "map_level"),
                                     7: ("recon", 0x873608, None), 8: ("recon", 0x873650, None),
                                     9: ("recon", 0x873660, "recon_icons"),
                                     10: ("recon", 0x873658, "recon_legend"),
                                     11: ("orders", 0x8736F8, "team"), 12: ("orders", 0x873700, "team"),
                                     13: ("orders", 0x873708, "team"), 14: ("orders", 0x873710, "team"),
                                     15: ("roster", 0x8737D8, "team"),
                                     28: ("orders", 0x873630, "team"), 29: ("roster", 0x873630, "team"),
                                     **{i: ("roster", None, "roster_kit") for i in range(16, 28)}},
                          0x46C23B: {1: ("map_controls", 0x873828, None),
                                     2: ("orders", 0x8736F8, None), 3: ("orders", 0x873700, None),
                                     4: ("orders", 0x873708, None), 5: ("orders", 0x873710, None),
                                     **{k: ("roster", None, "roster_kit") for k in range(6, 14)}}},
                "ids": {"recon": [*range(19, 35), 82, 83], "orders": [*range(35, 59)],
                        "map_controls": [*range(59, 82)], "roster": [*range(84, 88)]}}},
    # The EXECUTE page (the planning core's page 7, made with (core, 7, 0x30)): its frame and
    # bottom bar, the mission details window, the go-code and waypoint buttons of each team, the
    # objectives list, the four team boxes and the operatives list (composites)
    {"name": "planning_execute", "overlay": True, "ctor": 0x491130, "size": 0x2000,
     "build": [0x4929A0, 0x4933B0, 0x494210], "args": [7, 0x30],
     # loops whose counter the static count does not read: the 7 screen lights and the 3 lines
     # of the mission details (and the walk sees them run)
     "loops": {"bitmap": 2, "label": 4}},
    # Windows the planning pages, the options and the custom mission open on a button: each is
    # walked as its own screen (positions are from the window's top-left)
    {"name": "plan_window", "overlay": True, "window": True, "ctor": 0x51BA80, "size": 0x200,
     "build": [0x51C730, 0x51C910, 0x51CBE0, 0x51CE10], "args": [0, 1], "detail": True},
    {"name": "help_window", "overlay": True, "window": True, "ctor": 0x534E90, "size": 0x200,
     "build": [0x535450, 0x535600, 0x5358D0], "args": [0, 0]},
    {"name": "kit_window", "overlay": True, "window": True, "ctor": 0x5368C0, "size": 0x200,
     "build": [0x537580, 0x537760], "args": [0]},
    {"name": "mission_rewards", "overlay": True, "window": True, "ctor": 0x516990, "size": 0x800,
     "build": [0x5175B0, 0x517700, 0x5177D0], "args": [0, 0]},
    {"name": "remap_keys", "overlay": True, "window": True, "ctor": 0x540F60, "size": 0x2100,
     "build": [0x542890, 0x542AD0, 0x542C50, 0x542EE0], "args": [0, 0],
     # two loops of 10 key dropdowns each, counted down on the stack (the static count reads one
     # call site per loop)
     "loops": {"dropdown": 18}},
    {"name": "connection_message", "overlay": True, "window": True, "ctor": 0x538570, "size": 0x200,
     "args": [0, 0]},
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
        # where its painted parts sit, from the globals the static init sets (VERIFIED: the team's
        # stat sheet FUN_004a0df0(this, 0xc, x, y) from 0x423EA0, the operative card
        # FUN_004a4910(this, 0xd, x, y) from 0x423F30)
        "places": {"team_table": (0x86E5B0, 0x86E5B4), "operative_card": (0x86E5B8, 0x86E5BC)},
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
    {
        # The campaign screen (single player: the CAMPAIGN button of the main menu). The constructor
        # builds its widgets in these functions; FUN_0050faa0 loads its texts into the window
        # (the labels and prompt texts are not read from the string table again by any other
        # function of its class). The prompts it makes are the delete's yes/no (id 0x15) and the
        # name-already-used OK (id 0x16).
        "name": "campaign", "shell_mode": 10, "ctor": 0x50B010, "size": 0x2A0,
        "build": [0x50BA70, 0x50C000, 0x50CE80, 0x50D4C0, 0x50D670, 0x50FAA0],
        "loaded": True, "detail": True,
        "texts": {"single_player": 0x224, "mods": 0x230, "campaign": 0x23C, "missions": 0x248,
                  "campaign_name": 0x254, "prompt_text": 0x260, "status_text": 0x26C,
                  "recruit": 0x278, "veteran": 0x284, "elite": 0x290},
    },
]

# ---- the build's addresses as a flat list, so another build's can be put in their place ----
# Every address above is listed once, under a key that does not depend on the address itself
# (tools/menus/anchors.py finds each key's address in an executable by recipe; `configure` then
# puts them where the extractor reads them). The list order is the order recipes are resolved in.

API_NAMES = ["OP_NEW", "STR_ASSIGN", "STR_ASSIGN2", "STR_COPY", "STR_COPY2", "FILE_FIND", "FONT_GET", "STRTAB",
             "COLORS", "SURFACE_LOAD", "CONTAINER", "WIDGET_BASE", "APP", "REPLAY_RUNNING", "COLOUR_STORE"]
OPTIONS_KEYS = ("func", "table")
# call targets the main menu's button switch is read for (FUN_00524ee0 is the options window's
# constructor, the other two open the replays window and quit)
FLOW_TARGETS = {"options": 0x524EE0, "replays": 0x53A060, "quit": 0x40B980}
# the table of start-up initialisers: from the start of the data section, one code pointer each
STATIC_INIT = {"lo": 0x7FC000, "hi": 0x80307C}
SPEC_ADDRS = {"handler": ("switch", "table"), "buttons": ("handler", "switch", "table", "end", "prompt_text"),
              "keys": ("handler", "end"), "slides": ("names", "times", "alt_names", "alt_times")}


# the recipe keys of RUN_TIME's classes, in its order (named after Black Ops's addresses)
RUN_TIME_KEYS = ["run_time.%#x" % a for a in RUN_TIME]


def slots():
    """[(key, address)] of everything above that is an address of this build."""
    out = []
    g = globals()
    for n in API_NAMES:
        out.append(("api." + n, g[n]))
    for a, role in CTORS.items():
        out.append(("ctor." + role, a))
    for a, role in METHODS.items():
        out.append(("method." + role, a))
    for a, c in COMPOSITES.items():
        out.append(("composite." + c["class"], a))
        for sa, name in c.get("setters", {}).items():
            out.append(("composite.%s.%s" % (c["class"], name), sa))
    for key, a in zip(RUN_TIME_KEYS, RUN_TIME):
        out.append((key, a))
    for a, p in PARTS.items():
        out.append(("part." + p["kind"], a))
        for sa, name in p["setters"].items():
            out.append(("part.%s.%s" % (p["kind"], name), sa))
    for k in OPTIONS_KEYS:
        out.append(("options." + k, OPTIONS_PAGES[k]))
    out.append(("options.always0", OPTIONS_PAGES["always"][0]))
    out.append(("options.always1", OPTIONS_PAGES["always"][1]))
    out.append(("options.end0", OPTIONS_PAGES["end"][0]))
    out.append(("options.end1", OPTIONS_PAGES["end"][1]))
    for role, a in FLOW_TARGETS.items():
        out.append(("flow." + role, a))
    out.append(("static.lo", STATIC_INIT["lo"]))
    out.append(("static.hi", STATIC_INIT["hi"]))
    for sc in SCREENS:
        n = sc["name"]
        out.append((n + ".ctor", sc["ctor"]))
        for role in ("build", "after", "inline", "paint"):
            for i, a in enumerate(sc.get(role, [])):
                out.append(("%s.%s.%d" % (n, role, i), a))
        if "strings" in sc:
            out.append((n + ".strings", sc["strings"]))
        for grp, names in SPEC_ADDRS.items():
            sub = sc.get(grp)
            if sub:
                for nm in names:
                    if nm in sub:
                        out.append(("%s.%s.%s" % (n, grp, nm), sub[nm]))
        if "places" in sc:
            for role, xy in sc["places"].items():
                for k, a in enumerate(xy):
                    out.append(("%s.places.%s.%d" % (n, role, k), a))
        if "panels" in sc:
            for si, (site, byk) in enumerate(sc["panels"]["sites"].items()):
                out.append(("%s.site.%d" % (n, si), site))
                for k, (pname, table, rule) in sorted(byk.items()):
                    if table is not None:
                        out.append(("%s.site.%d.table.%d" % (n, si, k), table))
    return out


def configure(values):
    """Put the addresses of another build (key -> address, as slots() lists them) where the
    extractor reads them."""
    global OP_NEW, STR_ASSIGN, STR_ASSIGN2, STR_COPY, STR_COPY2, FILE_FIND, FONT_GET, STRTAB, COLORS
    global SURFACE_LOAD, CONTAINER, WIDGET_BASE, APP, REPLAY_RUNNING, COLOUR_STORE, CTORS, METHODS, OPTIONS_PAGES, SCREENS
    global FLOW_TARGETS, STATIC_INIT, COMPOSITES, PARTS, RUN_TIME
    g = globals()
    RUN_TIME = {values[key]: why for key, why in zip(RUN_TIME_KEYS, RUN_TIME.values())}
    COMPOSITES = {values["composite." + c["class"]]:
                  dict(c, setters={values["composite.%s.%s" % (c["class"], nm)]: nm
                                   for nm in c.get("setters", {}).values()})
                  for c in COMPOSITES.values()}
    PARTS = {values["part." + p["kind"]]: dict(p, setters={values["part.%s.%s" % (p["kind"], nm)]: nm
                                                           for nm in p["setters"].values()})
             for p in PARTS.values()}
    for n in API_NAMES:
        g[n] = values["api." + n]
    CTORS = {values["ctor." + r]: r for r in CTORS.values()}
    METHODS = {values["method." + r]: r for r in METHODS.values()}
    op = dict(OPTIONS_PAGES)
    for k in OPTIONS_KEYS:
        op[k] = values["options." + k]
    op["always"] = (values["options.always0"], values["options.always1"])
    op["end"] = (values["options.end0"], values["options.end1"])
    OPTIONS_PAGES = op
    FLOW_TARGETS = {r: values["flow." + r] for r in FLOW_TARGETS}
    STATIC_INIT = {"lo": values["static.lo"], "hi": values["static.hi"]}
    new = []
    for sc in SCREENS:
        n = sc["name"]
        sc = dict(sc)
        sc["ctor"] = values[n + ".ctor"]
        for role in ("build", "after", "inline", "paint"):
            if role in sc:
                sc[role] = [values["%s.%s.%d" % (n, role, i)] for i in range(len(sc[role]))]
        if "strings" in sc:
            sc["strings"] = values[n + ".strings"]
        for grp, names in SPEC_ADDRS.items():
            if sc.get(grp):
                sc[grp] = dict(sc[grp], **{nm: values["%s.%s.%s" % (n, grp, nm)] for nm in names if nm in sc[grp]})
        if "places" in sc:
            sc["places"] = {role: tuple(values["%s.places.%s.%d" % (n, role, k)] for k in range(len(xy)))
                            for role, xy in sc["places"].items()}
        if "panels" in sc:
            sites = {}
            for si, (site, byk) in enumerate(sc["panels"]["sites"].items()):
                nb = {}
                for k, (pname, table, rule) in byk.items():
                    t = values["%s.site.%d.table.%d" % (n, si, k)] if table is not None else None
                    nb[k] = (pname, t, rule)
                sites[values["%s.site.%d" % (n, si)]] = nb
            sc["panels"] = dict(sc["panels"], sites=sites)
        new.append(sc)
    SCREENS = new


# Shell modes set by the main menu (the game's mode switch FUN_0040db10, VERIFIED)
SHELL_MODES = {1: "intro", 2: "main_menu", 5: "game", 6: "game", 7: "debrief", 8: "replay_viewer",
               9: "credits", 10: "campaign", 11: "custom_mission", 12: "multiplayer",
               13: "training", 16: "planning", 22: "shell_22"}

# ---- a description per game: everything above is Black Ops's ----
_PER_GAME = ("OP_NEW", "STR_ASSIGN", "STR_ASSIGN2", "STR_COPY", "STR_COPY2", "FILE_FIND", "FONT_GET", "STRTAB",
             "COLORS", "SURFACE_LOAD", "CONTAINER", "WIDGET_BASE", "APP", "REPLAY_RUNNING", "COLOUR_STORE",
             "CTORS", "METHODS", "COMPOSITES", "PARTS", "RUN_TIME", "OPTIONS_PAGES", "FLOW_TARGETS",
             "STATIC_INIT", "SCREENS", "SHELL_MODES", "LIST_CENTRED")
_BLACK_OPS = {n: globals()[n] for n in _PER_GAME}
GAMES = ("black_ops", "rogue_spear")


def use_game(game):
    """Put a game's description in place. The addresses are still Black Ops's build's until
    `configure` puts a program's own there."""
    g = globals()
    g.update(_BLACK_OPS)
    if game == "rogue_spear":
        import rogue_spear
        g["SCREENS"] = rogue_spear.describe(SCREENS)
        g["OPTIONS_PAGES"] = dict(OPTIONS_PAGES, **rogue_spear.OPTIONS)
        g["SHELL_MODES"] = rogue_spear.SHELL_MODES
        g["LIST_CENTRED"] = None   # its list class has no "centre each line" byte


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
        # +0xc = lookup(key) -> the 16-bit pixel word (the team boxes' title and frame colour,
        # FUN_004b8b90): only where composites are walked, so the other screens' walks stay as they were
        self.colour_c = (1, colour)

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
        if ARENA <= v < self.arena or self.img.mapped(v) and not self.img.is_code(v):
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
                for off in range(0, 0xC, 4):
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

        def h_colour_store(e, i, ecx, a):
            # the colour (a key the colour table was asked for) lands in the pixel word: kept as
            # the key, two bytes wide, for the fields a part's paint reads
            v = a[0] if isinstance(a[0], Str) else e.load(a[0])
            if isinstance(v, Str) and v.kind == "colour" and a[1] is not None:
                e.store(a[1], v, 2)
            return None

        hooks = {
            OP_NEW: (1, h_new), STR_ASSIGN: (1, h_assign), STR_ASSIGN2: (1, h_assign),
            STR_COPY: (1, h_copy), STR_COPY2: (1, h_copy), FILE_FIND: (1, h_find),
            FONT_GET: (1, h_font), STRTAB: (0, h_strtab), SURFACE_LOAD: (2, h_surface),
            COLORS: (0, h_colors), REPLAY_RUNNING: (0, h_no), COLOUR_STORE: (2, h_colour_store),
        }
        self._last_file = None
        self.centred = False
        self.surface_names = {}
        self.desc_snaps = {}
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

    def snap_descriptor(self, d):
        """A descriptor's dwords and, for each, the text it points to, as they are now."""
        raw = [self.emu.load((d + 4 * k) & MASK) for k in range(24)]
        txt = []
        for v in raw:
            c = self.cstr(v)
            o = None
            if c is None and v is not None:
                try:
                    o = self.strobj(v)
                except Exception:
                    o = None
            txt.append((c, o))
        return raw, txt

    def run_static_init(self):
        lo, hi = STATIC_INIT["lo"], STATIC_INIT["hi"]
        for a in range(lo + 4, hi, 4):
            f = self.img.u32(a)
            if f and self.img.is_code(f):
                self.emu.run(f, max_steps=20000)
        self.emu.events = []

    def run_screen(self, spec):
        e = self.emu
        build = set(spec.get("build", [])) | set(spec.get("inline", []))
        # the composites this screen makes (the walk of a screen with none stays as it was)
        roots = [spec["ctor"]] + spec.get("build", []) + spec.get("after", [])
        comps = set(widget_classes(self.img, roots, spec["ctor"])) & set(COMPOSITES)
        cbuild = {a for c in comps for a in composite_builders(self.img, c)}
        build |= composite_leads(self.img, roots, comps)
        parts = set(PARTS) if comps else set()
        # a composite widget's constructor is walked into wherever the page makes one, and so are
        # the functions its constructor calls to make its children (on that object), and the
        # constructors of the parts
        known = list(CTORS) + list(METHODS) + [CONTAINER]
        lo, hi = (min(known) & ~0xFFFF), (max(known) | 0xFFFF) + 1
        comp_objs = set()

        def inline(t, ecx):
            if t in build and isinstance(ecx, Ptr) and ecx.base == "this":
                return True
            if not (isinstance(ecx, Ptr) and ecx.base.startswith("heap")):
                return False
            if t in comps:
                comp_objs.add(ecx)
                return True
            # the screen's calls on a composite after making it (its methods set the art, the
            # fonts, the colours and places of its rows: walked so the object holds them)
            return t in cbuild or t in parts or (ecx in comp_objs and not lo <= t < hi)
        e.inline = inline
        painted = {c for c in comps if COMPOSITES[c].get("painted")}
        comps -= painted
        e.ctors = set(CTORS) | {CONTAINER} | painted
        e.returns_this = comps | parts
        e.max_depth = 6 if comps else 3
        e.real_vtables = bool(comps)
        if comps:
            e.vmethods[("colors", 0xC)] = self.colour_c
        else:
            e.vmethods.pop(("colors", 0xC), None)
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
                if ev[0] == "call" and CTORS.get(ev[2]) in ("button_desc", "label_desc") \
                        and isinstance(ev[4][0], int):
                    # a descriptor built on the stack (the KIT slots build one per pass of a
                    # loop): read it now, before the next pass writes over it
                    self.desc_snaps[len(s)] = self.snap_descriptor(ev[4][0])
                list.append(s, ev)
                if ev[0] == "vcall":
                    self.on_vcall(ev)
                elif ev[0] == "call" and ev[2] == FILE_FIND:
                    self._last_file = self.strobj(ev[4][0])
        e.events = Sink()
        self.desc_snaps = {}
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
            for p in spec.get("paint", []) + spec.get("after", []):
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
        self.loaded = []              # bitmaps the window loads as surfaces, drawn by its own paint
        self.prompts = []             # yes/no and OK prompts the window makes as its children
        self.ctor_calls = 0
        self.composites = []          # widgets the page makes from a class of its own (spec "composites")
        self.children = []            # the widgets those make, placed from their composite's corner
        self.stopped = []             # walks that ended early inside a composite (decode, steps)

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
        comps = COMPOSITES
        cbuild = {a for c in comps for a in composite_builders(self.ex.img, c)}
        part_by_obj = {}
        setters = {sa: (pa, nm) for pa, p in PARTS.items() for sa, nm in p["setters"].items()}
        inside = []   # (function, composite) for each composite function being walked
        comp_by_obj = {}
        kids = set()  # id() of child widgets
        for n_ev, ev in enumerate(self.events):
            self._snap = self.ex.desc_snaps.get(n_ev)
            if ev[0] == "enter" and ev[2] in PARTS:
                _, pc, t, ecx, args = ev[:5]
                p = PARTS[t]
                comp = inside[-1][1] if inside else None
                w = {"kind": p["kind"]}
                for k, nm in p["args"].items():
                    if k < len(args) and _int(args[k]) is not None:
                        w[nm] = _int(args[k])
                if comp is not None:
                    w["slot"] = comp["id"]
                    w["slot_class"] = comp["class"]
                    comp["children"] += 1
                w["_obj"] = ecx
                w["_comp"] = comp
                part_by_obj[ecx] = w
                self.children.append(w)
                kids.add(id(w))
                inside.append((t, comp))
                continue
            if ev[0] == "call" and ev[2] in setters and ev[3] in part_by_obj:
                _, pc, t, ecx, args, ret, rs = ev
                w = part_by_obj[ecx]
                nm = setters[t][1]
                v = _colour(args[0]) if nm.startswith("colour") else _bmp(_file(rs[0]))
                if v:
                    w[nm] = v
                continue
            if ev[0] == "call" and ev[2] == FILE_FIND and inside and inside[-1][0] in PARTS:
                # the art the part's constructor loads before any setter changes it
                w = part_by_obj.get(ev[3]) or next((x for x in reversed(self.children)
                                                    if x.get("_obj") is not None), None)
                if w is not None and ev[6][0] and "bitmap" not in w:
                    w["bitmap"] = _bmp(_file(ev[6][0]))
                continue
            if ev[0] == "enter" and ev[3] in comp_by_obj:
                c = comp_by_obj[ev[3]]
                nm = next((v.get("setters", {}).get(ev[2]) for v in comps.values()
                           if v["class"] == c["class"]), None)
                if nm and ev[4] and _colour(ev[4][0]):
                    c[nm] = _colour(ev[4][0])
            if ev[0] == "enter" and (ev[2] in comps or ev[2] in cbuild):
                _, pc, t, ecx, args = ev[:5]
                if t in comps:
                    c = {"class": comps[t]["class"], "id": _int(args[1]) if len(args) > 1 else None,
                         "children": 0, "_obj": ecx, "_args": args}
                    place = comps[t].get("place")
                    if place and all(_int(args[k]) is not None for k in place if k < len(args)):
                        c["x"], c["y"] = _int(args[place[0]]), _int(args[place[1]])
                    for k, nm in comps[t].get("args", {}).items():
                        if k < len(args) and _int(args[k]) is not None:
                            c[nm] = _int(args[k])
                    if place and (c.get("x"), c.get("y")) == (0, 0):
                        # made at the corner and placed when its panel shows (the PLAN and
                        # EXECUTE pages' operatives list): the walk does not see that move
                        c["placed_later"] = True
                    self.composites.append(c)
                    comp_by_obj[ecx] = c
                inside.append((t, comp_by_obj.get(ecx)))
                continue
            if ev[0] == "leave" and inside and inside[-1][0] == ev[2]:
                inside.pop()
                continue
            if ev[0] == "stop" and inside:
                self.stopped.append((inside[-1][1] or {}).get("class"))
                continue
            comp = inside[-1][1] if inside else None
            if ev[0] == "call" and ev[2] in comps and comps[ev[2]].get("painted"):
                _, pc, t, ecx, args, ret, rs = ev
                c = {"class": comps[t]["class"], "id": _int(args[1]) if len(args) > 1 else None,
                     "painted": True, "children": 0, "_obj": ecx, "_args": args}
                self.composites.append(c)
                comp_by_obj[ecx] = c
                continue
            if ev[0] == "call" and comp is not None and ev[2] in CTORS:
                _, pc, t, ecx, args, ret, rs = ev
                w = self.make(CTORS[t], pc, ecx, args, rs, rsc)
                rsc = []
                if w is not None:
                    kind = w["kind"]
                    n = sum(1 for k in self.children if k["_comp"] is comp and k["kind"] == kind)
                    w.update(_comp=comp, slot=comp["id"], slot_index=n)
                    comp["children"] += 1
                    self.children.append(w)
                    kids.add(id(w))
                    self.by_obj[ecx] = w
                continue
            vs = self.vslot(ev) if ev[0] == "vcall" and len(ev[4]) >= 1 else None
            if vs is not None and vs[1] in (8, 0xC, 0x10):
                # a composite or one of its children placed (+0xc x, y), sized (+8 w, h) or put
                # in a draw layer (+0x10)
                obj, slot = vs
                w = comp_by_obj.get(obj) or self.by_obj.get(obj)
                if w is not None and (w in self.composites or id(w) in kids):
                    a = [_int(x) for x in ev[4]]
                    if slot == 0x10 and a[0] is not None:
                        w["layer"] = a[0]
                    elif slot in (8, 0xC) and len(a) >= 2 and None not in a[:2]:
                        k = ("x", "y") if slot == 0xC else ("w", "h")
                        w[k[0]], w[k[1]] = a[0], a[1]
                    continue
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
                    if rs[0] and _file(rs[0]):
                        self.loaded.append(_bmp(_file(rs[0])))
                    continue
                if self.spec.get("detail") and t == prompt_ctor():
                    # (parent, id, type, never-show box): the prompt's text follows in a call of
                    # the prompt's text setter on the same object
                    self.prompts.append({"id": _int(args[1]), "type": _int(args[2])})
                    continue
                if self.spec.get("detail") and t == prompt_text_setter() and self.prompts:
                    # the walk does not know which object the setter is called on; the builder sets
                    # each prompt's text right after making it, so it is the last one made
                    k = _key(rs[0])
                    if k:
                        self.prompts[-1]["text_key"] = k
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
                    if METHODS[t].startswith("edit_") and METHODS[t] != "edit_flag" and not self.spec.get("detail"):
                        continue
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
                elif self.spec.get("detail") and isinstance(target, VMethod) and target.slot == 8 and len(args) >= 2:
                    # vtable +8 sets the size of a widget (w, h at +8 and +0xc): an edit box is made
                    # with no size
                    w = self.by_obj.get(target.obj)
                    if w is not None and w.get("kind") == "edit_box" and _int(args[0]) is not None \
                            and _int(args[1]) is not None:
                        w["w"], w["h"] = _int(args[0]), _int(args[1])
                elif isinstance(target, VMethod) and target.slot == 0xC and len(args) >= 2:
                    # vtable +0xc moves a widget (x, y): how the options window places its
                    # dropdowns and edit boxes, whose constructors take no position
                    w = self.by_obj.get(target.obj)
                    if w is not None and w["kind"] in ("dropdown", "edit_box") \
                            and _int(args[0]) is not None and _int(args[1]) is not None:
                        w["x"], w["y"] = _int(args[0]), _int(args[1])
        # fields the paint of a part or a composite reads, as the walk left them in the object
        ld = lambda o, off: _int(self.ex.emu.load(o + off if isinstance(o, Ptr) else (o + off) & MASK))
        for w in self.children:
            o = w.pop("_obj", None)
            p = next((p for p in PARTS.values() if p["kind"] == w["kind"]), None)
            if o is None or p is None:
                continue
            for nm, (off, n) in p["fields"].items():
                v = [ld(o, off + 4 * k) for k in range(n)]
                if None not in v:
                    w[nm] = v
            for nm, off in p.get("colours", {}).items():
                if nm not in w:      # a setter's colour stands over the constructor's
                    c = _colour(self.ex.emu.load(o + off, 2))
                    if c:
                        w[nm] = c
        for c in self.composites:
            o = c.pop("_obj")
            c.pop("_args", None)
            spec = next(v for v in COMPOSITES.values() if v["class"] == c["class"])
            for nm, (off, n) in spec.get("fields", {}).items():
                v = [ld(o, off + 4 * k) for k in range(n)]
                if None not in v:
                    c[nm] = v
            for nm, off in spec.get("colours", {}).items():
                col = _colour(self.ex.emu.load(o + off, 2))
                if col and nm not in c:
                    c[nm] = col
            for nm, off in spec.get("names", {}).items():
                v = self.ex.emu.load(o + off)
                if isinstance(v, Str) and v.s:
                    c[nm] = _bmp(_file(v.s)) if v.kind == "surface" else v.s
        # children sit at offsets from their composite's corner: keep the offset, place them
        for w in self.children:
            c = w.pop("_comp")
            if c is None:
                continue
            if c["class"] == "roster_list" and w.get("index"):
                # the list stacks its rows: each one the height of its art plus the list's
                # row_gap below the one before (FUN_004b5f40); the art's height is in its file
                w.pop("y", None)
            if w.get("descriptor", "").startswith("0x7e"):
                # built on the stack: its address means nothing outside the walk
                del w["descriptor"]
            if w.get("x") is not None and w.get("y") is not None:
                w["rel"] = [w["x"], w["y"]]
                if c.get("x") is not None and c.get("y") is not None:
                    w["x"], w["y"] = c["x"] + w["x"], c["y"] + w["y"]
            elif w.get("x") is not None and c.get("x") is not None:
                w["x"] = c["x"] + w["x"]
            if w.get("w") == -1 and w.get("h") == -1:
                # (-1, -1): the bitmap's own size
                del w["w"], w["h"]
        # A list whose lines are centred in its area: a flag byte its builder sets on the list
        # object after making it (the prompt's message list does, 0x5015d4); the list's draw
        # centres each line when it is set (VERIFIED at 0x623b75)
        for obj, w in self.by_obj.items():
            if w["kind"] == "list" and LIST_CENTRED is not None:
                at = obj + LIST_CENTRED if isinstance(obj, Ptr) else (obj + LIST_CENTRED) & MASK
                v = self.ex.emu.load(at, 1)
                if isinstance(v, int) and v & 0xFF:
                    w["list_centred"] = True
        return self

    def vslot(self, ev):
        """(object, vtable slot) of a virtual call: from the method the walk saw, or, when the
        object's vtable is a real one (its constructor stored it), from the `call [reg+slot]`."""
        _, pc, target, ecx = ev[:4]
        if isinstance(target, VMethod):
            return target.obj, target.slot
        try:
            i = Decoder(self.ex.img.read).decode(pc)
        except DecodeError:
            return None
        if i.ops and i.ops[0][0] == "mem" and i.ops[0][2] is None:
            return ecx, i.ops[0][4]
        return None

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
        snap = getattr(self, "_snap", None)
        if snap is not None:
            # read when it was made (see Extractor.snap_descriptor)
            raw, txt = snap
            L = lambda k: raw[k]
            CS = lambda k: txt[k][0]
            TX = lambda k: txt[k][0] if txt[k][0] is not None else txt[k][1]
        else:
            L = lambda k: self.ex.emu.load((d + 4 * k) & MASK)
            CS = lambda k: self.ex.cstr(L(k))
            TX = lambda k: self.text(L(k))
        K = lambda k: TX(k)[1:] if TX(k) and TX(k).startswith("@") else None
        flags = L(0)
        w.update(kind="button" if kind == "button_desc" else "label", descriptor="%#x" % d,
                 flags="%#x" % flags, id=_int(L(2)))
        if flags & 4 or (kind == "button_desc" and flags & 0x80):
            # 0x80 places the widget too: the bitmap setter takes the same x, y
            w.update(x=_int(L(3)), y=_int(L(4)))
        if flags & 8:
            w.update(w=_int(L(5)), h=_int(L(6)))
        if flags & 0x10:
            k = K(7)
            if k:
                w["text_key"] = k
            elif TX(7):
                w["text"] = TX(7)
        if kind == "button_desc":
            if flags & 0x20:
                w["font"] = CS(8)
            if flags & 0x80:
                w["bitmap"] = _bmp(CS(10))
                w["frames"] = _int(L(11))
            if flags & 0x100:
                w["type"] = _int(L(12))
            if flags & 0x400:
                w["colour_normal"] = CS(14)
            if flags & 0x800:
                w["colour_pressed"] = CS(15)
            if flags & 0x1000:
                w["colour_highlighted"] = CS(16)
            if flags & 0x4000:
                # FUN_00620760(dx, dy): where the text sits from the button's left and top
                w["text_offset"] = [_int(L(19)), _int(L(20))]
            if flags & 0x8000:
                k = K(21)
                if k:
                    w["tooltip_key"] = k
        else:
            if flags & 0x20:
                w["font"] = CS(8)
            if flags & 0x80:
                # A label's own art behind its text (the results' page name and outcome boxes,
                # VERIFIED 0x80b088 pmw_titleTBB.bmp x2, 0x80b250 pmw_resultsTBB.bmp x3); the
                # window picks its frame (FUN_0061def0 from the results' show, 0x4229d0)
                w["bitmap"] = _bmp(CS(10))
                w["frames"] = _int(L(11))
            if flags & 0x100:
                w["style_d4"] = _int(L(12))     # widget +0xd4 (meaning not traced)
            if flags & 0x200:
                w["style_d8"] = _int(L(13))     # widget +0xd8 (meaning not traced)
            if flags & 0x400:
                w["colour"] = CS(14)
            if flags & 0x800:
                w["colour2"] = CS(15)
            if flags & 0x1000:
                w["colour3"] = CS(16)
            if flags & 0x2000:
                w["colour4"] = CS(17)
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
        elif name.startswith("button_colour_"):
            c = _colour(a[0])
            if c:
                w["colour_" + name[len("button_colour_"):]] = c
        elif name in ("list_text", "set_text"):
            k = _key(rs[0])
            if k:
                w["text_key"] = k
        elif name == "edit_bitmap":
            w["bitmap"] = _bmp(_file(rs[0]))
        elif name == "edit_colours":
            cs = [_colour(x) for x in a[:2]]
            if all(cs):
                w["colours"] = cs
        elif name == "edit_font":
            if rs[0]:
                w["font"] = rs[0]
        elif name == "edit_max":
            w["max_chars"] = _int(a[0])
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


def prompt_ctor():
    """The yes/no prompt window's constructor (the "prompt" screen's)."""
    return next(sc["ctor"] for sc in SCREENS if sc["name"] == "prompt")


def prompt_text_setter():
    """The prompt's text setter, read where the quick menu opens the prompt."""
    return next(sc["buttons"]["prompt_text"] for sc in SCREENS if sc["name"] == "quick_menu")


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
            if i.op == "call" and i.ops[0][1] == FLOW_TARGETS["options"]:
                act = ("open", "options")
            if i.op == "call" and i.ops[0][1] == FLOW_TARGETS["replays"]:
                act = ("open", "replays")
            if i.op == "call" and i.ops[0][1] == FLOW_TARGETS["quit"]:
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


def unshown_page(w):
    """The page of a widget no page block shows. A label is hidden by the switch and only shown by name, so it is on
    none; the row frames the switch never hides either, so they are on every page."""
    return "none" if w.get("kind") == "label" else "all"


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
        w.setdefault("page", unshown_page(w))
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


def direct_callees(img, fn):
    return [i.ops[0][1] for i in function_body(img, fn) if i.op == "call" and i.ops[0][0] == "rel"]


def own_callees(img, fn):
    """The functions `fn` calls. A thunk (its first branch is a jump, straight after a `pop`) ends at
    that jump: the sweep would go on into the functions that only happen to follow it."""
    body, tail = function_body(img, fn), []
    for k, i in enumerate(body):
        if i.op == "ret" or i.op.startswith("j"):
            if i.op == "jmp" and k and body[k - 1].op == "pop" and i.ops[0][0] == "rel":
                body, tail = body[:k], [i.ops[0][1]]
            break
    return [i.ops[0][1] for i in body if i.op == "call" and i.ops[0][0] == "rel"] + tail


_BUILDERS = {}


def composite_builders(img, ctor, depth=2):
    """The functions a composite widget's constructor calls (and those they call, `depth` deep)
    that make widgets: walked on the composite object like a screen's build functions. Found
    from the code, so a composite needs only its constructor named."""
    key = (id(img), ctor)
    if key in _BUILDERS:
        return _BUILDERS[key]
    known = set(CTORS) | set(METHODS) | {CONTAINER, OP_NEW, STR_ASSIGN, STR_ASSIGN2, STR_COPY,
                                          STR_COPY2, FILE_FIND, FONT_GET, STRTAB, COLORS, SURFACE_LOAD}
    out = []
    frontier = [(ctor, 0)]
    seen = {ctor}
    while frontier:
        f, d = frontier.pop(0)
        for c in direct_callees(img, f):
            if c in seen or c in known or not img.is_code(c):
                continue
            seen.add(c)
            if count_ctor_calls(img, c):
                out.append(c)
            if d + 1 < depth:
                frontier.append((c, d + 1))
    _BUILDERS[key] = out
    return out


def widget_classes(img, roots, own, depth=3):
    """Constructors of widget classes (a function that calls the container base constructor in its
    first instructions) reached from a screen's functions, `depth` calls deep. These are the
    composite widgets and the windows the screen can make; `own` (its constructor) is left out."""
    dec = Decoder(img.read)

    def is_class(f):
        a = f
        for _ in range(60):
            try:
                i = dec.decode(a)
            except DecodeError:
                return False
            if i.op == "call" and i.ops[0][0] == "rel" and i.ops[0][1] in (CONTAINER, WIDGET_BASE):
                return True
            if i.op == "ret":
                return False
            a = i.next
        return False

    # the widget library (the span of the constructors and methods above): its own parts (a
    # list's scroll bars) belong to the widgets the file already describes
    known = list(CTORS) + list(METHODS) + [CONTAINER]
    lo, hi = (min(known) & ~0xFFFF), (max(known) | 0xFFFF) + 1
    seen, found = set(), []
    stack = [(r, 0) for r in roots]
    while stack:
        f, d = stack.pop()
        if f in seen or lo <= f < hi:
            continue
        seen.add(f)
        if f != own and is_class(f):
            found.append(f)
            continue
        if d < depth:
            stack += [(c, d + 1) for c in own_callees(img, f) if img.is_code(c)]
    return sorted(found)


def composite_leads(img, roots, targets, depth=3):
    """Functions on a call path from a screen's functions to the constructor of a composite (in
    `targets`), the roots left out: walked on the screen object so the composite is made."""
    known = list(CTORS) + list(METHODS) + [CONTAINER]
    lo, hi = (min(known) & ~0xFFFF), (max(known) | 0xFFFF) + 1
    leads = set()

    def go(f, d, path):
        if f in targets:
            leads.update(path)
            return
        if d >= depth or lo <= f < hi:
            return
        for c in direct_callees(img, f):
            if img.is_code(c) and c not in path:
                go(c, d + 1, path + [c] if c not in targets else path + [c])

    for r in roots:
        go(r, 0, [])
    return leads - set(roots) - set(targets)


def coverage(img, spec, sc):
    """What a screen's widget classes come to: extracted as composites (with their children), a
    window of its own in menus.toml (another screen), or missing."""
    screens = {s["ctor"]: s["name"] for s in SCREENS}
    comps = COMPOSITES
    seen = {}
    painted = set()
    for c in sc.composites:
        seen[c["class"]] = seen.get(c["class"], 0) + c["children"]
        if c.get("painted"):
            painted.add(c["class"])
    out = {"composites": {}, "windows": {}, "run_time": {}, "missing": []}
    roots = [spec["ctor"]] + spec.get("build", []) + spec.get("after", [])
    for f in widget_classes(img, roots, spec["ctor"]):
        if f in comps and comps[f].get("painted") and comps[f]["class"] in painted:
            out["composites"][comps[f]["class"]] = 0
        elif f in comps and seen.get(comps[f]["class"], 0) > 0:
            out["composites"][comps[f]["class"]] = seen[comps[f]["class"]]
        elif f in screens:
            out["windows"][screens[f]] = "%#x" % f
        elif f in RUN_TIME:
            out["run_time"]["%#x" % f] = RUN_TIME[f]
        else:
            out["missing"].append("%#x" % f)
    return out


def count_ctor_calls(img, fn, once=()):
    """Widgets a function creates, counted from its code without running it.

    A constructor call outside a loop counts once. A call inside a counted loop (a backward branch
    after `cmp reg, imm`, the register stepped by `add reg, imm` and set by `mov reg, imm` before
    the loop) counts once per trip. This is a second method, independent of the emulator walk; the
    two must agree (`--check`, and the tests). A call site of a kind in `once` counts once whatever
    loop holds it: the game's description gives the passes beyond that.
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
            kind = CTORS[i.ops[0][1]]
            kind = {"button_desc": "button", "label_desc": "label"}.get(kind, kind)
            trips = 1
            for top, bottom, t in loops:
                if top <= i.addr <= bottom and kind not in once:
                    trips *= t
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


def write_toml(out, screens, exe_sha, name=BUILD_NAME):
    lines = ["# Generated by tools/menus_extract.py from the user's own program file. Do not commit.",
             "# Coordinates are the original's 640x480 grid.",
             "", "[source]", "exe_sha256 = %s" % toml_value(exe_sha),
             "build = %s" % toml_value(name), "grid = [640, 480]", ""]
    for s in screens:
        lines.append("[screens.%s]" % s["name"])
        for k in ("shell_mode", "overlay", "window", "centred", "prompt", "keys", "music", "slides", "surfaces",
                  "loaded", "prompts", "pages", "texts", "lists", "places", "counts", "default_panel"):
            if s.get(k) is not None:
                lines.append("%s = %s" % (k, toml_value(s[k])))
        if s.get("flow"):
            lines.append("flow = %s" % toml_value(s["flow"]))
        lines.append("")
        for table in ("widgets", "composites", "children"):
            for w in s.get(table, []):
                lines.append("[[screens.%s.%s]]" % (s["name"], table))
                for k, v in w.items():
                    if v is None or k == "at":
                        continue
                    lines.append("%s = %s" % (k, toml_value(v)))
                lines.append("")
    with open(out, "w") as f:
        f.write("\n".join(lines))


# ---------------------------------------------------------------- main

def tag_panels(ex, spec, widgets):
    """Put each widget of a page with tabbed panels in its panel (see the "panels" spec)"""
    panels = spec["panels"]
    by_id = {i: name for name, ids in panels["ids"].items() for i in ids}
    seen = {}
    for w in widgets:
        site = int(w["at"], 16)
        k = seen.get(site, 0)
        seen[site] = k + 1
        place = panels["sites"].get(site, {}).get(k)
        if place is not None:
            name, table, rule = place
            w["panel"] = name
            if table is not None:
                x, y = ex.emu.load(table), ex.emu.load(table + 4)
                if isinstance(x, int) and isinstance(y, int):
                    w["x"], w["y"] = _int(x), _int(y)
            if rule:
                w["rule"] = rule
        else:
            w["panel"] = by_id.get(w.get("id"), "all")


def slide_count(img, table):
    """How many entries a table of slide names holds: pointers to names alike in length and in
    all but their digits (the long list follows the short one in memory, its names a digit longer)."""
    first = img.cstr(img.u32(table) or 0) or ""
    shape = re.sub(r"\d", "#", first)
    n = 0
    while True:
        name = img.cstr(img.u32(table + 4 * n) or 0)
        if not name or re.sub(r"\d", "#", name) != shape:
            return n
        n += 1


def extract(data):
    ex = Extractor(data)
    ex.run_static_init()
    out = []
    for spec in SCREENS:
        evs = ex.run_screen(spec)
        sc = Screen(ex, spec, evs).interpret()
        if spec.get("strings"):
            # The page fills its own string table (help lines among them) in a function of its
            # own; a second run with it inlined resolves the help line each button is given
            # (0x61F500). Only the help keys are taken from it: the first run's widgets stand.
            saved = dict(ex.emu.mem)
            helped = Screen(ex, spec, ex.run_screen(dict(spec, build=[spec["strings"]] + list(spec.get("build", []))))).interpret()
            ex.emu.mem.clear()
            ex.emu.mem.update(saved)
            keys = {(w.get("at"), w.get("id")): w["help_key"] for w in helped.widgets if w.get("help_key")}
            for w in sc.widgets:
                k = keys.get((w.get("at"), w.get("id")))
                if k and not w.get("help_key"):
                    w["help_key"] = k
        entry = {"name": spec["name"], "widgets": sc.widgets, "ctor_calls_seen": sc.ctor_calls}
        if sc.composites:
            entry["composites"] = sc.composites
            entry["children"] = sc.children
        entry["coverage"] = coverage(ex.img, spec, sc)
        if "panels" in spec:
            tag_panels(ex, spec, sc.widgets)
            entry["default_panel"] = spec["panels"]["default"]
        if spec.get("shell_mode") is not None:
            entry["shell_mode"] = spec["shell_mode"]
        if spec.get("overlay"):
            entry["overlay"] = True
        if spec.get("window"):
            entry["window"] = True
        if spec.get("music"):
            entry["music"] = dict(spec["music"])
        if sc.surfaces:
            entry["surfaces"] = sc.surfaces
        if spec.get("loaded"):
            entry["loaded"] = sc.loaded
        if sc.prompts:
            entry["prompts"] = sc.prompts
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
        if "places" in spec:
            entry["places"] = {k: [_int(ex.emu.load(a)) for a in xy] for k, xy in spec["places"].items()}
        if isinstance(spec.get("flow"), dict):
            entry["flow"] = {str(k): v for k, v in spec["flow"].items()}
        for w in sc.widgets:
            if w.get("id") in spec.get("optional", {}):
                w["optional"] = spec["optional"][w["id"]]
        if "slides" in spec:
            sl = spec["slides"]

            def show(names, times):
                return [{"bitmap": _bmp(ex.img.cstr(ex.img.u32(sl[names] + 4 * k))),
                         "ms": ex.img.u32(sl[times] + 4 * k)} for k in range(slide_count(ex.img, sl[names]))]

            entry["slides"] = {"short": show("names", "times")}
            if "alt_names" in sl:
                entry["slides"]["long"] = show("alt_names", "alt_times")
        static = {}
        for fn in [spec["ctor"]] + spec.get("build", []) + spec.get("after", []):
            for k, n in count_ctor_calls(ex.img, fn, spec.get("once", ())).items():
                static[k] = static.get(k, 0) + n
        entry["counts"] = {"static_call_sites": static}
        if spec.get("loops"):
            entry["counts"]["made_in_loops"] = dict(spec["loops"])
        out.append(entry)
    return out


def check_build(data):
    """The pinned run reads one build only (the addresses written above)."""
    h = hashlib.sha256(data).hexdigest()
    if h != BUILD_SHA256:
        raise SystemExit(
            "This R6BO.exe is a different build (sha256 %s).\n"
            "The pinned run (--pinned) reads one build only: %s (sha256 %s).\n"
            "Leave --pinned off and the extractor finds what it needs in this executable itself." % (
                h, BUILD_NAME, BUILD_SHA256))
    return h


def cache_path(sha):
    """Where the menus of one executable are kept: $XDG_CACHE_HOME/open-rse/<sha256>/menus.toml."""
    base = os.environ.get("XDG_CACHE_HOME", "")
    if not os.path.isabs(base):
        base = os.path.join(os.path.expanduser("~"), ".cache")
    return os.path.join(base, "open-rse", sha, "menus.toml")


def anchored_config(data, report=None):
    """Find every address the extractor needs in this executable (tools/menus/anchors.py) and
    put them in place. Returns the keys it could not find, with the reason for each.

    Black Ops's recipe table is tried first, Rogue Spear's next. A program is
    taken by the table that finds all of its game's keys, never by two together; what is missing
    of one neither takes is told by Black Ops's."""
    import anchors
    from index import Index
    import recipes
    import recipes_rogue_spear
    ix = Index(data)
    tables = [("black_ops", recipes.RECIPES), ("rogue_spear", recipes_rogue_spear.RECIPES)]
    first = None
    for game, table in tables:
        use_game(game)
        values, why = anchors.resolve(ix, table)
        wanted = [k for k, _ in slots()]
        missing = {k: why.get(k, "not found") for k in wanted if values.get(k) is None}
        if not missing:
            if report is not None:
                report.update(values=values, missing=missing)
            configure(values)
            return missing
        first = first or (missing, len(wanted), values)
    use_game("black_ops")
    if report is not None:
        report.update(values=first[2], missing=first[0])
    return first[0]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--exe", required=True, help="the game's program file (R6BO.exe, RogueSpear.exe, ...)")
    ap.add_argument("--out", help="default: $XDG_CACHE_HOME/open-rse/<sha256 of the exe>/menus.toml")
    ap.add_argument("--check", action="store_true",
                    help="print widget counts against the constructor calls in the code")
    ap.add_argument("--pinned", action="store_true",
                    help="use the fixed addresses of the one build this file was written against")
    args = ap.parse_args(argv)
    with open(args.exe, "rb") as f:
        data = f.read()
    sha = hashlib.sha256(data).hexdigest()
    if args.pinned:
        check_build(data)
        name = BUILD_NAME
    else:
        missing = anchored_config(data)
        if missing:
            print("%s: %d of %d things not found, nothing written:" % (args.exe, len(missing), len(slots())),
                  file=sys.stderr)
            for k, why in missing.items():
                print("  %-40s %s" % (k, why), file=sys.stderr)
            return 2
        name = BUILD_NAME if sha == BUILD_SHA256 else os.path.basename(args.exe)
    out = args.out or cache_path(sha)
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    screens = extract(data)
    write_toml(out, screens, sha, name)
    print("wrote %s: %s" % (out, ", ".join("%s %d widgets" % (s["name"], len(s["widgets"]))
                                          for s in screens)))
    if args.check:
        ok = True
        for s in screens:
            seen = {}
            for w in s["widgets"]:
                seen[w["kind"]] = seen.get(w["kind"], 0) + 1
            static = dict(s["counts"]["static_call_sites"])
            # a constructor call inside a loop makes one widget per pass (the spec names each loop)
            for k, n in s["counts"].get("made_in_loops", {}).items():
                static[k] = static.get(k, 0) + n
            same = seen == static
            ok = ok and same
            print("%-16s %s  extracted %s  counted in the code %s" % (
                s["name"], "OK  " if same else "DIFF", seen, static))
        # composite widgets and windows: every widget class a screen makes is either extracted
        # with its children or a window of its own in the file
        print("\n%-18s %-34s %-44s %s" % ("screen", "composites (children)", "windows", "missing"))
        for s in screens:
            cv = s["coverage"]
            comp = ", ".join("%s (%d)" % kv for kv in cv["composites"].items()) or "-"
            win = ", ".join(cv["windows"]) or "-"
            miss = ", ".join(cv["missing"] + ["%s (run time)" % a for a in cv["run_time"]]) or "-"
            ok = ok and not cv["missing"]
            print("%-18s %-34s %-44s %s" % (s["name"], comp, win, miss))
        return 0 if ok else 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
