// What tools/menus_extract.py reads, for its Rust port (src/menus_make, which includes this file): the
// screens, the widget library's roles, and the places inside the program's objects it reads. No
// address of any build is here: each is found in the player's own program by the recipes in
// recipes.py, under the keys made from these names. A change to the Python's tables is made here too.

pub const BUILD_SHA256: &str = "dc1e7bd74158c2b388d334d996f6b0146cb4efd0cc0769335fa76e6413e1a9a1";
pub const BUILD_NAME: &str = "R6BO.exe, Black Thorn 2.61 engine as shipped by Black Ops 2.0";

pub const API_NAMES: [&str; 15] = ["OP_NEW", "STR_ASSIGN", "STR_ASSIGN2", "STR_COPY", "STR_COPY2", "FILE_FIND", "FONT_GET", "STRTAB",
    "COLORS", "SURFACE_LOAD", "CONTAINER", "WIDGET_BASE", "APP", "REPLAY_RUNNING", "COLOUR_STORE"];

pub const CTOR_ROLES: [&str; 10] = ["button", "text_button", "button_desc", "label_desc", "bitmap", "rect", "frame", "list", "edit_box", "dropdown"];

pub const METHOD_ROLES: [&str; 36] = ["sound", "help", "tooltip", "focusable", "text_offset", "fade_enable", "fade_ms", "fade_from", "fade_to",
    "fade_x", "set_bitmap", "set_text", "button_colour_normal", "button_colour_disabled", "button_colour_pressed",
    "button_colour_highlighted", "list_text_inset", "list_area", "list_scroll_bitmaps", "list_scrollbar_rect",
    "list_background", "list_highlight", "list_colours", "list_text", "list_add", "list_add_data", "edit_flag", "edit_bitmap",
    "edit_colours", "edit_font", "edit_max", "dropdown_size", "dropdown_font", "dropdown_add",
    "dropdown_colours", "dropdown_text_colours"];

/// A class of the game's own that makes widgets inside it, or paints itself
pub struct Composite {
    pub class: &'static str,
    /// (argument, name) kept from its constructor's call
    pub args: &'static [(usize, &'static str)],
    /// The arguments that are its place
    pub place: Option<(usize, usize)>,
    pub painted: bool,
    /// (name, offset in the object, dwords)
    pub fields: &'static [(&'static str, i64, usize)],
    pub colours: &'static [(&'static str, i64)],
    pub names: &'static [(&'static str, i64)],
    pub setters: &'static [&'static str],
}

const NO_COMPOSITE: Composite = Composite { class: "", args: &[], place: None, painted: false, fields: &[], colours: &[], names: &[], setters: &[] };

pub const COMPOSITES: [Composite; 6] = [
    Composite { class: "kit_slot", args: &[(2, "index")], ..NO_COMPOSITE },
    Composite { class: "roster_list", place: Some((2, 3)), args: &[(4, "row_gap")], ..NO_COMPOSITE },
    Composite { class: "team_button", place: Some((2, 3)), ..NO_COMPOSITE },
    Composite { class: "operative_card", place: Some((2, 3)), ..NO_COMPOSITE },
    Composite { class: "plan_map", painted: true, ..NO_COMPOSITE },
    Composite {
        class: "team_list",
        fields: &[("row_origin", 0xA0, 2), ("title_centre", 0x98, 2), ("frame", 0xC0, 4), ("header_at", 0x88, 2), ("art2_at", 0x90, 2)],
        colours: &[("title_colour", 0xB8), ("frame_colour", 0xD0)],
        names: &[("header_bitmap", 0x74), ("art2_bitmap", 0x78), ("title_font", 0x54), ("row_font", 0x58)],
        setters: &["frame_colour"],
        ..NO_COMPOSITE
    },
];

/// Widget classes made only at run time: the recipe key of each, and why it is not in the file
pub const RUN_TIME: [(&str, &str); 2] = [
    ("run_time.0x41d2e0", "the model view made when a 3D picture is shown"),
    ("run_time.0x4a33d0", "the team stat sheet the RESULTS window makes at places.team_table"),
];

/// A widget of a class of the game's own that paints itself: walked, its fields read back
pub struct Part {
    pub kind: &'static str,
    pub args: &'static [(usize, &'static str)],
    pub fields: &'static [(&'static str, i64, usize)],
    pub colours: &'static [(&'static str, i64)],
    pub setters: &'static [&'static str],
}

