//! The original's shell (main menu, custom mission, training, options, credits), drawn from
//! `data/menus.toml`, which `tools/menus_extract.py` writes from the player's own copy of the game, with
//! the game's art, fonts, string table and colour table (found through the mod-aware data path).
//!
//! Nothing here needs a window: the shell takes input (the pointer, focus moves, confirm, back,
//! tabs) and lays out a list of things to draw on the 640x480 grid, which rr draws with GL
//! (`shell_gl.rs`). Comments say where a choice is judged from the retail screenshots.

pub mod assets;
pub mod content;
pub mod debrief;
pub mod layout;
pub mod nav;
pub mod tables;
pub mod toml;

use std::collections::HashMap;
use std::path::Path;

use assets::Assets;
use content::{Content, DIFFICULTIES, MISSION_TYPES};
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
    Fill { rect: [f32; 4], colour: Rgb },
    Outline { rect: [f32; 4], colour: Rgb },
    /// Black over what is drawn already, this opaque
    Shade { rect: [f32; 4], alpha: f32 },
}

/// The pointer's art: the shell's animated red arrow (its default cursor, of four in its folder),
/// eight frames, its tip at the top left
pub const CURSOR: (&str, u32) = ("animatedarrow", 8);

/// The arrow's frames a second (an approximation: the glow's pace was not measured)
pub const CURSOR_FPS: f32 = 10.0;

/// How much of the game shows through under the quick menu: the original's view behind it is all
/// but black in the retail shot, its haze's dots over that (measured from the shot)
pub const UNDER_MENU_SHADE: f32 = 0.85;

/// What the shell asks of the game around it
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// An interface sound from data/sound
    Sound(String),
    /// A CD track (music/trackNN), looped or once
    Music { track: u32, looped: bool },
    /// Start the game with these words on its command line
    Start(Vec<String>),
    /// Set a console setting: the line as the console takes it
    Cvar(String),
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
    /// The results' CONTINUE: on to the screen the mission was started from
    Continue,
    /// The quick menu's STATUS DISPLAY: the game is asked for the results so far
    Status,
}

/// The yes/no window over the quick menu, its widgets placed, and what YES leads to
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    widgets: Vec<Widget>,
    then: String,
    keys: std::collections::BTreeMap<String, i64>,
}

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
}

/// Which of our console settings each original option sets (the original's own registry values
/// have no reader here yet); the rest of the original's options are drawn and do nothing
pub const WIRED: [(&str, i64, &str); 9] = [
    // (page, the control's id, the cvar): a toggle's id, or a slider's left arrow's id
    ("game", 55, "sensitivity"),
    ("game", 1, "blood"),
    ("sound", 23, "music"),
    ("sound", 69, "music_volume"),
    ("graphics", 71, "gamma"),
    ("advanced", 31, "r_sky"),
    ("advanced", 29, "r_fog"),
    ("advanced", 34, "r_dynamiclighting"),
    ("advanced", 35, "character_shadows"),
];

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
        }
    }

    /// The level nearest a stored value
    pub fn level(self, v: f32) -> i32 {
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
pub const MAP_ZOOMS: [f32; 5] = [2.5, 5.0, 10.0, 20.0, 40.0];

/// The scale a setting the original's sliders set follows: the original's own where it is the
/// same thing (mouse look against its default, the 3D world's gamma, the action music's volume as
/// a part of 100); None, a straight line over the setting's range
fn wired_scale(cvar: &str) -> Option<Scale> {
    match cvar {
        "sensitivity" => Some(Scale::Sensitivity),
        "gamma" => Some(Scale::Gamma),
        "music_volume" => Some(Scale::Volume),
        _ => None,
    }
}

/// Our own settings on tabs of their own in the options window, after the original's (added
/// 2026-12-07): each tab's text and its rows (the cvar and its line). A blank row is a gap.
pub const EXTRA_TABS: [(&str, &str, &[(&str, &str)]); 2] = [
    ("view", "VIEW", &[
        ("fov", "FIELD OF VIEW"),
        #[cfg(feature = "viewmodel")]
        ("viewmodel_fov", "WEAPON FIELD OF VIEW"),
        #[cfg(feature = "viewmodel")]
        ("viewmodel_ads", "AIM BRINGS WEAPON TO CENTRE"),
        ("aim_fov_scale", "AIM ZOOM"),
        ("aim_time", "AIM TIME"),
        ("", ""),
        ("hud_style", "HUD"),
        ("hud_scale", "HUD SIZE"),
        ("hud_panels", "HUD PANELS"),
        ("hud_waypoints", "PLAN WAYPOINTS"),
        ("hud_waypoint_action", "WAYPOINT ACTIONS"),
        ("hud_context_icon", "USE KEY ICON"),
        ("hud_max_aspect", "HUD WIDTH"),
        ("menu_scale", "IN-GAME MENU SIZE"),
        ("hud_dev", "FRAME RATE"),
    ]),
    ("gameplay", "GAMEPLAY+", &[
        ("aim_assist", "PAD AIM ASSIST"),
        ("", ""),
        ("lean_move", "WALK WHILE LEANING"),
        ("climb", "CLIMB LEDGES"),
        ("smoke_cloud", "SMOKE CLOUDS"),
        ("friendly_fire", "FRIENDLY FIRE"),
        ("dynamic_blast_light", "BLASTS LIGHT THE WORLD"),
        ("", ""),
        ("music_mission", "MISSION MUSIC"),
        ("music", "MUSIC"),
        ("music_volume", "MUSIC VOLUME"),
    ]),
];

/// The id the extra tabs' widgets start from
const EXTRA_ID: i64 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Normal,
    Highlighted,
    Pressed,
    Disabled,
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
    /// The screen's widget that had the focus when the window opened, which has it again after
    return_focus: Option<usize>,
}

/// A slider: the bitmap of its levels and its two arrows
#[derive(Clone, Debug, PartialEq)]
struct Slider {
    bitmap: usize,
    left: usize,
    right: usize,
}

