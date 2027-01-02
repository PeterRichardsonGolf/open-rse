//! The original's shell (main menu, custom mission, training, options, credits), drawn from
//! `data/menus.toml`, which `tools/menus_extract.py` writes from the player's own copy of the game, with
//! the game's art, fonts, string table and colour table (found through the mod-aware data path).
//!
//! Nothing here needs a window: the shell takes input (the pointer, focus moves, confirm, back,
//! tabs) and lays out a list of things to draw on the 640x480 grid, which rr draws with GL
//! (`shell_gl.rs`). Comments say where a choice is judged from the retail screenshots.

pub mod assets;
mod bind;
pub mod brief_pages;
pub mod campaign_ui;
pub mod content;
mod custom_page;
mod help_window;
pub mod pointer;
mod custom_locks;
mod planning_load;
pub use planning_load::LoadScreen;
pub mod debrief;
pub mod kit_page;
pub mod layout;
pub mod movie;
pub mod mods_page;
pub mod pages;
mod our_pages;
pub mod nav;
pub mod plan_map;
pub mod plan_map_ui;
pub mod plan_orders;
pub mod plan_doorway;
pub mod plan_edit_ui;
pub mod plan_roster;
pub mod plan_route;
pub mod plan_stairs;
pub mod plan_pages;
pub mod remap;
pub mod rewards;
pub mod roster_page;
pub mod roster_ui;
pub mod scrollbar;
pub mod tables;
pub mod toml;
pub mod tooltip;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use assets::Assets;
use content::{mission_types, Content, DIFFICULTIES};
use layout::{Kind, Menus, Widget};
use nav::{Dir, Spot};
use tables::{Rgb, Tables};

use crate::datapath::DataPath;

/// The original's grid
pub const GRID: [f32; 2] = [640.0, 480.0];

/// A list's rows are this far apart: the training lists set row spacing to 0x11 minus the font's
/// height, and the retail shots show the same pitch on the custom mission's lists
pub const LIST_ROW: f32 = 17.0;

/// The terrorists a Lone Wolf or Terrorist Hunt can have (the Black Ops listing: up to 30), and
/// the count the retail shot shows to begin with
pub const TERRORISTS: (u32, u32, u32) = (1, 30, 20);

/// The version line: "%s v%s" with "RELEASE BUILD" and a number the original builds at run time from
/// its settings; this is the number the retail shot shows
pub const VERSION_LINE: &str = "RELEASE BUILD v002.61";

/// Something to draw, on the grid
#[derive(Clone, Debug, PartialEq)]
pub enum Draw {
    /// A frame of a bitmap strip (frames stacked top to bottom), its top left at x, y; `src`
    /// picks a part of the frame (x, y, w, h in the frame's pixels); `size` stretches it
    Bitmap { name: String, frame: u32, frames: u32, x: f32, y: f32, src: Option<[f32; 4]>, size: Option<[f32; 2]>, alpha: f32 },
    Text { font: String, gap: Option<usize>, text: String, x: f32, y: f32, colour: Rgb },
    /// A line of text whose glyphs are `unit` times their size, its top left at x, y
    Named { font: String, text: String, x: f32, y: f32, unit: f32, colour: Rgb },
    Fill { rect: [f32; 4], colour: Rgb },
    Outline { rect: [f32; 4], colour: Rgb },
    /// Black over what is drawn already, this opaque
    Shade { rect: [f32; 4], alpha: f32 },
    /// A line one unit wide from the unit at `a` to the unit at `b`
    Line { a: [f32; 2], b: [f32; 2], colour: Rgb },
    /// The PLAN map's 3D view: the named rooms of the planned level, each its own textured model,
    /// through `matrix` (the level to GL's clip space, column major) over `rect`
    Level3d { rect: [f32; 4], matrix: [f32; 16], rooms: Vec<String>, objects: Vec<plan_map::PlanObject> },
    /// Triangles of a texture (from the game's texture folder), each corner a point on the grid
    /// and its place in the texture: x, y, u, v
    Tris { texture: String, tris: Vec<[[f32; 4]; 3]> },
    /// A circle's outline, one unit wide: the units a midpoint circle of this radius lights
    Circle { centre: [f32; 2], radius: f32, colour: Rgb },
    /// Nothing is drawn outside this rectangle (x, y, w, h) until the next clip; None: no clip
    Clip(Option<[f32; 4]>),
    /// Every later draw is this opaque (its own alpha times this) until the next opacity
    Opacity(f32),
    /// The game's frame as it was before the menus, whole, its shape kept, centred in the rectangle
    Game { rect: [f32; 4] },
}

/// Where the F2 dump's line sits on the 640x480 grid: its top left, inside the screen's edge
pub const DEBUG_NOTICE_AT: [f32; 2] = [6.0, 4.0];

/// The pointer's art: the shell's animated red arrow (its default cursor, of four in its folder),
/// eight frames, its tip at the top left
pub const CURSOR: (&str, u32) = ("animatedarrow", 8);

/// The arrow's frames a second: its eight go round once a second
pub const CURSOR_FPS: f32 = CURSOR.1 as f32;

/// What the shell asks of the game around it
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// An interface sound from data/sound
    Sound(String),
    /// A voice (`sound/<language>/<file>`) played once; it stops the one playing, and None stops it
    /// alone (the briefing's advisors speak while their brief shows)
    Voice(Option<String>),
    /// The test sound of the sound slider whose left arrow is this control (`sound::test_sound`)
    TestSound(i64),
    /// A CD track (music/trackNN), looped or once
    Music { track: u32, looped: bool },
    /// The CD track stops
    MusicStop,
    /// Start the game with these words on its command line
    Start(Vec<String>),
    /// Set a console setting: the line as the console takes it
    Cvar(String),
    /// Settings the player chose as they now stand: the config save writes each, changed or not
    Chosen(Vec<&'static str>),
    Quit,
    /// The quick menu closed: the mission goes on (RETURN TO MISSION, Escape, the prompt's NO,
    /// or the options window opened from it closing)
    Resume,
    /// The quick menu's MAIN MENU, answered YES: the game ends for the shell's main menu
    MainMenu,
    /// The quick menu's ABORT MISSION, answered YES
    Abort,
    /// The results' RETRY ACTION: the mission again from its start
    Retry,
    /// The results' RETRY PLAN: back to the mission's planning, with the plan it was played with
    RetryPlan,
    /// The results' CONTINUE: on to the screen the mission was started from
    Continue,
    /// The quick menu's STATUS DISPLAY: the game is asked for the results so far
    Status,
    /// The start prompt's OK (or its Escape): the mission begins. `prompt_again` is false when its
    /// never-show box was ticked: the prompt is not to show at the next mission
    StartMission { prompt_again: bool },
}

/// The yes/no window over the quick menu, its widgets placed, and what YES leads to
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    widgets: Vec<Widget>,
    then: String,
    keys: std::collections::BTreeMap<String, i64>,
    /// Its never-show box, ticked or not, when it has one
    never_show: Option<bool>,
    /// First visible wrapped line of a long message box
    scroll: usize,
}

impl Prompt {
    /// A notice with OK alone: the one answer
    fn ok_only(&self) -> bool {
        matches!(self.then.as_str(), "ok" | START | campaign_ui::TAKEN)
    }
}

/// What the start prompt's answer leads to
const START: &str = "start";
/// What may follow a restored state's last `@`: the planning window open on it
const RESTORE_AFTER: [&str; 5] = ["question", "view", "edit", "files", "kits"];
/// The prompt's optional never-show box, as menus.toml names it
const NEVER_SHOW_BOX: &str = "never_show_box";

/// RESTART MISSION in the quick menu (ours): the setting, the button's id (past the original's
/// six), its words and its prompt's
pub const RESTART_CVAR: &str = "quick_restart";
const RESTART_ID: i64 = 100;
const RESTART_TEXT: &str = "RESTART MISSION";
const RESTART_ASK: &str = "@Are you sure you wish to restart mission?";

/// The prompt's buttons (button 0 answers yes, button 1 no)
const PROMPT_YES: i64 = 0;
const PROMPT_NO: i64 = 1;
/// How far right a notice's OK button sits from where YES does
const PROMPT_OK_SHIFT: i32 = 76;

/// The name of what the shell shows in a game while no menu is open
pub const IN_GAME: &str = "game";

/// A console setting as the options window shows it
#[derive(Clone, Debug, PartialEq)]
pub enum Cvar {
    Bool(bool),
    Float { value: f32, min: f32, max: f32, default: f32 },
    Int { value: usize, choices: Vec<String> },
    /// One of a list of names (`names`), shown as `choices`: a pick sets it by its name, which a
    /// number may be (a speed of 1.5), never by its place in the list
    Name { value: usize, choices: Vec<String>, names: Vec<String> },
}

/// Which of our console settings each original option sets (the original's own registry values
/// have no reader here yet); the rest of the original's options are drawn and do nothing
pub const WIRED: [(&str, i64, &str); 46] = [
    // (page, the control's id, the cvar): a toggle's id, or a slider's left arrow's id
    ("game", 55, "sensitivity"),
    // The MODS page's four DISABLE DEFAULT boxes
    ("mods", 13, "disable_default_primary"),
    ("mods", 14, "disable_default_secondary"),
    ("mods", 15, "disable_default_special"),
    ("mods", 16, "disable_default_uniforms"),
    ("game", 1, "blood"),
    // The SOUND page: each row's checkbox, then its slider's left arrow. SHELL SOUND (22, 67) is the
    // sounds of the shell's widgets; USE MAXIMAL SOUNDS (25) has no slider.
    ("sound", 17, "master_sound"),
    ("sound", 57, "master_sound_volume"),
    ("sound", 18, "ambient_sound"),
    ("sound", 59, "ambient_sound_volume"),
    ("sound", 19, "gunshot_sound"),
    ("sound", 61, "gunshot_sound_volume"),
    ("sound", 20, "footstep_sound"),
    ("sound", 63, "footstep_sound_volume"),
    ("sound", 21, "radio_sound"),
    ("sound", 65, "radio_sound_volume"),
    ("sound", 23, "music"),
    ("sound", 69, "music_volume"),
    ("sound", 22, "shell_sound"),
    ("sound", 67, "shell_sound_volume"),
    ("sound", 24, "menu_music"),
    ("sound", 25, "max_sounds"),
    ("graphics", 71, "gamma"),
    ("advanced", 31, "r_sky"),
    ("advanced", 29, "r_fog"),
    ("advanced", 34, "r_dynamiclighting"),
    ("advanced", 35, "character_shadows"),
    ("graphics", 28, "show_tooltips"),
    // The original's rows wired here: BULLET HOLES (BulletNumber, 20 a level),
    // DETAIL LEVEL (its presets, see `DETAIL_PRESETS`), PREFERRED RATE OF FIRE (a gun's start mode),
    // ALWAYS RUN, USE ACTION GAMMA, PROJECTED TEXTURES (the pool of blood) and SHOW WEATHER FX; MOUSE
    // LOOK, INVERT MOUSE, UNLIMITED PRACTICE, PREFERRED MAP ZOOM and PREFERRED ACTION DISPLAY
    ("advanced", 73, "bullet_holes"),
    ("graphics", 100, "detail_level"),
    ("game", 94, "rate_of_fire"),
    ("game", 6, "always_run"),
    ("game", 0, "auto_targeting"),
    ("graphics", 27, "use_action_gamma"),
    ("advanced", 36, "projected_textures"),
    ("advanced", 30, "show_weatherfx"),
    ("advanced", 33, "mip_skip"),
    ("advanced", 99, "texture_filtering"),
    ("advanced", 32, "lod_skip"),
    ("advanced", 37, "retain_gun_models"),
    ("graphics", 98, "video_resolution"),
    ("game", 2, "mouse_look"),
    ("game", 3, "invert_mouse"),
    ("game", 5, "unlimited_practice"),
    ("game", 93, "map_zoom"),
    ("game", 95, "action_display"),
];

/// The original's rows this engine keeps the value of but does not act on: the row stays in the
/// disabled look (see `inert`) and shows what is kept, which DETAIL LEVEL's presets write.
/// None now.
pub const STORED: [(&str, i64, &str); 0] = [];

/// What each DETAIL LEVEL (low, medium, high) writes, as the original's presets do: the setting, then its value at each level. BulletNumber's 30, 100 and
/// 250 are rounded down to the slider's step by the ADVANCED page's refresh, which `detail_preset`
/// does.
pub const DETAIL_PRESETS: [(&str, [f32; 3]); 14] = [
    ("r_fog", [0.0, 1.0, 1.0]),
    ("show_weatherfx", [0.0, 1.0, 1.0]),
    ("character_shadows", [0.0, 1.0, 1.0]),
    ("projected_textures", [0.0, 1.0, 1.0]),
    ("bullet_holes", [30.0, 100.0, 250.0]),
    ("particle_fountains", [4.0, 8.0, 12.0]),
    ("retain_gun_models", [0.0, 1.0, 1.0]),
    // The same at every level
    ("r_sky", [1.0; 3]),
    ("lod_skip", [0.0; 3]),
    ("mip_skip", [0.0; 3]),
    ("darkmaps", [0.0; 3]),
    ("r_dynamiclighting", [1.0; 3]),
    ("texture_filtering", [1.0; 3]),
    ("antialiased_fonts", [1.0; 3]),
];

/// The switch that is turned with `name`, to the same side: MORE HUNT TERRORISTS brings the fire teams with it, as so many
/// need more room than the levels' own starting places have. Its own row still turns it alone
pub fn turned_with(name: &str) -> Option<&'static str> {
    (name == "hunt_uncapped").then_some("hunt_teams")
}

/// The settings a DETAIL LEVEL (0 low, 1 medium, 2 high) writes, with their values
pub fn detail_preset(level: usize) -> Vec<(&'static str, f32)> {
    DETAIL_PRESETS.iter().map(|(name, at)| {
        let v = at[level.min(2)];
        // The slider's step: the ring size rounds down to a multiple of 20
        (*name, if *name == "bullet_holes" { Scale::BulletNumber.value(Scale::BulletNumber.level(v)) } else { v })
    }).collect()
}

/// How the original turns a slider's level (0 to 20) into what it stores
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// A sound volume: level x 100 x 0.05, so 0 to 100
    Volume,
    /// Mouse look, as a part of the default: level 10 is the default (2 pi / 720 radians a pixel,
    /// half a degree), level 0 a tenth of it and level 20 ten
    /// times it, in a straight line either side
    Sensitivity,
    /// ActionGammaValue: level x 0.05 x (2.5 - 0.5) + 0.5, so 0.5 to 2.5
    Gamma,
    /// BulletNumber: level x 0.05 x 400, so 0 to 400 in steps of 20; the window shows the level of
    /// a stored number as its number divided by 20, cut off
    BulletNumber,
}

/// The original's mouse look at level 10: 2 pi / 720 radians a pixel
pub const ORIGINAL_SENSITIVITY: f32 = std::f32::consts::TAU / 720.0;

impl Scale {
    /// The level's value in what the original stores; for `Sensitivity`, as a part of the default
    pub fn value(self, level: i32) -> f32 {
        let l = level.clamp(0, 20) as f32;
        match self {
            Scale::Volume => l * 100.0 * 0.05,
            Scale::Sensitivity if l <= 10.0 => 1.0 - (1.0 - 0.1) * (10.0 - l) * 0.1,
            Scale::Sensitivity => (10.0 - 1.0) * (l - 10.0) * 0.1 + 1.0,
            Scale::Gamma => l * 0.05 * 2.0 + 0.5,
            Scale::BulletNumber => (l * 0.05 * 400.0).trunc(),
        }
    }

    /// The level nearest a stored value (BulletNumber's: the number over 20, cut off)
    pub fn level(self, v: f32) -> i32 {
        if self == Scale::BulletNumber {
            return ((v / 400.0 * 20.0) as i32).clamp(0, 20);
        }
        (0..=20).min_by(|a, b| (self.value(*a) - v).abs().total_cmp(&(self.value(*b) - v).abs())).unwrap_or(10)
    }
}

/// What the original stores for each option, by the control's id, as its registry value's name:
/// the field the options handler writes for the control, named by
/// the settings loader, which reads the same field by that name. A name starting with `!` is the other way round (the force feedback pair).
pub const ORIGINAL_TOGGLES: &[(i64, &str)] = &[
    (0, "AutoTarget"), (1, "GoreOn"),
    // MOUSE LOOK (2) and INVERT MOUSE (3) live in the key map object,
    // which the key map file fills; the registry's InvertMouse is shown
    (3, "InvertMouse"),
    (4, "RecordMission"), (5, "UnlimitedPractice"), (6, "AlwaysRun"),
    (7, "UseForceFeedbackMouse"), (8, "!UseForceFeedbackMouse"),
    (13, "DisableDefaultPrimaryItems"), (14, "DisableDefaultSecondaryItems"), (15, "DisableDefaultSpecialItems"), (16, "DisableDefaultUniformItems"),
    (17, "MasterSoundOn"), (18, "AmbientSoundOn"), (19, "GunshotSoundOn"), (20, "FootstepSoundOn"), (21, "RadioChatterSoundOn"), (22, "UISoundOn"),
    (23, "ActionMusicOn"), (24, "CDMusicOn"), (25, "UseMaxSounds"),
    (26, "SoftwareOnly"), (27, "UseActionGamma"), (28, "ShowTooltips"),
    (29, "ShowFog"), (30, "ShowWeatherFX"), (31, "ShowSky"), (32, "LODSkip"), (33, "MIPSkip"), (34, "DynamicLighting"),
    (35, "CharacterShadows"), (36, "ProjectedTextures"), (37, "RetainGunModels"),
];

/// The sliders, by their left arrow's id: the value, and how the level is stored in it
pub const ORIGINAL_SLIDERS: &[(i64, &str, Scale)] = &[
    (55, "MouseRadiansPerPixel", Scale::Sensitivity),
    (57, "MasterSoundVolume", Scale::Volume), (59, "AmbientSoundVolume", Scale::Volume), (61, "GunshotSoundVolume", Scale::Volume),
    (63, "FootstepSoundVolume", Scale::Volume), (65, "RadioChatterSoundVolume", Scale::Volume), (67, "UISoundVolume", Scale::Volume),
    (69, "ActionMusicVolume", Scale::Volume),
    (71, "ActionGammaValue", Scale::Gamma),
];

/// The dropdowns' values: the map zoom stores the value its choice stands for (the table
/// MAP_ZOOMS), VIDEO RESOLUTION (98) its text, the others the choice's number
pub const ORIGINAL_DROPDOWNS: &[(i64, &str)] = &[
    (93, "PreferredMapZoom"), (94, "PreferredRateOfFire"), (95, "PreferredActionDisplay"),
    (98, "VideoResolution"), (99, "TextureFiltering"), (100, "DetailLevel"),
];
pub const MAP_ZOOMS: [f32; 5] = crate::map_view::ZOOM_CHOICES;

/// The scale a setting the original's sliders set follows: the original's own where it is the
/// same thing (mouse look against its default, the 3D world's gamma, the action music's volume as
/// a part of 100); None, a straight line over the setting's range
fn wired_scale(cvar: &str) -> Option<Scale> {
    match cvar {
        "sensitivity" => Some(Scale::Sensitivity),
        "gamma" => Some(Scale::Gamma),
        "bullet_holes" => Some(Scale::BulletNumber),
        "music_volume" | "master_sound_volume" | "ambient_sound_volume" | "gunshot_sound_volume" | "footstep_sound_volume" | "radio_sound_volume" | "shell_sound_volume" => Some(Scale::Volume),
        _ => None,
    }
}

/// The level (0 to 20) a slider of the setting `cvar` shows for its `value`, the setting's range and
/// default given: by the original's scale where it has one (`wired_scale`), else in a straight line
/// over the range
pub fn slider_level(cvar: &str, value: f32, min: f32, max: f32, default: f32) -> i32 {
    match wired_scale(cvar) {
        Some(Scale::Sensitivity) => Scale::Sensitivity.level(value / default.max(1e-6)),
        Some(Scale::Volume) => Scale::Volume.level(value * 100.0),
        Some(sc) => sc.level(value),
        None if reversed(cvar) => (((max - value) / (max - min).max(1e-6)) * 20.0).round().clamp(0.0, 20.0) as i32,
        None => (((value - min) / (max - min).max(1e-6)) * 20.0).round().clamp(0.0, 20.0) as i32,
    }
}

/// The value a slider of the setting `cvar` sets at `level` (held to 0 to 20), the setting's range and
/// default given
pub fn slider_value(cvar: &str, level: i32, min: f32, max: f32, default: f32) -> f32 {
    let level = level.clamp(0, 20);
    let scale = wired_scale(cvar);
    // A setting whose least is open (above it, not at it) stops a step in
    let step = (max - min) / 20.0;
    let v = match scale {
        Some(Scale::Sensitivity) => default * Scale::Sensitivity.value(level),
        Some(Scale::Volume) => Scale::Volume.value(level) / 100.0,
        Some(sc) => sc.value(level),
        None if reversed(cvar) => max - (max - min) * level as f32 / 20.0,
        None => min + (max - min) * level as f32 / 20.0,
    };
    // The original's scales are inside these settings' ranges (sensitivity's notch 0 is a
    // tenth of its default, above its open least), so they are only kept in it; a
    // straight-line slider's notch 0 stops a little above an open least
    match scale {
        Some(_) => v.clamp(min, max),
        None => v.max(min + if level == 0 { step * 0.05 } else { 0.0 }).min(max),
    }
}

/// A setting whose slider reads the other way from its value: the aim zoom's value is the part of
/// the view left (1 for none), so the bar's left end is that 1 and growing to the right narrows it
fn reversed(cvar: &str) -> bool {
    cvar == "aim_fov_scale"
}

/// The additions on the SOUND and JOYSTICK pages, in their empty rows (par+: rate_of_fire, sound, pad_pointer): the page, the
/// row (counted from its first, MASTER SOUND), the cvar and its line. A row without a line is a
/// control set into one of the original's rows: the menu music volume's slider beside MENU MUSIC.
pub const PAGE_EXTRAS: [(&str, i32, &str, &str); 7] = [
    ("sound", 6, "room_echo_level", "ROOM ECHO LEVEL"),
    ("sound", 8, "music_mission", "MISSION MUSIC"),
    ("sound", 9, "menu_music_volume", ""),
    ("sound", 10, "sound_soft_edge", "SOUNDS EASE OUT AT THEIR EDGE"),
    ("sound", 12, "sound_doppler", "DOPPLER SHIFT"),
    ("sound", 13, "room_reverb_fade", "ROOM ECHO FADES BETWEEN ROOMS"),
    // par+: pad_pointer
    ("joystick", 1, pointer::CVAR, "RIGHT STICK MOVES A POINTER IN MENUS"),
];

/// The pixels between the bullet holes' number and the slider's left arrow
const HOLE_COUNT_GAP: f32 = 4.0;

/// The lowest a dropdown's open list may reach on the grid: just inside the options panel's frame
const DROPDOWN_BOTTOM: f32 = 448.0;

/// The step between the rows of our tabs, the height of the original's row frames
const ROW_PITCH: i32 = 20;

/// The least gap left between our last tab and the button below the tab column (MAIN MENU)
const TAB_CLEARANCE: i32 = 3;

/// The step down the tab column between `n` tabs of ours, `tab_h` high, placed after the
/// original's last at `after`: the column's own `pitch`, or less so that the last ends by `limit`.
/// An error (with the step that would be needed) when they could only fit by overlapping each other.
fn our_tab_step(after: i32, pitch: i32, tab_h: i32, limit: i32, n: i32) -> Result<i32, i32> {
    let step = pitch.min((limit - tab_h - after).div_euclid(n.max(1)));
    if step >= tab_h { Ok(step) } else { Err(step) }
}

/// The id the extra tabs' widgets start from
const EXTRA_ID: i64 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Normal,
    Highlighted,
    Pressed,
    Disabled,
}

/// Whether the menus put a button's word at its left; it is centred otherwise
fn words_left(w: &Widget) -> bool {
    w.text_offset.first() == Some(&0)
}

/// A button strip's frame, the first that fits: disabled, the fourth picture; held with the pointer on
/// it, the second; under the pointer, the third (a check box shows its mark there); at rest the first,
/// a lit check box the second
fn button_frame(look: Look, check_box: bool, on: bool) -> u32 {
    match look {
        Look::Disabled => 3,
        Look::Pressed => 1,
        Look::Highlighted if !check_box => 2,
        _ => on as u32,
    }
}

/// The options window, open over a screen
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub page: String,
    /// The original's toggles and sliders not wired to a setting keep their own state here
    toggles: HashMap<i64, bool>,
    levels: HashMap<i64, i32>,
    picks: HashMap<i64, usize>,
    /// The dropdown open, and the choice the focus is on in it
    open: Option<(usize, usize)>,
    /// The first choice the open dropdown shows, when its list is longer than the window has room for
    open_top: usize,
    /// The screen's widget that had the focus when the window opened, which has it again after
    return_focus: Option<usize>,
    ours: our_pages::OurState,
}

/// A slider: the bitmap of its levels and its two arrows
#[derive(Clone, Debug, PartialEq)]
struct Slider {
    bitmap: usize,
    left: usize,
    right: usize,
}

/// The tops of EXECUTE's filled boxes: MISSION DETAILS and the objectives' text box
const EXEC_FILLED_Y: [i32; 2] = [65, 268];

/// The planning pages in the order the original's bottom bar steps through them

/// Planning's tracks, the first to the last, and the two BRIEFING's forward plays
const BRIEFING_TRACKS: (u32, u32) = (7, 8);

