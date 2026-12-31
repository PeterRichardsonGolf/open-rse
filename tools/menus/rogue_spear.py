"""Rogue Spear's menus, as tools/menus_extract.py reads them: how its screens differ from the
Black Ops tables there. The addresses (for tools/menus/record.py) are in rogue_spear_addresses.py.
`src/menus_make` has the same in tools/menus/spec.rs.

Its menus play the same music numbers as Black Ops's, so the screens with music keep them; its
settings fields sit 0x20 lower.
"""

# not in this program: it holds none of their text keys
ABSENT = ("custom_mission", "mission_rewards")

OPTIONS = {"cases": 7, "ebp": 0xD8}

# the modes its mode switch is known to take (it has 21 where Black Ops has 22)
SHELL_MODES = {2: "main_menu", 9: "credits", 10: "campaign", 11: "multiplayer", 12: "training"}

# The constructor calls in loops that walk a table up to an end address, which the count does not
# read: each such call site is counted once (`once`) and the passes beyond it are given here
# (`loops`, with the screen's other loop counts). Each number is the table's length in dwords (in
# pairs for the planning_team and planning_execute buttons) less the sites:
#   planning_team     80ebf0-80ec10, 80ec10-80ec30 (8 bytes a pass): 8 text buttons of 2 sites
#   planning_execute  810610-810630, 810630-810650 (8 bytes): 9 text buttons of 3 sites
#   planning_plan     bitmaps 80e3e4-80e45c, and two counted loops of 3 and 7: 40 of 3 sites;
#                     buttons 7b601c-7b602c, 7b5fd0-7b5fec, 7b5ff0-7b600c, 7b600c-7b6014,
#                     7b6014-7b601c, 7b5ea8-7b5eb8 and 9 sites outside loops: 35 of 15 sites
#   plan_window       7d59d4-7d59e4: 4 text buttons of 1 site
#   help_window       7e75d8-7e75e4: 3 of 1
#   kit_window        7e77cc-7e77f8: 11 of 1
#   select            7d57f8-7d5810: 6 of 1
#   campaign          7d38b0-7d38d0, 7d38d0-7d38dc and 4 sites outside loops: 15 of 6 sites
ONCE = {
    "planning_team": ("text_button",), "planning_execute": ("text_button",),
    "planning_plan": ("bitmap", "button"), "plan_window": ("text_button",),
    "help_window": ("text_button",), "kit_window": ("text_button",), "select": ("text_button",),
    "campaign": ("text_button",),
}
LOOPS = {
    "planning_team": {"bitmap": 2, "label": 1, "text_button": 6},
    "planning_execute": {"bitmap": 2, "label": 4, "text_button": 6},
    "planning_plan": {"bitmap": 37, "button": 20, "label": 13, "text_button": 37},
    "plan_window": {"text_button": 3}, "help_window": {"text_button": 2},
    "kit_window": {"text_button": 10}, "select": {"text_button": 5}, "campaign": {"text_button": 9},
}

# the string objects of the campaign window that hold its texts
CAMPAIGN_TEXTS = {"single_player": 0x21C, "loading_mission": 0x228, "campaign": 0x234, "missions": 0x240,
                  "campaign_name": 0x24C, "prompt_text": 0x258, "status_text": 0x264,
                  "recruit": 0x270, "veteran": 0x27C, "elite": 0x288}


# the settings field the credits' music looks at
CREDITS_SETTINGS = 0x534

# the places the training page's paint reads (the addresses: rogue_spear_addresses.py)
TRAINING_PLACES = {role: (0, 0) for role in ("title", "skill_sets", "courses", "preview")}

# the places the campaign page's paint reads
CAMPAIGN_PLACES = {role: (0, 0) for role in ("title", "header", "missions", "name_label", "dialogue", "box", "frame")}


def describe(screens):
    """Rogue Spear's screens from Black Ops's (`screens`, which is left as it is)."""
    out = []
    for sc in screens:
        n = sc["name"]
        if n in ABSENT:
            continue
        sc = dict(sc)
        if n == "training":
            sc["shell_mode"] = 12
            sc["places"] = TRAINING_PLACES
        elif n == "options":
            # seven build functions (no mods lists) and eight dropdown fills
            sc["build"], sc["inline"] = sc["build"][:7], sc["inline"][:8]
        elif n == "credits":
            # the short list of slides only
            sc["slides"] = {k: sc["slides"][k] for k in ("names", "times")}
            sc["music"] = dict(sc["music"], settings_offset=CREDITS_SETTINGS)
        elif n == "campaign":
            # one build function fewer
            sc["build"], sc["texts"] = sc["build"][:5], CAMPAIGN_TEXTS
            sc["places"] = CAMPAIGN_PLACES
        if n in ONCE:
            sc["once"] = ONCE[n]
        if n in LOOPS:
            sc["loops"] = LOOPS[n]
        out.append(sc)
    return out