pub const PARTS: [Part; 1] = [Part {
    kind: "list_row",
    args: &[(1, "index"), (2, "x"), (3, "y"), (4, "lines")],
    fields: &[("picture_at", 0x64, 2), ("label_centre", 0x6C, 2), ("line_rects", 0x74, 12)],
    colours: &[("colour_line_1", 0x228), ("colour_line_2", 0x22A), ("colour_line_3", 0x22C),
        ("colour_line_1_highlighted", 0x22E), ("colour_line_2_highlighted", 0x230), ("colour_line_3_highlighted", 0x232),
        ("colour_line_1_disabled", 0x234), ("colour_line_2_disabled", 0x236), ("colour_line_3_disabled", 0x238)],
    setters: &["bitmap", "colour_line_1", "colour_line_2", "colour_line_3", "colour_line_1_highlighted",
        "colour_line_2_highlighted", "colour_line_3_highlighted", "colour_line_1_disabled", "colour_line_2_disabled",
        "colour_line_3_disabled"],
}];

pub const FLOW_ROLES: [&str; 3] = ["options", "replays", "quit"];
/// A list's "centre each line" byte
pub const LIST_CENTRED: i64 = 0x2A4;
/// The colour table's and the string table's virtual slots
pub const COLOUR_SLOT: i64 = 8;
pub const COLOUR_OUT_SLOT: i64 = 0x14;
pub const COLOUR_WORD_SLOT: i64 = 0xC;
pub const STRTAB_SLOT: i64 = 8;
/// A widget's virtual slots: set size, move, draw layer
pub const SIZE_SLOT: i64 = 8;
pub const MOVE_SLOT: i64 = 0xC;
pub const LAYER_SLOT: i64 = 0x10;
/// A surface's draw slot
pub const SURFACE_DRAW_SLOT: i64 = 4;
/// The options page switch: its "show" slot and a tab button's text
pub const SHOW_SLOT: i64 = 0x14;
pub const TAB_TEXT: i64 = 0xF8;
/// The main menu's button switch: where it stores the next shell mode
pub const MODE_FIELD: i64 = 0xD0;
/// A window handler's posted result and the prompt's mode; a key event's code; the re-send slot
pub const RESULT_FIELD: i64 = 0x40;
pub const PROMPT_MODE_FIELD: i64 = 0x4C;
pub const KEY_RESEND_SLOT: i64 = 0x24;
pub const KEY_EVENT: u32 = 7;
/// Display size fields read by the windows that centre themselves, and a surface's size fields
pub const DISPLAY_SIZE_FIELDS: [i64; 4] = [0x14, 0x18, 0x1C, 0x20];
pub const SURFACE_SIZE_FIELDS: [i64; 4] = [8, 0xC, 0x4C, 0x50];
/// Input key codes of the build
pub const KEY_NAMES: [(u32, &str); 2] = [(0x80, "escape"), (0x98, "return")];
pub const KEY_SUB_LEAST: u32 = 0x18;
pub struct PanelSite {
    /// (occurrence at the site, panel, has a position table, rule)
    pub widgets: &'static [(u32, &'static str, bool, Option<&'static str>)],
}

pub struct Panels {
    pub default: &'static str,
    pub sites: &'static [PanelSite],
    /// (panel, first id, last id)
    pub ids: &'static [(&'static str, i64, i64)],
}

const PLAN_PANELS: Panels = Panels {
    default: "orders",
    sites: &[
        PanelSite { widgets: &[
            (5, "map_controls", true, None), (6, "map_controls", true, Some("map_level")), (7, "recon", true, None), (8, "recon", true, None),
            (9, "recon", true, Some("recon_icons")), (10, "recon", true, Some("recon_legend")), (11, "orders", true, Some("team")),
            (12, "orders", true, Some("team")), (13, "orders", true, Some("team")), (14, "orders", true, Some("team")),
            (15, "roster", true, Some("team")),
            (16, "roster", false, Some("roster_kit")), (17, "roster", false, Some("roster_kit")), (18, "roster", false, Some("roster_kit")),
            (19, "roster", false, Some("roster_kit")), (20, "roster", false, Some("roster_kit")), (21, "roster", false, Some("roster_kit")),
            (22, "roster", false, Some("roster_kit")), (23, "roster", false, Some("roster_kit")), (24, "roster", false, Some("roster_kit")),
            (25, "roster", false, Some("roster_kit")), (26, "roster", false, Some("roster_kit")), (27, "roster", false, Some("roster_kit")),
            (28, "orders", true, Some("team")), (29, "roster", true, Some("team")),
        ] },
        PanelSite { widgets: &[
            (1, "map_controls", true, None), (2, "orders", true, None), (3, "orders", true, None), (4, "orders", true, None),
            (5, "orders", true, None),
            (6, "roster", false, Some("roster_kit")), (7, "roster", false, Some("roster_kit")), (8, "roster", false, Some("roster_kit")),
            (9, "roster", false, Some("roster_kit")), (10, "roster", false, Some("roster_kit")), (11, "roster", false, Some("roster_kit")),
            (12, "roster", false, Some("roster_kit")), (13, "roster", false, Some("roster_kit")),
        ] },
    ],
    ids: &[("recon", 19, 34), ("recon", 82, 83), ("orders", 35, 58), ("map_controls", 59, 81), ("roster", 84, 87)],
};