/// What BRIEFING's back arrow asks about
const CANCEL_MISSION: &str = "planning_cancel";

pub const PLANNING_PAGES: [&str; 7] = ["planning_briefing", "planning_intel", "planning_roster", "planning_kit", "planning_team", "planning_plan", plan_pages::EXECUTE];

/// Where a screen is among the planning pages
fn planning_page(screen: &str) -> Option<usize> {
    PLANNING_PAGES.iter().position(|p| *p == screen)
}

/// The start of the state the launcher's PLAN opens the menus on: `launcher_plan:MISSION:DIFFICULTY:TERRORISTS or -:0
/// or 1 (watch):PLAN FILE`
pub const LAUNCHER_PLAN: &str = "launcher_plan:";

/// A planning the launcher's PLAN opened
#[derive(Clone, Debug, PartialEq)]
pub struct LauncherPlan {
    pub mission: String,
    pub difficulty: crate::mission::Difficulty,
    /// The terrorists chosen in the launcher, for a mission that takes a count
    pub terrorists: Option<u32>,
    /// WATCH ticked in the launcher
    pub watch: bool,
    /// The plan handed over; planning's edited plan goes back into it
    pub file: PathBuf,
}

impl LauncherPlan {
    /// The state that opens it: the file last, as its path may hold the separator
    pub fn state(&self) -> String {
        let level = format!("{:?}", self.difficulty).to_lowercase();
        let terrorists = self.terrorists.map_or_else(|| "-".to_string(), |n| n.to_string());
        format!("{LAUNCHER_PLAN}{}:{level}:{terrorists}:{}:{}", self.mission, u8::from(self.watch), self.file.display())
    }

    fn parse(state: &str) -> Option<LauncherPlan> {
        let mut parts = state.strip_prefix(LAUNCHER_PLAN)?.splitn(5, ':');
        let mission = parts.next()?.to_string();
        let difficulty = crate::mission::Difficulty::parse(parts.next()?)?;
        let terrorists = parts.next()?.parse().ok();
        let watch = parts.next()? == "1";
        let file = PathBuf::from(parts.next()?);
        Some(LauncherPlan { mission, difficulty, terrorists, watch, file })
    }
}

pub struct Shell {
    pub menus: Menus,
    pub tables: Tables,
    pub content: Content,
    pub assets: Assets,
    /// The screen shown: main_menu, custom_mission, training or credits
    pub screen: String,
    /// The plan the planning pages share, once a mission's pages are entered
    pub planner: Option<crate::plan::planner::Planner>,
    /// The most operatives the planned mission takes on its ROSTER page
    pub(super) roster_limit: usize,
    /// The planning pages are a training course's
    pub(super) training_play: bool,
    /// ROSTER's ADD not yet dimmed by a pick in the list
    pub(super) roster_add_lit: bool,
    /// Planning's music: the generator its tracks are drawn with, and BRIEFING's track played last
    music_seed: u64,
    /// The CD track last asked to play and not stopped since, and the one stopped last
    pub(crate) cd_playing: Option<u32>,
    pub(crate) cd_last: Option<u32>,
    /// The picked course's pictures on a training page that places what it paints, and the course
    course_pictures: campaign_ui::Pictures,
    course_shown: Option<(usize, usize)>,
    /// The BRIEFING and INTEL pages' own state for this planning session
    pub brief: brief_pages::Pages,
    /// The mission's default plan (HQ's), which the question after INTEL loads on YES
    pub hq_default: Option<PathBuf>,
    /// The planning the launcher asked for: leaving it ends the menus
    pub launcher_plan: Option<LauncherPlan>,
    /// He has been told that the plan cannot be given back: leaving again leaves without it
    plan_loss_told: bool,
    /// Where the milestone plan is written (our user data folder when None)
    pub plan_root: Option<PathBuf>,
    /// The kit page's lists, read from the kit files the first time the page is drawn
    pub kit_cat: std::cell::OnceCell<kit_page::Catalogue>,
    /// The operative selected on the kit page, by place in the plan's roster
    pub kit_selected: usize,
    /// The list a slot of the kit page opened, while one is open
    pub kit_open: Option<kit_page::Open>,
    /// What the pad's or the keys' focus is on among the kit page's rows and slots
    pub kit_focus: Option<kit_page::Target>,
    /// The window of the user kits' ten slots (save or load), while it is open
    pub kit_window: Option<kit_page::UserKitWindow>,
    /// The EXECUTE page: WATCH MODE ticked, and what the focus is on among its boxes
    pub exec_watch: bool,
    /// The first row the EXECUTE page's objectives box shows
    exec_top: usize,
    /// The pointer's button is down
    mouse_down: bool,
    /// The part of a row the pad pointer's edge scroll has not yet made a whole one
    pointer_rest: f32,
    /// The PLAN page's map (read from the level when the page is first shown), the team the page
    /// has selected, whether the left panel and the map controls are open (commands 4 and 5), and
    /// the map size's switch (command 3)
    pub plan_map: Option<plan_map::PlanMap>,
    pub plan_map_tried: bool,
    /// The PLAN page has not been opened yet in this planning session (its first open selects the
    /// team's first waypoint)
    pub plan_first_open: bool,
    /// What this planning's recon signs are drawn by
    pub plan_recon_seed: u64,
    /// A proof or check run (hidden window): the restore states may use their proof-only steps
    pub proof_mode: bool,
    /// The way finder for the map's route points (made from the level when first wanted; the
    /// proofs put their own) and whether it was tried
    pub plan_router: Option<Box<dyn crate::plan::edit::Router>>,
    pub plan_router_tried: bool,
    /// The map itself has the focus (the pad and the keys add a waypoint at the middle of the view)
    pub plan_map_focus: bool,
    pub plan_team: usize,
    pub plan_left: bool,
    /// The orders file of the plan the pages hold
    pub plan_carried: crate::plan::orders_file::Carried,
    pub plan_controls: bool,
    /// The PLAN page's ROSTER tab: the member picked in each team's list, and the focused row
    pub plan_roster_pick: [usize; 4],
    pub plan_roster_focus: Option<usize>,
    /// The PLAN page's RECON tab: display toggles (hostages, terrorists, landmarks, legend), active row, legend index (0..29)
    pub plan_recon_on: [bool; 4],
    pub plan_recon_row: usize,
    pub plan_recon_idx: [usize; 3],
    pub plan_legend: usize,
    pub plan_big: bool,
    /// Map controls position: false = bottom, true = top
    pub plan_controls_top: bool,
    /// A held map button the pad's or the keys' confirm keeps down, by id
    pad_hold: Option<i64>,
    /// The map button the mouse's press holds, until its release
    mouse_hold: Option<i64>,
    /// The kit page's outline button the mouse holds down, by its rectangle
    kit_held: Option<[f32; 4]>,
    /// The planning map's keys held down (rotate, move, zoom, tilt)
    plan_keys: plan_map::Held,
    pub exec_focus: Option<plan_pages::Part>,
    /// The LOAD/SAVE MISSION PLAN window, while it is open
    pub plan_win: Option<plan_pages::PlanWindow>,
    /// The player's saved plan being worked on, by name (`plan_names`); none: a new one, or not the player's own
    pub plan_worked: Option<String>,
    /// The setting `plan_names` for this shell alone; none: as the process has it
    pub plan_names: Option<bool>,
    /// The EXECUTE page's sweeping lamp
    pub lamp: plan_pages::Lamp,
    /// The operatives the roster page offers, read from the actor files when first wanted
    pub roster_ops: std::cell::OnceCell<Vec<roster_page::Operative>>,
    /// The operative selected on the roster page, by place in that list, and its open tab
    pub roster_sel: usize,
    pub roster_tab: usize,
    /// The history box's first row, with the operative and tab it was set for (another one starts at the top)
    pub roster_top: (usize, usize, usize),
    /// The portrait tile picked on the roster page (REMOVE shows, ADD hides), else the list's row is
    pub roster_tile: Option<usize>,
    /// A campaign mission's roster modifiers, when the pages were entered for one
    pub roster_mods: Option<roster_page::Modifiers>,
    /// The member picked in the team page's left list, and the one picked in a team's box (both by
    /// place in the plan's roster)
    pub team_left: Option<usize>,
    pub team_box: Option<usize>,
    /// What the focus is on among the roster page's tiles and the team page's rows and members
    pub plan_focus: Option<roster_page::Target>,
    /// On a page with tabbed panels (the planning page), the open tab
    pub panel: String,
    pub options: Option<Options>,
    /// The REMAP KEYS window, over the options window
    pub remap: Option<remap::Remap>,
    /// The keys as they are bound
    pub keys: remap::Keys,
    /// The MODS page's lists
    pub mods: mods_page::ModsPage,
    /// The campaign whose set of mods the engine searches, from its screen to the main menu
    pub campaign: Option<String>,
    /// The CAMPAIGN screen's lists and name entry, while it is open
    pub camp: Option<campaign_ui::CampScreen>,
    /// CUSTOM MISSION's locked levels and cheat keys
    pub locks: custom_locks::Locks,
    ratings: custom_locks::Ratings,
    /// Puts the loading screen before planning on the display, when there is one to put it on
    pub load_screen: Option<planning_load::LoadScreen>,
    /// A headless run or a card's: the player's own files are neither read, written nor deleted
    pub hands_off: bool,
    /// Return (or the pad's confirm) is down since it last acted
    return_down: bool,
    /// The help window's text, wrapped once for each opening
    help_lines: std::cell::OnceCell<Vec<String>>,
    /// Where the campaign files are written (the user data folder when None)
    pub camp_dir: Option<PathBuf>,
    /// The campaign mission being planned or played, and its saved roster
    pub camp_play: Option<campaign_ui::CampPlay>,
    /// A launcher's campaign play state asked for watch mode (`campaign:watch:`), for the start it makes
    pub camp_watch: bool,
    pub camp_saved: Option<Vec<crate::campaign_save::RosterEntry>>,
    /// A one-shot mission's five kit files, as its record names them; none for any other mission
    pub(super) record_kits: Option<[String; 5]>,
    /// The pack and campaign folder the campaign screen opens on when a game or planning sends the shell back to it
    pub camp_back: Option<(String, String)>,
    /// The results are of a game started from a campaign mission (`Some(true)`) or a practice of one (`Some(false)`)
    pub results_campaign: Option<bool>,
    /// The results shown are of a course played from its plan file
    pub results_plan_course: bool,
    /// The results window shown over the campaign screen by VIEW RESULTS, and whether the record says it was won
    pub results_view: Option<bool>,
    pub results_row: Option<usize>,
    /// Where the results file of a single mission goes; none where none is written
    pub results_log: Option<std::path::PathBuf>,
    /// The difficulty of the results shown: 0 easy, 1 medium, 2 hard
    pub results_difficulty: usize,
    /// This debriefing's results file has been written
    results_logged: bool,
    /// How many times the game's files were read again (a mod switched, a campaign picked): what
    /// draws the shell's art makes it again when this changes
    pub reloaded: u32,
    /// The `gamedata::changes` count the files were read at: a language or reticle set chosen
    /// since (or an install, mods or campaign changed elsewhere) has the shell read them again
    pub data_epoch: u64,
    /// A note over the screen until confirmed (what is not built yet)
    pub message: Option<String>,
    /// The line saying an F2 dump was saved, and the menus' time it shows until (a developer aid
    /// drawn over the menus, not part of their art)
    debug_notice: Option<(String, f32)>,
    /// The widget with the focus, by its place in the active screen's widgets
    pub focus: Option<usize>,
    /// The pad or the keys moved or used the focus since the pointer last moved: the help line then names the focused
    /// button as well as the one under the pointer, for the controllers
    pub steered: bool,
    pressed: Option<usize>,
    pointer: [f32; 2],
    /// Seconds since the shell began, and since this screen did
    pub time: f32,
    pub screen_time: f32,
    pub cm_type: usize,
    pub cm_level: usize,
    pub cm_difficulty: usize,
    pub terrorists: u32,
    /// Where CUSTOM MISSION's choices are kept from one start of the program to the next; none: not kept
    pub cm_store: Option<PathBuf>,
    /// The type, level, difficulty and terrorists the game came back to CUSTOM MISSION with
    cm_back: Option<[usize; 4]>,
    /// CUSTOM MISSION's picture box
    cm_pictures: campaign_ui::Pictures,
    /// The levels' own limits, read when first wanted
    cm_caps: std::cell::OnceCell<crate::custom_levels::Caps>,
    /// The help window is up: the focus it came from
    help_from: Option<Option<usize>>,
    /// The mod last picked in either list of the MODS page
    help_mod: Option<String>,
    pub tr_group: usize,
    pub tr_course: usize,
    /// Each list's first row shown, by the list's place in its screen
    scroll: HashMap<(String, usize), usize>,
    /// The scroll bar press under way, and where a dragged thumb was left (screen, bar, row, place)
    bar_use: Option<scrollbar::Use>,
    bar_thumb: Option<(String, scrollbar::Key, usize, f32)>,
    pub slide: usize,
    slide_time: f32,
    /// The credits were opened for the launcher with its return to the launcher (`--shell-return credits
    /// --exit-after`): their end ends the program (the launcher shows again)
    pub credits_end_quits: bool,
    /// The part of a wheel turn not yet a whole step (a fine-grained wheel or a touchpad sends a
    /// notch as several small turns)
    wheel_rest: f32,
    pub cvars: HashMap<String, Cvar>,
    /// The original's own settings (the Wine prefix's registry), for the options we have no setting for
    pub registry: HashMap<String, crate::winreg::RegValue>,
    /// The options window's widgets: the toml's, then our tabs'
    options_widgets: Vec<Widget>,
    effects: Vec<Effect>,
    /// What of the grid the display shows (left, top, width, height): more than the grid where
    /// it is wider or taller (the bars beside it), which a centred window's backdrop covers
    pub view: [f32; 4],
    /// A centred screen's widgets at their places, and its background's top left
    placed: Vec<Widget>,
    origin: [i32; 2],
    /// The quick menu's yes/no window, while it asks
    pub prompt: Option<Prompt>,
    /// The options window was opened from the quick menu: closing it goes back to the mission
    game_options: bool,
    /// The options page the player left the pause menu's window on
    last_page: Option<String>,
    /// Each setting's Stock, as the console takes it
    pub stock: HashMap<String, String>,
    /// The display's size in pixels
    pub framebuffer: [i32; 2],
    /// The video mode the game draws the strip in, which the host says
    pub strip_mode: [u32; 2],
    /// The values left in each HUD LOOK, kept while the game runs
    looks: std::sync::Arc<std::sync::Mutex<our_pages::KeptLooks>>,
    /// A mission runs under the menus, so that the options can show its frame
    pub in_mission: bool,
    /// The pad in use, whose names the notes give its buttons (None: the keyboard's keys)
    pub pad_labels: Option<crate::testrun_keys::PadLabels>,
    /// Draw the pointer's arrow (the original draws its own; the system's is hidden), once the
    /// pointer has moved over the window
    pub cursor: bool,
    pointer_seen: bool,
    /// In a game the quick menu's backdrop is drawn apart, over the HUD (`draw_backdrop`)
    pub backdrop_apart: bool,
    /// The mission's results, while they show (the debriefing, or STATUS DISPLAY in a game)
    pub debrief: Option<debrief::Debrief>,
    /// The men of the campaign's roster who came into the mission fatigued, by name
    pub results_tired: Vec<String>,
    /// The men of the campaign's roster who came into the mission with a wound, by name
    pub results_wounded: Vec<String>,
    /// How the results' table stands
    table: debrief::Table,
    /// The results CONTINUE closed on its way out of the game: leaving the quick menu clears `debrief`, and the
    /// campaign's save after a won mission is made from these
    pub continued: Option<debrief::Debrief>,
    /// The movie playing over the screen, and how many have been started
    movies: Option<movie::Movies>,
    pub movies_off: bool,
    /// The program ends when the movies do
    quit_after_movies: bool,
    /// The pointer moved while a movie played
    moved_under_movie: bool,
    movie_serial: u32,
    /// The mission the results are of was the campaign's last: a win shows the end movie
    pub campaign_ends: bool,
    /// The credits showing follow the campaign's end: the final movie follows them
    final_movie_due: bool,
    /// The selection window open over the results, its widgets placed, and its choices
    pub choice: Option<debrief::Choice>,
    /// The custom mission's wins by mission and difficulty, whose medals its level list shows
    pub rewards: rewards::Rewards,
    /// What the last input moved: the pointer or the focus (none yet: no tip)
    tip_by: Option<TipBy>,
    tip: Tip,
}

/// What a tip follows: the control under the pointer, or the one with the focus
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TipBy {
    Pointer,
    Focus,
}

/// The control whose tip is due (what has the keys, its page, and the control's place there),
/// the time it was come onto, and where its tip went when it showed
#[derive(Clone, Debug, Default, PartialEq)]
struct Tip {
    target: Option<(String, String, usize)>,
    since: f32,
    at: Option<[f32; 2]>,
}

fn rect_of(w: &Widget, assets: &Assets, tables: &Tables) -> [f32; 4] {
    let (x, y) = (w.x as f32, w.y as f32);
    if w.w > 0 && w.h > 0 {
        return [x, y, w.w as f32, w.h as f32];
    }
    if let Some((bw, bh)) = w.bitmap.as_deref().and_then(|b| assets.bitmap_size(b)) {
        return [x, y, bw as f32, (bh / w.frames.max(1)) as f32];
    }
    // A text button without art: as large as its text
    let text = w.text_key.as_deref().map(|k| tables.text(k)).unwrap_or_default();
    let font = w.font.as_deref().unwrap_or("DEFAULT");
    [x, y, assets.text_width(font, w.char_gap, &text).max(1.0), assets.text_height(font)]
}

fn contains(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3]
}

impl Shell {
    /// The shell of the game in `root` (the folder with data/, and mods/ when there are), from
    /// its menus file (`Menus::file_for`: a readable one a person made in the cache for the game's
    /// program, else data/menus.toml, else the one the engine made by itself)
    pub fn open(root: &Path) -> Result<Shell, String> {
        let dp = DataPath::open(root);
        let menus = Menus::read(&Menus::file_for(root)).map_err(|e| format!("{e} (rr --make-menus makes it from the game's own program file)"))?;
        if menus.screen("options").is_some_and(|o| o.pages.is_empty()) {
            eprintln!("data/menus.toml has no options pages: it is an older one, so the options window shows every page at once; make it again with rr --make-menus");
        }
        let mut shell = Shell::new(menus, dp);
        shell.looks = our_pages::kept_in_this_run();
        Ok(shell)
    }