pub struct Shell {
    pub menus: Menus,
    pub tables: Tables,
    pub content: Content,
    pub assets: Assets,
    /// The screen shown: main_menu, custom_mission, training or credits
    pub screen: String,
    pub options: Option<Options>,
    /// A note over the screen until confirmed (what is not built yet)
    pub message: Option<String>,
    /// The widget with the focus, by its place in the active screen's widgets
    pub focus: Option<usize>,
    pressed: Option<usize>,
    pointer: [f32; 2],
    /// Seconds since the shell began, and since this screen did
    pub time: f32,
    pub screen_time: f32,
    pub cm_type: usize,
    pub cm_level: usize,
    pub cm_difficulty: usize,
    pub terrorists: u32,
    pub tr_group: usize,
    pub tr_course: usize,
    /// Each list's first row shown, by the list's place in its screen
    scroll: HashMap<(String, usize), usize>,
    pub slide: usize,
    slide_time: f32,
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
    /// Draw the pointer's arrow (the original draws its own; the system's is hidden), once the
    /// pointer has moved over the window
    pub cursor: bool,
    pointer_seen: bool,
    /// In a game the quick menu's backdrop is drawn apart, under the HUD (`draw_backdrop`)
    pub backdrop_apart: bool,
    /// The mission's results, while they show (the debriefing, or STATUS DISPLAY in a game)
    pub debrief: Option<debrief::Debrief>,
    /// The selection window open over the results, its widgets placed, and its choices
    pub choice: Option<debrief::Choice>,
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
    /// its data/menus.toml
    pub fn open(root: &Path) -> Result<Shell, String> {
        let dp = DataPath::open(root);
        let menus = Menus::read(&root.join("data/menus.toml")).map_err(|e| format!("{e} (make it with tools/menus_extract.py from the game's own program file)"))?;
        if menus.screen("options").is_some_and(|o| o.pages.is_empty()) {
            eprintln!("data/menus.toml has no options pages: it was made by an older tools/menus_extract.py, so the options window shows every page at once; make it again");
        }
        Ok(Shell::new(menus, dp))
    }