pub struct Screen {
    pub name: &'static str,
    pub shell_mode: Option<u32>,
    pub overlay: bool,
    pub window: bool,
    pub detail: bool,
    pub loaded: bool,
    /// How many functions it lists under each role
    pub build: usize,
    pub after: usize,
    pub inline: usize,
    pub paint: usize,
    pub strings: bool,
    /// The constructor's arguments after the parent (None: id 0, flags 0x10)
    pub args: Option<&'static [u32]>,
    pub loops: &'static [(&'static str, u32)],
    /// The main menu's button switch: its cases
    pub handler_cases: Option<u32>,
    /// The quick menu's handler: what the game does with each result
    pub results: Option<&'static [(u32, &'static str)]>,
    pub keys: bool,
    pub prompt: Option<&'static str>,
    pub slides: bool,
    /// The long list of slides too
    pub long_slides: bool,
    /// Kinds whose call sites the count takes once each, a loop it cannot read holding them: the
    /// passes beyond that are in `loops`
    pub once: &'static [&'static str],
    pub music: &'static [(&'static str, Music)],
    pub texts: &'static [(&'static str, i64)],
    pub lists: &'static [(&'static str, &'static [i64])],
    pub places: &'static [&'static str],
    pub flow: &'static [(u32, &'static str)],
    pub optional: &'static [(i64, &'static str)],
    /// Placed around its centred background: the fields of (backdrop, background)
    pub centred: Option<(Option<i64>, Option<i64>)>,
    pub panels: Option<&'static Panels>,
}

#[derive(Clone, Copy)]
pub enum Music {
    Num(i64),
    Loop,
}

const S: Screen = Screen {
    name: "", shell_mode: None, overlay: false, window: false, detail: false, loaded: false, build: 0, after: 0, inline: 0, paint: 0,
    strings: false, args: None, loops: &[], handler_cases: None, results: None, keys: false, prompt: None, slides: false, long_slides: false, once: &[], music: &[],
    texts: &[], lists: &[], places: &[], flow: &[], optional: &[], centred: None, panels: None,
};
const PAGE: Screen = Screen { overlay: true, ..S };
const WINDOW: Screen = Screen { overlay: true, window: true, ..S };

const MAIN_MENU: Screen = Screen { name: "main_menu", shell_mode: Some(2), build: 3, handler_cases: Some(8),
        music: &[("cd_track", Music::Num(2)), ("loop", Music::Loop)], ..S };
const CUSTOM_MISSION: Screen = Screen { name: "custom_mission", shell_mode: Some(11), build: 4, ..S };
const TRAINING: Screen = Screen { name: "training", shell_mode: Some(13), build: 1, paint: 1, ..S };
const OPTIONS: Screen = Screen { name: "options", build: 9, inline: 12, ..PAGE };
const CREDITS: Screen = Screen { name: "credits", shell_mode: Some(9), build: 2, slides: true, long_slides: true,
        music: &[("settings_offset", Music::Num(0x554)), ("cd_track", Music::Num(6)), ("loop", Music::Loop)], ..S };
const PLANNING_BRIEFING: Screen = Screen { name: "planning_briefing", strings: true, build: 3, args: Some(&[1, 0, 4]), loops: &[("bitmap", 6), ("label", 4)], ..PAGE };
const PLANNING_INTEL: Screen = Screen { name: "planning_intel", strings: true, build: 3, args: Some(&[2, 0, 0x3C]),
        loops: &[("bitmap", 6), ("label", 4), ("text_button", 3)], ..PAGE };