    pub fn new(mut menus: Menus, dp: DataPath) -> Shell {
        plan_pages::add_execute_page(&mut menus);
        brief_pages::add_buttons(&mut menus);
        bind::fit(&mut menus);
        campaign_ui::fit_menus(&mut menus);
        let tables = Tables::load(&dp);
        let content = Content::load(&dp, &tables.strings);
        let assets = Assets::new(dp);
        let mut shell = Shell {
            menus,
            tables,
            content,
            assets,
            screen: "main_menu".to_string(),
            planner: None,
            roster_limit: roster_page::MOST_ON_ROSTER,
            training_play: false,
            roster_add_lit: true,
            music_seed: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64) | 1,
            cd_playing: None,
            cd_last: None,
            course_pictures: Default::default(),
            course_shown: None,
            brief: brief_pages::Pages::default(),
            hq_default: None,
            launcher_plan: None,
            plan_loss_told: false,
            plan_root: None,
            kit_cat: std::cell::OnceCell::new(),
            kit_selected: 0,
            kit_open: None,
            kit_focus: None,
            kit_window: None,
            exec_watch: false,
            exec_top: 0,
            mouse_down: false,
            pointer_rest: 0.0,
            plan_map: None,
            plan_map_tried: false,
            plan_first_open: true,
            plan_recon_seed: 0,
            steered: false,
            proof_mode: false,
            plan_router: None,
            plan_router_tried: false,
            plan_map_focus: false,
            plan_team: 0,
            plan_left: true,
            plan_carried: Default::default(),
            plan_controls: true,
            plan_roster_pick: [0; 4],
            plan_roster_focus: None,
            plan_recon_on: [true; 4],
            plan_recon_row: 0,
            plan_recon_idx: [0; 3],
            plan_legend: 0,
            plan_big: false,
            plan_controls_top: false,
            pad_hold: None,
            mouse_hold: None,
            kit_held: None,
            plan_keys: plan_map::Held::default(),
            exec_focus: None,
            plan_win: None,
            plan_worked: None,
            plan_names: None,
            lamp: plan_pages::Lamp::default(),
            roster_ops: std::cell::OnceCell::new(),
            roster_sel: 0,
            roster_tab: 0,
            roster_top: (0, 0, 0),
            roster_tile: None,
            roster_mods: None,
            team_left: None,
            team_box: None,
            plan_focus: None,
            panel: String::new(),
            options: None,
            remap: None,
            keys: remap::Keys::default(),
            message: None,
            debug_notice: None,
            focus: None,
            pressed: None,
            pointer: [-1.0, -1.0],
            time: 0.0,
            screen_time: 0.0,
            cm_type: 2,
            cm_level: 0,
            cm_difficulty: 0,
            terrorists: TERRORISTS.2,
            cm_store: None,
            cm_back: None,
            cm_pictures: Default::default(),
            cm_caps: std::cell::OnceCell::new(),
            help_from: None,
            help_mod: None,
            tr_group: 0,
            tr_course: 0,
            scroll: HashMap::new(),
            bar_use: None,
            bar_thumb: None,
            slide: 0,
            slide_time: 0.0,
            credits_end_quits: false,
            wheel_rest: 0.0,
            cvars: HashMap::new(),
            registry: HashMap::new(),
            mods: mods_page::ModsPage::default(),
            campaign: None,
            camp: None,
            camp_dir: None,
            locks: Default::default(),
            ratings: Default::default(),
            load_screen: None,
            hands_off: false,
            return_down: false,
            help_lines: Default::default(),
            camp_play: None,
            camp_watch: false,
            camp_saved: None,
            record_kits: None,
            camp_back: None,
            results_campaign: None,
            results_plan_course: false,
            results_view: None,
            results_row: None,
            results_log: None,
            results_difficulty: 0,
            results_logged: false,
            reloaded: 0,
            data_epoch: crate::gamedata::changes(),
            options_widgets: Vec::new(),
            effects: Vec::new(),
            view: [0.0, 0.0, GRID[0], GRID[1]],
            placed: Vec::new(),
            origin: [0, 0],
            prompt: None,
            game_options: false,
            last_page: None,
            stock: HashMap::new(),
            framebuffer: [640, 480],
            strip_mode: [640, 480],
            looks: Default::default(),
            in_mission: false,
            pad_labels: None,
            cursor: false,
            pointer_seen: false,
            backdrop_apart: false,
            debrief: None,
            results_tired: Vec::new(),
            results_wounded: Vec::new(),
            table: debrief::Table::default(),
            continued: None,
            movies: None,
            movies_off: false,
            quit_after_movies: false,
            moved_under_movie: false,
            movie_serial: 0,
            campaign_ends: false,
            final_movie_due: false,
            choice: None,
            rewards: rewards::Rewards::default(),
            tip_by: None,
            tip: Tip::default(),
        };
        shell.options_widgets = shell.build_options_widgets();
        shell.goto("main_menu");
        shell
    }

    /// What the shell asks for since the last call
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    // ------------------------------------------------------------------ screens

    pub fn goto(&mut self, screen: &str) {
        // A game without the custom mission screen comes back to its campaign page
        let screen = if screen == "custom_mission" && self.menus.screen(screen).is_none() { campaign_ui::SCREEN } else { screen };
        // The credits opened for the launcher end the program when they end (the launcher shows again)
        if self.credits_end_quits && self.screen == "credits" && screen == "main_menu" {
            self.effects.push(Effect::Quit);
            return;
        }
        if self.menus.screen(screen).is_none() {
            self.message = Some(format!("{screen}: not in menus.toml"));
            return;
        }
        // The launcher's planning left, by whatever way: the plan goes back and the menus end
        if self.launcher_plan.is_some() && planning_page(screen).is_none() && planning_page(&self.screen).is_some() {
            if self.keep_launcher_plan() {
                self.effects.push(Effect::Quit);
            }
            return;
        }
        // The main menu turns every campaign mod on again, whatever campaign was played
        if screen == "main_menu" && self.campaign.take().is_some() {
            self.switch_play(crate::gamedata::Play::Menus);
        }
        let from = std::mem::replace(&mut self.screen, screen.to_string());
        // Credits left early, or left and opened again, have no movie after them
        self.final_movie_due = false;
        // The map keys held when the PLAN page loses the page are let go: the original kept such a
        // pan held (a defect of it, fixed here) and the map moved again when the page came back
        if from == "planning_plan" && screen != from {
            self.plan_keys = plan_map::Held::default();
            self.pad_hold = None;
            self.mouse_hold = None;
        }
        // A campaign's mission and roster are kept only while its planning pages and screen are the ones shown
        if planning_page(screen).is_none() && screen != campaign_ui::SCREEN {
            self.camp_play = None;
            self.camp_saved = None;
        }
        // Leaving the planning pages ends the session: the next START is a new one
        if planning_page(screen).is_none() && planning_page(&from).is_some() {
            self.planner = None;
            self.training_play = false;
            // Back in the menus: their track again (the main menu starts its own below)
            if screen != "main_menu" {
                self.play_menu_music();
            }
        }
        // Planning has its own tracks: one of them by chance, over and over
        if planning_page(screen).is_some() && planning_page(&from).is_none() {
            let track = crate::music::planning_track(&mut self.music_seed);
            self.cd_play(track, true);
        }
        self.brief_left(&from);
        if from == "custom_mission" && screen != from {
            self.keep_custom_choices();
        }
        self.panel = self.menus.screen(screen).and_then(|s| s.default_panel.clone()).unwrap_or_default();
        self.screen_time = 0.0;
        self.focus = None;
        self.pressed = None;
        self.options = None;
        self.prompt = None;
        self.help_from = None;
        self.game_options = false;
        (self.placed, self.origin) = self.place(screen);
        if screen == "planning_plan" {
            self.placed = self.menus.screen(screen).map(|s| s.widgets.clone()).unwrap_or_default();
            self.apply_plan_view_shift();
        }
        match screen {
            // Main menu: CD track 02, looped; it goes on from the pages that leave it playing
            "main_menu" => {
                if self.cd_playing != Some(self.menu_track()) {
                    self.play_menu_music();
                }
            }
            "custom_mission" => self.cm_opened(),
            "training" => self.course_shown = None,
            campaign_ui::SCREEN => self.camp_enter(),
            "planning_plan" => self.plan_page_opened(),
            // BRIEFING stops the music each time it is shown
            "planning_briefing" => {
                self.cd_stop();
                self.brief_shown(0)
            }
            "planning_intel" => self.brief_shown(1),
            // Credits: track 06 for the whole sequence
            "credits" => {
                self.slide = 0;
                self.slide_time = 0.0;
                self.cd_play(self.music_of("credits").unwrap_or(6), true);
            }
            _ => {}
        }
        self.focus = self.default_focus();
        self.kit_open = None;
        self.kit_window = None;
        self.kit_focus = None;
        self.plan_focus = None;
        self.plan_roster_focus = None;
        self.exec_focus = None;
        self.exec_top = 0;
        // The page shows its team again, so its WATCH MODE box does too (the original leaves it ticked)
        if screen == plan_pages::EXECUTE {
            // The launcher's planning shows its WATCH box as the launcher has it
            self.exec_watch = self.launcher_plan.as_ref().is_some_and(|p| p.watch);
        }
        self.plan_win = None;
        self.lamp = plan_pages::Lamp::default();
        // The kit page starts on the selected operative's row
        if screen == "planning_kit" {
            self.focus = None;
            self.kit_focus = Some(kit_page::Target::Row(self.kit_pick()));
        }
        // The roster page starts on its list's row
        if screen == "planning_roster" {
            self.roster_tile = None;
            self.roster_add_lit = true;
        }
        // The team page starts with the left list on a member on no team, else on none
        if screen == "planning_team" {
            self.focus = None;
            let ok = |m: &Option<usize>, s: &Self| m.is_some_and(|k| s.plan_members().get(k).is_some());
            if !ok(&self.team_left, self) || self.team_left.is_some_and(|k| (0..roster_page::TEAMS as i32).contains(&self.plan_members()[k].team)) {
                self.team_left = self.planner.as_ref().and_then(|p| roster_page::next_unassigned(&p.plan));
            }
            if !ok(&self.team_box, self) {
                self.team_box = None;
            }
            self.plan_focus = self.team_pick().map(roster_page::Target::Row);
        }
    }

    /// The game's files read again: the search path as the engine has it now (a mod switched, a
    /// campaign picked), the texts and colours, the lists the screens hold, and the art
    pub fn reload_data(&mut self) {
        let root = self.assets.dp.root.clone();
        let play = self.campaign.as_deref().map_or(crate::gamedata::Play::Menus, crate::gamedata::Play::Campaign);
        let mut dp = DataPath::open_play(&root, play);
        dp.disable_default = self.assets.dp.disable_default;
        self.tables = Tables::load(&dp);
        self.content = Content::load(&dp, &self.tables.strings);
        self.assets = Assets::new(dp);
        self.kit_cat = std::cell::OnceCell::new();
        self.cm_caps = std::cell::OnceCell::new();
        self.roster_ops = std::cell::OnceCell::new();
        self.options_widgets = self.build_options_widgets();
        self.reloaded += 1;
        self.data_epoch = crate::gamedata::changes();
    }

    /// Reads the game's files again when the data view has changed since they were read (a
    /// language or reticle set chosen, an install, mods or campaign switched elsewhere)
    pub fn follow_game_files(&mut self) {
        self.follow_game_files_at(crate::gamedata::changes());
    }

    /// As `follow_game_files`, for the data view's epoch `epoch`: the focus and the lists'
    /// scroll stay where they were across the reload
    pub fn follow_game_files_at(&mut self, epoch: u64) {
        if self.data_epoch != epoch {
            let (focus, scroll) = (self.focus, self.scroll.clone());
            self.reload_data();
            self.focus = focus;
            self.scroll = scroll;
        }
    }

    /// Takes the files as read at the data view's epoch now: for after the startup language and
    /// settings are applied, so they cause no reload
    pub fn mark_files_read(&mut self) {
        self.data_epoch = crate::gamedata::changes();
    }

    /// The campaign screen's choice of a campaign: the whole engine searches that campaign's own
    /// set from now on, and the lists (mission.lst's) are read again. The main menu undoes it.
    pub fn enter_campaign(&mut self, name: &str) {
        self.campaign = Some(name.to_string());
        self.switch_play(crate::gamedata::Play::Campaign(name));
    }

    // The engine's search path follows the screen's set when this shell reads the install in use;
    // the shell's own lists are then read again from it
    fn switch_play(&mut self, play: crate::gamedata::Play) {
        if crate::gamedata::in_use(&self.assets.dp.root) {
            crate::gamedata::set_play(play);
        }
        self.reload_data();
    }

    /// The packs the campaign screen's GAME list shows: the active folders that hold a mission list
    pub fn campaign_names(&self) -> Vec<String> {
        crate::gamedata::campaign_names(&self.assets.dp.root)
    }

    fn menu_track(&self) -> u32 {
        self.music_of("main_menu").unwrap_or(2)
    }

    /// The sound layer did not start the track asked for, so it is not one that plays
    pub fn cd_refused(&mut self, track: u32) {
        if self.cd_playing == Some(track) {
            self.cd_playing = None;
        }
    }

    /// Whether the music options let a CD track be heard
    fn music_audible(&self) -> bool {
        ["music", "menu_music"].iter().all(|c| !matches!(self.cvars.get(*c), Some(Cvar::Bool(false))))
    }

    fn play_menu_music(&mut self) {
        self.cd_play(self.menu_track(), true);
    }

    fn cd_play(&mut self, track: u32, looped: bool) {
        // A track the music options keep silent is not one the player has had
        self.cd_playing = self.music_audible().then_some(track);
        self.effects.push(Effect::Music { track, looped });
    }

    fn cd_stop(&mut self) {
        self.cd_last = self.cd_playing.take();
        self.effects.push(Effect::MusicStop);
    }

    /// Track 7 or 8, once: by chance while no track was stopped before, else never the one stopped
    /// last (after a track below the two the second, after one above them the first)
    fn cd_game_track(&mut self) {
        let (a, b) = BRIEFING_TRACKS;
        let track = match self.cd_last {
            Some(last) if last < a => b,
            Some(last) if last == a => b,
            Some(_) => a,
            None => [a, b][self.music_roll(2) as usize],
        };
        self.cd_play(track, false);
    }

    /// A number below `n`, by chance
    fn music_roll(&mut self, n: u32) -> u32 {
        ((crate::util::next_rng(&mut self.music_seed) >> 32) % u64::from(n)) as u32
    }

    fn music_of(&self, screen: &str) -> Option<u32> {
        self.menus.screen(screen).and_then(|s| s.music).map(|(t, _)| t)
    }

    /// Back to a screen the game was started from, with its choices: what `return_state` wrote
    pub fn restore(&mut self, state: &str) {
        // A trailing `@question` (EXECUTE's question open), `@files` / `@files=NAME` (the plan files'
        // window open, the name typed) goes with any planning page, `@kits` (the user kits' window) with KIT
        // Only those words: an `@` in a file's path (a campaign play state's plan) is part of the path
        let (state, after) = state.rsplit_once('@').filter(|(_, a)| RESTORE_AFTER.contains(&a.split_once('=').map_or(*a, |(k, _)| k))).map_or((state, None), |(s, a)| (s.trim_end_matches(':'), Some(a)));
        self.restore_page(state);
        match after.map(|a| a.split_once('=').unwrap_or((a, ""))) {
            Some(("question", _)) => self.exec_proceed(),
            Some(("kits", _)) => self.kit_open_window(true),
            Some(("view", v)) => self.plan_map_view(v),
            Some(("edit", v)) => self.plan_map_script(v),
            Some(("files", name)) => {
                self.open_plan_window();
                name.chars().for_each(|c| self.typed(c));
            }
            _ => {}
        }
    }

    fn restore_page(&mut self, state: &str) {
        if let Some(handed) = LauncherPlan::parse(state) {
            return self.enter_launcher_plan(handed);
        }
        let parts: Vec<&str> = state.split(':').collect();
        let n = |i: usize| parts.get(i).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        match parts.first().copied() {
            Some("custom_mission") => {
                self.cm_back = Some([n(1), n(2), n(3), n(4)]);
                self.goto("custom_mission");
                // `...:plan`: START pressed, RETRY PLAN's way back
                if parts.get(5) == Some(&"plan") {
                    self.start_chosen();
                }
            }
            // The campaign's credits
            Some("credits") if parts.get(1) == Some(&"final") => {
                self.goto("credits");
                self.final_movie_due = true;
            }
            // `campaign` (the screen as it opens), `campaign:new` or `campaign:new:NAME` (name entry, the name typed), `campaign:branch[:NAME]` (a branch's)
            Some(campaign_ui::SCREEN) => {
                // `campaign:at:PACK:FOLDER[:MISSION]` is the screen on that campaign, `campaign:plan:PACK:FOLDER:MISSION`
                // the mission's planning entered as RESUME does, `campaign:practice:PACK:FOLDER:MISSION` its practice,
                // `campaign:play:PACK:FOLDER:MISSION:<plan file>` the mission entered as RESUME does and played from that plan,
                // `campaign:watch:...` the same started in watch mode
                if matches!(parts.get(1).copied(), Some("at" | "one" | "oneplan" | "plan" | "practice" | "play" | "watch")) {
                    if let (Some(pack), Some(folder)) = (parts.get(2), parts.get(3)) {
                        self.camp_back = Some((pack.to_string(), folder.to_string()));
                    }
                }
                self.goto(campaign_ui::SCREEN);
                // A mission of a campaign that is not there (its pack or folder gone) is played in no other's place
                let target = (parts.get(2), parts.get(3));
                let named = |s: &Self| matches!(target, (Some(pack), Some(folder)) if s.camp_is(pack, folder));
                match (parts.get(1).copied(), parts.get(4)) {
                    (Some("oneplan" | "plan" | "practice" | "play" | "watch"), Some(_)) if !named(self) => {
                        self.message = Some(format!("the campaign {} of {} is not there", parts.get(3).unwrap_or(&""), parts.get(2).unwrap_or(&"")));
                    }
                    (Some("plan"), Some(mission)) => self.camp_plan(mission),
                    // `campaign:one:PACK:FOLDER:FILE` is the screen a one-shot came from, `campaign:oneplan:...` RETRY PLAN
                    (Some("oneplan"), Some(file)) => self.camp_one_shot_again(file),
                    // `campaign:practice:PACK:FOLDER:MISSION`: that mission practised, as PRACTICE does
                    (Some("practice"), Some(mission)) => self.camp_practice_of(mission),
                    // The plan file's path may hold the separator itself
                    (Some(kind @ ("play" | "watch")), Some(mission)) if parts.len() > 5 => {
                        self.camp_play_from(mission, std::path::Path::new(&parts[5..].join(":")), kind == "watch");
                    }
                    _ => {}
                }
                // The BRANCH button is id 3, NEW's id 1
                if let Some(button) = parts.get(1).and_then(|p| match *p { "new" => Some(1), "branch" => Some(3), _ => None }) {
                    self.camp_action(button);
                    parts.get(2).into_iter().flat_map(|t| t.chars()).for_each(|c| self.camp_typed(c));
                }
            }
            Some("training") => {
                self.tr_group = n(1);
                self.tr_course = n(2);
                self.goto("training");
                if parts.get(3) == Some(&"plan") {
                    self.start_training();
                }
            }
            // A planning page with the mission whose plan it shows (`planning_kit:cl01_hrc:hard`)
            Some(page) if planning_page(page).is_some() && self.menus.screen(page).is_some() => {
                if let Some(mission) = parts.get(1).filter(|m| !m.is_empty()) {
                    let difficulty = parts.get(2).and_then(|d| crate::mission::Difficulty::parse(d)).unwrap_or_default();
                    self.enter_planning(mission, difficulty, None);
                    // The pages after the question show HQ's plan (a state for the proofs); `:prompt`
                    // on INTEL shows the question
                    if planning_page(page).is_some_and(|k| k >= 2) {
                        self.hq_take();
                    }
                    // The kit page's selected operative
                    self.kit_selected = n(3);
                    // The roster page's selected operative (by place in its list) and open tab, the
                    // team page's selected member
                    self.roster_sel = n(3);
                    self.roster_tab = n(4).min(2);
                    self.team_left = Some(n(3));
                    self.team_box = None;
                }
                self.goto(page);
                if page == "planning_intel" && parts.get(3).copied() == Some("prompt") {
                    self.hq_prompt();
                }
                // `planning_roster:<mission>:<difficulty>:<operative>:<tab>:<add, remove or swap>` does that
                // (swap: the roster's last member off to make room, then the add)
                if page == "planning_roster" && matches!(parts.get(5).copied(), Some("add" | "remove" | "swap")) {
                    if parts.get(5).copied() == Some("swap") {
                        if let Some(p) = self.planner.as_mut().filter(|p| p.plan.members.len() >= roster_page::roster_room()) {
                            let last = p.plan.members.len() - 1;
                            roster_page::remove_from_roster(&mut p.plan, last);
                        }
                    }
                    match self.roster_member() {
                        Some(at) if parts.get(5).copied() == Some("remove") => {
                            self.roster_tile = Some(at);
                            self.roster_remove();
                        }
                        _ => self.roster_add(),
                    }
                }
                // `planning_team:<mission>:<difficulty>:<member>:<team 1 to 4>:<promote>` puts the
                // member on that team, and promotes him there
                if page == "planning_team" {
                    if let Some(team) = n(4).checked_sub(1).filter(|t| *t < roster_page::TEAMS) {
                        self.team_action(11 + team as i64);
                        if parts.get(5).copied() == Some("promote") {
                            self.team_box = Some(n(3));
                            self.team_action(15 + team as i64);
                        }
                    }
                    self.plan_focus = self.team_pick().map(roster_page::Target::Row);
                }
                // The kit page with a slot's list open (`planning_kit:<mission>:<difficulty>:<operative>:<slot 1 to 7>:<line>`)
                if page == "planning_kit" {
                    if let Some(slot) = n(4).checked_sub(1).and_then(|k| kit_page::Slot::ALL.get(k)) {
                        if self.kit_open_slot(*slot) {
                            // The line lit, when the state names one; else what the operative has
                            if let (Some(o), Some(_)) = (self.kit_open.as_mut(), parts.get(5)) {
                                o.pick = n(5).min(o.rows.len().saturating_sub(1));
                            }
                        }
                    }
                    self.keep_selection_visible();
                    // `:<save or load>` opens the user kits' window; `:<save or load>:<part 1 to 6>`
                    // first gives that part of the operative's kit to everyone (1 to 5 a slot's, 6 the whole kit)
                    if let Some(part) = parts.get(7).and_then(|p| p.parse::<usize>().ok()).and_then(|k| k.checked_sub(1)) {
                        let part = kit_page::Part::SLOTS.get(part).copied().unwrap_or(kit_page::Part::All);
                        self.kit_assign_all(part);
                    }
                    match parts.get(6).copied() {
                        Some("save") => self.kit_open_window(true),
                        Some("load") => self.kit_open_window(false),
                        _ => {}
                    }
                }
            }
            // `options[:PAGE]`: the options window over the main menu, on that page when the window has it (the
            // launcher's "Game controls" opens it on the controller page)
            Some("options") => {
                self.goto("main_menu");
                self.open_options();
                let page = parts.get(1).copied().unwrap_or("");
                let known = self.menus.screen("options").is_some_and(|o| o.pages.iter().any(|p| p.name == page)) || pages::PAGES.iter().any(|p| p.0 == page);
                if known {
                    self.show_page(page);
                }
            }
            // Any other screen the menus have is opened as it is
            Some(other) if self.menus.screen(other).is_some() => self.goto(other),
            _ => self.goto("main_menu"),
        }
        self.keep_selection_visible();
    }

    /// The screen and its choices, to come back to after the game
    pub fn return_state(&self) -> String {
        if let Some(handed) = self.launcher_plan.as_ref().filter(|_| planning_page(&self.screen).is_some()) {
            return handed.state();
        }
        match self.screen.as_str() {
            "custom_mission" => format!("custom_mission:{}:{}:{}:{}", self.cm_type, self.cm_level, self.cm_difficulty, self.terrorists),
            "training" => format!("training:{}:{}", self.tr_group, self.tr_course),
            // The planning pages are entered from the custom mission, which the game returns to
            page if planning_page(page).is_some() && self.camp_play.is_some() => self.camp_return_state(),
            page if planning_page(page).is_some() && self.training_play => format!("training:{}:{}", self.tr_group, self.tr_course),
            page if planning_page(page).is_some() => format!("custom_mission:{}:{}:{}:{}", self.cm_type, self.cm_level, self.cm_difficulty, self.terrorists),
            other => other.to_string(),
        }
    }

    pub fn open_options(&mut self) {
        let mut page = self.menus.screen("options").and_then(|o| o.pages.first()).map_or("game".to_string(), |p| p.name.clone());
        // From the pause menu: HUD the first time, then the page it was left on
        if self.game_options {
            page = self.last_page.clone().unwrap_or_else(|| "hud".to_string());
        }
        self.options = Some(Options { page: page.clone(), toggles: HashMap::new(), levels: HashMap::new(), picks: HashMap::new(), open: None, open_top: 0, return_focus: self.focus, ours: Default::default() });
        self.show_slot(&page);
        self.focus = None;
        self.focus = self.default_focus();
        if self.mods_open() {
            self.mods_show();
        }
    }

    pub fn close_options(&mut self) {
        self.remap = None;
        if self.game_options {
            self.last_page = self.options.as_ref().map(|o| o.page.clone());
        }
        let back = self.options.take().and_then(|o| o.return_focus);
        // Opened from the quick menu, which hid itself first: the game screen goes on with the
        // mission when it has the keys again (its event 0 resumes the game)
        if std::mem::take(&mut self.game_options) {
            return self.close_quick_menu();
        }
        self.focus = back.or_else(|| self.default_focus());
    }

    /// The name of what has the keys: the options window over the screen, the quick menu's
    /// prompt, or the screen (`game` in a game with no menu open)
    pub fn active(&self) -> &str {
        if self.remap.is_some() {
            "remap"
        } else if self.options.is_some() {
            "options"
        } else if self.prompt.is_some() {
            "prompt"
        } else if self.choice.is_some() {
            "select"
        } else {
            &self.screen
        }
    }

    fn widgets(&self) -> &[Widget] {
        if let Some(p) = self.prompt.as_ref().filter(|_| self.helping()) {
            &p.widgets
        } else if let Some(r) = &self.remap {
            &r.widgets
        } else if self.options.is_some() {
            &self.options_widgets
        } else if let Some(p) = &self.prompt {
            &p.widgets
        } else if let Some(c) = &self.choice {
            &c.widgets
        } else if self.screen == "results" && !self.results_shown() {
            &[]
        } else if self.screen == "results" || (self.screen == "planning_plan" && !self.placed.is_empty()) || self.menus.screen(&self.screen).is_some_and(|s| s.centred) {
            &self.placed
        } else {
            self.menus.screen(&self.screen).map_or(&[], |s| &s.widgets)
        }
    }

    // ------------------------------------------------------------------ the quick menu

    /// A centred window's widgets at their places, and its background's top left: the
    /// background (its surface, or its widgets' bounds) centred on the grid, as the original
    /// centres it on the display (as the original does). The optional widgets are left out.
    fn place(&self, name: &str) -> (Vec<Widget>, [i32; 2]) {
        self.place_with(name, false)
    }

    /// As `place`, with the optional widgets too when `optional` (the start prompt's never-show box)
    fn place_with(&self, name: &str, optional: bool) -> (Vec<Widget>, [i32; 2]) {
        let Some(s) = self.menus.screen(name).filter(|s| s.centred) else { return (Vec::new(), [0, 0]) };
        let mut size = [0i32, 0i32];
        for (b, x, y) in &s.surfaces {
            if let Some((w, h)) = self.assets.bitmap_size(b) {
                size = [size[0].max(x + w as i32), size[1].max(y + h as i32)];
            }
        }
        let mut ws: Vec<Widget> = s.widgets.iter().filter(|w| optional || w.optional.is_none()).cloned().collect();
        // RESTART MISSION (ours, off by default): one more button below ABORT MISSION, the window a
        // button's step taller
        let step = self.restart_step(name, &ws);
        if let Some((abort, step)) = step {
            let restart = Widget { id: RESTART_ID, text_key: Some(format!("@{RESTART_TEXT}")), y: ws[abort].y + step, ..ws[abort].clone() };
            let below = ws[abort].y;
            for w in ws.iter_mut().filter(|w| w.y > below && w.kind.is_button()) {
                w.y += step;
            }
            ws.insert(abort + 1, restart);
            size[1] += step;
        }
        for w in &ws {
            let r = rect_of(w, &self.assets, &self.tables);
            size = [size[0].max((r[0] + r[2]) as i32), size[1].max((r[1] + r[3]) as i32)];
        }
        let origin = [(GRID[0] as i32 - size[0]) / 2, (GRID[1] as i32 - size[1]) / 2];
        let placed = ws.into_iter().map(|mut w| {
            w.x += origin[0];
            w.y += origin[1];
            w
        }).collect();
        (placed, origin)
    }

    /// With RESTART MISSION on, the quick menu's ABORT MISSION button (its place in `ws`) and the
    /// step between its buttons: the new button goes one step below it
    fn restart_step(&self, name: &str, ws: &[Widget]) -> Option<(usize, i32)> {
        if name != "quick_menu" || !matches!(self.cvars.get(RESTART_CVAR), Some(Cvar::Bool(true))) {
            return None;
        }
        let abort = ws.iter().position(|w| w.kind.is_button() && self.menus.screen(name).is_some_and(|s| s.flow.get(&w.id).is_some_and(|f| f.ends_with(" abort"))))?;
        let before = ws.iter().filter(|w| w.kind.is_button() && w.y < ws[abort].y).map(|w| w.y).max()?;
        Some((abort, ws[abort].y - before))
    }

    /// Esc in a mission: the original's QUICK MENU (the original shows it). False when the menus
    /// have none (a menus.toml made before the extractor read it).
    pub fn open_quick_menu(&mut self) -> bool {
        if self.menus.screen("quick_menu").is_none() {
            return false;
        }
        self.message = None;
        self.goto("quick_menu");
        // It opens with nothing lit: a key, the pad or the pointer lights a button
        self.focus = None;
        true
    }

    /// The quick menu, its prompt or the options window opened from it is open
    pub fn quick_menu_open(&self) -> bool {
        self.screen == "quick_menu" || self.screen == "results" || self.prompt.is_some() || self.choice.is_some() || self.game_options
    }

    fn close_quick_menu(&mut self) {
        self.leave_quick_menu();
        self.effects.push(Effect::Resume);
    }

    /// A scene started over in the same game: the results and the menu under them close without
    /// an answer, so the game is not left paused behind them
    pub fn close_for_new_scene(&mut self) {
        self.leave_quick_menu();
    }

    fn leave_quick_menu(&mut self) {
        self.screen = IN_GAME.to_string();
        self.placed.clear();
        self.prompt = None;
        self.options = None;
        self.game_options = false;
        self.focus = None;
        self.pressed = None;
        self.message = None;
        self.debrief = None;
        self.choice = None;
    }

    /// A quick menu button's flow, read from its handler: a result, or a prompt first
    fn quick_action(&mut self, id: i64) {
        let flow = self.menus.screen("quick_menu").and_then(|s| s.flow.get(&id)).cloned().unwrap_or_default();
        let words: Vec<&str> = flow.split_whitespace().collect();
        match words.as_slice() {
            ["prompt", key, then] => self.open_prompt(key, then),
            [] if id == RESTART_ID && self.placed.iter().any(|w| w.id == RESTART_ID) => self.open_prompt(RESTART_ASK, "restart"),
            ["resume"] => self.close_quick_menu(),
            ["options"] => {
                // The quick menu hides, and the game screen opens the options window (result 1)
                self.game_options = true;
                self.open_options();
            }
            [then] if matches!(*then, "main_menu" | "abort" | "quit") => self.answer(then),
            // STATUS DISPLAY: the results window, which the game fills
            ["status"] => self.effects.push(Effect::Status),
            _ => {
                let w = self.placed.iter().find(|w| w.id == id).cloned();
                let name = w.map(|w| self.text_of(&w)).unwrap_or_else(|| flow.to_uppercase());
                self.message = Some(format!("{name}: NOT IN THIS BUILD YET"));
            }
        }
    }

    fn open_prompt(&mut self, key: &str, then: &str) {
        let name = self.menus.screen("quick_menu").and_then(|s| s.prompt.clone()).unwrap_or_else(|| "prompt".to_string());
        if !self.show_prompt(&name, key, then, false) {
            self.answer(then);
        }
    }

    /// The prompt window `name` asking `key`, for `then`; with its never-show box when `never_show`.
    /// False when the menus have no such window
    fn show_prompt(&mut self, name: &str, key: &str, then: &str, never_show: bool) -> bool {
        let Some(keys) = self.menus.screen(name).map(|s| s.keys.clone()) else { return false };
        let (mut widgets, _) = self.place_with(name, never_show);
        // The question goes in its message list
        for w in widgets.iter_mut().filter(|w| w.kind == Kind::List && w.list_highlight.is_none()) {
            w.text_key = Some(key.to_string());
        }
        let mut prompt = Prompt { widgets, then: then.to_string(), keys, never_show: never_show.then_some(false), scroll: 0 };
        // A notice has one button, OK, moved to the middle (the prompt's first kind); the box stays
        if prompt.ok_only() {
            prompt.widgets.retain(|w| !(w.kind.is_button() && w.id != PROMPT_YES && w.optional.is_none()));
            for w in prompt.widgets.iter_mut().filter(|w| w.kind.is_button() && w.optional.is_none()) {
                w.text_key = Some("YNND_OK".to_string());
                w.x += PROMPT_OK_SHIFT;
            }
        }
        self.prompt = Some(prompt);
        self.help_from = None;
        self.pressed = None;
        // Nothing lit, as the quick menu opens (Return is YES all the same). CLEAR's question, which
        // deletes a file, is lit on NO
        self.focus = None;
        if then == custom_locks::CLEAR_THEN {
            self.focus = self.widgets().iter().position(|w| w.id == PROMPT_NO && w.kind.is_button());
        }
        true
    }

    /// A new mission played alone: the original's start prompt over the mission's view (the game
    /// stands still behind it), "Press OK to start the mission." with OK alone and the box that
    /// turns it off. False without the prompt window in the menus
    pub fn open_start_prompt(&mut self) -> bool {
        if self.menus.screen("prompt").is_none() {
            return false;
        }
        self.message = None;
        self.leave_quick_menu();
        self.show_prompt("prompt", "AW_START_PROMPT", START, true)
    }

    /// The prompt's YES: what the quick menu asked about
    fn answer(&mut self, then: &str) {
        let effect = match then {
            "main_menu" => Effect::MainMenu,
            "abort" => Effect::Abort,
            "restart" => Effect::Retry,
            _ => Effect::Quit,
        };
        // EXIT from the launcher's planning gives the plan back first
        if effect == Effect::Quit && planning_page(&self.screen).is_some() && !self.keep_launcher_plan() {
            return;
        }
        self.leave_quick_menu();
        self.effects.push(effect);
    }

    /// A button of the prompt: YES does what it asked; NO is the quick menu's button 4, RETURN
    /// TO MISSION, as the quick menu re-sends it
    fn activate_prompt(&mut self, id: i64) {
        if self.helping() {
            return self.close_help();
        }
        let Some(mut p) = self.prompt.take() else { return };
        // The never-show box is ticked or cleared; the window stays
        if let Some(on) = p.never_show.as_mut().filter(|_| p.widgets.iter().any(|w| w.id == id && w.optional.as_deref() == Some(NEVER_SHOW_BOX))) {
            *on = !*on;
            self.prompt = Some(p);
            return;
        }
        self.focus = None;
        match id {
            // The start prompt: its OK, or its NO (Escape), which the game takes as OK all the
            // same; the box says whether it shows again
            PROMPT_YES | PROMPT_NO if p.then == START => {
                self.leave_quick_menu();
                self.effects.push(Effect::StartMission { prompt_again: !p.never_show.unwrap_or(false) });
            }
            // EXECUTE's question: either answer keeps the box's say; yes goes on
            PROMPT_YES | PROMPT_NO if p.then == plan_pages::ACTION => self.action_answered(id == PROMPT_YES, p.never_show.unwrap_or(false)),
            // INTEL's question: either answer keeps the box's say; yes loads HQ's plan, no loads none
            PROMPT_YES | PROMPT_NO if p.then == brief_pages::HQ_PLAN => self.hq_answered(id == PROMPT_YES, p.never_show.unwrap_or(false)),
            PROMPT_YES if p.then == plan_pages::DELETE => self.plan_win_delete(),
            PROMPT_YES if p.then == plan_pages::REPLACE => self.plan_win_replace(),
            // XX's question: yes deletes the team's waypoints; either answer shows the map again
            PROMPT_YES | PROMPT_NO if p.then == plan_edit_ui::DELETE_ONE => self.plan_map_delete_answered(id == PROMPT_YES),
            PROMPT_YES | PROMPT_NO if p.then == plan_edit_ui::DELETE_ALL => self.plan_map_delete_all_answered(id == PROMPT_YES),
            PROMPT_YES if p.then == custom_locks::CLEAR_THEN => self.ratings_clear(),
            // An OK window only closes
            PROMPT_YES if p.then == campaign_ui::DELETE => self.camp_delete(),
            PROMPT_YES if p.then == "ok" || p.then == campaign_ui::TAKEN => {}
            PROMPT_YES if p.then == "planning_main_menu" => self.goto("main_menu"),
            PROMPT_YES if p.then == CANCEL_MISSION => self.leave_planning(),
            PROMPT_YES => self.answer(&p.then),
            // Over the results, NO goes back to them; over the quick menu, to the mission
            PROMPT_NO if self.screen != "quick_menu" => {}
            PROMPT_NO => {
                let back = self.menus.screen("quick_menu").and_then(|s| s.keys.get("escape").copied()).unwrap_or(4);
                self.quick_action(back);
            }
            _ => self.prompt = Some(p),
        }
    }

    /// The prompt's message list widget and its max scroll line count, when its text overflows
    fn prompt_list_bounds(&self) -> Option<(usize, [f32; 4], usize)> {
        let p = self.prompt.as_ref()?;
        let (idx, w) = p.widgets.iter().enumerate().find(|(_, w)| w.kind == Kind::List && w.list_highlight.is_none() && w.text_key.is_some())?;
        let font = w.font.as_deref().unwrap_or("OCRB10");
        let width = w.list_area.first().copied().unwrap_or(w.w as i64) as f32;
        let area_h = w.list_area.get(1).copied().filter(|&v| v > 0).unwrap_or(w.h as i64) as f32;
        if area_h <= 0.0 {
            return None;
        }
        let inset_y = w.list_text_inset.get(1).copied().unwrap_or(0) as f32;
        let h = self.assets.text_height(font).max(1.0);
        let k = w.text_key.as_deref()?;
        let said = k.strip_prefix('@').map_or_else(|| self.tables.text(k), str::to_string);
        let lines = self.list_lines(w, font, &said, width);
        let visible = ((area_h - inset_y).max(h) / h).floor().max(1.0) as usize;
        let max = lines.len().saturating_sub(visible);
        (max > 0).then_some((idx, [w.x as f32, w.y as f32, width, area_h], max))
    }

    /// Scroll a long prompt message box up or down by `by` lines
    fn prompt_scroll(&mut self, by: i32) {
        let Some((_, _, max)) = self.prompt_list_bounds() else { return };
        if let Some(p) = self.prompt.as_mut() {
            p.scroll = (p.scroll as i32 + by).clamp(0, max as i32) as usize;
        }
    }

    /// Height of one frame of a 4-frame list scroll arrow bitmap
    fn scroll_arrow_h(&self, name: &str) -> f32 {
        self.assets.bitmap_size(name).map_or(14.0, |(_, h)| (h / 4) as f32)
    }

    /// CLEAR's question is up, which only what has the focus answers
    fn asks_clear(&self) -> bool {
        self.message.is_none() && self.options.is_none() && self.prompt.as_ref().is_some_and(|p| p.then == custom_locks::CLEAR_THEN)
    }

    /// Return: the prompt's YES whatever has the focus (its handler), else what has the focus
    pub fn enter(&mut self) {
        let held = std::mem::replace(&mut self.return_down, true);
        if self.asks_clear() {
            if !held && self.focus.is_some() {
                self.confirm();
            }
            return;
        }
        if self.message.is_none() && self.options.is_none() {
            if let Some(yes) = self.prompt.as_ref().and_then(|p| p.keys.get("return").copied()) {
                self.effects.push(Effect::Sound("I_Select.wav".to_string()));
                return self.activate_prompt(yes);
            }
        }
        // Return in the campaign's name box is its ENTER button
        if self.message.is_none() && self.camp_typing() {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.camp_action(campaign_ui::ENTER);
        }
        self.confirm();
    }

    // ------------------------------------------------------------------ the options window

    fn build_options_widgets(&self) -> Vec<Widget> {
        let Some(o) = self.menus.screen("options") else { return Vec::new() };
        let mut ws = o.widgets.clone();
        pages::trim_game_page(&mut ws);
        // VIDEO RESOLUTION lists the display's sizes, which the menu's own table has no words for
        if let (Some(w), Some(Cvar::Name { choices, .. })) = (ws.iter_mut().find(|w| w.id == 98 && w.page.as_deref() == Some("graphics")), self.cvars.get("video_resolution")) {
            w.item_keys = choices.iter().map(|c| format!("@{c}")).collect();
        }
        // Our tabs follow the original's: the same button, the same 32 between tabs, below the last
        let tabs: Vec<&Widget> = ws.iter().filter(|w| o.pages.iter().any(|p| p.tab == Some(w.id))).collect();
        let (Some(first), Some(last)) = (tabs.first().cloned().cloned(), tabs.last().cloned().cloned()) else { return ws };
        // The tab column's step: the least distance between the buttons of its column
        let mut column: Vec<i32> = ws.iter().filter(|w| w.kind.is_button() && w.x == first.x && w.bitmap == first.bitmap).map(|w| w.y).collect();
        column.sort();
        let pitch = column.windows(2).map(|p| p[1] - p[0]).filter(|d| *d > 0).min().unwrap_or(32);
        // The original's next tab after the last of its pages (REMAP KEYS) is one more step down
        let mut after = last.y;
        while column.contains(&(after + pitch)) {
            after += pitch;
        }
        // A row of the page: the frames' rows; a toggle, a label, a slider and a dropdown as the
        // original places them in a row (the game page's mouse sensitivity row is the model)
        let row_top = ws.iter().filter(|w| w.kind == Kind::Frame).map(|w| w.y).min().unwrap_or(64);
        let row_pitch = ROW_PITCH;
        // Our tabs go down the column at its step, or closer when that would run into what is
        // below them: the first button of any art across the column, or else the window's foot
        let col = rect_of(&first, &self.assets, &self.tables);
        let limit = ws.iter().filter(|w| w.kind.is_button() && w.y > after).map(|w| rect_of(w, &self.assets, &self.tables))
            .filter(|r| r[0] < col[0] + col[2] && col[0] < r[0] + r[2]).map(|r| r[1] as i32 - TAB_CLEARANCE).min()
            .unwrap_or(GRID[1] as i32);
        let tab_h = rect_of(&last, &self.assets, &self.tables)[3].ceil() as i32;
        let tab_step = match our_tab_step(after, pitch, tab_h, limit, our_pages::SLOTS as i32) {
            Ok(step) => step,
            // They do not fit: kept apart from each other at least, and said, until the column has
            // a second row or scrolls
            Err(step) => {
                eprintln!("options: our {} tabs do not fit the tab column (a step of {step} for tabs {tab_h} high)", our_pages::SLOTS);
                tab_h
            }
        };
        let model = |pred: &dyn Fn(&Widget) -> bool| ws.iter().find(|w| pred(w)).cloned();
        let toggle = model(&|w| w.kind.is_button() && w.button_type == 1);
        let label = model(&|w| w.kind == Kind::Label && w.font.as_deref() == Some("OCRB16_A"));
        let larrow = model(&|w| w.bitmap.as_deref() == Some("opt_larrow"));
        let rarrow = model(&|w| w.bitmap.as_deref() == Some("opt_rarrow"));
        let bar = model(&|w| w.bitmap.as_deref() == Some("op_sndfx_vlm"));
        let dropdown = model(&|w| w.kind == Kind::Dropdown && !w.item_keys.is_empty());
        let mut id = EXTRA_ID;
        let mut next = |ws: &mut Vec<Widget>, mut w: Widget, page: &str, y: i32| {
            w.id = id;
            id += 1;
            w.y = y;
            w.page = Some(page.to_string());
            ws.push(w);
            id - 1
        };
        // The three buttons of our pages, and the arrows that scroll them
        for k in 0..our_pages::SLOTS {
            let mut tab = last.clone();
            tab.text_key = None;
            tab.tooltip_key = None;
            tab.page = Some("all".to_string());
            tab.rule = Some(format!("slot{k}"));
            next(&mut ws, tab, "all", after + tab_step * (k as i32 + 1));
        }
        for (rule, art, y) in [("slots_up", "brief_text_uparrow", after + tab_step), ("slots_down", "brief_text_downarrow", after + tab_step * our_pages::SLOTS as i32 + 13)] {
            let arrow = Widget { x: 160, w: 11, h: 9, bitmap: Some(art.to_string()), frames: 4, text_key: None, tooltip_key: None, rule: Some(rule.to_string()), ..last.clone() };
            next(&mut ws, arrow, "all", y);
        }
        // Every added row: the seven pages' (the HUD page's by which HUD is on) and those added to the other pages
        let original_hud = matches!(self.cvars.get("hud_style"), Some(Cvar::Int { value: 1, .. }));
        let mut rows: Vec<(&str, i32, &str, &str)> = Vec::new();
        for (page, _, page_rows) in pages::PAGES {
            let shown = page_rows.iter().filter(|(c, _)| page != "hud" || pages::row_shown(c, original_hud));
            rows.extend(shown.enumerate().map(|(r, (c, l))| (page, r as i32, *c, *l)));
            // SET THIS PAGE BACK, the row after the last
            if let (Some(mut l), Some(d)) = (label.clone(), dropdown.clone()) {
                let y = row_top + row_pitch * rows.iter().filter(|r| r.0 == page).count() as i32 + 2;
                l.text_key = Some("@SET THIS PAGE BACK".to_string());
                l.tooltip_key = None;
                next(&mut ws, l, page, y);
                let button = Widget { kind: Kind::TextButton, w: 142, h: 15, item_keys: Vec::new(), arrow_bitmap: None, bitmap: None, text_key: None, tooltip_key: None, rule: Some("back".to_string()), ..d };
                next(&mut ws, button, page, y);
            }
        }
        rows.extend(PAGE_EXTRAS.iter().copied());
        {
            for (page, r, cvar, line) in rows {
                let y = row_top + row_pitch * r;
                let kind = self.cvars.get(cvar).cloned();
                // Every part of the row shows the setting's tip (tooltip::OURS), and its controls set it
                let tip = tooltip::ours(cvar).map(|t| format!("@{t}"));
                let ours = |mut w: Widget, control: bool| {
                    w.tooltip_key = tip.clone();
                    w.cvar = control.then(|| cvar.to_string());
                    w
                };
                // HUD LOOK is no setting of its own: it picks a look for the others
                if cvar == "hud_style" {
                    if let (Some(mut l), Some(mut d)) = (label.clone(), dropdown.clone()) {
                        l.text_key = Some(format!("@{line}"));
                        next(&mut ws, ours(l, false), page, y + 2);
                        d.item_keys = pages::LOOK_NAMES.iter().map(|c| format!("@{c}")).collect();
                        d.rule = Some("look".to_string());
                        next(&mut ws, ours(d, true), page, y + 2);
                    }
                    continue;
                }
                match kind {
                    Some(Cvar::Bool(_)) | None => {
                        if let Some(mut t) = toggle.clone() {
                            t.text_key = Some(format!("@{line}"));
                            next(&mut ws, ours(t, true), page, y + 2);
                        }
                    }
                    Some(Cvar::Float { .. }) => {
                        if let (Some(mut l), Some(b), Some(la), Some(ra)) = (label.clone(), bar.clone(), larrow.clone(), rarrow.clone()) {
                            // Without a line the slider stands in a row of the original's, which has its own
                            if !line.is_empty() {
                                l.text_key = Some(format!("@{line}"));
                                next(&mut ws, ours(l, false), page, y + 2);
                            }
                            next(&mut ws, ours(b, false), page, y + 3);
                            next(&mut ws, ours(la, true), page, y + 2);
                            next(&mut ws, ours(ra, true), page, y + 2);
                        }
                    }
                    Some(Cvar::Int { choices, .. } | Cvar::Name { choices, .. }) => {
                        if let (Some(mut l), Some(mut d)) = (label.clone(), dropdown.clone()) {
                            l.text_key = Some(format!("@{line}"));
                            next(&mut ws, ours(l, false), page, y + 2);
                            // The strip in one piece stands over the view as the others do, so its word says its shape
                            d.item_keys = choices.iter().enumerate().map(|(k, c)| format!("@{}", if let Some(words) = pages::choice_words(cvar) { words.get(k).copied().unwrap_or(c).to_string() } else if cvar == "hud_strip" && c == "overlay" { "ONE PIECE".to_string() } else { c.to_uppercase() })).collect();
                            next(&mut ws, ours(d, true), page, y + 2);
                        }
                    }
                }
            }
        }
        ws
    }

    /// Settings the options window shows: rebuild our tabs with them
    pub fn set_cvars(&mut self, cvars: HashMap<String, Cvar>) {
        self.cvars = cvars;
        // The main menu may have asked for its track before the settings were read
        if !self.music_audible() {
            self.cd_playing = None;
        }
        self.options_widgets = self.build_options_widgets();
        self.sync_disable_default();
    }

    /// The cvar a control of the options window sets: the original's wired ones, and our tabs'
    fn cvar_of(&self, w: &Widget) -> Option<String> {
        if w.id >= EXTRA_ID {
            return w.cvar.clone();
        }
        WIRED.iter().find(|(p, id, _)| w.page.as_deref() == Some(p) && *id == w.id).map(|(_, _, c)| c.to_string()).filter(|c| self.cvars.contains_key(c))
    }

    /// The setting that keeps the value of one of the original's rows that does nothing here (`STORED`)
    fn stored_cvar_of(&self, w: &Widget) -> Option<String> {
        if w.id >= EXTRA_ID {
            return None;
        }
        STORED.iter().find(|(p, id, _)| w.page.as_deref() == Some(p) && *id == w.id).map(|(_, _, c)| c.to_string()).filter(|c| self.cvars.contains_key(c))
    }

    /// The original's options that set one of our settings, and those drawn but inert, by their
    /// text keys
    pub fn wired_options(&self) -> (Vec<String>, Vec<String>) {
        let mut wired = Vec::new();
        let mut inert = Vec::new();
        for w in self.options_widgets.iter().filter(|w| w.id < EXTRA_ID && matches!(w.page.as_deref(), Some("game" | "sound" | "graphics"))) {
            let is_control = (w.kind.is_button() && w.bitmap.as_deref() != Some("opt_rarrow") && w.bitmap.as_deref() != Some("sp_mp_medbtn")) || w.kind == Kind::Dropdown;
            if !is_control {
                continue;
            }
            let name = w.text_key.clone().or(w.tooltip_key.clone()).unwrap_or_else(|| format!("id {}", w.id));
            match self.cvar_of(w) {
                Some(c) => wired.push(format!("{name} = {c}")),
                None => inert.push(name),
            }
        }
        (wired, inert)
    }

    fn visible(&self, w: &Widget) -> bool {
        if self.help_widget(w) {
            return true;
        }
        if !self.camp_visible(w) || !self.plan_visible(w) {
            return false;
        }
        if !self.plan_map_shown(w) || !self.brief_visible(w) {
            return false;
        }
        // A tabbed page draws the widgets of every panel, the map controls' and the open tab's
        if let Some(p) = w.panel.as_deref() {
            if !matches!(p, "all" | "map_controls") && p != self.panel {
                return false;
            }
        }
        // A planning page with no tools of its own (ROSTER, TEAM, EXECUTE) leaves the bar's three
        // tool places empty: the bar's own dark squares show, nothing lights under the pointer
        if planning_page(&self.screen).is_some() && w.bitmap.as_deref() == Some("pmw_default_btn") {
            return false;
        }
        if self.options.is_some() && w.page.as_deref() == Some("all") {
            match w.rule.as_deref() {
                Some("slots_up") if !self.arrows().0 => return false,
                Some("slots_down") if !self.arrows().1 => return false,
                // The HUD page has its own lower half in place of the rows' frames
                _ if w.kind == Kind::Frame && w.x >= 174 && w.y >= 304 && self.open_our_page() == Some("hud") => return false,
                _ => {}
            }
        }
        // Placed from the roster; recon icon vs legend icon swap when the legend row is active
        match w.rule.as_deref() {
            Some("roster_kit") => return false,
            Some("recon_icons") if self.recon_legend_active() => return false,
            Some("recon_legend") if !self.recon_legend_active() => return false,
            _ => {}
        }
        // The kit page's lists wait until a slot is opened
        if self.screen == "planning_kit" && kit_page::held_back(w, self.kit_open.as_ref().map(|o| o.slot)) {
            return false;
        }
        match (&self.options, w.page.as_deref()) {
            (Some(o), Some(p)) => p == "all" || p == o.page,
            _ => true,
        }
    }

    /// The sliders of the options window: a levels bitmap with its arrows on the same row
    fn sliders(&self) -> Vec<Slider> {
        let ws = &self.options_widgets;
        let mut out = Vec::new();
        for (b, bw) in ws.iter().enumerate().filter(|(_, w)| w.bitmap.as_deref() == Some("op_sndfx_vlm")) {
            let near = |name: &str| ws.iter().position(|w| w.bitmap.as_deref() == Some(name) && w.page == bw.page && (w.y - bw.y).abs() <= 2 && w.x <= bw.x + 140 && w.x + 20 >= bw.x);
            if let (Some(left), Some(right)) = (near("opt_larrow"), near("opt_rarrow")) {
                // The original has two bitmaps on some rows of a page; the first with arrows wins
                if !out.iter().any(|s: &Slider| s.left == left) {
                    out.push(Slider { bitmap: b, left, right });
                }
            }
        }
        out
    }

    /// A slider's level, 0 to 20
    fn level(&self, s: &Slider) -> i32 {
        let left = &self.options_widgets[s.left];
        if let Some(c) = self.cvar_of(left) {
            if let Some(Cvar::Float { value, min, max, default }) = self.cvars.get(&c) {
                return slider_level(&c, *value, *min, *max, *default);
            }
        }
        if let Some(l) = self.options.as_ref().and_then(|o| o.levels.get(&left.id)) {
            return *l;
        }
        // What the original stores for it
        ORIGINAL_SLIDERS.iter().find(|(id, _, _)| *id == left.id).and_then(|(_, name, sc)| {
            let v = self.registry.get(*name)?.as_f32()?;
            Some(match sc {
                Scale::Sensitivity => sc.level(v / ORIGINAL_SENSITIVITY),
                _ => sc.level(v),
            })
        }).unwrap_or(10)
    }

    fn set_level(&mut self, s: &Slider, level: i32) {
        let level = level.clamp(0, 20);
        let left = self.options_widgets[s.left].clone();
        if let Some(c) = self.cvar_of(&left) {
            if let Some(Cvar::Float { value, min, max, default }) = self.cvars.get_mut(&c) {
                let v = slider_value(&c, level, *min, *max, *default);
                *value = v;
                self.effects.push(Effect::Cvar(format!("{c} {v}")));
                return;
            }
        }
        if let Some(o) = self.options.as_mut() {
            o.levels.insert(left.id, level);
        }
    }

    fn toggled(&self, w: &Widget) -> bool {
        if let Some(on) = self.orders_lit(w).or_else(|| self.recon_lit(w)).or_else(|| self.plan_toggled(w)).or_else(|| self.brief_toggled(w)) {
            return on;
        }
        if let Some(on) = self.prompt.as_ref().and_then(|p| p.never_show).filter(|_| w.optional.as_deref() == Some(NEVER_SHOW_BOX)) {
            return on;
        }
        if let Some(Cvar::Bool(v)) = self.cvar_of(w).or_else(|| self.stored_cvar_of(w)).and_then(|c| self.cvars.get(&c)) {
            return *v;
        }
        if let Some(v) = self.options.as_ref().and_then(|o| o.toggles.get(&w.id)) {
            return *v;
        }
        // What the original stores for it
        let original = (w.id < EXTRA_ID).then(|| ORIGINAL_TOGGLES.iter().find(|(id, _)| *id == w.id)).flatten();
        original.and_then(|(_, name)| match name.strip_prefix('!') {
            Some(n) => self.registry.get(n).and_then(|v| v.as_bool()).map(|b| !b),
            None => self.registry.get(*name).and_then(|v| v.as_bool()),
        }).unwrap_or(false)
    }

    fn pick_of(&self, w: &Widget) -> usize {
        if w.rule.as_deref() == Some("look") {
            let now = self.look_now();
            return pages::LOOKS.iter().position(|l| *l == now).unwrap_or(0);
        }
        if let Some(Cvar::Int { value, .. } | Cvar::Name { value, .. }) = self.cvar_of(w).or_else(|| self.stored_cvar_of(w)).and_then(|c| self.cvars.get(&c)) {
            return *value;
        }
        if let Some(p) = self.options.as_ref().and_then(|o| o.picks.get(&w.id)) {
            return *p;
        }
        let original = (w.id < EXTRA_ID).then(|| ORIGINAL_DROPDOWNS.iter().find(|(id, _)| *id == w.id)).flatten();
        original.and_then(|(id, name)| {
            let v = self.registry.get(*name)?.as_f32()?;
            if *id == 93 { MAP_ZOOMS.iter().position(|z| (z - v).abs() < 1e-3) } else { Some(v.max(0.0) as usize) }
        }).unwrap_or(0)
    }

    /// An option of the original's that sets nothing in this engine: drawn in its disabled look
    /// with what the original stores, and it takes no focus or click. The tabs and the window's
    /// last button work; REMAP KEYS (91) is not for a mission's options.
    fn inert(&self, w: &Widget) -> bool {
        if self.options.is_none() || w.id < 0 || w.id >= EXTRA_ID {
            return false;
        }
        if w.page.as_deref() == Some("all") {
            return w.id == 91 && self.game_options;
        }
        // The MODS page works
        if w.page.as_deref() == Some("mods") {
            return false;
        }
        if !matches!(w.kind, Kind::Button | Kind::TextButton | Kind::Dropdown | Kind::EditBox | Kind::List) || self.cvar_of(w).is_some() {
            return false;
        }
        // A slider's right arrow goes with its left
        !self.sliders().iter().any(|s| self.options_widgets.get(s.right).is_some_and(|r| r.id == w.id) && self.cvar_of(&self.options_widgets[s.left]).is_some())
    }

    // ------------------------------------------------------------------ focus

    /// The widgets that take the focus, by their place, with their rectangles
    fn focusable(&self) -> Vec<(usize, [f32; 4])> {
        let ws = self.widgets();
        ws.iter().enumerate().filter(|(_, w)| self.visible(w)).filter_map(|(i, w)| {
            let takes = match w.kind {
                Kind::Button | Kind::TextButton => !self.disabled(w),
                Kind::List => w.list_highlight.is_some() && !self.disabled(w),
                Kind::Dropdown => !w.item_keys.is_empty() && !self.disabled(w),
                _ => false,
            };
            takes.then(|| (i, rect_of(w, &self.assets, &self.tables)))
        }).collect()
    }

    fn default_focus(&self) -> Option<usize> {
        let f = self.focusable();
        let ws = self.widgets();
        // The options window starts on its first tab; a screen on its first list, else its first button
        let first_tab = self.options.as_ref().and_then(|o| {
            let tab = self.menus.screen("options")?.pages.iter().find(|p| p.name == o.page)?.tab?;
            ws.iter().position(|w| w.id == tab)
        });
        self.first_row().or(first_tab).or_else(|| f.iter().find(|(i, _)| ws[*i].kind == Kind::List).map(|(i, _)| *i)).or_else(|| f.first().map(|(i, _)| *i))
    }

    pub(super) fn cm_takes_terrorists(&self) -> bool {
        mission_types().get(self.cm_type).is_some_and(|t| t.terrorists)
    }

    fn disabled(&self, w: &Widget) -> bool {
        if self.help_widget(w) {
            return false;
        }
        if self.remap.is_some() {
            return self.remap_disabled(w);
        }
        // The terrorists' stepper works for the types that take a number of terrorists
        (self.screen == "custom_mission" && self.options.is_none() && (3..=6).contains(&w.id) && w.kind.is_button() && !self.cm_takes_terrorists())
            || self.inert(w)
            || self.lock_disabled(w)
            || self.camp_disabled(w)
            || self.results_disabled(w)
            || self.mods_disabled(w)
            || self.plan_disabled(w)
            || self.orders_disabled(w)
            || self.brief_disabled(w)
    }

    /// Moves the focus. A list with the focus moves its choice up and down first.
    pub fn nav(&mut self, dir: Dir) {
        self.steered = true;
        if self.message.is_some() {
            return;
        }
        self.tip_by = Some(TipBy::Focus);
        // The help window: up and down scroll its text
        if self.helping() {
            if matches!(dir, Dir::Up | Dir::Down) {
                self.prompt_scroll(if dir == Dir::Up { -1 } else { 1 });
            }
            return;
        }
        if let Some((d, at)) = self.options.as_ref().and_then(|o| o.open) {
            let n = self.options_widgets[d].item_keys.len();
            let at = match dir {
                Dir::Up => at.saturating_sub(1),
                Dir::Down => (at + 1).min(n.saturating_sub(1)),
                _ => at,
            };
            self.open_dropdown(d, at);
            return;
        }
        if self.our_nav(dir) {
            return;
        }
        if self.plan_win_open() {
            return self.plan_win_nav(dir);
        }
        if self.kit_window.is_some() && self.screen == "planning_kit" {
            return self.kit_window_nav(dir);
        }
        if self.execute_active() {
            return self.exec_nav(dir);
        }
        if self.kit_active() {
            return self.kit_nav(dir);
        }
        if self.plan_page_active() {
            return self.plan_nav(dir);
        }
        if self.table_nav(dir) {
            return;
        }
        if let Some(f) = self.focus {
            let w = self.widgets()[f].clone();
            if w.kind == Kind::List && matches!(dir, Dir::Up | Dir::Down) && self.move_in_list(f, if dir == Dir::Up { -1 } else { 1 }) {
                return;
            }
        }
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Stop {
            Widget(usize),
            Map,
            RosterRow(usize),
            Table(debrief::Cell),
        }
        let mut spots: Vec<(Stop, [f32; 4])> = self.focusable().into_iter().map(|(i, r)| (Stop::Widget(i), r)).collect();
        // The plan page's map and active ROSTER tab rows are stops of the focus too
        let map_stop = self.plan_map_screen_open();
        if map_stop {
            spots.push((Stop::Map, self.plan_map_frame()));
        }
        let roster_rows = self.plan_roster_rows();
        for &(k, r) in &roster_rows {
            spots.push((Stop::RosterRow(k), r));
        }
        spots.extend(self.table_stops().into_iter().map(|(c, r)| (Stop::Table(c), r)));
        let list: Vec<Spot> = spots.iter().map(|(_, r)| Spot { x: r[0], y: r[1], w: r[2], h: r[3] }).collect();
        let at = if self.plan_map_focus && map_stop {
            Some(Stop::Map)
        } else if let Some(k) = self.plan_roster_focus.filter(|k| roster_rows.iter().any(|(r, _)| r == k)) {
            Some(Stop::RosterRow(k))
        } else {
            self.table.focus.filter(|_| self.table_open()).map(Stop::Table).or(self.focus.map(Stop::Widget))
        };
        let from = at.and_then(|f| spots.iter().position(|(i, _)| *i == f));
        let to = match from {
            Some(k) => nav::step(&list, k, dir).map(|k| spots[k].0),
            None => spots.first().map(|(i, _)| *i),
        };
        if let Some(t) = to {
            self.plan_map_focus = t == Stop::Map;
            self.focus = match t {
                Stop::Widget(i) => Some(i),
                _ => None,
            };
            self.plan_roster_focus = match t {
                Stop::RosterRow(k) => Some(k),
                _ => None,
            };
            if let Stop::RosterRow(k) = t {
                self.plan_roster_pick_row(k);
            }
            self.table.focus = match t {
                Stop::Table(c) => Some(c),
                _ => None,
            };
        }
        self.disarm();
    }

    /// Moves a list's choice; false at its end
    fn move_in_list(&mut self, i: usize, by: i32) -> bool {
        // The roster page's list goes from operative to operative, over its headings
        if self.screen == "planning_roster" && self.widgets()[i].id == 24 {
            return self.roster_list_step(by);
        }
        let n = self.list_len(i) as i32;
        let at = self.list_pick(i) as i32 + by;
        if at < 0 || at >= n {
            return false;
        }
        self.pick_in_list(i, at as usize);
        true
    }

    // ------------------------------------------------------------------ lists

    /// A list of the screen by its place in the screen's widgets: also while a window is open over the
    /// screen (the window's own widgets are not that list)
    fn list_widget(&self, i: usize) -> &Widget {
        let own = self.options.is_none() && (self.prompt.is_some() || self.choice.is_some()) && self.menus.screen(&self.screen).is_some_and(|s| !s.centred) && self.screen != "results";
        match self.menus.screen(&self.screen).filter(|_| own) {
            Some(s) => &s.widgets[i],
            None => &self.widgets()[i],
        }
    }

    /// The rows of a screen's list
    fn list_rows(&self, i: usize) -> Vec<String> {
        if let Some(list) = self.mods_list(i) {
            return self.mods_rows(list);
        }
        let w = self.list_widget(i);
        match (self.screen.as_str(), w.id) {
            (campaign_ui::SCREEN, id) => self.camp_rows(id),
            (custom_locks::RATINGS, id) => self.ratings_rows(id),
            ("custom_mission", 7) => mission_types().iter().map(|t| self.tables.text(&t.key)).collect(),
            ("custom_mission", 8) => self.content.levels.get(self.cm_type).map(|l| l.iter().map(|e| e.name.clone()).collect()).unwrap_or_default(),
            ("custom_mission", 9) => DIFFICULTIES.iter().map(|(k, _)| self.tables.text(k)).collect(),
            ("training", 3) => self.content.training.iter().map(|g| g.name.clone()).collect(),
            ("training", 4) => self.content.training.get(self.tr_group).map(|g| g.courses.iter().map(|e| e.name.clone()).collect()).unwrap_or_default(),
            // The kit page's open list (the middle's, or the uniforms' on the right)
            ("planning_kit", 11 | 15) => self.kit_open.as_ref().map(|o| o.rows.iter().map(|r| r.label.clone()).collect()).unwrap_or_default(),
            ("planning_roster", 24) => self.roster_list_texts(),
            ("planning_intel", 15) => self.intel_rows(),
            _ => Vec::new(),
        }
    }

    fn list_len(&self, i: usize) -> usize {
        self.list_rows(i).len()
    }

    fn list_pick(&self, i: usize) -> usize {
        if let Some(list) = self.mods_list(i) {
            return self.mods_pick(list);
        }
        let w = self.list_widget(i);
        match (self.screen.as_str(), w.id) {
            (campaign_ui::SCREEN, id) => self.camp_pick(id),
            (custom_locks::RATINGS, custom_locks::FILES) => self.ratings_pick(),
            ("custom_mission", 7) => self.cm_type,
            ("custom_mission", 8) => self.cm_level,
            ("custom_mission", 9) => self.cm_difficulty,
            ("training", 3) => self.tr_group,
            ("training", 4) => self.tr_course,
            ("planning_kit", 11 | 15) => self.kit_open.as_ref().map_or(0, |o| o.pick),
            ("planning_roster", 24) => self.roster_list_pick(),
            ("planning_intel", 15) => self.brief.entry,
            _ => 0,
        }
    }

    fn pick_in_list(&mut self, i: usize, at: usize) {
        let id = self.list_widget(i).id;
        let before = self.list_pick(i);
        if let Some(list) = self.mods_list(i) {
            self.mods_pick_row(list, at);
            if before != at {
                self.effects.push(Effect::Sound(self.list_widget(i).sound.clone().unwrap_or_else(|| "I_Select.wav".to_string())));
            }
            return;
        }
        match (self.screen.as_str(), id) {
            (campaign_ui::SCREEN, id) => self.camp_pick_row(id, at),
            (custom_locks::RATINGS, custom_locks::FILES) => self.ratings_pick_at(at),
            ("custom_mission", 7) => {
                if at != self.cm_type {
                    self.cm_type = at;
                    self.cm_level = 0;
                    self.locks_refilled();
                    self.cm_bring_down();
                    self.cm_say_type();
                    self.cm_new_pictures();
                }
            }
            ("custom_mission", 8) => {
                self.cm_level = at;
                self.cm_bring_down();
                self.cm_new_pictures();
            }
            ("custom_mission", 9) => self.cm_difficulty = at,
            ("training", 3) => {
                self.course_shown = None;
                if at != self.tr_group {
                    self.tr_group = at;
                    self.tr_course = 0;
                }
            }
            // Picking a course shows its first picture at once
            ("training", 4) => (self.tr_course, self.course_shown) = (at, None),
            ("planning_kit", 11 | 15) => {
                if let Some(o) = self.kit_open.as_mut() {
                    if o.pick != at {
                        o.desc_top = 0;
                    }
                    o.pick = at;
                }
                // Picking a line gives it to the operative at once, slot pictures and roster row too
                self.kit_take_pick();
            }
            ("planning_roster", 24) => self.roster_list_pick_at(at),
            ("planning_intel", 15) => self.intel_pick(at),
            _ => {}
        }
        if before != at {
            if let Some(s) = self.list_widget(i).sound.clone().or_else(|| Some("I_Select.wav".to_string())) {
                self.effects.push(Effect::Sound(s));
            }
        }
        self.keep_selection_visible();
    }

    /// The name a list's scroll is kept under: its screen, the options window's own lists apart
    pub(super) fn scroll_screen(&self) -> String {
        if self.options.is_some() { "options".to_string() } else { self.screen.clone() }
    }

    /// How many rows a list shows
    fn list_visible(&self, w: &Widget) -> usize {
        let h = w.list_area.get(1).copied().unwrap_or(w.h as i64) as f32;
        ((h / LIST_ROW).floor() as usize).max(1)
    }

    fn keep_selection_visible(&mut self) {
        let Some(s) = self.menus.screen(&self.screen) else { return };
        let lists: Vec<(usize, Widget)> = s.widgets.iter().cloned().enumerate().filter(|(_, w)| w.kind == Kind::List && w.list_highlight.is_some()).collect();
        let saved_options = self.options.take();
        for (i, w) in lists {
            let pick = self.list_pick(i);
            let shown = self.list_visible(&w);
            let key = (self.screen.clone(), i);
            let top = self.scroll.get(&key).copied().unwrap_or(0);
            let top = if pick < top { pick } else if pick >= top + shown { pick + 1 - shown } else { top };
            self.scroll.insert(key, top);
        }
        self.options = saved_options;
    }

    // ------------------------------------------------------------------ actions

    pub fn confirm(&mut self) {
        self.steered = true;
        if self.message.take().is_some() || self.reveal_results() {
            return;
        }
        if self.screen == "credits" && self.options.is_none() {
            return self.next_credit();
        }
        if self.helping() {
            return self.help_exit();
        }
        if let Some((d, at)) = self.options.as_ref().and_then(|o| o.open) {
            self.pick_dropdown(d, at);
            return;
        }
        // A prompt with nothing lit: the pad's confirm is Return (YES, or a notice's OK)
        if self.focus.is_none() && !self.asks_clear() && self.options.is_none() && self.message.is_none() && self.prompt.as_ref().is_some_and(|p| p.keys.contains_key("return")) {
            return self.enter();
        }
        if self.plan_win_open() {
            return self.plan_win_confirm();
        }
        if self.kit_window.is_some() && self.screen == "planning_kit" {
            return self.kit_window_confirm();
        }
        if self.execute_active() && self.exec_confirm() {
            return;
        }
        if self.plan_roster_confirm() {
            return;
        }
        if self.plan_map_hold_start() || self.plan_map_confirm() {
            return;
        }
        if self.kit_active() && self.kit_confirm() {
            return;
        }
        if self.plan_page_active() && self.plan_confirm() {
            return;
        }
        if let Some(cell) = self.table.focus.filter(|_| self.table_open()) {
            return self.table_act(cell);
        }
        if let Some(f) = self.focus.filter(|_| !self.on_our_slider()) {
            self.activate(f);
        }
    }

    pub fn back(&mut self) {
        self.steered = true;
        if self.message.take().is_some() || self.reveal_results() {
            return;
        }
        if self.helping() {
            return self.help_exit();
        }
        if self.remap.is_some() {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.remap_back();
        }
        if let Some(o) = self.options.as_mut() {
            if o.open.take().is_none() {
                self.close_options();
                self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            }
            return;
        }
        // The plan files' window, and the kit page's user kit window: back closes it, nothing done
        if self.plan_win_open() {
            return self.plan_win_back();
        }
        if self.kit_window.is_some() && self.screen == "planning_kit" {
            return self.kit_window_back();
        }
        // Escape in the prompt is its NO, in the quick menu its RETURN TO MISSION (their
        // handlers: keys.escape)
        if let Some(no) = self.prompt.as_ref().map(|p| p.keys.get("escape").copied().unwrap_or(PROMPT_NO)) {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.activate_prompt(no);
        }
        if self.choice.take().is_some() {
            self.focus = None;
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return;
        }
        if self.screen == custom_locks::RATINGS {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.close_ratings();
        }
        if self.screen == "results" {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.results_back();
        }
        if self.screen == campaign_ui::SCREEN && self.camp_back() {
            return;
        }
        if let Some(back) = self.menus.screen(&self.screen).filter(|s| s.centred).and_then(|s| s.keys.get("escape").copied()) {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.quick_action(back);
        }
        // The kit page with a list open: back closes it, the choice not taken
        if self.kit_active() && self.kit_back() {
            return;
        }
        // A planning page: the SELECTION window, as its menu button opens it
        if planning_page(&self.screen).is_some() {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.open_planning_select();
        }
        match self.screen.as_str() {
            "main_menu" | IN_GAME => {}
            _ => {
                self.effects.push(Effect::Sound("I_Select.wav".to_string()));
                self.goto("main_menu");
            }
        }
    }

    /// A bumper: the options window's previous or next tab
    pub fn tab(&mut self, by: i32) {
        self.steered = true;
        if self.helping() {
            return;
        }
        // The kit page's window has the bumpers; with a list open they scroll its description
        if self.screen == "planning_kit" && (self.kit_window.is_some() || (self.kit_active() && self.kit_scroll_description(-(by as f32)))) {
            return;
        }
        if self.plan_win_open() || self.choice.is_some() {
            return;
        }
        if self.remap.is_some() {
            return self.remap_tab(by);
        }
        // On a planning page the bumpers are the bottom bar's arrows, with no window or question over it
        if let Some(at) = planning_page(&self.screen).filter(|_| self.options.is_none()) {
            if self.prompt.is_none() && self.message.is_none() {
                self.tip_by = Some(TipBy::Focus);
                self.planning_step(at, by);
            }
            return;
        }
        let Some(o) = self.options.as_ref() else { return };
        self.tip_by = Some(TipBy::Focus);
        let mut names: Vec<String> = self.menus.screen("options").map(|s| s.pages.iter().map(|p| p.name.clone()).collect()).unwrap_or_default();
        names.extend(pages::PAGES.iter().map(|p| p.0.to_string()));
        let at = names.iter().position(|n| *n == o.page).unwrap_or(0) as i32;
        let next = (at + by).rem_euclid(names.len().max(1) as i32) as usize;
        if let Some(name) = names.get(next).cloned() {
            self.show_page(&name);
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
        }
    }

    fn show_page(&mut self, name: &str) {
        if let Some(o) = self.options.as_mut() {
            o.page = name.to_string();
            o.open = None;
        }
        if name == "mods" {
            self.mods_show();
        }
        // On one of the seven pages the focus goes to its first row, else to the page's tab
        if self.open_our_page().is_some() {
            self.show_slot(name);
            self.focus = self.default_focus();
        } else {
            let tab = self.tab_index(name);
            self.focus = tab.or_else(|| self.default_focus());
        }
        self.disarm();
    }

    fn tab_index(&self, page: &str) -> Option<usize> {
        if let Some(t) = self.menus.screen("options").and_then(|s| s.pages.iter().find(|p| p.name == page)).and_then(|p| p.tab) {
            return self.options_widgets.iter().position(|w| w.id == t);
        }
        self.slot_of(page)
    }

    fn activate(&mut self, i: usize) {
        let w = self.widgets()[i].clone();
        // The help window's one button always acts: the options' rules below are the page's
        if !self.helping() && self.disabled(&w) {
            return;
        }
        if let Some(s) = &w.sound {
            self.effects.push(Effect::Sound(s.clone()));
        } else if w.kind.is_button() {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
        }
        if self.remap.is_some() && !self.helping() {
            return self.remap_press(w.id);
        }
        if self.options.is_some() && !self.helping() {
            return self.activate_option(i, &w);
        }
        if self.prompt.is_some() {
            return self.activate_prompt(w.id);
        }
        if self.choice.is_some() {
            return self.choice_action(w.id);
        }
        // The planning pages: the bottom bar's arrows step through them
        let screen = self.screen.clone();
        if self.planning_arrow(&screen, w.id) {
            return;
        }
        match self.screen.as_str() {
            // The WATCH MODE box, and each team's two counters, which lead that team
            "planning_execute" if w.id == plan_pages::WATCH_ID => self.exec_set(plan_pages::Part::Watch),
            "planning_execute" if (plan_pages::CODES_ID..plan_pages::OBJECTIVES_ID).contains(&w.id) => {
                self.exec_set(plan_pages::Part::Team((w.id - plan_pages::CODES_ID) as usize % roster_page::TEAMS))
            }
            "quick_menu" => self.quick_action(w.id),
            "results" => self.results_action(w.id),
            "main_menu" => {
                let flow = self.menus.screen("main_menu").and_then(|s| s.flow.get(&w.id)).cloned().unwrap_or_default();
                match flow.split_once(' ').unwrap_or((flow.as_str(), "")) {
                    ("goto", "custom_mission") => {
                        self.forget_milestone();
                        // A mission started from the main menu is a new planning session
                        self.planner = None;
                        self.goto("custom_mission")
                    }
                    ("goto", "training") => {
                        self.forget_milestone();
                        self.goto("training")
                    }
                    ("goto", "campaign") if self.menus.screen(campaign_ui::SCREEN).is_some() => {
                        self.forget_milestone();
                        self.planner = None;
                        self.goto(campaign_ui::SCREEN)
                    }
                    ("goto", "credits") => self.goto("credits"),
                    ("open", "options") => self.open_options(),
                    ("quit", _) => self.effects.push(Effect::Quit),
                    // Campaign (phase 3), multiplayer and replays are not built yet; CAMPAIGN and MULTIPLAYER
                    // still delete the milestone plan, as every mode the main menu starts does
                    (verb, what) => {
                        if verb == "goto" && ["multiplayer", "campaign"].contains(&what) {
                            self.forget_milestone();
                        }
                        self.message = Some(format!("{}: NOT IN THIS BUILD YET", w.text_key.as_deref().map(|k| self.tables.text(k)).unwrap_or_else(|| what.to_uppercase())));
                    }
                }
            }
            "custom_mission" => match w.id {
                0 => self.start_custom(),
                1 => self.open_options(),
                2 => self.goto("main_menu"),
                3 => self.terrorists = TERRORISTS.0,
                4 => self.terrorists = (self.terrorists.min(self.most_terrorists()) - 1).max(TERRORISTS.0),
                5 => self.terrorists = (self.terrorists + 1).min(self.most_terrorists()),
                6 => self.terrorists = self.most_terrorists(),
                _ => {}
            },
            "training" => match w.id {
                0 => self.start_training(),
                1 => self.open_options(),
                2 => self.goto("main_menu"),
                _ => {}
            },
            "credits" => self.goto("main_menu"),
            custom_locks::RATINGS => self.ratings_action(w.id),
            campaign_ui::SCREEN => self.camp_action(w.id),
            // The planning page's tabs open their panels
            "planning_kit" => self.kit_action(w.id),
            "planning_roster" => self.roster_action(w.id),
            "planning_briefing" | "planning_intel" => self.brief_action(w.id),
            "planning_team" => self.team_action(w.id),
            "planning_plan" => match w.id {
                19..=34 => self.plan_recon_action(w.id),
                35..=58 => self.orders_click(w.id),
                16 => {
                    self.panel = "recon".to_string();
                    self.plan_roster_focus = None;
                    let last = self.plan_recon_row;
                    self.plan_recon_pick(last);
                }
                17 => {
                    self.panel = "orders".to_string();
                    self.plan_roster_focus = None;
                    if let Some(m) = self.plan_map.as_mut() {
                        m.recon_highlight = None;
                    }
                }
                18 => {
                    self.panel = "roster".to_string();
                    self.plan_roster_focus = None;
                    if let Some(m) = self.plan_map.as_mut() {
                        m.recon_highlight = None;
                    }
                }
                id => self.plan_map_action(id),
            },
            _ => {}
        }
    }

    fn activate_option(&mut self, i: usize, w: &Widget) {
        // A tab shows its page; the last button (EXIT, "MAIN MENU") closes the window
        if let Some(p) = self.menus.screen("options").and_then(|s| s.pages.iter().find(|p| p.tab == Some(w.id))).map(|p| p.name.clone()) {
            return self.show_page(&p);
        }
        if let Some(k) = self.slot_page(w) {
            return self.show_page(pages::PAGES[k].0);
        }
        match w.rule.as_deref() {
            Some("slots_up") => return self.scroll_slots(-1),
            Some("slots_down") => return self.scroll_slots(1),
            Some("back") => return self.press_back(i),
            _ => {}
        }
        if w.id == 91 && w.page.as_deref() == Some("all") {
            return self.open_remap();
        }
        if w.text_key.as_deref() == Some("OMW_EXIT") {
            return self.close_options();
        }
        if self.mods_open() && w.page.as_deref() == Some("mods") && (mods_page::ACTIVATE..=mods_page::DECREASE).contains(&w.id) {
            return self.mods_press(w.id);
        }
        if w.kind == Kind::Dropdown {
            let at = self.pick_of(w);
            self.open_dropdown(i, at);
            return;
        }
        if w.button_type == 1 {
            let on = !self.toggled(w);
            match self.cvar_of(w) {
                Some(c) => {
                    self.cvars.insert(c.clone(), Cvar::Bool(on));
                    self.effects.push(Effect::Cvar(format!("{c} {}", on as u8)));
                    if let Some(with) = turned_with(&c) {
                        self.cvars.insert(with.to_string(), Cvar::Bool(on));
                        self.effects.push(Effect::Cvar(format!("{with} {}", on as u8)));
                    }
                    self.sync_disable_default();
                    // ACTION MUSIC turned on plays at once; MENU MUSIC turned off stops the track
                    match (c.as_str(), on) {
                        ("music", true) => self.cd_game_track(),
                        ("menu_music", false) => self.cd_stop(),
                        _ => {}
                    }
                }
                None => {
                    if let Some(o) = self.options.as_mut() {
                        o.toggles.insert(w.id, on);
                    }
                }
            }
            return;
        }
        if let Some(s) = self.sliders().into_iter().find(|s| s.left == i || s.right == i) {
            let by = if s.left == i { -1 } else { 1 };
            let level = self.level(&s);
            self.set_level(&s, level + by);
            let left = self.options_widgets[s.left].id;
            if self.options_widgets[s.left].page.as_deref() == Some("sound") && crate::sound::test_sound(left).is_some() {
                self.effects.push(Effect::TestSound(left));
            }
        }
    }

    /// Opens dropdown `d` with the focus on choice `at`, scrolled to show it
    fn open_dropdown(&mut self, d: usize, at: usize) {
        let top = self.dropdown_top(d, at);
        if let Some(o) = self.options.as_mut() {
            o.open = Some((d, at));
            o.open_top = top;
        }
    }

    /// How many choices the open list of dropdown `d` shows: all of them, or as many as fit
    /// above the options panel's lower edge (the rest scroll)
    fn dropdown_rows(&self, d: usize) -> usize {
        let w = &self.options_widgets[d];
        let r = rect_of(w, &self.assets, &self.tables);
        let fit = ((DROPDOWN_BOTTOM - (r[1] + r[3])) / r[3]).floor().max(1.0) as usize;
        w.item_keys.len().min(fit)
    }

    /// The first choice of the open list of `d` shown, moved the least that shows choice `at`
    fn dropdown_top(&self, d: usize, at: usize) -> usize {
        let (rows, n) = (self.dropdown_rows(d), self.options_widgets[d].item_keys.len());
        let top = self.options.as_ref().map_or(0, |o| o.open_top);
        let top = if at < top { at } else if at >= top + rows { at + 1 - rows } else { top };
        top.min(n.saturating_sub(rows))
    }

    /// `text` cut to fit `max` wide in `font`
    fn clipped(&self, font: &str, text: &str, max: f32) -> String {
        let mut text = text.to_string();
        while !text.is_empty() && self.assets.text_width(font, None, &text) > max {
            text.pop();
        }
        text
    }

    /// Writes DETAIL LEVEL `level`'s preset into the settings (and into the window's copy of them)
    fn apply_detail_preset(&mut self, level: usize) {
        for (name, v) in detail_preset(level) {
            match self.cvars.get_mut(name) {
                Some(Cvar::Bool(b)) => *b = v != 0.0,
                Some(Cvar::Int { value, .. }) => *value = v as usize,
                Some(Cvar::Float { value, .. }) => *value = v,
                _ => continue,
            }
            self.effects.push(Effect::Cvar(format!("{name} {v}")));
        }
    }

    fn pick_dropdown(&mut self, d: usize, at: usize) {
        let w = self.options_widgets[d].clone();
        if w.rule.as_deref() == Some("look") {
            if let Some(o) = self.options.as_mut() {
                o.open = None;
            }
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.apply_look(at);
        }
        match self.cvar_of(&w) {
            Some(c) => {
                let line = match self.cvars.get_mut(&c) {
                    Some(Cvar::Name { value, names, .. }) => {
                        *value = at;
                        names.get(at).map(|n| format!("{c} {}", crate::command::quote(n)))
                    }
                    Some(Cvar::Int { value, .. }) => {
                        *value = at;
                        None
                    }
                    _ => None,
                };
                self.effects.push(Effect::Cvar(line.unwrap_or_else(|| format!("{c} {at}"))));
                // DETAIL LEVEL writes its preset into the ADVANCED rows (the original's window does
                // it when its list is picked, not when the setting is read)
                if c == "detail_level" {
                    self.apply_detail_preset(at);
                }
            }
            None => {
                if let Some(o) = self.options.as_mut() {
                    o.picks.insert(w.id, at);
                }
            }
        }
        if let Some(o) = self.options.as_mut() {
            o.open = None;
        }
        self.effects.push(Effect::Sound("I_Select.wav".to_string()));
    }

    fn start_custom(&mut self) {
        if !self.cm_locked() {
            self.start_chosen();
        }
    }

    /// The level picked, started whether it is locked or not (the game's way back to its planning)
    fn start_chosen(&mut self) {
        self.keep_custom_choices();
        let Some(e) = self.content.levels.get(self.cm_type).and_then(|l| l.get(self.cm_level)) else { return };
        let mut words = vec!["--mission".to_string(), e.mission.clone(), "--difficulty".to_string(), DIFFICULTIES[self.cm_difficulty].1.to_string()];
        if self.cm_takes_terrorists() {
            words.extend(["--terrorists".to_string(), self.terrorists.min(self.most_terrorists()).to_string()]);
        }
        // A mission with a plan opens its planning pages first; the game starts from the last one
        let difficulty = crate::mission::Difficulty::parse(DIFFICULTIES[self.cm_difficulty].1).unwrap_or_default();
        let mission = e.mission.clone();
        if self.enter_planning(&mission, difficulty, None) {
            // The limit goes by the file picked: another type's file of the same name has its own line
            if let Some(t) = mission_types().get(self.cm_type) {
                let base = crate::mission::typed_name(&mission).map_or(mission.as_str(), |(stem, _)| stem);
                self.roster_limit = self.listed_operatives(&format!("{base}.{}", t.ext));
            }
            return self.goto(PLANNING_PAGES[0]);
        }
        self.effects.push(Effect::Start(words));
    }

    /// A bottom-bar arrow of a planning page: true when widget `id` of `page` was one
    fn planning_arrow(&mut self, page: &str, id: i64) -> bool {
        let Some(at) = planning_page(page) else { return false };
        // The arrows are ids 0 and 1 on the pages, 1 and 2 on the planning page
        let first = if page == "planning_plan" { 1 } else { 0 };
        match id - first {
            0 => self.planning_step(at, -1),
            1 => self.planning_step(at, 1),
            // The floppy, help (?) and menu buttons along the right of the bottom bar
            5 => self.open_plan_window(),
            6 => self.open_plan_help(),
            7 => self.open_planning_select(),
            _ => return false,
        }
        true
    }

    /// Step from page `at` of the planning pages: the next page, the one before, or (forward from
    /// the last one) to action
    fn planning_step(&mut self, at: usize, by: i32) {
        // Forward from INTEL asks about HQ's plan, once in a planning session
        if by > 0 && PLANNING_PAGES.get(at).copied() == Some("planning_intel") && self.hq_prompt() {
            return;
        }
        // The roster page's next needs an operative, the team page's every one on a team, the plan
        // page's a point in every team's plan that has operatives: else the page's status prompt
        if by > 0 {
            let blocked = self.planner.as_ref().map(|p| match PLANNING_PAGES.get(at).copied() {
                Some("planning_roster") => (!roster_page::roster_next(&p.plan)).then_some("PMRW_STATUS_PROMPT"),
                Some("planning_team") => (!roster_page::team_next(&p.plan)).then_some("PMTW_STATUS_PROMPT"),
                Some("planning_plan") => (!plan_map_ui::plan_next(&p.plan)).then_some("PMPW_STATUS_PROMPT"),
                _ => None,
            });
            if let Some(Some(key)) = blocked {
                // In the prompt window with OK alone (its ATTENTION window); a note without it
                if !self.show_prompt("prompt", key, "ok", false) {
                    self.message = Some(self.tables.text(key));
                }
                return;
            }
        }
        // BRIEFING's forward plays one of its two tracks once
        if by > 0 && at == 0 {
            self.cd_game_track();
        }
        if by > 0 {
            match PLANNING_PAGES.get(at + 1).filter(|next| self.menus.screen(next).is_some()) {
                Some(next) => self.goto(next),
                // Forward from the last page: the question, then to action
                None => self.exec_proceed(),
            }
        } else if let Some(prev) = at.checked_sub(1).and_then(|p| PLANNING_PAGES.get(p)) {
            self.goto(prev);
        } else if !self.show_prompt("prompt", "PMBW_CANCEL_PROMPT", CANCEL_MISSION, false) {
            self.leave_planning();
        }
    }

    /// The screen the planning pages were entered from
    fn leave_planning(&mut self) {
        let to = match () {
            _ if self.camp_play.is_some() => campaign_ui::SCREEN,
            _ if self.training_play => "training",
            _ => "custom_mission",
        };
        self.goto(to);
    }

    /// F1: the help window of a planning page with nothing over it
    pub fn f1_help(&mut self) {
        if self.mods_open() && self.prompt.is_none() && self.message.is_none() && self.options.as_ref().is_some_and(|o| o.open.is_none()) {
            return self.open_mod_help();
        }
        let clear = self.options.is_none() && self.prompt.is_none() && self.choice.is_none() && self.message.is_none() && self.plan_win.is_none() && self.kit_window.is_none();
        if clear && planning_page(&self.screen).is_some() {
            self.open_plan_help();
        }
    }

    /// Entering a mission's planning pages: the one shared plan is loaded for it (kept when it is
    /// already the mission's, so the pages go on with the same changes). False when the mission
    /// has no plan.
    pub fn enter_planning(&mut self, mission: &str, difficulty: crate::mission::Difficulty, campaign: Option<&Path>) -> bool {
        if !self.planner.as_ref().is_some_and(|p| p.mission == mission && p.difficulty == difficulty) {
            let texts = self.planning_load_texts(mission);
            self.show_loading("LOAD_PP_INITIATE", &texts);
            let full = crate::plan::planner::Planner::enter(mission, difficulty, campaign);
            self.show_loading("LOAD_PP_ESTABLISH", &texts);
            // A custom mission's planning starts with nothing of the plan: HQ's plan comes only from
            // the question's YES (or LOAD). A campaign's copy is loaded as it was.
            let hq = full.as_ref().filter(|_| campaign.is_none()).map(|p| p.source.clone());
            let planner = if campaign.is_some() { full } else { full.map(crate::plan::planner::Planner::blanked) };
            // With no default plan the pages still open, on the mission alone, and no question of HQ's plan
            let planner = planner.or_else(|| crate::plan::planner::Planner::from_mission(mission, difficulty));
            self.start_planning(planner, hq, campaign.map(|_| mission));
            // A custom mission's own limit; training and the campaign take the eight
            if campaign.is_none() {
                self.roster_limit = self.operatives_of(mission, difficulty);
            }
            self.show_loading("LOAD_PP_VERIFY", &texts);
            self.end_loading();
            self.say_launcher_orders();
        }
        self.planner.is_some()
    }

    /// The most operatives MaxOperatives gives the mission's file (the eight without a line)
    fn operatives_of(&self, mission: &str, difficulty: crate::mission::Difficulty) -> usize {
        // A lone wolf beside a campaign mission is for one man, whatever way it is entered
        if crate::mission::typed_name(mission).is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("lwf")) {
            return 1;
        }
        let file = crate::mission::named(mission, difficulty).and_then(|f| crate::mission::definition(&f));
        let name = file.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned());
        name.map_or(roster_page::MOST_ON_ROSTER, |n| self.listed_operatives(&n))
    }

    fn listed_operatives(&self, file: &str) -> usize {
        crate::custom_levels::Caps::load(&self.assets.dp).listed_operatives(file).unwrap_or(roster_page::MOST_ON_ROSTER)
    }

    /// A planning session on `planner`, everything of the last one let go; `campaign_mission` is a campaign mission's name
    fn start_planning(&mut self, planner: Option<crate::plan::planner::Planner>, hq: Option<PathBuf>, campaign_mission: Option<&str>) {
        // A plan taken with nothing in it takes no orders either
        let taken = planner.as_ref().filter(|p| p.plan.teams.iter().any(|t| !t.orders.is_empty()));
        self.plan_carried = taken.map(|p| crate::plan::orders_file::Carried::load(&p.source)).unwrap_or_default();
        (self.planner, self.hq_default) = (planner, hq);
        self.record_kits = None;
        self.roster_limit = roster_page::MOST_ON_ROSTER;
        self.plan_worked = None;
        // The page's left panel is open for each planning session
        self.plan_left = true;
        self.brief = brief_pages::Pages::default();
        (self.plan_map, self.plan_map_tried, self.plan_team) = (None, false, 0);
        self.plan_first_open = true;
        self.plan_recon_seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        (self.plan_router, self.plan_router_tried) = (None, false);
        // A campaign mission's file says who can be offered; a custom mission offers everyone
        self.roster_mods = campaign_mission.and_then(|mission| self.assets.dp.find(&format!("mission/{mission}.mis"))).and_then(|p| std::fs::read(p).ok()).map(|b| {
            let text = String::from_utf8_lossy(&b);
            // The weeks since the last mission count even in a file with no modifiers
            roster_page::Modifiers { weeks: roster_page::parse_weeks(&text), ..roster_page::parse_modifiers(&text).unwrap_or_default() }
        });
        self.roster_tile = None;
        (self.team_left, self.team_box) = (None, None);
        if let Some(ops) = self.roster_ops.get_mut() {
            roster_page::start_state(ops, self.camp_saved.as_deref(), self.roster_mods.as_ref());
        }
    }

    /// Going to action from the planning pages: the plan is written as the milestone plan under
    /// `root` (our user data folder) and the game starts from it
    /// The launcher's planning: the plan as it is now goes back into the file handed over, when it was changed
    /// False when it could not be written: the player is told, in a window, and may leave all the same the next time
    pub fn keep_launcher_plan(&mut self) -> bool {
        let (Some(handed), Some(planner)) = (self.launcher_plan.as_ref(), self.planner.as_ref()) else { return true };
        if crate::plan::read(&handed.file).is_ok_and(|p| p == planner.plan) {
            return true;
        }
        let Err(e) = self.plan_carried.save(&planner.plan, &handed.file, true) else {
            self.plan_loss_told = false;
            return true;
        };
        let said = format!("Could not keep the plan: {e:#}. Leave again to go without the changes.");
        eprintln!("{said}");
        if std::mem::replace(&mut self.plan_loss_told, true) {
            return true;
        }
        if !self.show_prompt("prompt", &format!("@{said}"), "ok", false) {
            self.message = Some(said);
        }
        false
    }

    /// Says once, as a plan is opened, that it has orders these pages do not show
    pub(super) fn say_launcher_orders(&mut self) {
        let Some(planner) = self.planner.as_ref() else { return };
        let n = self.plan_carried.hidden(&planner.plan);
        if n > 0 {
            self.message = Some(plan_edit_ui::launcher_orders_words(n));
        }
    }

    /// The launcher's PLAN: the mission's planning with the plan handed over, from its first page
    fn enter_launcher_plan(&mut self, handed: LauncherPlan) {
        let texts = self.planning_load_texts(&handed.mission);
        self.show_loading("LOAD_PP_INITIATE", &texts);
        let loaded = crate::plan::planner::Planner::load(&handed.mission, handed.difficulty, &handed.file);
        self.show_loading("LOAD_PP_ESTABLISH", &texts);
        let planner = match loaded {
            Ok(p) => p,
            // Nothing to plan with: back to the launcher
            Err(e) => {
                eprintln!("no plan for the planning pages: {e:#}");
                self.end_loading();
                self.effects.push(Effect::Quit);
                return;
            }
        };
        let hq = crate::mission::named(&handed.mission, handed.difficulty).and_then(|f| crate::mission::default_plan(&f));
        self.start_planning(Some(planner), hq, None);
        self.show_loading("LOAD_PP_VERIFY", &texts);
        self.end_loading();
        // The question after INTEL would put HQ's plan over the handed one
        self.brief.hq_asked = true;
        self.terrorists = handed.terrorists.unwrap_or(self.terrorists);
        self.launcher_plan = Some(handed);
        self.goto(PLANNING_PAGES[0]);
        self.say_launcher_orders();
    }

    pub fn go_to_action(&mut self, root: &Path) -> bool {
        let Some(planner) = self.planner.as_ref() else { return false };
        match planner.write_milestone(root) {
            Ok(path) => {
                // The orders the pages do not show go with the milestone plan and the copy of it
                if self.plan_carried != Default::default() {
                    if let Err(e) = self.plan_carried.save(&planner.plan, &path, true) {
                        self.message = Some(format!("{e:#}"));
                        return false;
                    }
                    if crate::plan::last_played::keep(&path, root).is_err() {
                        let _ = std::fs::remove_file(crate::plan::last_played::path(root));
                    }
                } else {
                    crate::plan::orders_file::remove_beside(&path);
                    crate::plan::orders_file::remove_beside(&crate::plan::last_played::path(root));
                }
                let mut words = planner.start_words(&path);
                // A campaign mission whose save or plan copy could not be written does not start (the message says why)
                if !self.camp_action_start(&path) {
                    return false;
                }
                // WATCH MODE ticked: the mission starts in the original's observer mode
                if self.exec_watch {
                    words.push("--observe".to_string());
                }
                if !self.keep_launcher_plan() {
                    return false;
                }
                self.effects.push(Effect::Start(words));
                true
            }
            Err(e) => {
                self.message = Some(format!("{e:#}"));
                false
            }
        }
    }

    /// Whether `mission` is a training course the mission list gives as a plan file
    pub fn plan_course(&self, mission: &str) -> bool {
        self.content.training.iter().any(|g| g.courses.iter().zip(&g.planned).any(|(e, planned)| !planned && e.mission.eq_ignore_ascii_case(mission)))
    }

    fn start_training(&mut self) {
        let Some(g) = self.content.training.get(self.tr_group) else { return };
        let Some(e) = g.courses.get(self.tr_course) else { return };
        let mission = e.mission.clone();
        // A course listed as a mission opens planning first
        if g.planned.get(self.tr_course) == Some(&true) && self.enter_planning(&mission, Default::default(), None) {
            self.training_play = true;
            // Training takes the eight, whatever MaxOperatives lists (it is the custom missions' file)
            self.roster_limit = roster_page::MOST_ON_ROSTER;
            return self.goto(PLANNING_PAGES[0]);
        }
        self.effects.push(Effect::Start(vec!["--mission".to_string(), mission]));
    }

    // ------------------------------------------------------------------ the pointer

    pub fn pointer_moved(&mut self, at: [f32; 2]) {
        self.pointer = at;
        self.pointer_seen = true;
        // Under a movie the pointer is only followed; what it points at is found when that is over
        if self.movies.is_some() {
            self.moved_under_movie = true;
            return;
        }
        self.steered = false;
        if self.bar_drag() {
            return;
        }
        self.tip_by = Some(TipBy::Pointer);
        if self.message.is_some() {
            return;
        }
        if self.options.as_ref().is_some_and(|o| o.open.is_some()) {
            return;
        }
        if self.plan_win_open() {
            return self.plan_win_hover();
        }
        if self.screen == "planning_kit" && self.kit_window_hover() {
            return;
        }
        // The pointer takes the focus: what is under it shows highlighted
        if let Some((i, _)) = self.focusable().into_iter().rev().find(|(_, r)| contains(*r, at)) {
            self.plan_map_focus = false;
            self.plan_roster_focus = None;
            self.focus = Some(i);
            self.table.focus = None;
            self.kit_focus = None;
            self.plan_focus = None;
        } else if self.screen == "results" {
            // Over the table a cell takes the focus from the buttons, for its column's help line
            self.table.focus = self.table_cell_at(at);
            if self.table.focus.is_some() {
                self.focus = None;
            }
        } else if self.plan_page_active() {
            self.plan_hover(at);
        } else if self.execute_active() {
            self.exec_hover(at);
        } else if self.kit_active() {
            // The kit page's slot buttons are not widgets: one under the pointer is lit
            if let Some(part) = self.kit_assign_hit(at) {
                self.kit_focus = Some(kit_page::Target::Assign(part));
                self.focus = None;
            }
        }
    }

    pub fn press(&mut self) {
        if self.movies.is_some() {
            return;
        }
        self.mouse_down = true;
        if self.message.is_some() || self.reveal_results() {
            return;
        }
        if let Some((d, _)) = self.options.as_ref().and_then(|o| o.open) {
            let w = &self.options_widgets[d];
            let r = rect_of(w, &self.assets, &self.tables);
            let row = ((self.pointer[1] - (r[1] + r[3])) / r[3]).floor();
            let top = self.options.as_ref().map_or(0, |o| o.open_top);
            if self.pointer[0] >= r[0] && self.pointer[0] < r[0] + r[2] && row >= 0.0 && (row as usize) < self.dropdown_rows(d) {
                self.pick_dropdown(d, top + row as usize);
            } else if let Some(o) = self.options.as_mut() {
                o.open = None;
            }
            return;
        }
        // The plan files' window and the kit page's user kit window take every press (on the release)
        if self.plan_win_open() || (self.kit_window.is_some() && self.screen == "planning_kit") {
            return;
        }
        // The scroll bars: arrows, thumb and track take the press (their rows are not picked)
        if self.bar_press() {
            return;
        }
        // The kit page's roster: a click on a row selects that operative
        if self.screen == "planning_kit" && self.options.is_none() && self.prompt.is_none() && self.choice.is_none() && self.kit_click() {
            return;
        }
        let hit = self.focusable().into_iter().rev().find(|(_, r)| contains(*r, self.pointer));
        if hit.is_none() && let Some(cell) = self.table_cell_at(self.pointer) {
            return self.table_act(cell);
        }
        // The roster page's tiles, the team page's rows and members: a click selects him
        if hit.is_none() && self.plan_page_active() && self.plan_click() {
            return;
        }
        if hit.is_none() && self.execute_active() && self.exec_click() {
            return;
        }
        if hit.is_none() && self.plan_roster_press() {
            return;
        }
        if hit.is_none() && self.plan_map_press() {
            return;
        }
        let Some((i, r)) = hit else { return };
        let w = self.widgets()[i].clone();
        if w.kind == Kind::List {
            self.focus = Some(i);
            let top = self.scroll.get(&(self.scroll_screen(), i)).copied().unwrap_or(0);
            let inset = w.list_text_inset.get(1).copied().unwrap_or(0) as f32;
            let hl = w.list_highlight_args.get(2).copied().unwrap_or(inset as i64) as f32;
            let row = ((self.pointer[1] - r[1] - hl.min(inset)) / LIST_ROW).floor();
            if row >= 0.0 {
                let at = top + row as usize;
                // Under the ratings' last shown row there is nothing
                let under = self.screen == custom_locks::RATINGS && row as usize >= self.list_visible(&w);
                if at < self.list_len(i) && !under {
                    self.pick_in_list(i, at);
                }
            }
            return;
        }
        self.pressed = Some(i);
        self.focus = Some(i);
        // The map buttons of the press kind act now
        if !self.disabled(&w) {
            self.plan_map_button_down(w.id);
        }
    }

    pub fn release(&mut self) {
        if self.movies.is_some() {
            return;
        }
        let was_down = std::mem::replace(&mut self.mouse_down, false);
        self.kit_held = None;
        // The mouse's release ends a held map button, whatever is on top of the page now
        if self.mouse_hold.is_some() {
            self.plan_map_mouse_up();
        }
        if self.bar_release() {
            return;
        }
        if self.message.take().is_some() {
            return;
        }
        // A click in the credits goes on to the next picture
        if self.screen == "credits" && self.options.is_none() {
            if was_down {
                self.next_credit();
            }
            return;
        }
        if self.plan_win_open() {
            return self.plan_win_press();
        }
        // The kit page's user kit window picks on the release, so that a note the pick leaves
        // (the file could not be read) stays up
        if self.kit_window.is_some() && self.screen == "planning_kit" {
            return self.kit_window_press();
        }
        let Some(i) = self.pressed.take() else { return };
        if self.plan_map_press_kind(i) {
            return self.plan_map_mouse_up();
        }
        let still = self.focusable().into_iter().any(|(j, r)| j == i && contains(r, self.pointer));
        if still {
            self.activate(i);
        }
    }

    pub fn wheel(&mut self, by: f32) {
        if self.movie_wheel() {
            return;
        }
        // One step a whole notch, as the arrows and the pad move one: small turns add up first
        if by * self.wheel_rest < 0.0 {
            self.wheel_rest = 0.0;
        }
        self.wheel_rest += by;
        if self.wheel_rest.abs() < 1.0 {
            return;
        }
        let by = self.wheel_rest.signum();
        self.wheel_rest = 0.0;
        if self.over_slots() {
            return self.scroll_slots(-by as i32);
        }
        if self.plan_win_open() {
            return self.plan_win_wheel(by);
        }
        if self.prompt.is_some() {
            return self.prompt_scroll(-by as i32);
        }
        if self.kit_active() && self.kit_wheel(by) {
            return;
        }
        if self.brief_active() && self.brief_wheel(by) {
            return;
        }
        if self.execute_active() && self.exec_wheel(by) {
            return;
        }
        if self.roster_active() && self.roster_wheel(by) {
            return;
        }
        if self.table_wheel(by) {
            return;
        }
        if let Some((d, at)) = self.options.as_ref().and_then(|o| o.open) {
            let n = self.options_widgets[d].item_keys.len();
            self.open_dropdown(d, if by > 0.0 { at.saturating_sub(1) } else { (at + 1).min(n.saturating_sub(1)) });
            return;
        }
        if let Some(f) = self.focus.filter(|f| self.widgets().get(*f).is_some_and(|w| w.kind == Kind::List)) {
            self.move_in_list(f, if by > 0.0 { -1 } else { 1 });
        }
    }

    /// Show `line` over the menus for `seconds`, whatever page they go to
    pub fn show_debug_notice(&mut self, line: String, seconds: f32) {
        self.debug_notice = Some((line, self.time + seconds));
    }

    /// The dump line still showing, if its time has not passed
    pub fn debug_notice(&self) -> Option<&str> {
        self.debug_notice.as_ref().filter(|(_, until)| self.time < *until).map(|(line, _)| line.as_str())
    }

    pub fn tick(&mut self, dt: f32) {
        self.time += dt;
        // The screen under a movie waits for it
        if self.movies.is_some() {
            return;
        }
        self.screen_time += dt;
        self.bar_tick();
        // A won mission's picture gives way to the results after a while, as it does to a click
        if self.screen == "results" && self.screen_time >= debrief::PICTURE_SECONDS {
            self.reveal_results();
        }
        if self.screen == plan_pages::EXECUTE {
            self.lamp.tick(dt);
        }
        self.update_tip();
        self.plan_map_tick(dt);
        self.brief_tick();
        self.camp_tick();
        self.cm_tick();
        self.course_tick();
        if self.screen == "credits" && self.options.is_none() {
            let slides = self.credit_slides();
            self.slide_time += dt;
            if let Some(s) = slides.get(self.slide) {
                if self.slide_time * 1000.0 >= s.ms as f32 {
                    self.next_credit();
                }
            }
        }
    }

    /// The credits' next picture; after the last one, back to the main menu
    fn next_credit(&mut self) {
        self.slide_time = 0.0;
        self.slide += 1;
        if self.slide >= self.credit_slides().len() {
            // The campaign's credits are followed by the final movie
            let movie = std::mem::take(&mut self.final_movie_due);
            // Credits that end the program do so after the movie
            if self.credits_end_quits {
                self.quit_after_movies = true;
                if movie {
                    self.play_movies(&[movie::FINAL_MOVIE], movie::Skip::Release);
                } else {
                    self.effects.push(Effect::Quit);
                }
                return;
            }
            self.goto("main_menu");
            if movie {
                self.play_movies(&[movie::FINAL_MOVIE], movie::Skip::Release);
            }
        }
    }

    /// Black Ops has credits_01..12 only, so the long set runs
    fn credit_slides(&self) -> Vec<layout::Slide> {
        let has = |bitmap: &str| self.assets.bitmap_path(bitmap).is_some();
        let from_menus = match self.menus.screen("credits") {
            Some(s) if !s.slides_long.is_empty() || !s.slides_short.is_empty() => Some((s.slides_long.clone(), s.slides_short.clone())),
            _ => None,
        };
        match from_menus {
            Some((long, short)) => if long.first().is_some_and(|sl| has(&sl.bitmap)) { long } else { short },
            // a menus file without the slides: the program's own table of them
            None => crate::exe_tables::current().credit_slides(has),
        }
    }

    // ------------------------------------------------------------------ tips

    /// The player's ShowTooltips: our setting, else what the original stores, else on (its default)
    pub(super) fn tips_on(&self) -> bool {
        match self.cvars.get("show_tooltips") {
            Some(Cvar::Bool(on)) => *on,
            _ => self.registry.get("ShowTooltips").and_then(|v| v.as_bool()).unwrap_or(true),
        }
    }

    /// A widget's tip, if it has one
    fn tip_text(&self, w: &Widget) -> Option<String> {
        // A label whose text is wider than its place tips the whole of it
        if w.kind == Kind::Label && w.w > 0 {
            let (shown, text) = self.label_shown(w);
            if self.assets.text_width(shown.font.as_deref().unwrap_or("DEFAULT"), shown.char_gap, &text) > shown.w as f32 {
                return Some(text);
            }
        }
        let k = self.mods_tip(w).or(w.tooltip_key.as_deref())?;
        let text = k.strip_prefix('@').map_or_else(|| self.tables.text(k), str::to_string);
        (!text.trim().is_empty()).then_some(text)
    }

    /// The widget whose tip is due, by its place in the active widgets: the one under the pointer
    /// with a tip (the topmost), or the one with the focus. None while a note or an open dropdown
    /// list is up, or with tips off.
    fn tip_widget(&self) -> Option<usize> {
        if self.open_our_page() == Some("hud") {
            return None;
        }
        if !self.tips_on() || self.message.is_some() || self.options.as_ref().is_some_and(|o| o.open.is_some()) {
            return None;
        }
        let ws = self.widgets();
        match self.tip_by? {
            TipBy::Focus => self.focus.filter(|f| ws.get(*f).is_some_and(|w| self.visible(w) && self.tip_text(w).is_some())),
            TipBy::Pointer => (0..ws.len())
                .filter(|i| self.visible(&ws[*i]) && self.tip_text(&ws[*i]).is_some() && contains(rect_of(&ws[*i], &self.assets, &self.tables), self.pointer))
                .max_by_key(|i| (ws[*i].layer, *i)),
        }
    }

    /// The tip's box for a line: its size
    fn tip_size(&self, text: &str) -> [f32; 2] {
        // No wider than the screen, a pixel clear of each side
        let w = self.assets.text_width(tooltip::FONT, None, text).min(GRID[0] - tooltip::INSET * 2.0 - 2.0);
        tooltip::size(w, self.assets.text_height(tooltip::FONT))
    }

    /// A new control come onto starts its tip's time; a tip due is placed when it first shows, and
    /// stays there while it shows
    fn update_tip(&mut self) {
        let target = self.tip_widget().map(|i| (self.active().to_string(), self.options.as_ref().map_or(String::new(), |o| o.page.clone()), i));
        if target != self.tip.target {
            self.tip = Tip { target, since: self.time, at: None };
        }
        let Some((_, _, i)) = self.tip.target.clone() else { return };
        if self.tip.at.is_none() && tooltip::shown(self.time - self.tip.since) {
            let w = self.widgets()[i].clone();
            let size = self.tip_size(&self.tip_text(&w).unwrap_or_default());
            self.tip.at = Some(match self.tip_by {
                Some(TipBy::Pointer) => {
                    let cursor = self.assets.bitmap_size(CURSOR.0).map_or([0.0, 0.0], |(w, h)| [w as f32, (h / CURSOR.1) as f32]);
                    tooltip::at_pointer(self.pointer, cursor, size, GRID)
                }
                _ => tooltip::at_focus(rect_of(&w, &self.assets, &self.tables), size, GRID, &self.taken()),
            });
        }
    }

    /// Where the active window has text or a control, as drawn: what a focused control's tip keeps
    /// clear of (a check box with its line, a slider's bar; not the frames and art behind them)
    fn taken(&self) -> Vec<[f32; 4]> {
        let bars: Vec<usize> = if self.options.is_some() { self.sliders().iter().map(|s| s.bitmap).collect() } else { Vec::new() };
        self.widgets().iter().enumerate().filter(|(i, w)| self.visible(w) && (matches!(w.kind, Kind::Label | Kind::Button | Kind::TextButton | Kind::List | Kind::Dropdown | Kind::EditBox) || bars.contains(i)))
            .map(|(_, w)| {
                let r = rect_of(w, &self.assets, &self.tables);
                let text = self.text_of(w);
                if w.button_type == 1 && words_left(w) && !text.is_empty() {
                    // A check box's line is drawn beside it (see draw_button)
                    let font = w.font.as_deref().unwrap_or("DEFAULT");
                    let right = r[0] + 25.0 + self.assets.text_width(font, w.char_gap, &text);
                    return [r[0], r[1], (right - r[0]).max(r[2]), r[3].max(self.assets.text_height(font))];
                }
                r
            })
            .filter(|r| r[2] > 0.0 && r[3] > 0.0)
            .collect()
    }

    /// The tip showing now: its line and its box's top left
    pub fn tooltip(&self) -> Option<(String, [f32; 2])> {
        let (_, _, i) = self.tip.target.clone()?;
        let at = self.tip.at.filter(|_| tooltip::shown(self.time - self.tip.since))?;
        // The same control still under the pointer or focused (nothing has moved since the tick)
        (self.tip_widget() == Some(i)).then_some(())?;
        Some((self.tip_text(self.widgets().get(i)?)?, at))
    }

    /// The tip's box, its border a pixel wide, and its line two pixels in
    fn draw_tip(&self, out: &mut Vec<Draw>) {
        let Some((text, [x, y])) = self.tooltip() else { return };
        let [w, h] = self.tip_size(&text);
        out.push(Draw::Fill { rect: [x, y, w, h], colour: self.tables.colour(Some(tooltip::BORDER)) });
        out.push(Draw::Fill { rect: [x + 1.0, y + 1.0, w - 2.0, h - 2.0], colour: self.tables.colour(Some(tooltip::BACKGROUND)) });
        let text = self.clipped(tooltip::FONT, &text, w - tooltip::INSET * 2.0);
        self.text(out, tooltip::FONT, None, &text, x + tooltip::INSET, y + tooltip::INSET, self.tables.colour(Some(tooltip::TEXT)));
    }

    // ------------------------------------------------------------------ what it shows

    /// The focused widget's text key, or its id, for tests and telemetry
    pub fn focus_name(&self) -> Option<String> {
        let w = self.widgets().get(self.focus?)?;
        Some(w.text_key.clone().map(|k| k.trim_start_matches('@').to_string()).or_else(|| w.cvar.clone()).or_else(|| w.tooltip_key.clone().map(|k| k.trim_start_matches('@').to_string())).unwrap_or_else(|| format!("{}", w.id)))
    }

    /// A line for the F2-style dump: the screen, the page and the focus
    pub fn status(&self) -> String {
        format!("screen={} page={} focus={} message={}", self.active(), self.options.as_ref().map_or("-", |o| o.page.as_str()), self.focus_name().unwrap_or_else(|| "-".to_string()), self.message.as_deref().unwrap_or("-"))
    }

    fn text_of(&self, w: &Widget) -> String {
        if let Some(k) = self.slot_page(w) {
            return pages::PAGES[k].1.to_string();
        }
        if w.rule.as_deref() == Some("back") {
            return self.back_words();
        }
        if w.text_key.is_none() && w.text.is_none() {
            if let Some(t) = self.plan_text(w).or_else(|| self.brief_text(w)) {
                return t;
            }
        }
        match (&w.text_key, &w.text) {
            (Some(k), _) if k.starts_with('@') => k[1..].to_string(),
            (Some(k), _) => self.tables.text(k),
            (None, Some(t)) => t.clone(),
            _ => String::new(),
        }
    }

    fn look(&self, i: usize, w: &Widget, active: bool) -> Look {
        if self.disabled(w) {
            Look::Disabled
        } else if !active {
            Look::Normal
        } else if self.pressed == Some(i) && contains(rect_of(w, &self.assets, &self.tables), self.pointer) {
            Look::Pressed
        } else if self.focus == Some(i) || self.slot_page(w).is_some_and(|k| self.open_our_page() == Some(pages::PAGES[k].0)) {
            Look::Highlighted
        } else {
            Look::Normal
        }
    }

    /// The look of a button that is no widget (a window's, the kit page's): its rectangle, whether
    /// it takes a press, and whether it is the one pointed at or focused
    fn own_look(&self, rect: [f32; 4], usable: bool, lit: bool) -> Look {
        if !usable {
            Look::Disabled
        } else if self.mouse_down && contains(rect, self.pointer) {
            Look::Pressed
        } else if lit {
            Look::Highlighted
        } else {
            Look::Normal
        }
    }

    fn text(&self, out: &mut Vec<Draw>, font: &str, gap: Option<usize>, text: &str, x: f32, y: f32, colour: Rgb) {
        if !text.is_empty() {
            out.push(Draw::Text { font: font.to_string(), gap, text: text.to_string(), x, y, colour });
        }
    }

    fn bitmap(&self, out: &mut Vec<Draw>, name: &str, frame: u32, frames: u32, x: f32, y: f32) {
        out.push(Draw::Bitmap { name: name.to_string(), frame, frames, x, y, src: None, size: None, alpha: 1.0 });
    }

    /// `bitmap` at `scale` of its size (1: as it is)
    fn bitmap_scaled(&self, out: &mut Vec<Draw>, name: &str, frame: u32, frames: u32, x: f32, y: f32, scale: f32) {
        let size = (scale != 1.0).then(|| self.assets.bitmap_size(name)).flatten().map(|(w, h)| [w as f32 * scale, h as f32 / frames.max(1) as f32 * scale]);
        out.push(Draw::Bitmap { name: name.to_string(), frame, frames, x, y, src: None, size, alpha: 1.0 });
    }

    /// Everything to draw this frame, on the grid, back to front
    pub fn draw(&self) -> Vec<Draw> {
        let mut out = Vec::new();
        // A movie has the whole display
        if self.movies.is_some() || self.peeking() {
            return out;
        }
        if self.screen == "credits" {
            if let Some(s) = self.credit_slides().get(self.slide) {
                self.bitmap(&mut out, &s.bitmap, 0, 1, 0.0, 0.0);
            }
        } else if self.screen == "results" {
            self.draw_results(&mut out);
        } else if let Some(s) = self.menus.screen(&self.screen).filter(|s| s.centred) {
            // The quick menu hides while the options window it opened is up
            if !self.game_options {
                self.draw_centred(&mut out, s);
            }
        } else if let Some(s) = self.menus.screen(&self.screen) {
            for (name, x, y) in &s.surfaces {
                self.bitmap(&mut out, name, 0, 1, *x as f32, *y as f32);
            }
            // The roster, team and plan pages: the window's grid, and the team boxes, under the widgets
            let plan_page = self.options.is_none() && matches!(self.screen.as_str(), "planning_roster" | "planning_team");
            if plan_page || (matches!(self.screen.as_str(), plan_pages::EXECUTE | "planning_plan") && self.options.is_none()) || (self.brief_screen().is_some() && self.options.is_none()) {
                self.draw_plan_grid(&mut out);
                self.draw_box_fills(&mut out);
                if matches!(self.screen.as_str(), "planning_team" | plan_pages::EXECUTE) {
                    self.draw_team_under(&mut out);
                }
            }
            if self.screen == "planning_plan" && self.options.is_none() {
                self.draw_plan_map(&mut out);
            }
            let widgets = if self.screen == "planning_plan" && !self.placed.is_empty() { &self.placed } else { &s.widgets };
            if self.screen == campaign_ui::SCREEN {
                self.draw_camp_under(&mut out);
            }
            self.draw_widgets(&mut out, widgets, false, self.options.is_none());
            if self.screen == "planning_plan" && self.options.is_none() {
                self.draw_plan_number(&mut out);
            }
            if self.screen == campaign_ui::SCREEN {
                self.draw_camp_over(&mut out);
            }
            self.draw_painted(&mut out);
            self.draw_plan_roster(&mut out);
            if plan_page {
                if self.screen == "planning_team" {
                    self.draw_team_over(&mut out);
                } else {
                    self.draw_roster_over(&mut out);
                }
                self.draw_plan_help(&mut out);
            }
            if self.screen == plan_pages::EXECUTE && self.options.is_none() {
                self.draw_execute(&mut out);
            }
            if self.screen == "planning_kit" {
                self.draw_kit_page(&mut out);
                self.draw_kit_help(&mut out);
                self.draw_kit_window(&mut out);
            }
            if self.options.is_none() {
                self.draw_brief_page(&mut out);
            }
            if planning_page(&self.screen).is_some() {
                self.draw_plan_win(&mut out);
            }
        }
        if let Some(c) = &self.choice {
            if planning_page(&self.screen).is_some() {
                self.draw_haze(&mut out);
            }
            self.draw_widgets(&mut out, &c.widgets, false, self.prompt.is_none());
        }
        if let Some(p) = self.prompt.as_ref().filter(|_| !self.helping()) {
            if planning_page(&self.screen).is_some() {
                self.draw_haze(&mut out);
            }
            if self.camp_asking() {
                self.draw_camp_haze(&mut out);
            }
            self.draw_widgets(&mut out, &p.widgets, false, true);
        }
        if self.remap.is_some() {
            self.draw_remap(&mut out);
        } else if self.options.is_some() {
            // The window covers the screen: black, in its border (RSC_OW_RECT_FILL, _BORDER)
            out.push(Draw::Fill { rect: [0.0, 0.0, GRID[0], GRID[1]], colour: self.tables.colour(Some("RSC_OW_RECT_FILL")) });
            out.push(Draw::Outline { rect: [0.0, 0.0, GRID[0], GRID[1]], colour: self.tables.colour(Some("RSC_OW_RECT_BORDER")) });
            self.draw_widgets(&mut out, &self.options_widgets, true, true);
            self.draw_hud_page(&mut out);
            self.draw_dropdown_open(&mut out);
        }
        self.draw_help(&mut out);
        if let Some(m) = &self.message {
            // A note in the version line's font and colour, over the bottom of the screen
            let w = self.assets.text_width("IMPACT14_A", None, m);
            self.text(&mut out, "IMPACT14_A", None, m, ((GRID[0] - w) / 2.0).round(), 440.0, self.tables.colour(Some("RSC_MM_TEXT_HIGHLIGHTED")));
        }
        // The F2 dump's line: small, white, in the top left corner, over the page and under the tip
        if let Some(line) = self.debug_notice() {
            self.text(&mut out, "IMPACT14_A", None, line, DEBUG_NOTICE_AT[0], DEBUG_NOTICE_AT[1], [255; 3]);
        }
        // A tip over everything but the pointer's arrow
        self.draw_help_line(&mut out);
        self.draw_tip(&mut out);
        // The pointer's arrow over everything, its tip on the pointer
        if self.cursor && self.pointer_seen && (self.screen != IN_GAME || self.quick_menu_open()) {
            let frame = (self.time * CURSOR_FPS) as u32 % CURSOR.1;
            self.bitmap(&mut out, CURSOR.0, frame, CURSOR.1, self.pointer[0].floor(), self.pointer[1].floor());
        }
        out
    }

    /// In a game, what goes over the view and the HUD while the quick menu is up: the menu's haze tiled over the whole
    /// display
    pub fn draw_backdrop(&self) -> Vec<Draw> {
        let mut out = Vec::new();
        // A movie has the whole display
        if self.movies.is_some() {
            return out;
        }
        let Some(s) = self.menus.screen(&self.screen).filter(|s| s.centred && !self.game_options) else { return out };
        if self.peeking() {
            return out;
        }
        self.draw_tiles(&mut out, s);
        out
    }

    fn draw_tiles(&self, out: &mut Vec<Draw>, s: &layout::Screen) {
        let [vx, vy, vw, vh] = self.view;
        for tile in &s.tiles {
            let Some((tw, th)) = self.assets.bitmap_size(tile).filter(|(w, h)| *w > 0 && *h > 0) else {
                self.bitmap(out, tile, 0, 1, vx, vy);
                continue;
            };
            let mut y = vy;
            while y < vy + vh {
                let mut x = vx;
                while x < vx + vw {
                    self.bitmap(out, tile, 0, 1, x, y);
                    x += tw as f32;
                }
                y += th as f32;
            }
        }
    }

    /// A centred window (the quick menu): its backdrop tiled over the whole display from its top
    /// left (unless a game draws it apart), its background at its place, then its widgets
    fn draw_centred(&self, out: &mut Vec<Draw>, s: &layout::Screen) {
        if !self.backdrop_apart {
            self.draw_tiles(out, s);
        }
        // With RESTART MISSION the window is a button's step taller: its background is drawn twice,
        // the lower part moved down, the join between two of the buttons' rows
        let grown = self.restart_step("quick_menu", &s.widgets).filter(|_| self.screen == "quick_menu" && self.placed.iter().any(|w| w.id == RESTART_ID));
        // Its question window is smaller than the taller menu, which would show round it: the
        // menu stays out of the way while it asks
        if grown.is_some() && self.prompt.is_some() {
            return;
        }
        for (name, x, y) in &s.surfaces {
            let (bx, by) = ((self.origin[0] + x) as f32, (self.origin[1] + y) as f32);
            match grown.filter(|_| name != "haze") {
                Some((abort, step)) => {
                    let join = by + (s.widgets[abort].y + step) as f32;
                    out.push(Draw::Clip(Some([0.0, 0.0, GRID[0], join])));
                    self.bitmap(out, name, 0, 1, bx, by);
                    out.push(Draw::Clip(Some([0.0, join, GRID[0], GRID[1] - join])));
                    self.bitmap(out, name, 0, 1, bx, by + step as f32);
                    out.push(Draw::Clip(None));
                }
                None => self.bitmap(out, name, 0, 1, bx, by),
            }
        }
        self.draw_widgets(out, &self.placed, false, self.prompt.is_none() && self.options.is_none());
    }

    /// `active`: these are the widgets with the keys, so the focus and a press show on them
    fn draw_widgets(&self, out: &mut Vec<Draw>, widgets: &[Widget], options: bool, active: bool) {
        let mut order: Vec<usize> = (0..widgets.len()).filter(|i| self.visible(&widgets[*i])).collect();
        order.sort_by_key(|i| widgets[*i].layer);
        let sliders = if options { self.sliders() } else { Vec::new() };
        // EXECUTE's boxes are filled under its pictures
        if self.screen == plan_pages::EXECUTE && !options {
            // (the emblem's box and WATCH MODE's are outlines alone: the grid shows in them)
            for w in order.iter().map(|i| &widgets[*i]).filter(|w| w.kind == Kind::Frame && EXEC_FILLED_Y.contains(&w.y)) {
                let rect = [w.x as f32, w.y as f32, w.w as f32, w.h as f32];
                out.push(Draw::Fill { rect, colour: self.tables.colour(Some("RSC_PME_RECT_FILL")) });
            }
        }
        for i in order {
            let w = &widgets[i];
            let (x, y) = (w.x as f32, w.y as f32);
            match w.kind {
                Kind::Bitmap => {
                    let Some(name) = &w.bitmap else { continue };
                    if name == "dot" {
                        continue;
                    }
                    // The roster's panel under the tabs is the open tab's own art
                    let swapped = self.plan_bitmap(name);
                    let name = swapped.as_ref().unwrap_or(name);
                    // BRIEFING and INTEL draw their pictures themselves
                    if self.brief_screen().is_some() && self.options.is_none() && !options && (matches!(name.as_str(), "empty_picture" | "blank_picture") || matches!(name.as_str(), "pmw_brf_rcn" | "pmw_brf_map" | "pmw_brf_sat" | "pmw_int_rcn" | "pmw_int_map" | "pmw_int_sat")) {
                        continue;
                    }
                    // A campaign page that places what it paints takes turns with the pictures
                    if matches!(name.as_str(), "empty_picture" | "blank_picture") && self.screen == campaign_ui::SCREEN && !options && self.camp_placed() {
                        self.draw_camp_picture(out, w, name);
                        continue;
                    }
                    // CUSTOM MISSION's two: the level's pictures, the new one fading in over the last
                    if self.screen == "custom_mission" && !options && (name == "empty_picture" || name == "blank_picture") {
                        self.draw_pictures(out, w, name, &self.cm_pictures);
                        continue;
                    }
                    // The preview window's picture: the chosen mission's briefing picture
                    if name == "empty_picture" || name == "blank_picture" {
                        if name == "empty_picture" {
                            match self.preview() {
                                Some(p) => self.bitmap(out, &p, 0, 1, x, y),
                                None => self.bitmap(out, name, 0, 1, x, y),
                            }
                        }
                        continue;
                    }
                    let frame = match sliders.iter().find(|s| s.bitmap == i) {
                        Some(s) => self.level(s) as u32,
                        None => 0,
                    };
                    let frame = self.exec_lamp_frame(widgets, i).or_else(|| if options { None } else { self.page_lamp_frame(widgets, i) }).unwrap_or(frame);
                    let frame = self.plan_floor_frame(w).unwrap_or(frame);
                    let frame = self.orders_bar_frame(w).unwrap_or(frame);
                    let frame = self.recon_icon_frame(w).unwrap_or(frame);
                    let alpha = w.fade_ms.filter(|ms| *ms > 0).map_or(1.0, |ms| (self.screen_time * 1000.0 / ms as f32).clamp(0.0, 1.0));
                    out.push(Draw::Bitmap { name: name.clone(), frame, frames: w.frames, x, y, src: None, size: None, alpha });
                }
                Kind::Frame if self.brief_frame_hidden(w) && !options => {}
                // EXECUTE's boxes have a border of their own colour
                Kind::Frame if self.screen == plan_pages::EXECUTE && !options => out.push(Draw::Outline { rect: [x, y, w.w as f32, w.h as f32], colour: self.tables.colour(Some("RSC_PME_RECT_BORDER")) }),
                Kind::Frame => out.push(Draw::Outline { rect: [x, y, w.w as f32, w.h as f32], colour: self.tables.colour(Some(self.roster_frame_colour(w).filter(|_| !options).unwrap_or("RSC_OW_RECT_BORDER"))) }),
                Kind::Label => self.draw_label(out, w),
                Kind::Button | Kind::TextButton => self.draw_button(out, i, w, active),
                Kind::List => self.draw_list(out, i, w),
                Kind::Dropdown => self.draw_dropdown(out, i, w),
                _ => {}
            }
        }
        for s in &sliders {
            self.draw_hole_count(out, &widgets[s.left]);
            if options {
                self.draw_number(out, &widgets[s.left]);
            }
        }
    }

    /// BULLET HOLES' slider with the number of holes it keeps just left of its left arrow (par+: launcher_options):
    /// its notch alone does not say it. Nothing of the page moves for it
    fn draw_hole_count(&self, out: &mut Vec<Draw>, left: &Widget) {
        if !self.visible(left) || self.cvar_of(left).as_deref() != Some("bullet_holes") {
            return;
        }
        let Some(Cvar::Float { value, .. }) = self.cvars.get("bullet_holes") else { return };
        let text = format!("{value:.0}");
        let font = "DEFAULT";
        let [x, y, _, h] = rect_of(left, &self.assets, &self.tables);
        let at_x = (x - HOLE_COUNT_GAP - self.assets.text_width(font, None, &text)).round();
        let at_y = y + ((h - self.assets.text_height(font)) / 2.0).round();
        // In its row's label's colour
        let label = self.options_widgets.iter().find(|w| w.kind == Kind::Label && w.page == left.page && w.y.abs_diff(left.y) <= 2);
        self.text(out, font, None, &text, at_x, at_y, self.tables.colour(label.and_then(|w| w.colour.as_deref())));
    }

    /// A label as it is shown: its widget with the page's own changes, and its text
    fn label_shown<'a>(&self, w: &'a Widget) -> (std::borrow::Cow<'a, Widget>, String) {
        let w = self.plan_label_fix(w).or_else(|| self.orders_label(w)).map_or(std::borrow::Cow::Borrowed(w), std::borrow::Cow::Owned);
        let mut text = self.text_of(&w);
        // The kit page's titles: the extractor does not keep these labels' keys
        if self.screen == "planning_kit" && text.is_empty() {
            text = match w.y {
                43 => self.tables.text("PMKW_LIST_TITLE"),
                430 => self.tables.text("PMKW_TITLE"),
                // The open list's title, over its column
                45 => self.kit_title(w.x),
                _ => String::new(),
            };
        }
        if self.version_line(&w, &text) {
            text = VERSION_LINE.to_string();
        }
        if let Some(o) = self.options.as_ref().filter(|_| text.is_empty() && w.w > 0) {
            // The page's title: the text of its tab
            text = self.page_title(&o.page);
        }
        if self.cm_count_label(&w) && text.is_empty() {
            // The number of terrorists between the stepper's buttons
            text = self.terrorists.min(self.most_terrorists()).to_string();
        }
        (w, text)
    }

    fn version_line(&self, w: &Widget, text: &str) -> bool {
        self.screen == "main_menu" && self.options.is_none() && text.is_empty() && w.colour.as_deref() == Some("RSC_MM_TEXT_VERSION")
    }

    fn cm_count_label(&self, w: &Widget) -> bool {
        self.screen == "custom_mission" && self.options.is_none() && w.w > 0 && w.text_key.is_none()
    }

    fn draw_label(&self, out: &mut Vec<Draw>, w: &Widget) {
        let (w, text) = self.label_shown(w);
        let w = w.as_ref();
        // Its own art behind the text, when it has some
        if let Some(b) = &w.bitmap {
            self.bitmap(out, b, w.frame, w.frames, w.x as f32, w.y as f32);
        }
        let font = w.font.as_deref().unwrap_or("DEFAULT");
        let (mut x, mut y) = (w.x as f32, w.y as f32);
        let mut colour = self.tables.colour(w.colour.as_deref());
        // The version line sits at the bottom: y = 480 - its height
        if self.version_line(w, &self.text_of(w)) {
            y = GRID[1] - self.assets.text_height(font);
        }
        if (self.cm_count_label(w) || self.screen == "custom_mission" && self.options.is_none() && w.text_key.as_deref() == Some("CMW_TERRORISTS_LABEL")) && !self.cm_takes_terrorists() {
            colour = self.tables.colour(Some("RSC_CMW_TEXT_OTHER_DISABLED"));
        }
        if w.w > 0 && w.h > 0 {
            // A label with a box: the text in its middle (judged from the shots), or at its left
            // with style 8 (the results' values and the operative card's lines)
            if w.style & 8 == 0 {
                x += ((w.w as f32 - self.assets.text_width(font, w.char_gap, &text)) / 2.0).round();
            }
            y += ((w.h as f32 - self.assets.text_height(font)) / 2.0).round();
        }
        if self.options.is_some() {
            colour = self.row_colour(w).unwrap_or(colour);
        }
        if w.style & 2 != 0 {
            self.text(out, font, w.char_gap, &text, x + 1.0, y + 1.0, self.tables.colour(w.colour2.as_deref()));
        }
        self.text(out, font, w.char_gap, &text, x, y, colour);
    }

    fn page_title(&self, page: &str) -> String {
        if let Some(k) = self.menus.screen("options").and_then(|s| s.pages.iter().find(|p| p.name == page)).and_then(|p| p.title_key.clone()) {
            return self.tables.text(&k);
        }
        pages::PAGES.iter().find(|p| p.0 == page).map(|p| p.1.to_string()).unwrap_or_default()
    }

    fn draw_button(&self, out: &mut Vec<Draw>, i: usize, w: &Widget, active: bool) {
        if self.camp_radio(w) {
            return self.draw_camp_radio(out, i, w, active);
        }
        if w.rule.as_deref() == Some("back") {
            return self.draw_back(out, w);
        }
        let fixed = self.orders_widget(w).or_else(|| self.recon_widget(w));
        let w = fixed.as_ref().unwrap_or(w);
        let look = self.look(i, w, active);
        let (x, y) = (w.x as f32, w.y as f32);
        let text = self.text_of(w);
        let font = w.font.as_deref().unwrap_or(self.plan_font(w));
        let toggle = w.button_type == 1;
        let on = toggle && self.toggled(w);
        // A check box that sets nothing shows its stored value, dimmed. The ORDERS tab's
        // buttons show the fourth picture whether lit or not
        let dimmed = toggle && look == Look::Disabled && fixed.is_none() && self.inert(w);
        let frame = if dimmed { on as u32 } else { button_frame(look, toggle, on) };
        let size = w.bitmap.as_deref().and_then(|b| self.assets.bitmap_size(b));
        if let Some(b) = &w.bitmap {
            let alpha = if dimmed { 0.5 } else { 1.0 };
            let b = self.plan_arrow_art(w).unwrap_or_else(|| b.clone());
            out.push(Draw::Bitmap { name: b, frame: frame.min(w.frames.saturating_sub(1)), frames: w.frames, x, y, src: None, size: None, alpha });
        }
        if text.is_empty() {
            return;
        }
        let colour = match look {
            Look::Disabled if on => self.tables.colour(w.colour_pressed.as_deref()).map(|c| c / 2),
            Look::Disabled => self.tables.colour(w.colour_normal.as_deref()).map(|c| c / 2),
            Look::Pressed => self.tables.colour(w.colour_pressed.as_deref()),
            Look::Highlighted => self.tables.colour(w.colour_highlighted.as_deref()),
            Look::Normal if on => self.tables.colour(w.colour_pressed.as_deref()),
            Look::Normal => self.tables.colour(w.colour_normal.as_deref()),
        };
        let th = self.assets.text_height(font);
        let (tx, ty) = match (toggle, size) {
            // A check box's line starts in the column the window's labels start in (206 for a box
            // at 181: judged from the labels' x in the toml and the shots)
            (true, Some((_, bh))) if words_left(w) => (x + 25.0, (y + ((bh / w.frames.max(1)) as f32 - th) / 2.0).round()),
            (_, Some((bw, bh))) => {
                let fh = (bh / w.frames.max(1)) as f32;
                let tw = self.assets.text_width(font, w.char_gap, &text);
                let shift = if look == Look::Pressed { 1.0 } else { 0.0 };
                (((x + (bw as f32 - tw) / 2.0).round() + shift), ((y + (fh - th) / 2.0).round() + shift))
            }
            _ => (x, y),
        };
        self.text(out, font, w.char_gap, &text, tx, ty, colour);
    }

    /// A list row's text: the campaign screen's lists write fixed pitch, each character its own place
    fn list_text(&self, out: &mut Vec<Draw>, font: &str, text: &str, x: f32, y: f32, colour: Rgb) {
        if self.screen != campaign_ui::SCREEN {
            return self.text(out, font, None, text, x, y, colour);
        }
        let (advance, _) = self.assets.fixed_pitch(font);
        for (n, ch) in text.chars().enumerate().filter(|(_, c)| !c.is_whitespace()) {
            self.text(out, font, None, &ch.to_string(), x + advance * n as f32, y, colour);
        }
    }

    fn list_colours(&self) -> (Rgb, Rgb) {
        // the keys these screens' lists take, by the screens' prefixes in the table
        match self.screen.as_str() {
            "training" => (self.tables.colour(Some("RSC_TM_LIST")), self.tables.colour(Some("RSC_TM_LIST_HIGHLIGHT"))),
            campaign_ui::SCREEN => (self.tables.colour(Some("RSC_SP_LIST")), self.tables.colour(Some("RSC_SP_LIST_HIGHLIGHTED"))),
            _ => (self.tables.colour(Some("RSC_CMW_TEXT_LIST")), self.tables.colour(Some("RSC_CMW_TEXT_LIST_HIGHLIGHTED"))),
        }
    }

    fn draw_list(&self, out: &mut Vec<Draw>, i: usize, w: &Widget) {
        // The kit page's description panes show the lit line's text
        if self.screen == "planning_kit" && matches!(w.id, 12 | 16) {
            return self.draw_kit_description(out, i, w);
        }
        if self.screen == plan_pages::EXECUTE && self.options.is_none() && w.id == plan_pages::OBJECTIVES_ID {
            return self.draw_exec_objectives(out, w);
        }
        if self.screen == custom_locks::RATINGS && w.id == custom_locks::RECORDS {
            return self.draw_records(out, w);
        }
        let recon_fixed = self.recon_list(w);
        let w = recon_fixed.as_ref().unwrap_or(w);
        let (x, y) = (w.x as f32, w.y as f32);
        if let Some(bg) = &w.list_background {
            if self.assets.bitmap_size(bg).is_some_and(|(bw, bh)| bw > 1 || bh > 1) {
                self.bitmap(out, bg, 0, 1, x, y);
            }
        }
        let font = w.font.as_deref().unwrap_or(if self.screen == "planning_kit" { "OCRB12" } else { "OCRB10" });
        let inset = [w.list_text_inset.first().copied().unwrap_or(0) as f32, w.list_text_inset.get(1).copied().unwrap_or(0) as f32];
        // A list of text alone (the custom mission's notes, a prompt's message): its key's text,
        // wrapped to its area, each line centred in it when the list is a centred one; clipped to
        // its area height with its scroll bar when the wrapped lines overflow
        if w.list_highlight.is_none() {
            if let Some(k) = &w.text_key {
                let width = w.list_area.first().copied().unwrap_or(w.w as i64) as f32;
                let area_h = w.list_area.get(1).copied().filter(|&v| v > 0).unwrap_or(w.h as i64) as f32;
                // Its own text colour where the toml has one (the prompt's), else the custom
                // mission's notes' (judged from the retail look)
                let colour = if self.screen == "custom_mission" && self.options.is_none() && self.prompt.is_none() && w.id == custom_locks::NOTE {
                    self.tables.colour(Some(self.note_colour(w)))
                } else {
                    self.tables.colour(Some(w.list_colours.first().map_or("RSC_CMW_TEXT_OTHER", String::as_str)))
                };
                let h = self.assets.text_height(font).max(1.0);
                let said = k.strip_prefix('@').map_or_else(|| self.tables.text(k), str::to_string);
                let lines = self.list_lines(w, font, &said, width);
                let visible = if area_h > 0.0 { ((area_h - inset[1]).max(h) / h).floor().max(1.0) as usize } else { lines.len().max(1) };
                let prompt_match = self.prompt.as_ref().filter(|p| p.widgets.get(i).is_some_and(|pw| pw.id == w.id && pw.x == w.x && pw.y == w.y));
                let kept = self.scroll.get(&(self.scroll_screen(), i)).copied().unwrap_or(0);
                let top = prompt_match.map_or(kept, |p| p.scroll).min(lines.len().saturating_sub(visible));
                if area_h > 0.0 {
                    out.push(Draw::Clip(Some([x, y, (w.w as f32).max(width), area_h])));
                }
                for (n, line) in lines.iter().skip(top).take(visible).enumerate() {
                    let lw = self.assets.text_width(font, None, line);
                    let shift = if w.list_centred { ((width - lw) / 2.0).trunc() } else { 0.0 };
                    self.text(out, font, None, line, x + inset[0] + shift, y + inset[1] + h * n as f32, colour);
                }
                if area_h > 0.0 {
                    out.push(Draw::Clip(None));
                }
                if let Some(bar) = self.list_bar(i, w) {
                    self.draw_scrollbar(out, &bar);
                }
            }
            return;
        }
        let rows = self.list_rows(i);
        let pick = self.list_pick(i);
        let top = self.scroll.get(&(self.scroll_screen(), i)).copied().unwrap_or(0);
        let shown = self.list_visible(w);
        let (normal, selected) = match (self.screen.as_str(), w.list_colours.as_slice()) {
            // The kit page's lists name their own colours
            ("planning_kit" | "planning_roster" | "planning_intel", [n, h, ..]) => (self.tables.colour(Some(n)), self.tables.colour(Some(h))),
            // The ratings window's list names its own
            (custom_locks::RATINGS, [n, h, ..]) => (self.tables.colour(Some(n)), self.tables.colour(Some(h))),
            // The MODS page's lists name theirs too
            (_, [n, h, ..]) if self.mods_list(i).is_some() => (self.tables.colour(Some(n)), self.tables.colour(Some(h))),
            _ => self.list_colours(),
        };
        let hl = w.list_highlight.clone().unwrap_or_default();
        let args = &w.list_highlight_args;
        // The highlight strip: `args[0]` rows of icons, then the same rows lit (the custom
        // mission's medals); a row is 16 high
        let icons = w.highlight_icons();
        let (hx, hy) = (args.get(1).copied().unwrap_or(0) as f32, args.get(2).copied().unwrap_or(inset[1] as i64) as f32);
        let hl_size = self.assets.bitmap_size(&hl).unwrap_or((0, 16));
        let row_h = layout::highlight_row_h(hl_size.1, icons) as f32;
        for (n, text) in rows.iter().enumerate().skip(top).take(shown) {
            let ry = (n - top) as f32 * LIST_ROW;
            let lit = n == pick;
            if icons > 1 || lit {
                let strip_row = layout::highlight_src_row(self.row_medal(w, n), icons, lit);
                out.push(Draw::Bitmap { name: hl.clone(), frame: 0, frames: 1, x: x + hx, y: y + hy + ry, src: Some([0.0, strip_row as f32 * row_h, hl_size.0 as f32, row_h]), size: None, alpha: 1.0 });
            }
            let colour = self.roster_row_colour(i, n, lit).or_else(|| self.brief_row_colour(i, n, lit)).unwrap_or(if lit { selected } else { normal });
            let indent = if self.screen == "planning_roster" && w.id == 24 { self.roster_row_indent(n) } else { 0.0 };
            // The ratings window's two lists stand side by side: a long text ends at its list's edge
            let cut = (self.screen == custom_locks::RATINGS).then(|| self.fitted(font, text, w.w as f32 - inset[0]));
            self.list_text(out, font, cut.as_deref().unwrap_or(text), x + inset[0] + indent, y + inset[1] + ry, colour);
        }
        // The scroll bar, shown only when the rows do not all fit
        if let Some(bar) = self.list_bar(i, w) {
            self.draw_scrollbar(out, &bar);
        }
    }

    /// The medal a list's row shows (the row of the strip without its lit half): the custom
    /// mission's levels show the difficulties each has been won at (none for a level never won),
    /// its difficulty list each difficulty's own medal; other lists none
    fn row_medal(&self, w: &Widget, n: usize) -> u32 {
        match (self.screen.as_str(), w.id) {
            ("custom_mission", 8) => {
                let (ext, entry) = (mission_types().get(self.cm_type).map(|t| t.ext.clone()), self.content.levels.get(self.cm_type).and_then(|l| l.get(n)));
                match (ext, entry) {
                    (Some(ext), Some(e)) => rewards::medal_row(self.rewards.wins(&rewards::key(&e.mission, &ext))),
                    _ => 0,
                }
            }
            layout::DIFFICULTY_LIST => rewards::difficulty_row(n),
            ("planning_roster", 24) => self.roster_row_icon(n),
            _ => 0,
        }
    }

    /// As much of `text` as `width` holds
    fn fitted(&self, font: &str, text: &str, width: f32) -> String {
        let mut said = text.to_string();
        while self.assets.text_width(font, None, &said) > width && said.pop().is_some() {}
        said
    }

    fn wrap(&self, font: &str, text: &str, width: f32) -> Vec<String> {
        self.wrap_to(font, text, width, usize::MAX)
    }

    /// As `wrap`, no further than the word that begins a line past `most`
    fn wrap_to(&self, font: &str, text: &str, width: f32, most: usize) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for word in text.split_whitespace() {
            if lines.len() > most {
                break;
            }
            match lines.last_mut() {
                Some(l) if self.assets.text_width(font, None, &format!("{l} {word}")) <= width => {
                    l.push(' ');
                    l.push_str(word);
                }
                _ => lines.push(word.to_string()),
            }
        }
        lines
    }

    fn preview(&self) -> Option<String> {
        let e = match self.screen.as_str() {
            "training" => self.content.training.get(self.tr_group).and_then(|g| g.courses.get(self.tr_course)),
            campaign_ui::SCREEN => return self.camp_preview(),
            _ => None,
        }?;
        e.picture.clone().filter(|p| self.assets.bitmap_path(p).is_some())
    }

    /// The picked course's pictures take turns, on a training page that places what it paints
    fn course_tick(&mut self) {
        if self.screen != "training" || self.menus.screen("training").is_none_or(|s| s.places.is_empty()) {
            return;
        }
        let picked = (self.tr_group, self.tr_course);
        if self.course_shown != Some(picked) {
            let course = self.content.training.get(picked.0).and_then(|g| g.courses.get(picked.1));
            let brief = course.and_then(|c| content::brief_file(&self.assets.dp, &c.mission));
            let brief = brief.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned());
            let names = brief.map(|n| campaign_ui::briefing_pictures(&self.assets, &n)).unwrap_or_default();
            self.course_pictures = Default::default();
            self.course_pictures.load(names, self.time);
            self.course_shown = Some(picked);
        }
        self.course_pictures.advance(self.time);
    }

    /// What the training screen paints itself: its title with a shadow, and the
    /// two lists' headers centred over them
    fn draw_painted(&self, out: &mut Vec<Draw>) {
        if self.screen != "training" {
            return;
        }
        let t = &self.tables;
        let places = self.menus.screen("training").map(|s| &s.places);
        let placed = |role: &str| places.and_then(|p| p.get(role)).map(|&[x, y]| (x as f32, y as f32));
        // The course's picture: where the file places it, taking turns with the course's others;
        // else at 402, 213
        match placed("preview") {
            Some((x, y)) => {
                if let Some(p) = self.course_pictures.shown() {
                    self.bitmap(out, p, 0, 1, x, y);
                }
            }
            None => {
                if let Some(p) = self.preview() {
                    self.bitmap(out, &p, 0, 1, 402.0, 213.0);
                }
            }
        }
        let title = t.text("TRAIN_TITLE");
        let (x, y) = placed("title").unwrap_or((27.0, 20.0));
        // the shadow a pixel right and down
        self.text(out, "IMPACT24_A", Some(10), &title, x + 1.0, y + 1.0, t.colour(Some("RSC_TM_COLOR_SHADOW")));
        self.text(out, "IMPACT24_A", Some(10), &title, x, y, t.colour(Some("RSC_TM_TITLE")));
        // SKILL SETS is lettered as the titles are, COURSES as the lists are
        for (key, role, at, font, gap, colour) in [("TRAIN_SKILL_SETS", "skill_sets", (281.0, 72.0), "IMPACT14_A", Some(2), "RSC_TM_CAMPAIGN_TITLE"), ("TRAIN_COURSES", "courses", (281.0, 194.0), "OCRB12", None, "RSC_TM_CAMPAIGN_TITLE_HIGHLIGHT")] {
            let (cx, cy) = placed(role).unwrap_or(at);
            let text = t.text(key);
            let w = self.assets.text_width(font, gap, &text);
            let h = self.assets.text_height(font);
            self.text(out, font, gap, &text, (cx - (w / 2.0).floor()).round(), (cy - (h / 2.0).floor()).round(), t.colour(Some(colour)));
        }
    }

    fn dropdown_texts(&self, w: &Widget) -> Vec<String> {
        w.item_keys.iter().map(|k| k.strip_prefix('@').map_or_else(|| self.tables.text(k), str::to_string)).collect()
    }

    fn draw_dropdown(&self, out: &mut Vec<Draw>, i: usize, w: &Widget) {
        let r = rect_of(w, &self.assets, &self.tables);
        let cs: Vec<Rgb> = w.dropdown_colours.iter().map(|c| self.tables.colour(Some(c))).collect();
        let ts: Vec<Rgb> = w.dropdown_text_colours.iter().map(|c| self.tables.colour(Some(c))).collect();
        // RSC_OW_DDL_2 fills the box, _1 and _3 frame it (the order the colours are
        // set in is not known; the retail shot's box is dark in a yellow frame)
        let fill = cs.get(1).copied().unwrap_or([8, 8, 8]);
        let border = cs.first().copied().unwrap_or([248, 192, 0]);
        out.push(Draw::Fill { rect: r, colour: fill });
        out.push(Draw::Outline { rect: r, colour: border });
        let items = self.dropdown_texts(w);
        let font = w.font.as_deref().unwrap_or("OCRB10");
        let lit = self.focus == Some(i);
        let off = self.disabled(w);
        let colour = if lit { ts.get(1).copied().unwrap_or([248, 192, 0]) } else { ts.first().copied().unwrap_or([230, 230, 230]) };
        let colour = if off { colour.map(|c| c / 2) } else { colour };
        // VIDEO RESOLUTION's choices are the display's modes (see `build_options_widgets`); before
        // the display is asked it shows the resolution the original stores
        let stored = (w.id == 98 && self.cvar_of(w).is_none()).then(|| self.registry.get("VideoResolution").and_then(|v| v.as_str()).map(str::to_string)).flatten();
        let text = stored.or_else(|| items.get(self.pick_of(w)).cloned());
        if let Some(text) = text {
            let th = self.assets.text_height(font);
            // The text stops before the arrow button
            let arrow = w.arrow_bitmap.as_ref().and_then(|a| self.assets.bitmap_size(a)).map_or(0.0, |(aw, _)| aw as f32 + 1.0);
            let text = self.clipped(font, &text, r[2] - arrow - 6.0);
            self.text(out, font, None, &text, r[0] + 3.0, (r[1] + (r[3] - th) / 2.0).round(), colour);
        }
        if let Some(a) = &w.arrow_bitmap {
            let (aw, _) = self.assets.bitmap_size(a).unwrap_or((16, 52));
            let frame = button_frame(self.own_look(r, !off, lit), false, false);
            self.bitmap(out, a, frame, 4, r[0] + r[2] - aw as f32 - 1.0, r[1] + 1.0);
        }
    }

    fn draw_dropdown_open(&self, out: &mut Vec<Draw>) {
        let Some((d, at)) = self.options.as_ref().and_then(|o| o.open) else { return };
        let w = &self.options_widgets[d];
        let r = rect_of(w, &self.assets, &self.tables);
        let items = self.dropdown_texts(w);
        let cs: Vec<Rgb> = w.dropdown_colours.iter().map(|c| self.tables.colour(Some(c))).collect();
        let ts: Vec<Rgb> = w.dropdown_text_colours.iter().map(|c| self.tables.colour(Some(c))).collect();
        let font = w.font.as_deref().unwrap_or("OCRB10");
        let h = r[3];
        let rows = self.dropdown_rows(d);
        let top = self.options.as_ref().map_or(0, |o| o.open_top);
        let list = [r[0], r[1] + h, r[2], h * rows as f32];
        out.push(Draw::Fill { rect: list, colour: cs.get(1).copied().unwrap_or([8, 8, 8]) });
        out.push(Draw::Outline { rect: list, colour: cs.get(2).copied().unwrap_or([248, 192, 0]) });
        // A list longer than it shows has a thin bar on its right edge, the part shown lit
        let bar = if items.len() > rows { 3.0 } else { 0.0 };
        if bar > 0.0 {
            let thumb = list[3] * rows as f32 / items.len() as f32;
            let y = list[1] + (list[3] - thumb) * top as f32 / (items.len() - rows) as f32;
            out.push(Draw::Fill { rect: [list[0] + list[2] - bar - 1.0, y, bar, thumb], colour: cs.get(2).copied().unwrap_or([248, 192, 0]) });
        }
        for (n, text) in items.iter().enumerate().skip(top).take(rows) {
            let y = r[1] + h * (n - top + 1) as f32;
            let lit = n == at;
            if lit {
                out.push(Draw::Fill { rect: [r[0] + 1.0, y, r[2] - 2.0 - bar, h], colour: cs.first().copied().unwrap_or([248, 192, 0]) });
            }
            let th = self.assets.text_height(font);
            let text = self.clipped(font, text, r[2] - 6.0 - bar);
            self.text(out, font, None, &text, r[0] + 3.0, (y + (h - th) / 2.0).round(), if lit { cs.get(1).copied().unwrap_or([8, 8, 8]) } else { ts.first().copied().unwrap_or([230, 230, 230]) });
        }
    }
}

#[cfg(test)]
mod tests;