    pub fn new(menus: Menus, dp: DataPath) -> Shell {
        let tables = Tables::load(&dp);
        let content = Content::load(&dp, &tables.strings);
        let assets = Assets::new(dp);
        let mut shell = Shell {
            menus,
            tables,
            content,
            assets,
            screen: "main_menu".to_string(),
            options: None,
            message: None,
            focus: None,
            pressed: None,
            pointer: [-1.0, -1.0],
            time: 0.0,
            screen_time: 0.0,
            cm_type: 2,
            cm_level: 0,
            cm_difficulty: 0,
            terrorists: TERRORISTS.2,
            tr_group: 0,
            tr_course: 0,
            scroll: HashMap::new(),
            slide: 0,
            slide_time: 0.0,
            cvars: HashMap::new(),
            registry: HashMap::new(),
            options_widgets: Vec::new(),
            effects: Vec::new(),
            view: [0.0, 0.0, GRID[0], GRID[1]],
            placed: Vec::new(),
            origin: [0, 0],
            prompt: None,
            game_options: false,
            cursor: false,
            pointer_seen: false,
            backdrop_apart: false,
            debrief: None,
            choice: None,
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
        if self.menus.screen(screen).is_none() {
            self.message = Some(format!("{screen}: not in menus.toml"));
            return;
        }
        self.screen = screen.to_string();
        self.screen_time = 0.0;
        self.focus = None;
        self.pressed = None;
        self.options = None;
        self.prompt = None;
        self.game_options = false;
        (self.placed, self.origin) = self.place(screen);
        match screen {
            // Main menu: CD track 02, looped
            "main_menu" => self.effects.push(Effect::Music { track: self.music_of("main_menu").unwrap_or(2), looped: true }),
            // Credits: track 06 for the whole sequence
            "credits" => {
                self.slide = 0;
                self.slide_time = 0.0;
                self.effects.push(Effect::Music { track: self.music_of("credits").unwrap_or(6), looped: true });
            }
            _ => {}
        }
        self.focus = self.default_focus();
    }

    fn music_of(&self, screen: &str) -> Option<u32> {
        self.menus.screen(screen).and_then(|s| s.music).map(|(t, _)| t)
    }

    /// Back to a screen the game was started from, with its choices: what `return_state` wrote
    pub fn restore(&mut self, state: &str) {
        let parts: Vec<&str> = state.split(':').collect();
        let n = |i: usize| parts.get(i).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        match parts.first().copied() {
            Some("custom_mission") => {
                self.cm_type = n(1).min(MISSION_TYPES.len() - 1);
                self.cm_level = n(2);
                self.cm_difficulty = n(3).min(2);
                self.terrorists = (n(4) as u32).clamp(TERRORISTS.0, TERRORISTS.1);
                self.goto("custom_mission");
            }
            Some("training") => {
                self.tr_group = n(1);
                self.tr_course = n(2);
                self.goto("training");
            }
            _ => self.goto("main_menu"),
        }
        self.keep_selection_visible();
    }

    /// The screen and its choices, to come back to after the game
    pub fn return_state(&self) -> String {
        match self.screen.as_str() {
            "custom_mission" => format!("custom_mission:{}:{}:{}:{}", self.cm_type, self.cm_level, self.cm_difficulty, self.terrorists),
            "training" => format!("training:{}:{}", self.tr_group, self.tr_course),
            other => other.to_string(),
        }
    }

    pub fn open_options(&mut self) {
        let page = self.menus.screen("options").and_then(|o| o.pages.first()).map_or("game".to_string(), |p| p.name.clone());
        self.options = Some(Options { page, toggles: HashMap::new(), levels: HashMap::new(), picks: HashMap::new(), open: None, return_focus: self.focus });
        self.focus = None;
        self.focus = self.default_focus();
    }

    pub fn close_options(&mut self) {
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
        if self.options.is_some() {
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
        if self.options.is_some() {
            &self.options_widgets
        } else if let Some(p) = &self.prompt {
            &p.widgets
        } else if let Some(c) = &self.choice {
            &c.widgets
        } else if self.screen == "results" && !self.results_shown() {
            &[]
        } else if self.screen == "results" || self.menus.screen(&self.screen).is_some_and(|s| s.centred) {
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
        let Some(s) = self.menus.screen(name).filter(|s| s.centred) else { return (Vec::new(), [0, 0]) };
        let mut size = [0i32, 0i32];
        for (b, x, y) in &s.surfaces {
            if let Some((w, h)) = self.assets.bitmap_size(b) {
                size = [size[0].max(x + w as i32), size[1].max(y + h as i32)];
            }
        }
        let ws: Vec<Widget> = s.widgets.iter().filter(|w| w.optional.is_none()).cloned().collect();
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
            ["resume"] => self.close_quick_menu(),
            ["options"] => {
                // The quick menu hides, and the game screen opens the options window (result 1)
                self.open_options();
                self.game_options = true;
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
        let Some(keys) = self.menus.screen(&name).map(|s| s.keys.clone()) else { return self.answer(then) };
        let (mut widgets, _) = self.place(&name);
        // The question goes in its message list
        for w in widgets.iter_mut().filter(|w| w.kind == Kind::List && w.list_highlight.is_none()) {
            w.text_key = Some(key.to_string());
        }
        // A notice has one button, OK, moved to the middle (the prompt's first kind)
        if then == "ok" {
            widgets.retain(|w| !(w.kind.is_button() && w.id != PROMPT_YES));
            for w in widgets.iter_mut().filter(|w| w.kind.is_button()) {
                w.text_key = Some("YNND_OK".to_string());
                w.x += PROMPT_OK_SHIFT;
            }
        }
        self.prompt = Some(Prompt { widgets, then: then.to_string(), keys });
        self.pressed = None;
        // Nothing lit, as the quick menu opens (Return is YES all the same)
        self.focus = None;
    }

    /// The prompt's YES: what the quick menu asked about
    fn answer(&mut self, then: &str) {
        let effect = match then {
            "main_menu" => Effect::MainMenu,
            "abort" => Effect::Abort,
            _ => Effect::Quit,
        };
        self.leave_quick_menu();
        self.effects.push(effect);
    }

    /// A button of the prompt: YES does what it asked; NO is the quick menu's button 4, RETURN
    /// TO MISSION, as the quick menu re-sends it
    fn activate_prompt(&mut self, id: i64) {
        let Some(p) = self.prompt.take() else { return };
        self.focus = None;
        match id {
            // An OK window only closes
            PROMPT_YES if p.then == "ok" => {}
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

    /// Return: the prompt's YES whatever has the focus (its handler), else what has the focus
    pub fn enter(&mut self) {
        if self.message.is_none() && self.options.is_none() {
            if let Some(yes) = self.prompt.as_ref().and_then(|p| p.keys.get("return").copied()) {
                self.effects.push(Effect::Sound("I_Select.wav".to_string()));
                return self.activate_prompt(yes);
            }
        }
        self.confirm();
    }

    // ------------------------------------------------------------------ the options window

    fn build_options_widgets(&self) -> Vec<Widget> {
        let Some(o) = self.menus.screen("options") else { return Vec::new() };
        let mut ws = o.widgets.clone();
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
        let row_pitch = 20;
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
        for (k, (page, text, rows)) in EXTRA_TABS.iter().enumerate() {
            let mut tab = last.clone();
            tab.text_key = Some(format!("@{text}"));
            tab.tooltip_key = None;
            tab.page = Some("all".to_string());
            next(&mut ws, tab, "all", after + pitch * (k as i32 + 1));
            for (r, (cvar, line)) in rows.iter().enumerate() {
                if cvar.is_empty() {
                    continue;
                }
                let y = row_top + row_pitch * r as i32;
                let kind = self.cvars.get(*cvar).cloned();
                match kind {
                    Some(Cvar::Bool(_)) | None => {
                        if let Some(mut t) = toggle.clone() {
                            t.text_key = Some(format!("@{line}"));
                            t.tooltip_key = Some(format!("@{cvar}"));
                            next(&mut ws, t, page, y + 2);
                        }
                    }
                    Some(Cvar::Float { .. }) => {
                        if let (Some(mut l), Some(b), Some(la), Some(ra)) = (label.clone(), bar.clone(), larrow.clone(), rarrow.clone()) {
                            l.text_key = Some(format!("@{line}"));
                            next(&mut ws, l, page, y + 2);
                            next(&mut ws, b, page, y + 3);
                            let mut la = la;
                            la.tooltip_key = Some(format!("@{cvar}"));
                            next(&mut ws, la, page, y + 2);
                            next(&mut ws, ra, page, y + 2);
                        }
                    }
                    Some(Cvar::Int { choices, .. }) => {
                        if let (Some(mut l), Some(mut d)) = (label.clone(), dropdown.clone()) {
                            l.text_key = Some(format!("@{line}"));
                            next(&mut ws, l, page, y + 2);
                            d.item_keys = choices.iter().map(|c| format!("@{}", c.to_uppercase())).collect();
                            d.tooltip_key = Some(format!("@{cvar}"));
                            next(&mut ws, d, page, y + 2);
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
        self.options_widgets = self.build_options_widgets();
    }

    /// The cvar a control of the options window sets: the original's wired ones, and our tabs'
    fn cvar_of(&self, w: &Widget) -> Option<String> {
        if w.id >= EXTRA_ID {
            return w.tooltip_key.as_deref().and_then(|k| k.strip_prefix('@')).map(str::to_string);
        }
        WIRED.iter().find(|(p, id, _)| w.page.as_deref() == Some(p) && *id == w.id).map(|(_, _, c)| c.to_string()).filter(|c| self.cvars.contains_key(c))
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
                return match wired_scale(&c) {
                    Some(Scale::Sensitivity) => Scale::Sensitivity.level(value / default.max(1e-6)),
                    Some(Scale::Volume) => Scale::Volume.level(value * 100.0),
                    Some(sc) => sc.level(*value),
                    None => (((value - min) / (max - min).max(1e-6)) * 20.0).round().clamp(0.0, 20.0) as i32,
                };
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
            let scale = wired_scale(&c);
            if let Some(Cvar::Float { value, min, max, default }) = self.cvars.get_mut(&c) {
                // A setting whose least is open (above it, not at it) stops a step in
                let step = (*max - *min) / 20.0;
                let v = match scale {
                    Some(Scale::Sensitivity) => *default * Scale::Sensitivity.value(level),
                    Some(Scale::Volume) => Scale::Volume.value(level) / 100.0,
                    Some(sc) => sc.value(level),
                    None => *min + (*max - *min) * level as f32 / 20.0,
                };
                // The original's scales are inside these settings' ranges (sensitivity's notch 0 is a
                // tenth of its default, above its open least), so they are only kept in it; a
                // straight-line slider's notch 0 stops a little above an open least
                let v = match scale {
                    Some(_) => v.clamp(*min, *max),
                    None => v.max(*min + if level == 0 { step * 0.05 } else { 0.0 }).min(*max),
                };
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
        if let Some(Cvar::Bool(v)) = self.cvar_of(w).and_then(|c| self.cvars.get(&c)) {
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
        if let Some(Cvar::Int { value, .. }) = self.cvar_of(w).and_then(|c| self.cvars.get(&c)) {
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
    /// last button work; REMAP KEYS (91) opens a window this engine does not have.
    fn inert(&self, w: &Widget) -> bool {
        if self.options.is_none() || w.id < 0 || w.id >= EXTRA_ID {
            return false;
        }
        if w.page.as_deref() == Some("all") {
            return w.id == 91;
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
        first_tab.or_else(|| f.iter().find(|(i, _)| ws[*i].kind == Kind::List).map(|(i, _)| *i)).or_else(|| f.first().map(|(i, _)| *i))
    }

    fn disabled(&self, w: &Widget) -> bool {
        // The terrorists' stepper works for the types that take a number of terrorists
        (self.screen == "custom_mission" && self.options.is_none() && (3..=6).contains(&w.id) && w.kind.is_button() && !MISSION_TYPES[self.cm_type].2)
            || self.inert(w)
    }

    /// Moves the focus. A list with the focus moves its choice up and down first.
    pub fn nav(&mut self, dir: Dir) {
        if self.message.is_some() {
            return;
        }
        if let Some((d, at)) = self.options.as_ref().and_then(|o| o.open) {
            let n = self.options_widgets[d].item_keys.len();
            let at = match dir {
                Dir::Up => at.saturating_sub(1),
                Dir::Down => (at + 1).min(n.saturating_sub(1)),
                _ => at,
            };
            if let Some(o) = self.options.as_mut() {
                o.open = Some((d, at));
            }
            return;
        }
        if let Some(f) = self.focus {
            let w = self.widgets()[f].clone();
            if w.kind == Kind::List && matches!(dir, Dir::Up | Dir::Down) && self.move_in_list(f, if dir == Dir::Up { -1 } else { 1 }) {
                return;
            }
        }
        let spots = self.focusable();
        let list: Vec<Spot> = spots.iter().map(|(_, r)| Spot { x: r[0], y: r[1], w: r[2], h: r[3] }).collect();
        let from = self.focus.and_then(|f| spots.iter().position(|(i, _)| *i == f));
        let to = match from {
            Some(k) => nav::step(&list, k, dir).map(|k| spots[k].0),
            None => spots.first().map(|(i, _)| *i),
        };
        if let Some(t) = to {
            self.focus = Some(t);
        }
    }

    /// Moves a list's choice; false at its end
    fn move_in_list(&mut self, i: usize, by: i32) -> bool {
        let n = self.list_len(i) as i32;
        let at = self.list_pick(i) as i32 + by;
        if at < 0 || at >= n {
            return false;
        }
        self.pick_in_list(i, at as usize);
        true
    }

    // ------------------------------------------------------------------ lists

    /// The rows of a screen's list
    fn list_rows(&self, i: usize) -> Vec<String> {
        let w = &self.widgets()[i];
        match (self.screen.as_str(), w.id) {
            ("custom_mission", 7) => MISSION_TYPES.iter().map(|(k, _, _)| self.tables.text(k)).collect(),
            ("custom_mission", 8) => self.content.levels.get(self.cm_type).map(|l| l.iter().map(|e| e.name.clone()).collect()).unwrap_or_default(),
            ("custom_mission", 9) => DIFFICULTIES.iter().map(|(k, _)| self.tables.text(k)).collect(),
            ("training", 3) => self.content.training.iter().map(|g| g.name.clone()).collect(),
            ("training", 4) => self.content.training.get(self.tr_group).map(|g| g.courses.iter().map(|e| e.name.clone()).collect()).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn list_len(&self, i: usize) -> usize {
        self.list_rows(i).len()
    }

    fn list_pick(&self, i: usize) -> usize {
        let w = &self.widgets()[i];
        match (self.screen.as_str(), w.id) {
            ("custom_mission", 7) => self.cm_type,
            ("custom_mission", 8) => self.cm_level,
            ("custom_mission", 9) => self.cm_difficulty,
            ("training", 3) => self.tr_group,
            ("training", 4) => self.tr_course,
            _ => 0,
        }
    }

    fn pick_in_list(&mut self, i: usize, at: usize) {
        let id = self.widgets()[i].id;
        let before = self.list_pick(i);
        match (self.screen.as_str(), id) {
            ("custom_mission", 7) => {
                if at != self.cm_type {
                    self.cm_type = at;
                    self.cm_level = 0;
                }
            }
            ("custom_mission", 8) => self.cm_level = at,
            ("custom_mission", 9) => self.cm_difficulty = at,
            ("training", 3) => {
                if at != self.tr_group {
                    self.tr_group = at;
                    self.tr_course = 0;
                }
            }
            ("training", 4) => self.tr_course = at,
            _ => {}
        }
        if before != at {
            if let Some(s) = self.widgets()[i].sound.clone().or_else(|| Some("I_Select.wav".to_string())) {
                self.effects.push(Effect::Sound(s));
            }
        }
        self.keep_selection_visible();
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
        if self.message.take().is_some() || self.reveal_results() {
            return;
        }
        if let Some((d, at)) = self.options.as_ref().and_then(|o| o.open) {
            self.pick_dropdown(d, at);
            return;
        }
        if let Some(f) = self.focus {
            self.activate(f);
        }
    }

    pub fn back(&mut self) {
        if self.message.take().is_some() || self.reveal_results() {
            return;
        }
        if let Some(o) = self.options.as_mut() {
            if o.open.take().is_none() {
                self.close_options();
                self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            }
            return;
        }
        // Escape in the prompt is its NO, in the quick menu its RETURN TO MISSION (their
        // handlers: keys.escape)
        if let Some(no) = self.prompt.as_ref().map(|p| p.keys.get("escape").copied().unwrap_or(PROMPT_NO)) {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.activate_prompt(no);
        }
        if self.screen == "results" {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.results_back();
        }
        if let Some(back) = self.menus.screen(&self.screen).filter(|s| s.centred).and_then(|s| s.keys.get("escape").copied()) {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            return self.quick_action(back);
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
        let Some(o) = self.options.as_ref() else { return };
        let mut names: Vec<String> = self.menus.screen("options").map(|s| s.pages.iter().map(|p| p.name.clone()).collect()).unwrap_or_default();
        names.extend(EXTRA_TABS.iter().map(|(n, _, _)| n.to_string()));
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
        // The focus goes to the page's tab
        let tab = self.tab_index(name);
        self.focus = tab.or_else(|| self.default_focus());
    }

    fn tab_index(&self, page: &str) -> Option<usize> {
        if let Some(t) = self.menus.screen("options").and_then(|s| s.pages.iter().find(|p| p.name == page)).and_then(|p| p.tab) {
            return self.options_widgets.iter().position(|w| w.id == t);
        }
        let k = EXTRA_TABS.iter().position(|(n, _, _)| *n == page)?;
        self.options_widgets.iter().filter(|w| w.id >= EXTRA_ID && w.page.as_deref() == Some("all")).nth(k).and_then(|t| self.options_widgets.iter().position(|w| w.id == t.id))
    }

    fn activate(&mut self, i: usize) {
        let w = self.widgets()[i].clone();
        if self.disabled(&w) {
            return;
        }
        if let Some(s) = &w.sound {
            self.effects.push(Effect::Sound(s.clone()));
        } else if w.kind.is_button() {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
        }
        if self.options.is_some() {
            return self.activate_option(i, &w);
        }
        if self.prompt.is_some() {
            return self.activate_prompt(w.id);
        }
        if self.choice.is_some() {
            return self.choice_action(w.id);
        }
        match self.screen.as_str() {
            "quick_menu" => self.quick_action(w.id),
            "results" => self.results_action(w.id),
            "main_menu" => {
                let flow = self.menus.screen("main_menu").and_then(|s| s.flow.get(&w.id)).cloned().unwrap_or_default();
                match flow.split_once(' ').unwrap_or((flow.as_str(), "")) {
                    ("goto", "custom_mission") => self.goto("custom_mission"),
                    ("goto", "training") => self.goto("training"),
                    ("goto", "credits") => self.goto("credits"),
                    ("open", "options") => self.open_options(),
                    ("quit", _) => self.effects.push(Effect::Quit),
                    // Campaign (phase 3), multiplayer and replays are not built yet
                    (_, what) => self.message = Some(format!("{}: NOT IN THIS BUILD YET", w.text_key.as_deref().map(|k| self.tables.text(k)).unwrap_or_else(|| what.to_uppercase()))),
                }
            }
            "custom_mission" => match w.id {
                0 => self.start_custom(),
                1 => self.open_options(),
                2 => self.goto("main_menu"),
                3 => self.terrorists = TERRORISTS.0,
                4 => self.terrorists = (self.terrorists - 1).max(TERRORISTS.0),
                5 => self.terrorists = (self.terrorists + 1).min(TERRORISTS.1),
                6 => self.terrorists = TERRORISTS.1,
                _ => {}
            },
            "training" => match w.id {
                0 => self.start_training(),
                1 => self.open_options(),
                2 => self.goto("main_menu"),
                _ => {}
            },
            "credits" => self.goto("main_menu"),
            _ => {}
        }
    }

    fn activate_option(&mut self, i: usize, w: &Widget) {
        // A tab shows its page; the last button (EXIT, "MAIN MENU") closes the window
        if let Some(p) = self.menus.screen("options").and_then(|s| s.pages.iter().find(|p| p.tab == Some(w.id))).map(|p| p.name.clone()) {
            return self.show_page(&p);
        }
        if w.id >= EXTRA_ID && w.page.as_deref() == Some("all") {
            let k = self.options_widgets.iter().filter(|x| x.id >= EXTRA_ID && x.page.as_deref() == Some("all")).position(|x| x.id == w.id).unwrap_or(0);
            return self.show_page(EXTRA_TABS[k].0);
        }
        if w.text_key.as_deref() == Some("OMW_EXIT") {
            return self.close_options();
        }
        if w.kind == Kind::Dropdown {
            let at = self.pick_of(w);
            if let Some(o) = self.options.as_mut() {
                o.open = Some((i, at));
            }
            return;
        }
        if w.button_type == 1 {
            let on = !self.toggled(w);
            match self.cvar_of(w) {
                Some(c) => {
                    self.cvars.insert(c.clone(), Cvar::Bool(on));
                    self.effects.push(Effect::Cvar(format!("{c} {}", on as u8)));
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
        }
    }

    fn pick_dropdown(&mut self, d: usize, at: usize) {
        let w = self.options_widgets[d].clone();
        match self.cvar_of(&w) {
            Some(c) => {
                if let Some(Cvar::Int { value, .. }) = self.cvars.get_mut(&c) {
                    *value = at;
                }
                self.effects.push(Effect::Cvar(format!("{c} {at}")));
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
        let Some(e) = self.content.levels.get(self.cm_type).and_then(|l| l.get(self.cm_level)) else { return };
        let mut words = vec!["--mission".to_string(), e.mission.clone(), "--difficulty".to_string(), DIFFICULTIES[self.cm_difficulty].1.to_string()];
        if MISSION_TYPES[self.cm_type].2 {
            words.extend(["--terrorists".to_string(), self.terrorists.to_string()]);
        }
        self.effects.push(Effect::Start(words));
    }

    fn start_training(&mut self) {
        let Some(e) = self.content.training.get(self.tr_group).and_then(|g| g.courses.get(self.tr_course)) else { return };
        self.effects.push(Effect::Start(vec!["--mission".to_string(), e.mission.clone()]));
    }

    // ------------------------------------------------------------------ the pointer

    pub fn pointer_moved(&mut self, at: [f32; 2]) {
        self.pointer = at;
        self.pointer_seen = true;
        if self.message.is_some() {
            return;
        }
        if self.options.as_ref().is_some_and(|o| o.open.is_some()) {
            return;
        }
        // The pointer takes the focus: what is under it shows highlighted
        if let Some((i, _)) = self.focusable().into_iter().rev().find(|(_, r)| contains(*r, at)) {
            self.focus = Some(i);
        }
    }

    pub fn press(&mut self) {
        if self.message.is_some() || self.reveal_results() {
            return;
        }
        if let Some((d, _)) = self.options.as_ref().and_then(|o| o.open) {
            let w = &self.options_widgets[d];
            let r = rect_of(w, &self.assets, &self.tables);
            let row = ((self.pointer[1] - (r[1] + r[3])) / r[3]).floor();
            if self.pointer[0] >= r[0] && self.pointer[0] < r[0] + r[2] && row >= 0.0 && (row as usize) < w.item_keys.len() {
                self.pick_dropdown(d, row as usize);
            } else if let Some(o) = self.options.as_mut() {
                o.open = None;
            }
            return;
        }
        let hit = self.focusable().into_iter().rev().find(|(_, r)| contains(*r, self.pointer));
        let Some((i, r)) = hit else { return };
        let w = self.widgets()[i].clone();
        if w.kind == Kind::List {
            self.focus = Some(i);
            let top = self.scroll.get(&(self.screen.clone(), i)).copied().unwrap_or(0);
            let inset = w.list_text_inset.get(1).copied().unwrap_or(0) as f32;
            let hl = w.list_highlight_args.get(2).copied().unwrap_or(inset as i64) as f32;
            let row = ((self.pointer[1] - r[1] - hl.min(inset)) / LIST_ROW).floor();
            if row >= 0.0 {
                let at = top + row as usize;
                if at < self.list_len(i) {
                    self.pick_in_list(i, at);
                }
            }
            return;
        }
        self.pressed = Some(i);
        self.focus = Some(i);
    }

    pub fn release(&mut self) {
        if self.message.take().is_some() {
            return;
        }
        let Some(i) = self.pressed.take() else { return };
        let still = self.focusable().into_iter().any(|(j, r)| j == i && contains(r, self.pointer));
        if still {
            self.activate(i);
        }
    }

    pub fn wheel(&mut self, by: f32) {
        if let Some(f) = self.focus.filter(|f| self.widgets().get(*f).is_some_and(|w| w.kind == Kind::List)) {
            self.move_in_list(f, if by > 0.0 { -1 } else { 1 });
        }
    }

    pub fn tick(&mut self, dt: f32) {
        self.time += dt;
        self.screen_time += dt;
        self.tick_results();
        if self.screen == "credits" && self.options.is_none() {
            let slides = self.credit_slides();
            self.slide_time += dt;
            if let Some(s) = slides.get(self.slide) {
                if self.slide_time * 1000.0 >= s.ms as f32 {
                    self.slide_time = 0.0;
                    self.slide += 1;
                    // After the last slide: back to the main menu (RETURN_TO_MAIN_MENU)
                    if self.slide >= slides.len() {
                        self.goto("main_menu");
                    }
                }
            }
        }
    }

    /// Black Ops has credits_01..12 only, so the long set runs
    fn credit_slides(&self) -> Vec<layout::Slide> {
        let s = self.menus.screen("credits");
        let long = s.map(|s| s.slides_long.clone()).unwrap_or_default();
        if long.first().is_some_and(|sl| self.assets.bitmap_path(&sl.bitmap).is_some()) { long } else { s.map(|s| s.slides_short.clone()).unwrap_or_default() }
    }

    // ------------------------------------------------------------------ what it shows

    /// The focused widget's text key, or its id, for tests and telemetry
    pub fn focus_name(&self) -> Option<String> {
        let w = self.widgets().get(self.focus?)?;
        Some(w.text_key.clone().map(|k| k.trim_start_matches('@').to_string()).or_else(|| w.tooltip_key.clone().map(|k| k.trim_start_matches('@').to_string())).unwrap_or_else(|| format!("{}", w.id)))
    }

    /// A line for the F2-style dump: the screen, the page and the focus
    pub fn status(&self) -> String {
        format!("screen={} page={} focus={} message={}", self.active(), self.options.as_ref().map_or("-", |o| o.page.as_str()), self.focus_name().unwrap_or_else(|| "-".to_string()), self.message.as_deref().unwrap_or("-"))
    }

    fn text_of(&self, w: &Widget) -> String {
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
        } else if self.focus == Some(i) {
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

    /// Everything to draw this frame, on the grid, back to front
    pub fn draw(&self) -> Vec<Draw> {
        let mut out = Vec::new();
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
            self.draw_widgets(&mut out, &s.widgets, false, self.options.is_none());
            self.draw_painted(&mut out);
        }
        if let Some(c) = &self.choice {
            self.draw_widgets(&mut out, &c.widgets, false, self.prompt.is_none());
        }
        if let Some(p) = &self.prompt {
            self.draw_widgets(&mut out, &p.widgets, false, true);
        }
        if self.options.is_some() {
            // The window covers the screen: black, in its border (RSC_OW_RECT_FILL, _BORDER)
            out.push(Draw::Fill { rect: [0.0, 0.0, GRID[0], GRID[1]], colour: self.tables.colour(Some("RSC_OW_RECT_FILL")) });
            out.push(Draw::Outline { rect: [0.0, 0.0, GRID[0], GRID[1]], colour: self.tables.colour(Some("RSC_OW_RECT_BORDER")) });
            self.draw_widgets(&mut out, &self.options_widgets, true, true);
            self.draw_dropdown_open(&mut out);
        }
        if let Some(m) = &self.message {
            // A note in the version line's font and colour, over the bottom of the screen
            let w = self.assets.text_width("IMPACT14_A", None, m);
            self.text(&mut out, "IMPACT14_A", None, m, ((GRID[0] - w) / 2.0).round(), 440.0, self.tables.colour(Some("RSC_MM_TEXT_HIGHLIGHTED")));
        }
        // The pointer's arrow over everything, its tip on the pointer
        if self.cursor && self.pointer_seen && (self.screen != IN_GAME || self.quick_menu_open()) {
            let frame = (self.time * CURSOR_FPS) as u32 % CURSOR.1;
            self.bitmap(&mut out, CURSOR.0, frame, CURSOR.1, self.pointer[0].floor(), self.pointer[1].floor());
        }
        out
    }

    /// In a game, what goes under the HUD while the quick menu is up: the view all but blacked out
    /// and the menu's haze tiled over the whole display
    pub fn draw_backdrop(&self) -> Vec<Draw> {
        let mut out = Vec::new();
        let Some(s) = self.menus.screen(&self.screen).filter(|s| s.centred && !self.game_options) else { return out };
        out.push(Draw::Shade { rect: self.view, alpha: UNDER_MENU_SHADE });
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
        for (name, x, y) in &s.surfaces {
            self.bitmap(out, name, 0, 1, (self.origin[0] + x) as f32, (self.origin[1] + y) as f32);
        }
        self.draw_widgets(out, &self.placed, false, self.prompt.is_none() && self.options.is_none());
    }

    /// `active`: these are the widgets with the keys, so the focus and a press show on them
    fn draw_widgets(&self, out: &mut Vec<Draw>, widgets: &[Widget], options: bool, active: bool) {
        let mut order: Vec<usize> = (0..widgets.len()).filter(|i| self.visible(&widgets[*i])).collect();
        order.sort_by_key(|i| widgets[*i].layer);
        let sliders = if options { self.sliders() } else { Vec::new() };
        for i in order {
            let w = &widgets[i];
            let (x, y) = (w.x as f32, w.y as f32);
            match w.kind {
                Kind::Bitmap => {
                    let Some(name) = &w.bitmap else { continue };
                    if name == "dot" {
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
                    let alpha = w.fade_ms.filter(|ms| *ms > 0).map_or(1.0, |ms| (self.screen_time * 1000.0 / ms as f32).clamp(0.0, 1.0));
                    out.push(Draw::Bitmap { name: name.clone(), frame, frames: w.frames, x, y, src: None, size: None, alpha });
                }
                Kind::Frame => out.push(Draw::Outline { rect: [x, y, w.w as f32, w.h as f32], colour: self.tables.colour(Some("RSC_OW_RECT_BORDER")) }),
                Kind::Label => self.draw_label(out, w),
                Kind::Button | Kind::TextButton => self.draw_button(out, i, w, active),
                Kind::List => self.draw_list(out, i, w),
                Kind::Dropdown => self.draw_dropdown(out, i, w),
                _ => {}
            }
        }
    }

    fn draw_label(&self, out: &mut Vec<Draw>, w: &Widget) {
        let font = w.font.as_deref().unwrap_or("DEFAULT");
        let mut text = self.text_of(w);
        let (mut x, mut y) = (w.x as f32, w.y as f32);
        let mut colour = self.tables.colour(w.colour.as_deref());
        if self.screen == "main_menu" && self.options.is_none() && text.is_empty() && w.colour.as_deref() == Some("RSC_MM_TEXT_VERSION") {
            // The version line sits at the bottom: y = 480 - its height
            text = VERSION_LINE.to_string();
            y = GRID[1] - self.assets.text_height(font);
        }
        if let Some(o) = self.options.as_ref().filter(|_| text.is_empty() && w.w > 0) {
            // The page's title: the text of its tab
            text = self.page_title(&o.page);
        }
        if self.screen == "custom_mission" && self.options.is_none() && text.is_empty() && w.w > 0 {
            // The number of terrorists between the stepper's buttons
            text = self.terrorists.to_string();
            if !MISSION_TYPES[self.cm_type].2 {
                colour = self.tables.colour(Some("RSC_CMW_TEXT_OTHER_DISABLED"));
            }
        }
        if self.screen == "custom_mission" && self.options.is_none() && w.text_key.as_deref() == Some("CMW_TERRORISTS_LABEL") && !MISSION_TYPES[self.cm_type].2 {
            colour = self.tables.colour(Some("RSC_CMW_TEXT_OTHER_DISABLED"));
        }
        if w.w > 0 && w.h > 0 {
            // A label with a box: the text in its middle (judged from the shots)
            x += ((w.w as f32 - self.assets.text_width(font, w.char_gap, &text)) / 2.0).round();
            y += ((w.h as f32 - self.assets.text_height(font)) / 2.0).round();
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
        EXTRA_TABS.iter().find(|(n, _, _)| *n == page).map(|(_, t, _)| t.to_string()).unwrap_or_default()
    }

    fn draw_button(&self, out: &mut Vec<Draw>, i: usize, w: &Widget, active: bool) {
        let look = self.look(i, w, active);
        let (x, y) = (w.x as f32, w.y as f32);
        let text = self.text_of(w);
        let font = w.font.as_deref().unwrap_or("DEFAULT");
        let toggle = w.button_type == 1;
        let on = toggle && self.toggled(w);
        // The strips: normal, highlighted, pressed, disabled; a check box: off, on, pressed,
        // disabled (judged from the art; the shots show these frames)
        let frame = match (toggle, look) {
            // A check box that sets nothing shows what the original stores, dimmed
            (true, Look::Disabled) => on as u32,
            (_, Look::Disabled) => 3,
            (true, Look::Pressed) => 2,
            (true, _) => on as u32,
            (false, Look::Normal) => 0,
            (false, Look::Highlighted) => 1,
            (false, Look::Pressed) => 2,
        };
        let size = w.bitmap.as_deref().and_then(|b| self.assets.bitmap_size(b));
        if let Some(b) = &w.bitmap {
            let alpha = if toggle && look == Look::Disabled { 0.5 } else { 1.0 };
            out.push(Draw::Bitmap { name: b.clone(), frame: frame.min(w.frames.saturating_sub(1)), frames: w.frames, x, y, src: None, size: None, alpha });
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
            (true, Some((_, bh))) => (x + 25.0, (y + ((bh / w.frames.max(1)) as f32 - th) / 2.0).round()),
            (false, Some((bw, bh))) => {
                let fh = (bh / w.frames.max(1)) as f32;
                let tw = self.assets.text_width(font, w.char_gap, &text);
                let shift = if look == Look::Pressed { 1.0 } else { 0.0 };
                (((x + (bw as f32 - tw) / 2.0).round() + shift), ((y + (fh - th) / 2.0).round() + shift))
            }
            _ => (x, y),
        };
        self.text(out, font, w.char_gap, &text, tx, ty, colour);
    }

    fn list_colours(&self) -> (Rgb, Rgb) {
        // the keys these screens' lists take, by the screens' prefixes in the table
        match self.screen.as_str() {
            "training" => (self.tables.colour(Some("RSC_TM_LIST")), self.tables.colour(Some("RSC_TM_LIST_HIGHLIGHT"))),
            _ => (self.tables.colour(Some("RSC_CMW_TEXT_LIST")), self.tables.colour(Some("RSC_CMW_TEXT_LIST_HIGHLIGHTED"))),
        }
    }

    fn draw_list(&self, out: &mut Vec<Draw>, i: usize, w: &Widget) {
        let (x, y) = (w.x as f32, w.y as f32);
        if let Some(bg) = &w.list_background {
            if self.assets.bitmap_size(bg).is_some_and(|(bw, bh)| bw > 1 || bh > 1) {
                self.bitmap(out, bg, 0, 1, x, y);
            }
        }
        let font = w.font.as_deref().unwrap_or("OCRB10");
        let inset = [w.list_text_inset.first().copied().unwrap_or(0) as f32, w.list_text_inset.get(1).copied().unwrap_or(0) as f32];
        // A list of text alone (the custom mission's notes): its key's text, wrapped and centred
        if w.list_highlight.is_none() {
            if let Some(k) = &w.text_key {
                let width = w.list_area.first().copied().unwrap_or(w.w as i64) as f32;
                // Its own text colour where the toml has one (the prompt's), else the custom
                // mission's notes' (judged from the retail look)
                let colour = self.tables.colour(Some(w.list_colours.first().map_or("RSC_CMW_TEXT_OTHER", String::as_str)));
                let h = self.assets.text_height(font);
                for (n, line) in self.wrap(font, &self.tables.text(k), width).iter().enumerate() {
                    let lw = self.assets.text_width(font, None, line);
                    self.text(out, font, None, line, (x + inset[0] + (width - lw) / 2.0).round(), y + inset[1] + h * n as f32, colour);
                }
            }
            return;
        }
        let rows = self.list_rows(i);
        let pick = self.list_pick(i);
        let top = self.scroll.get(&(self.screen.clone(), i)).copied().unwrap_or(0);
        let shown = self.list_visible(w);
        let (normal, selected) = self.list_colours();
        let hl = w.list_highlight.clone().unwrap_or_default();
        let args = &w.list_highlight_args;
        // The highlight strip: `args[0]` rows of icons, then the same rows lit (the difficulty
        // list's medals); a row is 16 high. The custom mission's levels take the row without a
        // medal (the first), the difficulties their own (judged from the art and the shots).
        let icons = args.first().copied().unwrap_or(1).max(1) as u32;
        let (hx, hy) = (args.get(1).copied().unwrap_or(0) as f32, args.get(2).copied().unwrap_or(inset[1] as i64) as f32);
        let hl_size = self.assets.bitmap_size(&hl).unwrap_or((0, 16));
        let row_h = if icons > 1 { (hl_size.1 / (icons * 2)) as f32 } else { hl_size.1 as f32 };
        for (n, text) in rows.iter().enumerate().skip(top).take(shown) {
            let ry = (n - top) as f32 * LIST_ROW;
            // Row 0 of the strip has no medal; the difficulties take theirs, 1 to 3
            let icon = if icons > 1 && self.screen == "custom_mission" && w.id == 9 { (n as u32 + 1).min(icons - 1) } else { 0 };
            let lit = n == pick;
            if icons > 1 || lit {
                let strip_row = if icons > 1 { icon + if lit { icons } else { 0 } } else { 0 };
                out.push(Draw::Bitmap { name: hl.clone(), frame: 0, frames: 1, x: x + hx, y: y + hy + ry, src: Some([0.0, strip_row as f32 * row_h, hl_size.0 as f32, row_h]), size: None, alpha: 1.0 });
            }
            self.text(out, font, None, text, x + inset[0], y + inset[1] + ry, if lit { selected } else { normal });
        }
        // The scroll bar: its arrows at the ends of its rectangle, lit while the list has the focus
        if let ([sx, sy, _, sh], [up, down, _]) = (w.list_scrollbar_rect.as_slice(), w.list_scroll_bitmaps.as_slice()) {
            let frame = if self.focus == Some(i) { 1 } else { 0 };
            let (bx, by) = (x + *sx as f32, y + *sy as f32);
            self.bitmap(out, up, frame, 4, bx, by);
            let dh = self.assets.bitmap_size(down).map_or(14.0, |(_, h)| (h / 4) as f32);
            self.bitmap(out, down, frame, 4, bx, by + *sh as f32 - dh);
        }
    }

    fn wrap(&self, font: &str, text: &str, width: f32) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for word in text.split_whitespace() {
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
            "custom_mission" => self.content.levels.get(self.cm_type).and_then(|l| l.get(self.cm_level)),
            "training" => self.content.training.get(self.tr_group).and_then(|g| g.courses.get(self.tr_course)),
            _ => None,
        }?;
        e.picture.clone().filter(|p| self.assets.bitmap_path(p).is_some())
    }

    /// What the training screen paints itself: its title with a shadow, and the
    /// two lists' headers centred over them
    fn draw_painted(&self, out: &mut Vec<Draw>) {
        if self.screen != "training" {
            return;
        }
        let t = &self.tables;
        // The course's picture, at 402, 213
        if let Some(p) = self.preview() {
            self.bitmap(out, &p, 0, 1, 402.0, 213.0);
        }
        let title = t.text("TRAIN_TITLE");
        self.text(out, "IMPACT24_A", Some(10), &title, 28.0, 21.0, t.colour(Some("RSC_TM_COLOR_SHADOW")));
        self.text(out, "IMPACT24_A", Some(10), &title, 27.0, 20.0, t.colour(Some("RSC_TM_TITLE")));
        for (key, cy, gap, colour) in [("TRAIN_SKILL_SETS", 72.0, Some(2), "RSC_TM_CAMPAIGN_TITLE"), ("TRAIN_COURSES", 194.0, None, "RSC_TM_CAMPAIGN_TITLE_HIGHLIGHT")] {
            let text = t.text(key);
            let w = self.assets.text_width("IMPACT14_A", gap, &text);
            let h = self.assets.text_height("IMPACT14_A");
            self.text(out, "IMPACT14_A", gap, &text, (281.0 - (w / 2.0).floor()).round(), (cy - (h / 2.0).floor()).round(), t.colour(Some(colour)));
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
        // VIDEO RESOLUTION's choices are the display's modes, which the original asks the display
        // for: it shows the resolution the original stores, and sets nothing here
        let stored = (w.id == 98).then(|| self.registry.get("VideoResolution").and_then(|v| v.as_str()).map(str::to_string)).flatten();
        let text = stored.or_else(|| items.get(self.pick_of(w)).cloned());
        if let Some(text) = text {
            let th = self.assets.text_height(font);
            self.text(out, font, None, &text, r[0] + 3.0, (r[1] + (r[3] - th) / 2.0).round(), colour);
        }
        if let Some(a) = &w.arrow_bitmap {
            let (aw, _) = self.assets.bitmap_size(a).unwrap_or((16, 52));
            let frame = if off { 3 } else if lit { 1 } else { 0 };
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
        let list = [r[0], r[1] + h, r[2], h * items.len() as f32];
        out.push(Draw::Fill { rect: list, colour: cs.get(1).copied().unwrap_or([8, 8, 8]) });
        out.push(Draw::Outline { rect: list, colour: cs.get(2).copied().unwrap_or([248, 192, 0]) });
        for (n, text) in items.iter().enumerate() {
            let y = r[1] + h * (n + 1) as f32;
            let lit = n == at;
            if lit {
                out.push(Draw::Fill { rect: [r[0] + 1.0, y, r[2] - 2.0, h], colour: cs.first().copied().unwrap_or([248, 192, 0]) });
            }
            let th = self.assets.text_height(font);
            self.text(out, font, None, text, r[0] + 3.0, (y + (h - th) / 2.0).round(), if lit { cs.get(1).copied().unwrap_or([8, 8, 8]) } else { ts.first().copied().unwrap_or([230, 230, 230]) });
        }
    }
}

#[cfg(test)]
mod tests;