const PLANNING_ROSTER: Screen = Screen { name: "planning_roster", strings: true, build: 3, args: Some(&[3, 0x6C]), loops: &[("label", 31), ("text_button", 2)], ..PAGE };
const PLANNING_TEAM: Screen = Screen { name: "planning_team", strings: true, build: 2, args: Some(&[4, 0x34]), loops: &[("bitmap", 2), ("label", 1)], ..PAGE };
const PLANNING_KIT: Screen = Screen { name: "planning_kit", strings: true, build: 4, args: Some(&[5, 0x34]), loops: &[("bitmap", 2), ("label", 3)], ..PAGE };
const PLANNING_PLAN: Screen = Screen { name: "planning_plan", strings: true, build: 4, after: 4, args: Some(&[6, 0, 0, 0x94]),
        loops: &[("label", 13), ("text_button", 37)], panels: Some(&PLAN_PANELS), ..PAGE };
const PLANNING_EXECUTE: Screen = Screen { name: "planning_execute", build: 3, args: Some(&[7, 0x30]), loops: &[("bitmap", 2), ("label", 4)], ..PAGE };
const PLAN_WINDOW: Screen = Screen { name: "plan_window", build: 4, args: Some(&[0, 1]), detail: true, ..WINDOW };
const HELP_WINDOW: Screen = Screen { name: "help_window", build: 3, args: Some(&[0, 0]), ..WINDOW };
const KIT_WINDOW: Screen = Screen { name: "kit_window", build: 2, args: Some(&[0]), ..WINDOW };
const MISSION_REWARDS: Screen = Screen { name: "mission_rewards", build: 3, args: Some(&[0, 0]), ..WINDOW };
const REMAP_KEYS: Screen = Screen { name: "remap_keys", build: 4, args: Some(&[0, 0]), loops: &[("dropdown", 18)], ..WINDOW };
const CONNECTION_MESSAGE: Screen = Screen { name: "connection_message", args: Some(&[0, 0]), ..WINDOW };
const QUICK_MENU: Screen = Screen { name: "quick_menu", build: 1, args: Some(&[0]), centred: Some((Some(0x4C), Some(0x48))),
        results: Some(&[(0, "main_menu"), (1, "options"), (2, "status"), (3, "abort"), (4, "resume"), (5, "quit")]),
        prompt: Some("prompt"), ..PAGE };
const RESULTS: Screen = Screen { name: "results", build: 9, args: Some(&[0, 1, 0, 0x28]),
        texts: &[("title", 0xC8), ("success", 0xD4), ("failure", 0xE0), ("aborted", 0xEC), ("team_stats", 0xF8),
            ("objectives", 0x104), ("obj_unknown", 0x110), ("obj_success", 0x11C), ("obj_failure", 0x128),
            ("label_1", 0x134), ("label_2", 0x140), ("label_3", 0x14C), ("label_4", 0x158),
            ("status_prompt", 0x20C), ("prompt_main_menu", 0x218), ("prompt_exit", 0x230),
            ("game_in_progress", 0x23C), ("mission_rating", 0x248)],
        lists: &[("selection", &[0x1F4, 0x200, 0x1D0, 0x1DC]), ("retry", &[0x1F4, 0x200])],
        places: &["team_table", "operative_card"],
        flow: &[(0, "open retry"), (1, "continue"), (5, "view_replay"), (6, "save_replay"), (7, "open selection")], ..PAGE };
const SELECT: Screen = Screen { name: "select", build: 5, args: Some(&[0x10, 5]), centred: Some((None, None)), ..PAGE };
const PROMPT: Screen = Screen { name: "prompt", build: 7, args: Some(&[6, 2, 1]), centred: Some((None, None)), optional: &[(2, "never_show_box")],
        keys: true, ..PAGE };
const CAMPAIGN: Screen = Screen { name: "campaign", shell_mode: Some(10), build: 6, loaded: true, detail: true,
        texts: &[("single_player", 0x224), ("mods", 0x230), ("campaign", 0x23C), ("missions", 0x248),
            ("campaign_name", 0x254), ("prompt_text", 0x260), ("status_text", 0x26C),
            ("recruit", 0x278), ("veteran", 0x284), ("elite", 0x290)], ..S };

pub const SCREENS: [Screen; 23] = [
    MAIN_MENU, CUSTOM_MISSION, TRAINING, OPTIONS, CREDITS, PLANNING_BRIEFING, PLANNING_INTEL, PLANNING_ROSTER,
    PLANNING_TEAM, PLANNING_KIT, PLANNING_PLAN, PLANNING_EXECUTE, PLAN_WINDOW, HELP_WINDOW, KIT_WINDOW,
    MISSION_REWARDS, REMAP_KEYS, CONNECTION_MESSAGE, QUICK_MENU, RESULTS, SELECT, PROMPT, CAMPAIGN,
];

// ---- a description per game ----

/// What differs from one game's program to another's
pub struct Game {
    pub screens: &'static [Screen],
    /// The options window's page switch: its cases, and where its pages' buttons start in the window
    pub options_cases: u32,
    pub options_ebp: i64,
    /// The modes the main menu's buttons set
    pub shell_modes: &'static [(u32, &'static str)],
    /// A list's "centre each line" byte, where the class has one
    pub list_centred: Option<i64>,
}

pub const BLACK_OPS: Game = Game {
    screens: &SCREENS,
    options_cases: 8,
    options_ebp: 0x180,
    shell_modes: &[(1, "intro"), (2, "main_menu"), (5, "game"), (6, "game"), (7, "debrief"), (8, "replay_viewer"), (9, "credits"),
        (10, "campaign"), (11, "custom_mission"), (12, "multiplayer"), (13, "training"), (16, "planning"), (22, "shell_22")],
    list_centred: Some(0x2A4),
};

// Rogue Spear (tools/menus/rogue_spear.py says what each difference is). Its menus play the same
// music numbers as Black Ops's; its settings fields sit 0x20 lower
const RS_TRAINING: Screen = Screen { shell_mode: Some(12), places: &["title", "skill_sets", "courses", "preview"], ..TRAINING };
const RS_OPTIONS: Screen = Screen { build: 7, inline: 8, ..OPTIONS };
const RS_CREDITS: Screen = Screen {
    music: &[("settings_offset", Music::Num(0x534)), ("cd_track", Music::Num(6)), ("loop", Music::Loop)], long_slides: false, ..CREDITS };
const RS_PLANNING_TEAM: Screen = Screen { once: &["text_button"], loops: &[("bitmap", 2), ("label", 1), ("text_button", 6)], ..PLANNING_TEAM };
const RS_PLANNING_PLAN: Screen = Screen { once: &["bitmap", "button"],
    loops: &[("bitmap", 37), ("button", 20), ("label", 13), ("text_button", 37)], ..PLANNING_PLAN };
const RS_PLANNING_EXECUTE: Screen = Screen { once: &["text_button"], loops: &[("bitmap", 2), ("label", 4), ("text_button", 6)], ..PLANNING_EXECUTE };
const RS_PLAN_WINDOW: Screen = Screen { once: &["text_button"], loops: &[("text_button", 3)], ..PLAN_WINDOW };
const RS_HELP_WINDOW: Screen = Screen { once: &["text_button"], loops: &[("text_button", 2)], ..HELP_WINDOW };
const RS_KIT_WINDOW: Screen = Screen { once: &["text_button"], loops: &[("text_button", 10)], ..KIT_WINDOW };
const RS_SELECT: Screen = Screen { once: &["text_button"], loops: &[("text_button", 5)], ..SELECT };
const RS_CAMPAIGN: Screen = Screen { once: &["text_button"], loops: &[("text_button", 9)], build: 5,
    texts: &[("single_player", 0x21C), ("loading_mission", 0x228), ("campaign", 0x234), ("missions", 0x240),
        ("campaign_name", 0x24C), ("prompt_text", 0x258), ("status_text", 0x264),
        ("recruit", 0x270), ("veteran", 0x27C), ("elite", 0x288)],
    places: &["title", "header", "missions", "name_label", "dialogue", "box", "frame"], ..CAMPAIGN };

const RS_SCREENS: [Screen; 21] = [
    MAIN_MENU, RS_TRAINING, RS_OPTIONS, RS_CREDITS, PLANNING_BRIEFING, PLANNING_INTEL, PLANNING_ROSTER,
    RS_PLANNING_TEAM, PLANNING_KIT, RS_PLANNING_PLAN, RS_PLANNING_EXECUTE, RS_PLAN_WINDOW, RS_HELP_WINDOW,
    RS_KIT_WINDOW, REMAP_KEYS, CONNECTION_MESSAGE, QUICK_MENU, RESULTS, RS_SELECT, PROMPT, RS_CAMPAIGN,
];

pub const ROGUE_SPEAR: Game = Game {
    screens: &RS_SCREENS,
    options_cases: 7,
    options_ebp: 0xD8,
    shell_modes: &[(2, "main_menu"), (9, "credits"), (10, "campaign"), (11, "multiplayer"), (12, "training")],
    list_centred: None,
};
