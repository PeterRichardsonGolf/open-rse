//! The launcher's window: pick a mission type, a mission (with its own pictures and briefing), the
//! difficulty and (for hunts) the terrorists, then play it in `rr`. The window hides while the
//! mission runs and comes back when it ends.
//!
//! Layout: the mission types on the left, the missions with their pictures in the middle, the
//! picked mission's pictures, briefing and PLAY on the right. The right column takes the width a
//! wide screen adds; the picture grows with it and a second column of pictures and briefs opens.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui::{self, RichText, Vec2};

use super::briefing::{self, Briefing};
use super::campaign;
use super::catalog::{Catalog, MissionRef, Mode};
use super::options::{self, Options};
use super::recent::{self, Recent};
use super::run::{self, LaunchSpec, Outcome};
use super::thumbs::{self, Renderer};
use super::crosshair;
use super::flow::{self, Ask, Back, Origin, Screen};
use super::widgets;
use super::ops_gear::{self, OpsGear, Page};
use super::pad::{Device, PadReader};
use super::plan_flow::{self, PlanFlow};
use super::plan_pick::{self, Kind, Level};
use crate::datapath::DataPath;
use crate::mission::Difficulty;

#[path = "briefing_page.rs"]
mod briefing_page;
#[path = "campaign_dialogs.rs"]
mod campaign_dialogs;
#[path = "campaign_page.rs"]
mod campaign_page;
#[path = "crosshair_page.rs"]
mod crosshair_page;
mod mouse;
#[path = "custom_page.rs"]
mod custom_page;
#[path = "mission_page.rs"]
pub(super) mod mission_page;
#[path = "options_page.rs"]
mod options_page;
#[path = "mods_group.rs"]
mod mods_group;
#[path = "game_groups.rs"]
mod game_groups;
#[path = "hud_page.rs"]
mod hud_page;
#[path = "find.rs"]
mod find;
#[path = "ratings_page.rs"]
mod ratings_page;
#[path = "replays_page.rs"]
mod replays_page;
#[path = "results_page.rs"]
mod results_page;
/// The PLAN tab's page
mod plan_tab;
/// "Start from a plan?" on the way out of BRIEFING
mod plan_ask;
/// The campaign missions' side of that question
mod plan_campaign;
#[cfg(all(test, feature = "launcher"))]
#[path = "app/plan_ask_tests.rs"]
mod plan_ask_tests;
#[cfg(all(test, feature = "launcher"))]
#[path = "app/plan_campaign_tests.rs"]
mod plan_campaign_tests;
/// What joins the PLAN tab to saving, PLAY and the game's planning
mod plan_play;
#[cfg(all(test, feature = "launcher"))]
#[path = "app/plan_play_tests.rs"]
mod plan_play_tests;
#[path = "training_page.rs"]
mod training_page;
#[path = "players_page.rs"]
mod players_page;

// The launcher's colours: a dark app with one warm accent for the choice and the PLAY button
use super::tokens::{ACCENT, BG, BODY, DIM, FOCUS, ON_ACCENT, PANEL, RAISED, SELECTED, TEXT};

/// Width of the mission types' column, the list's share of the window and its bounds, and the
/// list's thumbnail and row heights, in points
const MODES_W: f32 = 240.0;
const LIST_SHARE: f32 = 0.26;
const LIST_W: [f32; 2] = [320.0, 460.0];
const THUMB_H: f32 = 48.0;
const ROW_H: f32 = 64.0;
/// A training skill set's row under Training: its height and how far in it starts
const SUB_H: f32 = 34.0;
const SUB_INDENT: f32 = 12.0;
/// Wider than this, the right column opens a second column beside the main picture
const SIDE_MIN: f32 = 260.0;
/// The PLAN rows' height, and how tall the list grows before it scrolls
const PLAN_ROW_H: f32 = 26.0;
const PLAN_LIST_H: f32 = 136.0;
/// How much of a plan row's width its name may take
const PLAN_LABEL_SHARE: f32 = 0.45;

/// The words `rrlaunch --page` takes, each with the screen it opens (OPTIONS on its first group)
pub const PAGE_WORDS: [(&str, Screen); 14] = [
    ("home", Screen::Home),
    ("mission", Screen::Flow(Page::Mission)),
    ("briefing", Screen::Flow(Page::Briefing)),
    ("operators", Screen::Flow(Page::Operators)),
    ("gear", Screen::Flow(Page::Gear)),
    ("plan", Screen::Flow(Page::Plan)),
    ("players", Screen::Flow(Page::Players)),
    ("campaign", Screen::Campaign),
    ("training", Screen::Training),
    ("options", Screen::Options(flow::FIRST_GROUP)),
    ("multiplayer", Screen::Multiplayer),
    ("replays", Screen::Replays),
    ("results", Screen::Results),
    ("ratings", Screen::Ratings),
];

/// The screen a `--page` word names (None: not a page word)
pub fn page_screen(word: &str) -> Option<Screen> {
    PAGE_WORDS.iter().find(|(w, _)| *w == word).map(|(_, s)| *s)
}

/// What `rrlaunch` says of `--page` when its word (`given`; None: none was given) is not one of them
pub fn page_usage(given: Option<&str>) -> String {
    let words: Vec<&str> = PAGE_WORDS.iter().map(|(w, _)| *w).collect();
    let words = words.join("|");
    match given {
        Some(w) => format!("rrlaunch --page {w}: not a screen; --page {words}: the screen the window opens on"),
        None => format!("rrlaunch --page needs a word: --page {words}: the screen the window opens on"),
    }
}

/// The frames a headless picture waits once the page is ready, so the fonts, the lists and the pictures are laid out
const SHOT_AFTER: u32 = 3;

pub struct Launcher {
    rr: PathBuf,
    game_dir: Option<PathBuf>,
    dp: DataPath,
    /// The install the launcher reads (its `rets` folder holds the reticle sets)
    root: PathBuf,
    /// The screen shown (`flow`), where the mission flow was entered from, the question over the page (quit, leave a
    /// changed mission) and the screen OPTIONS was opened from (Back returns there with its state)
    screen: Screen,
    origin: Origin,
    prompt: Option<Ask>,
    options_from: Option<Screen>,
    /// The roster's revision and the plan choices' count when the mission flow was entered: leaving it changed asks first
    flow_mark: Option<(u64, u64)>,
    /// How many times the player chose a plan (a list read or read again chooses none of its own)
    plan_choices: u64,
    /// A question was up at some point of this frame (the frame it was answered in counts): no queued start goes
    asked_this_frame: bool,
    /// QUIT was answered yes: the window's own close that follows is let through
    closing: bool,
    /// START's start with what is left of the last mission, waiting for its question's answer
    /// (the start, its recent entry, the entry asked about, and the offered plan's bytes as they were read)
    fallback: Option<(LaunchSpec, Recent, Recent, Option<Vec<u8>>)>,
    /// The frame the question up was asked in (a confirm in that frame does not answer it)
    prompt_at: u32,
    /// Whether QUIT was answered yes (the window closes at the frame's end)
    quit: bool,
    /// The OPTIONS page's own state (the ring's zone and row, where it drew its parts), CROSSHAIR's, and the game's
    /// window CROSSHAIR's stage draws for (pixels; the screen the launcher is on, made known at the first draw)
    opage: options_page::State,
    hudg: hud_page::Hud,
    /// OPTIONS > MODS' and OPTIONS > LIBRARY's own state
    modsg: mods_group::ModsState,
    /// OPTIONS' game groups: the install's menus and rr's settings (`rr --cvar-table`), each read once
    game_menus: Option<crate::shell::layout::Menus>,
    game_menus_tried: bool,
    cvar_table: Option<crate::cvar::Table>,
    cvar_tried: bool,
    /// rr being asked for its settings, and why it could not answer
    cvar_job: Option<std::sync::mpsc::Receiver<game_groups::Answer>>,
    cvar_error: Option<String>,
    /// How long rr may take to print its settings before it is stopped
    cvar_timeout: std::time::Duration,
    libg: mods_group::LibraryState,
    xpage: crosshair_page::State,
    xwindow: (f32, f32),
    /// Whether that is the size the game will really have: false when the screen's size could not be read
    xwindow_known: bool,
    /// The pick at the end of the last frame (a new pick of a level not played takes the difficulty default)
    pick_seen: Option<String>,
    /// HOME's menu (`home::Page`: the focus, kept while the launcher runs, and where it drew its entries and START)
    home_menu: super::home::Page,
    /// The MULTIPLAYER page, made when it is first opened, and its levels being read on a thread
    mp: Option<super::multiplayer::Page>,
    mp_job: Option<mpsc::Receiver<Vec<super::multiplayer::Level>>>,
    mp_search: Option<crate::net::lan::Search>,
    /// The kind of the start under way, for the line said when its game ends
    start_kind: StartKind,
    /// HOME's pictures (the main menu's art and the logo's letters; read once), and its CONTINUE lines (made again when
    /// HOME is entered, a game has started or the tables are read again)
    home_art: Option<HomeArt>,
    home_lines: Option<[Option<String>; 2]>,
    home_version: String,
    /// The game's colour table (HOME's colours) and its clear colour
    colours: HashMap<String, [u8; 3]>,
    transparent: [u8; 3],
    /// The interface sounds and the menu music (opened when first wanted), the music playing, and whether it was looked
    /// for since MENU MUSIC was turned on (a missing track is not looked for every frame)
    audio: Option<Option<crate::sound::Sound>>,
    music: Option<rodio::Player>,
    music_tried: bool,
    /// For tests: the interface sounds asked for, by name
    #[cfg(test)]
    sounds: Vec<String>,
    /// For tests: where the sidebar drew its RECENT list and its foot (the switches) last frame
    #[cfg(test)]
    sidebar_rects: (egui::Rect, egui::Rect),
    /// The game's font and the button prompts the question over the page is drawn with (made when first asked)
    face: Option<super::bitmap_text::Typeface>,
    glyphs: Option<super::prompts::Glyphs>,
    /// The CAMPAIGN page's state, every campaign pack with its campaigns, and the campaign mission the flow was entered
    /// for from it (pack, campaign folder, mission file)
    campaign: campaign_page::State,
    campaign_packs: Vec<(String, Vec<campaign::Campaign>)>,
    /// The plan that campaign mission starts from (`campaign_page`'s `campaign_base_plan`), read when its flow is entered
    campaign_base: Option<crate::plan::Plan>,
    /// "Start from a plan?" in the campaign mission's flow
    campaign_ask: plan_campaign::CampaignAsk,
    /// The custom missions' roster and kits (None in it: not made yet), set aside while a campaign mission's or a training
    /// course's are on the pages
    custom_gear: Option<Option<OpsGear>>,
    /// Their plan list and the plan chosen, set aside while the pages are on a training course
    custom_plans: Option<PlanFlow>,
    campaign_session: Option<campaign::Session>,
    /// For a headless picture: the set whose card takes the focus on the first frames
    focus_set: Option<String>,
    /// The crosshair set saved in rr's settings ("default": none), and the
    /// Kenney shape's size and colour picked here
    reticle_set: String,
    /// MEN PER TEAM: the team_size setting, as the game's settings hold it
    men: usize,
    shape_size: usize,
    /// The Kenney colour chosen (none: the palette's first, Stock's)
    shape_colour: Option<[u8; 3]>,
    /// The crosshair page's stage backgrounds being taken
    xframes: Option<super::crosshair_frames::Maker>,
    /// Whether the Kenney set keeps the moving spread markers, has the black outline, and gives each sight its own size
    shape_markers: bool,
    shape_outline: bool,
    shape_own: bool,
    /// What the last change of crosshair did, when it failed
    crosshair_note: Option<String>,
    strings: HashMap<String, String>,
    catalog: Catalog,
    /// The tables of the program of the install the launcher is for
    exe: std::sync::Arc<crate::exe_tables::ExeTables>,
    /// Each mode with the name the game's string table gives it
    modes: Vec<(Mode, String)>,
    /// Each difficulty with the game's name for it
    difficulties: Vec<(Difficulty, String)>,
    mode: Mode,
    /// MISSION's type, skill set and pick before HOME's TRAINING route changed them (CUSTOM MISSION goes back to them)
    before_training: Option<(Mode, usize, Option<String>)>,
    /// The training skill set shown (its place in the catalog's list), as the game's training
    /// screen picks a skill set, then a course of it
    set: usize,
    filter: String,
    picked: Option<String>,
    /// The picked mission's briefing, read once per pick and difficulty
    briefing: Option<((String, Difficulty), Option<Briefing>)>,
    /// The BRIEFING tab's own state (the sub-page, the brief and intel picked, the pictures' cycles, the help)
    bpage: briefing_page::State,
    /// The pick AUTO squad on a new pick last saw (None: none seen yet)
    auto_picked: Option<Option<String>>,
    /// Pictures loaded so far, by bitmap name (None: the game has no such picture), and the
    /// pictures rr made, by "rr:" and the mission's name
    textures: HashMap<String, Option<egui::TextureHandle>>,
    /// Makes the pictures of missions the game has none for (started with the first one asked)
    renderer: Option<Renderer>,
    difficulty: Difficulty,
    terrorists: u32,
    observe: bool,
    /// The MISSION page's own state (its focus, the terrorists' field, the list's scroll and order, the pictures)
    mpage: mission_page::State,
    /// The MISSION RATINGS page's own state (its files, the pick, the ring)
    ratings: ratings_page::State,
    replays: replays_page::State,
    /// The RESULTS page: the results file of the game that ended last, and the page's state
    results: results_page::State,
    /// When the game shown last was started: a results file older than that is an earlier game's
    launched_at: std::time::SystemTime,
    /// The last start, as it was made (and the recent entry it went on the list as): RETRY makes it again
    last_launch: Option<(LaunchSpec, Option<Recent>)>,
    /// The squad's plan the last start was given, if any
    last_planned: Option<Planned>,
    /// The word of the last start's attempt: rr writes that start's results under it
    attempt: String,
    /// The TRAINING page's own state (the skill set and course chosen, the ring, the pictures)
    training: training_page::Page,
    /// Each custom level's most operatives and terrorists, the game's most terrorists, the save folders a level's lock
    /// is read from, and the file the medals are counted in
    caps: crate::custom_levels::Caps,
    terror_global: u32,
    /// MORE HUNT TERRORISTS, as the game's settings hold it: every level takes as many as the engine starts
    hunt_uncapped: bool,
    /// How loud the menu music plays here, from the game's MENU MUSIC and its volume (`menu_music_level`); None: it is off
    menu_music: Option<f32>,
    save_dirs: Vec<PathBuf>,
    rewards_file: Option<PathBuf>,
    /// A button's tooltip the MISSION page shows in the bar's foot (the one under the mouse or the ring)
    foot_tip: Option<String>,
    /// How the game starts (fullscreen, back to the launcher after), kept between runs
    options: Options,
    /// The orders the lists were last kept in (the option `keep_sort`)
    sorts: super::sorts::Sorts,
    /// The number of terrorists as the file has it (`keep_count`)
    kept_count: u32,
    recent: Vec<Recent>,
    /// What the launch under way did, in the order it did it (see `Launch`)
    running: Option<mpsc::Receiver<Launch>>,
    /// The mission and difficulty that go on the recent list once the game has started
    pending_recent: Option<Recent>,
    /// A plan last played the started game could not keep, said with how the game ended
    publish_note: Option<String>,
    /// The last start as it was before a PLAN, put back when nothing was played from it
    before_plan: Option<((LaunchSpec, Option<Recent>), Option<Planned>)>,
    last: Option<String>,
    /// The thread making the program's tables: what to tell the player when it ends
    tables_job: Option<std::sync::mpsc::Receiver<Option<String>>>,
    /// The menus file being made from the game's program, and why it could not be
    menus_job: Option<std::sync::mpsc::Receiver<Result<Option<crate::menus_make::Made>, crate::menus_make::Missing>>>,
    menus_missing: Option<String>,
    /// A start PLAY asked for while the menus were being made
    waiting_launch: Option<(LaunchSpec, Option<Planned>, Option<Recent>)>,
    /// OPTIONS found a menus file it could not read
    pub(super) game_menus_unread: bool,
    /// No game folder is known: HOME says where one is chosen
    no_game: bool,
    /// A line HOME keeps showing: a portable copy that cannot write its own folder
    warning: Option<String>,
    /// The game's lists being read again after a mod switch
    mods_job: Option<mpsc::Receiver<mods_group::Reread>>,
    styled: bool,
    /// The OPERATORS and GEAR screens (`ops_gear`), built when first opened
    /// The PLAYERS page's lobby (par+: splitscreen)
    players: players_page::State,
    /// The mission flow is set up for a split screen: its last page is PLAYERS, and PLAY starts there
    couch: bool,
    opsgear: Option<OpsGear>,
    /// The plans on offer for the picked mission (built when the pick or the difficulty changes), and the one chosen
    /// (0: the mission's own, which `rr` plays when none is given)
    plan_flow: PlanFlow,
    /// "Start from a plan?" on the way out of BRIEFING
    plan_ask: plan_ask::PlanAsk,
    plan_tab: plan_tab::PlanTab,
    plan_kept: plan_play::Kept,
    /// The words about skipped orders PLAY was just answered yes to: for the next start alone
    skip_ok: Option<String>,
    /// The mission list's row ids of the last frame, and whether Enter may start the game this frame
    list_ids: std::collections::HashSet<egui::Id>,
    /// The mission each row of the list drawn last holds, and the row the focus was on at the end of the last frame
    list_rows: HashMap<egui::Id, String>,
    list_focus_seen: Option<egui::Id>,
    /// The plan list being read (the folders are read off the window's thread): the key it is for
    plan_job: Option<(String, mpsc::Receiver<Vec<plan_pick::PlanEntry>>)>,
    /// The state of the plan folders (`PlanFlow::generation`) when the list being read was started: an answer read before
    /// the folders last changed is not taken
    plan_job_at: u64,
    /// A PLAY asked while the mission's plan list was still being read: started when its list comes, as it was asked
    queued_play: Option<Queued>,
    /// A plan row chosen once over a roster the player built, waiting to be chosen again
    plan_confirm: Option<Confirm>,
    /// The plan list whose thread died (not started again until the folders may have changed)
    plan_failed: Option<String>,
    /// A native control held the keyboard focus (or Tab was pressed) and the launcher has not acted since: Enter is not a PLAY
    native_taken: bool,
    /// Whether the mouse button came up on the last frame
    clicked_before: bool,
    enter_ok: bool,
    /// The row the ring moved to is scrolled into view on the next draw
    plan_scroll: bool,
    /// Whether the window had the focus on the last frame (the plan folders are read again when it comes back)
    had_focus: bool,
    /// The pad, read on every page while the window has the focus
    pad: PadReader,
    /// A test's pad: one frame of pad state, read through the pad's own mapping in place of the device
    scripted_state: Option<crate::pad::PadState>,
    /// The right stick's pointer: its setting, what it has done for the next frame's input, where it is, and whether
    /// this frame's clicks and wheel are its own
    pad_pointer: bool,
    pointer_queue: Vec<crate::pad::pointer::Ev>,
    pointer_pos: egui::Pos2,
    pointer_injected: bool,
    /// The headless picture shows the pointer
    pointer_proof: bool,
    /// A test's place for the pointer to start at
    #[cfg(test)]
    pointer_from: Option<egui::Pos2>,
    /// The device used last (the prompts show its keys) and the screen shown last frame
    device: Device,
    last_screen: Screen,
    /// What the pad did this frame, for the MISSION screen's keys
    pad_acts: Vec<super::focus::Action>,
    /// For the Steam Input notice: keys pressed for the screens, whether the pad ever spoke, whether Steam runs (asked at the first key)
    pad_seen: bool,
    steam: Option<bool>,
    pad_now: Vec<super::focus::Action>,
    /// For a headless picture: fill the roster with this many operatives at the start
    fill_roster: Option<usize>,
    /// For a headless picture: the game type the new men's kits come from, and the tile of the picker lit
    kit_type_proof: Option<String>,
    /// A headless picture of AUTO KIT's menu: GEAR shows AUTO KIT for the run, the saved option untouched
    auto_kit_proof: bool,
    /// The delete-a-plan question's ring is on YES
    ask_lit_yes: bool,
    /// LONE WOLF or TERRORIST HUNT entered from the campaign screen: its mission and the campaign mission's kits
    pub(super) hunt_kits: Option<HuntKits>,
    tile_proof: Option<usize>,
    state_proof: Option<String>,
    /// Headless proof: write the window to this PNG once it has drawn, then close
    screenshot: Option<PathBuf>,
    /// The frames drawn since the headless picture's page was ready (the game's tables read)
    shot_frames: u32,
    frames: u32,
    /// The plan row the ring was on at the end of the last frame (a move of the focus since is the keyboard's Tab)
    plan_focus_seen: Option<usize>,
    /// The id of that row (the list read again may no longer have it), and whether this frame moved the ring off a row
    /// whose file went (its confirm chooses nothing)
    plan_focus_id: Option<egui::Id>,
    plan_rehomed: bool,
    /// For tests: the launch thread waits for this before it writes the plan last played
    #[cfg(test)]
    publish_hold: Option<mpsc::Receiver<()>>,
    /// For tests: what each start asked rr for
    #[cfg(test)]
    specs: Vec<LaunchSpec>,
    /// Whether the line under the PLAY button is a problem (a failed start), which no notice covers
    last_alert: bool,
    /// Whether the Find box held the focus when the last frame ended (egui drops that focus on an Esc before the frame
    /// reads its keys, and that Esc is the box's)
    typed_before: bool,
    typed_at_end: bool,
    /// Which path (Enter or the pad's A) holds the press under way: one press seen on both is one press
    claim: ConfirmClaim,
    /// What had the pad's input at the end of the last frame: the page, the MISSION screen's own views, and which menu,
    /// dialog or pending swap was over it. A press of A or X under way when it changes is dropped
    owner_seen: (Screen, bool, Option<ops_gear::Owner>, Option<((super::multiplayer::Tab, Option<usize>), bool)>),
    /// For tests: keep the launcher's files (plans, recent list, options) under this folder, not the user's
    scratch: Option<PathBuf>,
    /// The user data folder the Kenney set is kept in (a test's own under `scratch`), and rr's settings file
    user: Option<PathBuf>,
    /// By later map, why it cannot be walked (none: it can), read once
    walk_refusals: HashMap<PathBuf, Option<String>>,
    /// Why each later map shown cannot be hunted on, none when it can
    hunt_refusals: HashMap<PathBuf, Option<String>>,
    /// Which of a later map's controls the pad or the keys are on; none, the mission list
    later_ring: Option<usize>,
    /// The mission `later_ring` was entered on: with another picked, the keys are the list's again
    later_ring_of: Option<String>,
    /// Whether `rr` would find no terrorist for a later map's hunt, looked up once
    no_hunt_roster: Option<bool>,
    /// The mission whose page the later maps' refusals were last worked out for
    refused_for: Option<String>,
    /// The later page's Terrorist Hunt button, as last drawn
    later_hunt_button: Option<egui::Id>,
    config: Result<PathBuf, String>,
}

/// What the launch thread says, one stream in the order it happened: the launch files could not be made (nothing started),
/// the game is running, then what went wrong keeping its plan as the plan last played (written after the game started, so
/// the window never waits for it), then how it ended
enum Launch {
    Refused(String),
    Started,
    Published(Option<String>),
    /// What the launcher's PLAN left, sent before `Ended`
    Planned(PlanReturn),
    Ended(Outcome),
}

/// What the game left of a plan handed to its planning
struct PlanReturn {
    /// The plan as planning left it; none when nothing changed
    left: Option<crate::plan::orders::PlanDoc>,
    /// What is said when what it left could not be read
    unread: Option<String>,
    squad_plan: Option<PathBuf>,
}

/// What is said when the plan the game's planning left could not be read; `kept` names its copy
fn unread_words(kept: Option<&str>) -> String {
    let kept = kept.map_or_else(|| "what came back could not be kept".to_string(), |name| format!("what came back is kept as {name} beside your draft"));
    format!("The plan from the game's planning could not be read, so yours is as it was; {kept}.")
}

/// A PLAY waiting for its mission's plan list, with the whole start it was asked for: started only while all of it still
/// holds
struct Queued {
    mission: String,
    /// Every option of the start (difficulty, watch, terrorists, fullscreen, return to the launcher)
    spec: LaunchSpec,
    /// The plan file chosen when PLAY was pressed (None: the list held then was not this mission's, nothing chosen yet)
    pick: Option<Option<PathBuf>>,
    /// The roster's revision (`OpsGear::revision`): any change of a man or his kit since drops the PLAY
    roster: u64,
    /// The screen PLAY was pressed on: another one drops it
    page: Screen,
    /// The words about skipped orders the player already said yes to for this start
    agreed: Option<String>,
}

/// A plan row chosen once over a roster the player built: the question asked, which holds only for the file it named in
/// the list it was asked of, while the choice is still the one it was asked over
struct Confirm {
    key: String,
    at: usize,
    path: Option<PathBuf>,
    generation: u64,
    pick: usize,
    /// The frame it was asked in: the answer is a press in a later one
    frame: u32,
    text: String,
}

/// What a start was, for the line said when the game ends
#[derive(Clone, Debug, PartialEq)]
pub(super) enum StartKind {
    Mission,
    Host,
    /// A split-screen hunt
    Couch,
    /// Joining the server at this address
    Join(String),
    Credits,
    /// rr's controls page, opened from OPTIONS
    Controls,
    /// The game's planning opened by PLAN and left with no mission played
    Planning,
}

impl StartKind {
    fn of(spec: &LaunchSpec) -> StartKind {
        if !spec.couch.is_empty() {
            return StartKind::Couch;
        }
        match (&spec.connect, spec.host, spec.shell_return.as_deref()) {
            (Some(address), _, _) => StartKind::Join(address.clone()),
            (None, true, _) => StartKind::Host,
            (None, false, Some("credits" | "credits:final")) => StartKind::Credits,
            (None, false, Some(options_page::GAME_CONTROLS)) => StartKind::Controls,
            _ => StartKind::Mission,
        }
    }
}

/// What the window says when the game of a start ended: worded by the kind of start. Joining, rr ends with code 2 when it
/// cannot find the server and 1 when the server does not answer or refuses the game, which no crash log tells
fn end_line(kind: &StartKind, outcome: &Outcome, why: Option<&str>) -> String {
    use crate::net::lan;
    let network = matches!(kind, StartKind::Host | StartKind::Join(_));
    match (kind, outcome) {
        (_, Outcome::Finished { code: lan::EXIT_NO_ANSWER }) if network => "No answer from the host. Check that its game is still running, that both machines are on the same network, and that the host's firewall lets the game through.".to_string(),
        (_, Outcome::Finished { code: lan::EXIT_OTHER_BUILD }) if network => "The host runs another version of the game: put the same one on both machines.".to_string(),
        (_, Outcome::Finished { code: lan::EXIT_REFUSED | lan::EXIT_OTHER_MODS }) if network => format!("Could not join: {}", why.unwrap_or("the host refused the game.")),
        (_, Outcome::Finished { code: lan::EXIT_NO_SERVER }) if network => "The game could not be hosted. Another game may already be hosted on this machine.".to_string(),
        (StartKind::Couch, Outcome::Finished { code: lan::EXIT_NO_SERVER }) => "The split-screen game could not start, or stopped with an error.".to_string(),
        (StartKind::Couch, Outcome::Finished { code: 0 }) => "The hunt ended.".to_string(),
        (_, Outcome::FailedToStart(why)) => format!("Not started: {why}"),
        (StartKind::Mission, Outcome::Finished { code: 0 }) => "The mission ended.".to_string(),
        (StartKind::Planning, Outcome::Finished { code: 0 }) => "Planning closed.".to_string(),
        (StartKind::Host | StartKind::Join(_), Outcome::Finished { code: 0 }) => "The network game ended.".to_string(),
        (StartKind::Credits, Outcome::Finished { code: 0 }) => "The credits ended.".to_string(),
        (StartKind::Controls, Outcome::Finished { code: 0 }) => "The game's controls were closed.".to_string(),
        (StartKind::Join(address), Outcome::Finished { code: 2 }) => format!("rr could not join the server {address}: its address was not found."),
        (StartKind::Join(address), Outcome::Finished { code: 1 }) => format!("rr could not join the server {address}: it did not answer, or refused the game."),
        (_, Outcome::Finished { code }) => format!("rr exited with code {code}; see crash.log in the data folder."),
    }
}

/// A new attempt's word: the launcher's process and a count of its starts, with the time
fn new_attempt() -> String {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let k = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("l{}-{k}-{nanos}", std::process::id())
}

/// A squad's plan, kept as the plan last played once the game it was made for is running
#[derive(Clone)]
struct Planned {
    plan: crate::plan::Plan,
    data: PathBuf,
    /// The PLAN tab's plan with its orders, when that is what starts
    doc: Option<crate::plan::orders::PlanDoc>,
    /// Handed to the game's planning (PLAN), at this difficulty: read back when the game ends
    edit: Option<Difficulty>,
}

/// HOME's pictures: the main menu's art and the logo's letters alone (None: the install has no such picture)
struct HomeArt {
    art: Option<egui::TextureHandle>,
    logo: Option<egui::TextureHandle>,
    /// The publishers' pictures the main menu places on its art (not blank), each with its place
    publishers: Vec<(egui::TextureHandle, [u32; 2])>,
}

impl HomeArt {
    /// The install's mm_bg00 and mm_logo; the logo keyed with the colour table's clear colour, then cut to the
    /// letters that differ from the art under it (no logo without the art)
    fn load(ctx: &egui::Context, dp: &DataPath, key: [u8; 3], root: &Path) -> HomeArt {
        let read = |name: &str| dp.find_in(&crate::shell::assets::BITMAP_DIRS, name, "rsb").and_then(|p| crate::rsb::read(&p).ok());
        let tex = |name: &str, w: u32, h: u32, px: &[u8]| ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], px), egui::TextureOptions::LINEAR);
        let bg = read("mm_bg00").map(|b| (b.width, b.height, b.to_rgba8_palette_solid())).filter(|(w, h, px)| px.len() == (*w * *h * 4) as usize);
        let art = bg.as_ref().map(|(w, h, px)| {
            let solid: Vec<u8> = px.chunks(4).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            tex("home:mm_bg00", *w, *h, &solid)
        });
        // The logo carries the art under it: with no art its letters cannot be told apart, and it is not drawn
        let logo = bg.as_ref().and_then(|(bw, _, px)| read("mm_logo").map(|l| {
            let keyed = l.to_rgba8_keyed_solid(key);
            let letters = super::home::logo_letters(&keyed, px, *bw, super::home::LOGO_AT, [l.width, l.height]);
            tex("home:mm_logo", l.width, l.height, &letters)
        }));
        // The main menu's other pictures (the publishers' mm_rse and mm_ubi) at the places its menu data gives, keyed; a
        // blank one is not drawn
        let menus = crate::shell::layout::Menus::read(&crate::shell::layout::Menus::file_for(root)).ok();
        let placed: Vec<(String, [u32; 2])> = menus.as_ref().and_then(|m| m.screen("main_menu")).map(|s| s.widgets.iter().filter_map(|w| {
            let name = w.bitmap.clone().filter(|b| b != "mm_bg00" && b != "mm_logo")?;
            Some((name, [u32::try_from(w.x).ok()?, u32::try_from(w.y).ok()?]))
        }).collect()).unwrap_or_default();
        let publishers = placed.into_iter().filter(|_| art.is_some()).filter_map(|(name, at)| {
            let b = read(&name)?;
            let px = b.to_rgba8_keyed_solid(key);
            (px.len() == (b.width * b.height * 4) as usize && !super::home::blank(&px)).then(|| (tex(&format!("home:{name}"), b.width, b.height, &px), at))
        }).collect();
        HomeArt { art, logo, publishers }
    }
}

/// What the launcher says while, and after, it makes the game's menus
const MAKING_MENUS: &str = "Making the game's menus from its program file...";
/// The line while PLAY waits for the menus
const WAITING_FOR_MENUS: &str = "Starting when the game's menus are ready...";
const WAITING_FOR_TABLES: &str = "The game starts when its tables are read.";
/// What is said when the thread making them ended with no answer
const MENUS_STOPPED: &str = "The game's menus could not be made: the work on them stopped without saying why.";
const MENUS_MADE: &str = "The game's menus were made from its program file.";
/// HOME's line when the launcher has no game
const NO_GAME: &str = "No game found: choose your game's folder in OPTIONS, LIBRARY.";

/// The main menu's choose sound
const HOME_SOUND: &str = "I_Mode.wav";

struct PlanInputs {
    mission: String,
    difficulty: Difficulty,
    root: PathBuf,
    install_view: bool,
    data: Option<PathBuf>,
    ops: Vec<crate::shell::roster_page::Operative>,
    dp: DataPath,
    /// The mission file, when it is not the one the data view names (a campaign pack's)
    file: Option<PathBuf>,
    /// The launcher_free_start option
    free_start: bool,
    /// The settings file, read for `map_plans`, and what each kind of mission's row is called
    config: Result<PathBuf, String>,
    map_names: Vec<(String, String)>,
}

impl PlanInputs {
    fn build(self) -> Vec<plan_pick::PlanEntry> {
        if self.install_view {
            crate::gamedata::set_root(self.root.clone(), crate::gamedata::Play::Menus);
        }
        let named = self.file.clone().or_else(|| crate::mission::named(&self.mission, self.difficulty));
        let default = named.as_deref().and_then(crate::mission::default_plan);
        // The level the mission is played on: its map's name and folder
        let level = named.as_deref().and_then(crate::mission::map_of).and_then(|m| {
            let name = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().to_string());
            Some(Level { map: name(&m)?, dir: m.parent()?.file_name()?.to_string_lossy().to_string() })
        });
        let data = self.data.clone();
        let mut dirs: Vec<PathBuf> = self.data.map(|d| d.join("plan")).into_iter().collect();
        dirs.extend(self.dp.roots.iter().filter_map(|r| crate::util::find_path(r, "plan")).filter(|d| d.is_dir()));
        // A campaign mission's plan naming a man who cannot go stays usable: he is left off when it is chosen
        let ops = if self.file.is_some() { Vec::new() } else if self.ops.is_empty() { crate::shell::roster_page::load(&self.dp) } else { self.ops };
        let zones = if self.free_start { named.as_deref().map(|f| crate::mission::layout(f).insertions) } else { None };
        // `map_plans` is on unless the settings say not
        let on = crate::config::saved_value(&self.config, "map_plans").as_deref() != Some("0");
        let maps = on.then(|| plan_pick::MapPlans {
            names: self.map_names,
            line: named.as_deref().and_then(Path::file_name).map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
            zones: named.as_deref().map(|f| crate::mission::layout(f).insertions).unwrap_or_default(),
            relocate: self.free_start,
            alone: named.as_deref().is_some_and(|f| crate::mission::kind_of(f).alone()),
        });
        let mut list = plan_pick::list_maps(&self.mission, default.as_deref(), level.as_ref(), &dirs, &ops, zones.as_deref(), maps.as_ref());
        if let Some(draft) = data.and_then(|d| plan_play::draft_row(&d, &self.mission, self.difficulty)) {
            plan_flow::put_draft(&mut list, draft);
        }
        list
    }
}

/// What a row of another kind of mission's plan is called: the game's name for the kind of mission ("Hostage rescue
/// plan"), and for a campaign mission's plan its word for the campaign
fn map_names(exe: &crate::exe_tables::ExeTables, strings: &HashMap<String, String>) -> Vec<(String, String)> {
    let kinds = exe.mission_types().iter().map(|t| (t.ext.as_str(), t.key.as_str()));
    kinds.chain([("mis", "SPM_CAMPAIGN")]).filter_map(|(ext, key)| {
        let mut letters = strings.get(key)?.chars();
        let first = letters.next()?;
        let name: String = first.to_uppercase().chain(letters.flat_map(char::to_lowercase)).collect();
        Some((ext.to_ascii_lowercase(), format!("{name} plan")))
    }).collect()
}

/// The custom mission kinds the program lists, then training, with their names
fn modes_of(exe: &crate::exe_tables::ExeTables, strings: &HashMap<String, String>) -> Vec<(Mode, String)> {
    let name = |key: &str| strings.get(key).cloned().unwrap_or_else(|| key.to_string());
    let mut modes: Vec<(Mode, String)> = Mode::CUSTOM.iter().zip(exe.mission_types().iter()).map(|(m, t)| (*m, super::names::title_case(&name(&t.key)))).collect();
    modes.push((Mode::Training, "Training".to_string()));
    modes
}

impl Launcher {
    /// The string table the launcher reads its words from (every active layer's)
    pub fn strings(&self) -> &HashMap<String, String> {
        &self.strings
    }

    /// The launcher for the game in `game_dir` (None: the install `rr` itself would find), starting
    /// the `rr` at `rr`
    pub fn new(rr: PathBuf, game_dir: Option<PathBuf>, root: &Path) -> Launcher {
        Self::new_in(rr, game_dir, root, None)
    }

    /// `new`, with the launcher's own files (its user data folder with the crosshair set, settings, recent list, options,
    /// plans) under `scratch` instead of the user's, from the first thing it does (a test's own folder)
    fn new_in(rr: PathBuf, game_dir: Option<PathBuf>, root: &Path, scratch: Option<PathBuf>) -> Launcher {
        let user = match &scratch {
            Some(s) => Some(s.join("user")),
            None => crate::gamedata::our_sets_root(),
        };
        let config = match &scratch {
            Some(s) => Ok(s.join("rr.cfg")),
            None => crate::config::default_path(),
        };
        let later = crate::gamespec::detect(root)
            .filter(|game| game.family == crate::gamespec::EngineFamily::Later)
            .and_then(|_| super::library::scan(root).into_iter().next());
        let mut dp = if later.is_some() { DataPath::plain(root) } else { DataPath::open(root) };
        dp.disable_default = mods_group::saved_boxes(&config);
        let tables = if later.is_some() { crate::shell::tables::Tables::default() }
            else { crate::shell::tables::Tables::load_filled(&dp) };
        // A crosshair change the last run did not finish is put right before the set is read
        let recovered = user.as_deref().and_then(crosshair::recover_set);
        let ours = user.as_deref().map(|u| crate::gamedata::our_sets_for(u, root));
        let recovered = ours.as_deref().and_then(crosshair::recover_set).or(recovered);
        let saved_set = crate::config::saved_value(&config, "reticle_set").unwrap_or_else(|| "default".to_string());
        // An older launcher's own set, by its old name
        let saved_set = user.as_deref().zip(ours.as_deref()).and_then(|(u, o)| crosshair::adopt_old(u, root, o, &saved_set)).unwrap_or(saved_set);
        let kept_look = ours.as_deref().and_then(crosshair::kept_look);
        let name = |key: &str| table_word(&tables.strings, key);
        let exe = crate::exe_tables::for_root(root);
        let mut modes = modes_of(&exe, &tables.strings);
        if later.is_some() {
            modes = vec![(Mode::Later, "Missions".to_string())];
        }
        let difficulties = crate::shell::content::DIFFICULTIES.iter().filter_map(|(key, word)| Some((Difficulty::parse(word)?, super::names::title_case(&name(key))))).collect();
        let recent_path = match &scratch {
            Some(s) => Some(s.join("recent.txt")),
            None => recent::path(),
        };
        let recent = if later.is_some() { Vec::new() }
            else { recent_path.map(|p| recent::load(&p)).unwrap_or_default() };
        // The count the player last set, whether or not a game was started with it, else the count last played
        let counts_path = match &scratch {
            Some(s) => Some(s.join("counts.txt")),
            None => super::kept_count::path(),
        };
        let kept = if later.is_some() { None } else { counts_path.and_then(|p| super::kept_count::load(&p)) };
        let start = kept.or_else(|| recent.iter().find_map(|r| r.terrorists)).unwrap_or(crate::shell::TERRORISTS.2);
        let options_path = match &scratch {
            Some(s) => Some(s.join("options.txt")),
            None => options::path(),
        };
        let picked = recent.first().map(|r| r.mission.clone());
        let options = options_path.map(|p| options::load(&p)).unwrap_or_default();
        let sorts_path = match &scratch {
            Some(s) => Some(s.join("sorts.txt")),
            None => super::sorts::path(),
        };
        let sorts = sorts_path.filter(|_| options.keep_sort).map(|p| super::sorts::load(&p)).unwrap_or_default();
        let difficulty = recent.first().map(|r| r.difficulty).unwrap_or_default();
        let mut catalog = later.as_ref().map_or_else(|| Catalog::load_with(&dp, &tables.strings, &exe), Catalog::load_later);
        catalog.set_extra_hunts(options.hunt_extra_maps);
        let default_mode = if later.is_some() { Mode::Later } else { Mode::Assault };
        let mode = picked.as_deref().and_then(|p| mode_of(&catalog, p)).unwrap_or(default_mode);
        let set = picked.as_deref().and_then(|p| catalog.set_of(p)).unwrap_or(0);
        let dp_for_caps = dp.clone();
        Launcher {
            rr,
            game_dir,
            strings: tables.strings.clone(),
            dp,
            root: root.to_path_buf(),
            // HOME first; a later game's install has only its mission list
            screen: if later.is_some() { Screen::Flow(Page::Mission) } else { Screen::Home },
            origin: Origin::Home,
            couch: false,
            prompt: None,
            options_from: None,
            flow_mark: None,
            plan_choices: 0,
            asked_this_frame: false,
            closing: false,
            fallback: None,
            prompt_at: 0,
            quit: false,
            opage: options_page::State::default(),
            hudg: Default::default(),
            modsg: mods_group::ModsState::default(),
            game_menus: None,
            game_menus_tried: false,
            cvar_table: None,
            cvar_tried: false,
            cvar_job: None,
            cvar_error: None,
            cvar_timeout: std::time::Duration::from_secs(5),
            libg: mods_group::LibraryState::default(),
            xpage: crosshair_page::State::default(),
            xwindow: (0.0, 0.0),
            xwindow_known: false,
            pick_seen: picked.clone(),
            home_menu: Default::default(),
            mp: None,
            mp_job: None, mp_search: None,
            start_kind: StartKind::Mission,
            home_art: None,
            home_lines: None,
            home_version: String::new(),
            colours: tables.colours.clone(),
            transparent: tables.transparent(),
            audio: None,
            music: None,
            music_tried: false,
            #[cfg(test)]
            sounds: Vec::new(),
            #[cfg(test)]
            sidebar_rects: (egui::Rect::NOTHING, egui::Rect::NOTHING),
            face: None,
            glyphs: None,
            campaign: campaign_page::State::default(),
            campaign_packs: Vec::new(),
            campaign_session: None,
            campaign_base: None,
            campaign_ask: Default::default(),
            custom_gear: None,
            custom_plans: None,
            focus_set: None,
            reticle_set: saved_set,
            men: crate::plan::size_of_setting(&crate::config::saved_value(&config, "team_size").unwrap_or_default()),
            shape_size: kept_look.and_then(|k| crosshair::SIZES.iter().position(|s| s.1 == k.size)).unwrap_or(1),
            shape_colour: kept_look.map(|k| k.colour),
            xframes: None,
            shape_markers: ours.as_deref().and_then(crosshair::markers_now).unwrap_or(true),
            shape_outline: kept_look.is_none_or(|k| k.outline),
            shape_own: kept_look.is_none_or(|k| k.own_size),
            crosshair_note: recovered,
            catalog,
            exe,
            modes,
            difficulties,
            mode,
            set,
            before_training: None,
            filter: String::new(),
            picked,
            auto_picked: None,
            briefing: None,
            bpage: briefing_page::State { voice: super::voice_player::for_launcher(config.clone()), ..Default::default() },
            textures: HashMap::new(),
            renderer: None,
            difficulty,
            terrorists: start,
            kept_count: start,
            // Watch mode as OPTIONS starts it
            observe: options.watch_default,
            // The level list opens on the level chosen
            mpage: mission_page::State { follow: true, sort: sorts.missions, ..Default::default() },
            sorts,
            ratings: ratings_page::State::default(),
            replays: replays_page::State::default(),
            results: results_page::State::default(),
            launched_at: std::time::SystemTime::now(),
            last_launch: None,
            last_planned: None,
            attempt: String::new(),
            training: training_page::Page::default(),
            caps: if later.is_some() { Default::default() } else { crate::custom_levels::Caps::load(&dp_for_caps) },
            hunt_uncapped: hunt_uncapped(&config),
            menu_music: menu_music_level(&config),
            terror_global: if scratch.is_some() { mission_page::GLOBAL_TERRORISTS } else { mission_page::global_terrorists(root) },
            save_dirs: crate::custom_levels::save_dirs(root, &user.clone().unwrap_or_default()),
            foot_tip: None,
            rewards_file: match &scratch {
                Some(s) => Some(s.join(crate::shell::rewards::FILE)),
                None => crate::shell::rewards::path(),
            },
            options,
            recent,
            running: None,
            pending_recent: None,
            publish_note: None,
            before_plan: None,
            last: None,
            tables_job: None,
            menus_job: None,
            menus_missing: None,
            waiting_launch: None,
            game_menus_unread: false,
            no_game: false,
            warning: None,
            mods_job: None,
            styled: false,
            opsgear: None,
            plan_flow: PlanFlow::default(),
            plan_ask: Default::default(),
            plan_tab: Default::default(),
            plan_kept: Default::default(),
            skip_ok: None,
            list_ids: Default::default(),
            list_rows: HashMap::new(),
            list_focus_seen: None,
            plan_job: None,
            plan_job_at: 0,
            queued_play: None,
            plan_confirm: None,
            plan_failed: None,
            native_taken: false,
            clicked_before: false,
            enter_ok: true,
            plan_scroll: false,
            had_focus: true,
            pad: PadReader::default(),
            scripted_state: None,
            pad_pointer: mouse::saved_on(&config),
            pointer_queue: Vec::new(),
            pointer_pos: egui::Pos2::ZERO,
            pointer_injected: false,
            pointer_proof: false,
            players: Default::default(),
            #[cfg(test)]
            pointer_from: None,
            device: Device::default(),
            last_screen: if later.is_some() { Screen::Flow(Page::Mission) } else { Screen::Home },
            pad_acts: Vec::new(),
            pad_seen: false,
            steam: None,
            pad_now: Vec::new(),
            fill_roster: None,
            kit_type_proof: None,
            auto_kit_proof: false,
            ask_lit_yes: false,
            hunt_kits: None,
            tile_proof: None,
            state_proof: None,
            screenshot: None,
            shot_frames: 0,
            frames: 0,
            plan_focus_seen: None,
            plan_focus_id: None,
            plan_rehomed: false,
            #[cfg(test)]
            publish_hold: None,
            #[cfg(test)]
            specs: Vec::new(),
            last_alert: false,
            typed_before: false,
            typed_at_end: false,
            claim: ConfirmClaim::default(),
            owner_seen: (if later.is_some() { Screen::Flow(Page::Mission) } else { Screen::Home }, false, None, None),
            scratch,
            user,
            config,
            walk_refusals: HashMap::new(),
            hunt_refusals: HashMap::new(),
            later_ring_of: None,
            no_hunt_roster: None,
            refused_for: None,
            later_ring: None,
            later_hunt_button: None,
        }
    }

    /// The roster and gear screens' state, made on first use with its kits kept beside the launcher's plans (a test
    /// launcher's in its own folder)
    fn gear(&mut self) -> &mut OpsGear {
        if self.opsgear.is_none() {
            self.opsgear = Some(self.gear_for(self.dp.clone()));
        }
        self.opsgear.as_mut().expect("made above")
    }

    /// The roster and gear screens' state on the files `dp` finds
    fn gear_for(&self, dp: DataPath) -> OpsGear {
        let mut og = OpsGear::new(dp);
        og.set_team_size(self.men);
        og.kit_dir = self.data_dir();
        // The player's favourites, beside the launcher's options (a test's in its own folder)
        og.set_favourites_file(match &self.scratch {
            Some(s) => Some(s.join("launcher-favourites.txt")),
            None => super::favourites::path(),
        });
        // The orders its lists were last sorted by
        if self.options.keep_sort {
            (og.sort, og.gsort, og.uni_sort) = (self.sorts.operators, self.sorts.weapons, self.sorts.uniforms);
        }
        // The header's medal: the difficulty list's own strip and icon count, as the game's menus declare them
        og.set_medal_strip(crate::shell::layout::Menus::read(&crate::shell::layout::Menus::file_for(&self.root)).ok().and_then(|m| m.difficulty_medals()));
        og
    }

    /// The roster and gear screens made anew on a campaign pack's own set `dp` (its actors and kits)
    fn campaign_gear(&mut self, dp: DataPath) {
        let og = self.gear_for(dp);
        self.lend_gear(og);
    }

    /// Puts `og` on the roster and kit pages, the custom missions' own set aside until `custom_gear_back`
    fn lend_gear(&mut self, og: OpsGear) {
        let own = self.opsgear.replace(og);
        self.custom_gear.get_or_insert(own);
    }

    /// The custom missions' roster and kits on the pages again, as they were left, at MEN PER TEAM as it is now
    fn custom_gear_back(&mut self) {
        let Some(own) = self.custom_gear.take() else { return };
        self.opsgear = own;
        let men = self.men;
        if let Some(og) = self.opsgear.as_mut().filter(|og| og.team_size != men) {
            og.set_team_size(men);
        }
    }

    /// A training course's roster is its own (four places a team, whatever MEN PER TEAM says), the custom missions' stays
    /// as it was built: whichever the mission type shown takes is put on the pages
    fn roster_for_mode(&mut self) {
        if self.campaign_session.is_none() && self.mode != Mode::Training {
            if let Some(plans) = self.custom_plans.take() {
                self.plan_flow = plans;
                // The folders may have changed since: read again, the choice kept
                self.plan_flow.mark_stale();
            }
        }
        if self.campaign_session.is_some() || (self.mode == Mode::Training) == self.custom_gear.is_some() {
            return;
        }
        if self.mode == Mode::Training {
            let mut og = self.gear_for(self.dp.clone());
            og.set_team_size(crate::plan::TEAM_SIZE);
            self.lend_gear(og);
            if self.custom_plans.is_none() {
                self.custom_plans = Some(std::mem::take(&mut self.plan_flow));
            }
        } else {
            self.custom_gear_back();
        }
        // Another roster on the pages is no change the player made
        let revision = self.roster_revision();
        if let Some(mark) = &mut self.flow_mark {
            mark.0 = revision;
        }
    }

    /// The folder the launcher keeps its plans in
    fn data_dir(&self) -> Option<PathBuf> {
        match &self.scratch {
            Some(s) => Some(s.join("data")),
            None => crate::testrun::data_dir(),
        }
    }

    fn recent_file(&self) -> Option<PathBuf> {
        match &self.scratch {
            Some(s) => Some(s.join("recent.txt")),
            None => recent::path(),
        }
    }

    /// Writes the lists' orders to their file when the player has picked another one (the option `keep_sort`)
    fn keep_sorts(&mut self) {
        if !self.options.keep_sort {
            return;
        }
        let mut now = super::sorts::Sorts { missions: self.mpage.sort, ..self.sorts };
        if let Some(og) = &self.opsgear {
            (now.operators, now.weapons, now.uniforms) = (og.sort, og.gsort, og.uni_sort);
        }
        if now == self.sorts {
            return;
        }
        self.sorts = now;
        let file = match &self.scratch {
            Some(s) => Some(s.join("sorts.txt")),
            None => super::sorts::path(),
        };
        if let Some(p) = file {
            if let Err(e) = super::sorts::save(&p, &now) {
                self.last = Some(format!("The lists' orders were not saved: {e}"));
                self.last_alert = true;
            }
        }
    }

    /// Writes the number of terrorists to its file when the player has set another one, once a drag along its slider ends
    fn keep_count(&mut self, ctx: &egui::Context) {
        if self.terrorists == self.kept_count || self.later() || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        self.kept_count = self.terrorists;
        let file = match &self.scratch {
            Some(s) => Some(s.join("counts.txt")),
            None => super::kept_count::path(),
        };
        if let Some(Err(e)) = file.map(|p| super::kept_count::save(&p, self.terrorists)) {
            self.last = Some(format!("The number of terrorists was not saved: {e}"));
            self.last_alert = true;
        }
    }

    fn options_file(&self) -> Option<PathBuf> {
        match &self.scratch {
            Some(s) => Some(s.join("options.txt")),
            None => options::path(),
        }
    }

    /// Write the window to `path` once it has drawn, then close (for headless checks)
    pub fn with_screenshot(mut self, path: Option<PathBuf>) -> Launcher {
        self.screenshot = path;
        self
    }

    /// Whether the headless picture is taken this frame: once, a few frames after the page is ready (the game's
    /// tables read, the fonts, the lists and the pictures laid out)
    fn shot_due(&mut self) -> bool {
        if self.tables_job.is_some() || self.menus_job.is_some() {
            self.shot_frames = 0;
            return false;
        }
        // The PLAN tab's picture waits for its level and ways
        if self.screen == Screen::Flow(Page::Plan) && !self.plan_tab.ready() {
            self.shot_frames = 0;
            return false;
        }
        // The question's picture waits for the plan list
        if self.screen == Screen::Flow(Page::Briefing) && self.state_proof.as_deref() == Some("plan-ask") {
            self.shot_frames = 0;
            return false;
        }
        self.shot_frames += 1;
        self.shot_frames == SHOT_AFTER
    }

    /// Put the focus on this set's card (for the headless picture)
    pub fn with_focus_set(mut self, set: Option<String>) -> Launcher {
        self.focus_set = set;
        self
    }

    /// Start on `page` (any screen of the site map, as `--page` names it), with `roster` operatives already on the roster;
    /// a page not built yet opens the screen that stands in for it (`stand_in`)
    pub fn with_page(mut self, page: Option<Screen>, roster: Option<usize>, kit_type: Option<String>, tile: Option<usize>, state: Option<String>) -> Launcher {
        self.pointer_proof = state.as_deref() == Some("pointer");
        self.state_proof = state.filter(|s| s != "pointer");
        self.kit_type_proof = kit_type;
        self.tile_proof = tile;
        // No page asked: the screen the window opens on (HOME, or the one another option asked for)
        // A later game's install has its list alone: it opens no other screen, as HOME's entries open none on it
        if let Some(page) = page.filter(|_| !self.later()) {
            // RESULTS shows the last results file rr wrote, whenever it was written (a picture of the page)
            if page == Screen::Results {
                if let Some(r) = self.data_dir().and_then(|d| crate::results_file::read_last(&d, std::time::UNIX_EPOCH)) {
                    self.results = results_page::State::load(r, Screen::Home);
                    // A picture of the RETRY or the SELECT window open over the page
                    self.results.window = match self.state_proof.as_deref() {
                        Some("retry") => Some(results_page::Window::Retry),
                        Some("select") => Some(results_page::Window::Selection),
                        _ => None,
                    };
                }
            }
            let shown = self.stand_in(page);
            self.open_screen(shown);
        }
        self.fill_roster = roster;
        self
    }

    /// The OPERATORS or GEAR screen in place of the missions: what it asks for is done here
    fn tabs_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context) {
        let pad = std::mem::take(&mut self.pad_now);
        let page = match self.screen {
            Screen::Flow(p) => p,
            _ => Page::Operators,
        };
        let header = self.flow_prep();
        let og = self.opsgear.as_mut().expect("made by flow_prep");
        og.set_pad(pad);
        let out = og.show(root, header, page);
        self.header_out(ctx, out);
    }

    /// Does what a flow page's header or page asked
    fn header_out(&mut self, ctx: &egui::Context, out: ops_gear::Out) {
        match out {
            ops_gear::Out::Stay => {}
            // The MISSION tab of a campaign mission's flow is the CAMPAIGN page, left as Back leaves the flow
            ops_gear::Out::Tab(Page::Mission) if self.campaign_session.is_some() => {
                let b = flow::leave(self.screen, Screen::Campaign, self.dirty());
                self.apply(b);
            }
            // A shoulder or key steps to PLAN only where its tab stands
            ops_gear::Out::Tab(Page::Plan) if !self.plannable() => {}
            ops_gear::Out::Tab(p) => self.go(Screen::Flow(p)),
            ops_gear::Out::Play => self.play_squad(ctx),
            ops_gear::Out::Home => self.leave_for(Screen::Home),
            ops_gear::Out::Back => self.go_back(),
            ops_gear::Out::Options => self.open_options(flow::FIRST_GROUP),
            ops_gear::Out::Watch => self.observe = !self.observe,
        }
    }

    /// What every flow page's header and roster strip need, set on the roster screens' state: the header's words (the
    /// picked or campaign mission, its type and difficulty), the teams the plan can start, a headless picture's roster,
    /// the device and the prompts. The header made
    fn flow_prep(&mut self) -> ops_gear::Header {
        self.auto_on_pick();
        // The mission, its type and so its kit files are one thing: the type is the picked mission's own
        let picked = self.picked.as_deref().and_then(|p| self.mission(p)).cloned();
        let mode = picked.as_ref().map_or(self.mode, |m| m.mode);
        let header = ops_gear::Header {
            plan_tab: self.plannable(),
            players_tab: self.couch,
            // The map's name without its code (owner 2026-12-18), as MISSION's header names it
            mission: picked.as_ref().map(|m| super::names::level_name(&m.id, &m.title, &self.strings, None).map).unwrap_or_default(),
            mode: self.mode_word(mode),
            difficulty: self.difficulty_name(self.difficulty),
            medal_row: Some(crate::shell::rewards::difficulty_row(match self.difficulty {
                Difficulty::Easy => 0,
                Difficulty::Medium => 1,
                Difficulty::Hard => 2,
            })),
            play_primary: false,
            play_ready: None,
            watch: self.observe,
            last: bar_line(self.steam_notice(), self.last.clone(), self.last_alert),
            // Lone Wolf and Terrorist Hunt take Assault's kits
            kit_type: self.kit_type_proof.clone().or_else(|| Mode::CUSTOM.iter().position(|m| *m == mode).and_then(|i| self.exe.mission_types().get(i)).and_then(|t| crate::shell::roster_page::custom_kit_type(&t.ext)).map(str::to_ascii_lowercase)),
            campaign_kits: hunt_kits_for(self.hunt_kits.as_ref(), self.picked.as_deref(), mode),
        };
        // A campaign mission's flow names its mission, campaign and difficulty
        let header = self.campaign_header(header);
        // The teams the plan PLAY will use can start (none known while the picked mission's list is not held): the list is
        // asked for here too, for a flow entered on this page. A campaign mission's flow starts from the campaign's plan
        // and has no list
        let campaign = self.campaign_session.is_some();
        if let Some(m) = self.picked.clone().filter(|_| !campaign) {
            self.ensure_plans(&m);
        }
        self.ensure_campaign_plans();
        let held = self.picked.as_deref().is_some_and(|m| self.plan_flow.holds(&self.plan_key(m)));
        let free = self.picked.as_deref().and_then(|m| self.free_zones(m));
        let mut starts = if held { self.plan_flow.starts_free(free.as_deref()) } else { None };
        if let Some(s) = &self.campaign_session {
            let free = self.options.free_start.then(|| super::launch_plan::zones_for(&s.stem(), s.level()));
            starts = self.campaign_plan_now().map(|b| super::launch_plan::starts_free(b, free.as_deref()));
        }
        // A roster asked for before the list is read: the mission's own plan, as PLAY would read it
        if !held && !campaign && self.fill_roster.is_some() {
            let difficulty = self.difficulty;
            starts = self.picked.as_deref().and_then(|m| super::launch_plan::base_for(m, difficulty)).map(|b| super::launch_plan::starts_free(&b, free.as_deref()));
        }
        self.gear().set_starts(starts);
        self.feed_auto();
        // The roster a headless picture asked for is the flow as entered
        if let Some(n) = self.fill_roster.take() {
            // The new men's kits are the ones of this header, which no page has drawn yet
            let og = self.gear();
            (og.header.kit_type, og.header.campaign_kits) = (header.kit_type.clone(), header.campaign_kits.clone());
            self.gear().fill_roster(n);
            self.flow_mark = Some((self.roster_revision(), self.plan_choices));
        }
        let addons = crate::portable::addons_of(&self.rr);
        let set = self.prompt_set();
        let modern = self.modern_handling_saved();
        self.gear();
        let og = self.opsgear.as_mut().expect("made above");
        og.set_header(header.clone());
        if let Some(n) = self.tile_proof.take() {
            og.proof_tile(n);
        }
        // The UNIFORM showcase's turnaround shots: rrlab beside rr, kept in the user's cache
        let cache = crate::sim::tactical::cache::dir().and_then(|d| d.parent().and_then(|p| p.parent()).map(Path::to_path_buf));
        og.set_shot_tool(&self.rr.with_file_name(super::uniform::exe_name("rrlab")), &self.root, cache.as_deref());
        // GEAR shows AUTO KIT when its option is on (a headless picture of its menu turns it on for that run)
        og.auto_kit = self.options.auto_kit || self.auto_kit_proof;
        og.keep_ammo = self.options.keep_ammo;
        og.modern_handling = modern;
        // (`plan-ask` is BRIEFING's own: it waits for the plan list)
        if let Some(s) = self.state_proof.take_if(|s| s.as_str() != "plan-ask") {
            self.auto_kit_proof |= s == "auto-kit";
            og.auto_kit |= self.auto_kit_proof;
            og.proof_state(&s);
        }
        og.set_device(self.device);
        og.set_prompts(&addons, set);
        header
    }

    /// What AUTO builds from: the chosen plan's men, the level's most men (LONE WOLF one), the mission and difficulty. In a
    /// campaign mission's flow the campaign's own plan and mission, which no custom level's count limits
    pub(super) fn feed_auto(&mut self) {
        if let Some(mission) = self.campaign_session.as_ref().map(|s| (s.stem(), s.level())) {
            let men = self.campaign_plan_now().map(|p| p.members.clone()).unwrap_or_default();
            return self.gear().set_auto_source(men, None, Some(mission));
        }
        let difficulty = self.difficulty;
        let men = self.plan_flow.chosen_men();
        let picked = self.picked.clone();
        let mode = picked.as_deref().and_then(|p| self.mission(p)).map_or(self.mode, |m| m.mode);
        // LONE WOLF is one man at any size; a level MaxOperatives lists, its count
        let cap = picked.as_deref().and_then(|id| if mode == Mode::LoneWolf { Some(1) } else { self.op_cap(id) });
        self.gear().set_auto_source(men, cap, picked.map(|p| (p, difficulty)));
    }

    /// AUTO squad on a new pick (an option): when the picked level changed and the bar is empty, AUTO runs, kept
    pub(super) fn auto_on_pick(&mut self) {
        // A campaign mission's flow plays no pick: one changed before it is seen when the custom missions are back
        if self.campaign_session.is_some() {
            return;
        }
        // The pick the launcher opened on is not a choice: it is only noted
        let seen = self.auto_picked.replace(self.picked.clone());
        if seen.is_none_or(|s| s == self.picked) {
            return;
        }
        if !self.options.auto_squad_on_pick || self.picked.is_none() || self.gear().members() > 0 {
            return;
        }
        // The pick's own teams, as PLAY would start them
        if let Some(m) = self.picked.clone() {
            self.ensure_plans(&m);
            let held = self.plan_flow.holds(&self.plan_key(&m));
            let free = self.free_zones(&m);
            let starts = if held { self.plan_flow.starts_free(free.as_deref()) } else { None };
            self.gear().set_starts(starts);
        }
        self.feed_auto();
        self.by_the_launcher(|l| l.gear().run_auto(None, true));
    }

    /// PLAY on the OPERATORS or GEAR screen: the same start as the mission's own PLAY
    fn play_squad(&mut self, ctx: &egui::Context) {
        // A campaign mission's flow plays its mission on rr's campaign path
        if self.campaign_session.is_some() {
            return self.play_campaign(ctx);
        }
        if let Some(mission) = self.picked.clone() {
            self.play(ctx, &mission);
        }
    }

    /// The plan file PLAY starts the mission from, the same on every screen: the plan picked in the launcher and the
    /// roster built on OPERATORS and GEAR, together (see `launch_plan::squad_for`); None starts the mission as `rr` would
    /// The squad's plan and the folder it is kept in; the launch thread writes it (`play_plan`), never the window's
    fn squad_plan(&mut self, mission: &str) -> Result<Option<Planned>, String> {
        // PLAY waits for the list (`play`): one not read is never read here, on the window's thread
        if !self.plan_flow.current(&self.plan_key(mission)) {
            return Err("The plan list is still being read".to_string());
        }
        let difficulty = self.difficulty;
        let free = self.free_zones(mission);
        self.plan_flush();
        if let Some(doc) = self.chosen_doc(mission)? {
            let squad = self.plan_flow.squad_doc(&doc, self.opsgear.as_ref(), free.as_deref())?;
            let data = self.data_dir().ok_or_else(|| "No folder to keep the squad's plan in".to_string())?;
            return Ok(Some(Planned { plan: squad.plain_plan(), data, doc: Some(squad), edit: None }));
        }
        let Some(plan) = self.plan_flow.squad_free(self.opsgear.as_ref(), || super::launch_plan::base_for(mission, difficulty), free.as_deref())? else { return Ok(None) };
        let dir = self.data_dir().ok_or_else(|| "No folder to keep the squad's plan in".to_string())?;
        Ok(Some(Planned { plan, data: dir, doc: None, edit: None }))
    }

    /// The mission's insertion zones when a team with men and no start is given one (the launcher_free_start option)
    fn free_zones(&self, mission: &str) -> Option<Vec<crate::mission::Zone>> {
        self.options.free_start.then(|| super::launch_plan::zones_for(mission, self.difficulty))
    }

    fn plan_key(&self, mission: &str) -> String {
        plan_play::plan_key(mission, self.difficulty)
    }

    /// What reading the plan list of `mission` needs: names and numbers only, the folders are asked on the thread that reads
    fn plan_inputs(&mut self, mission: &str) -> PlanInputs {
        PlanInputs {
            mission: mission.to_string(),
            difficulty: self.difficulty,
            root: self.root.clone(),
            // (a test's launcher keeps to its own folder and leaves the process's data view alone)
            install_view: self.scratch.is_none(),
            data: self.data_dir(),
            ops: self.opsgear.as_ref().map(|og| og.ops.clone()).unwrap_or_default(),
            dp: self.dp.clone(),
            file: None,
            free_start: self.options.free_start,
            config: self.config.clone(),
            map_names: map_names(&self.exe, &self.strings),
        }
    }

    /// Keeps the plan list of `mission` at its difficulty up to date: a list not held is read on another thread (the folders
    /// are never read on the window's thread when the mission changes) and put in place when it comes
    fn ensure_plans(&mut self, mission: &str) {
        self.drop_stale_confirm();
        self.poll_plans();
        // One thread at a time: the list asked for next waits for this one
        if self.plan_job.is_some() {
            return;
        }
        let key = self.plan_key(mission);
        if self.plan_flow.current(&key) || self.plan_failed.as_deref() == Some(key.as_str()) {
            return;
        }
        let inputs = self.plan_inputs(mission);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(inputs.build());
        });
        self.plan_job = Some((key, rx));
        self.plan_job_at = self.plan_flow.generation;
    }

    /// Takes the answer of the plan list being read, on every page and every frame: put in place when it is still wanted (the
    /// picked mission's, or the one a PLAY waits for) and was read after the folders last changed, else dropped
    fn poll_plans(&mut self) {
        let Some((job_key, rx)) = &self.plan_job else { return };
        let answer = match rx.try_recv() {
            Ok(list) => Some(list),
            Err(mpsc::TryRecvError::Disconnected) => None,
            Err(mpsc::TryRecvError::Empty) => return,
        };
        let key = job_key.clone();
        self.plan_job = None;
        // An answer counts, list or failure alike, only for a list still wanted and read since the folders last changed
        let wanted = [self.picked.clone(), self.queued_play.as_ref().map(|q| q.mission.clone())].into_iter().flatten().any(|m| self.plan_key(&m) == key);
        if !wanted || self.plan_job_at != self.plan_flow.generation {
            return;
        }
        match answer {
            Some(mut list) => {
                // The draft as it is now, written or not
                if let Some(draft) = self.plan_kept.drafts.get(&key) {
                    plan_flow::put_draft(&mut list, plan_play::draft_entry(&draft.doc, draft.file()));
                }
                let clean = !self.roster_built();
                // The list is the custom missions' (or the course's): never a campaign's roster it takes men off
                let og = match (&self.campaign_session, &mut self.custom_gear) {
                    (Some(_), Some(own)) => own.as_mut(),
                    _ => self.opsgear.as_mut(),
                };
                if let Some(name) = self.plan_flow.refresh(&key, || list, og) {
                    let text = format!("{name} is not in this mission's list of plans now: the mission's own plan is chosen.");
                    if let Some(og) = &mut self.opsgear {
                        og.note = Some(text.clone());
                    }
                    // Said on the MISSION screen too, under PLAY
                    self.last = Some(text);
                    self.last_alert = false;
                }
                self.follow_roster(clean);
            }
            // The thread died: not tried again for this list until the folders may have changed, or PLAY asks for it
            None => self.plan_failed = Some(key),
        }
    }

    /// Whether the question `c` still stands: the list it was asked of is the picked mission's, unchanged, the row still
    /// holds the file it named, and the choice is the one it was asked over
    fn confirm_holds(&self, c: &Confirm) -> bool {
        self.picked.as_deref().is_some_and(|m| self.plan_key(m) == c.key)
            && c.generation == self.plan_flow.generation
            && c.pick == self.plan_flow.pick
            && self.plan_flow.list.get(c.at).map(|e| &e.path) == Some(&c.path)
    }

    /// Forgets a question about replacing the roster that no longer stands, and its words where they are still shown
    fn drop_stale_confirm(&mut self) {
        let Some(c) = self.plan_confirm.take() else { return };
        if self.confirm_holds(&c) {
            self.plan_confirm = Some(c);
            return;
        }
        self.forget_confirm(c);
    }

    /// Takes the words of the question `c` (answered, withdrawn or out of date) off the line under PLAY and the roster bar,
    /// where they are still shown
    fn forget_confirm(&mut self, c: Confirm) {
        if self.last.as_deref() == Some(c.text.as_str()) {
            self.last = None;
        }
        if let Some(og) = self.opsgear.as_mut().filter(|og| og.note.as_deref() == Some(c.text.as_str())) {
            og.note = None;
        }
    }

    /// Chooses plan `at` of the list (0: the mission's own): a plan's squad and kits go on the roster, which is the
    /// player's to change from then on; one that cannot be used says why
    fn choose_plan(&mut self, at: usize) {
        self.choose_plan_as(at, false);
    }

    /// `choose_plan`; `asked`: chosen in the question on the way out of BRIEFING, which asks no second one and always
    /// puts the plan's men on
    fn choose_plan_as(&mut self, at: usize, asked: bool) {
        self.gear();
        let clean = !self.roster_built();
        let og = self.opsgear.as_ref().expect("made above");
        let before = self.plan_flow.pick;
        // A plan's men replace the roster: over one the player built or edited, the first ask only says so. The answer is
        // the same file chosen again, in a later frame (one press that comes as two events is one ask)
        let key = self.picked.as_deref().map(|m| format!("{m}/{:?}", self.difficulty)).unwrap_or_default();
        // The mission's own plan brings its men as any other does; chosen again, it replaces a squad that is AUTO's with no
        // question
        let own_men = self.plan_flow.list.get(at).is_some_and(|e| e.kind == Kind::Default && e.plan.as_ref().is_ok_and(|p| !p.members.is_empty()));
        let replaces = !asked && self.plan_flow.list.get(at).is_some_and(|e| match e.kind {
            Kind::Draft | Kind::Fresh => false,
            Kind::Default => own_men && (at != before || !clean),
            _ => at != before && e.usable(),
        }) && og.members() > 0 && !og.from_pick();
        let force = asked || own_men && !og.from_pick();
        let answered = self.plan_confirm.as_ref().is_some_and(|c| c.at == at && self.frames > c.frame && self.confirm_holds(c));
        if replaces && !answered {
            let entry = self.plan_flow.list.get(at);
            let name = entry.map(|e| e.name.clone()).unwrap_or_default();
            let text = format!("Choosing {name} replaces the roster you built. Choose it again to replace it.");
            let og = self.opsgear.as_mut().expect("made above");
            og.note = Some(text.clone());
            // Said on the MISSION screen too, under PLAY
            self.last = Some(text.clone());
            self.last_alert = false;
            let (path, generation, pick, frame) = (entry.and_then(|e| e.path.clone()), self.plan_flow.generation, before, self.frames);
            self.plan_confirm = Some(Confirm { key, at, path, generation, pick, frame, text });
            return;
        }
        // Answered, or withdrawn by another choice: its words go with it
        if let Some(c) = self.plan_confirm.take() {
            self.forget_confirm(c);
        }
        let og = self.opsgear.as_mut().expect("made above");
        let said = og.note.take();
        let chose = if force { self.plan_flow.take(at, og) } else { self.plan_flow.select(at, og) };
        if chose.is_ok() && !asked {
            self.plan_ask.chosen = self.picked.clone();
        }
        match chose {
            Ok(true) => {
                self.plan_choices += 1;
                // The men the team size left off are named first
                let at_draft = self.plan_flow.list[at].kind == Kind::Draft;
                let og = self.opsgear.as_mut().expect("made above");
                let left = og.note.take();
                if !at_draft && og.from_pick() {
                    let here = "Its men are on the roster, yours to change. Emptied, the roster starts nothing: choose the plan again.";
                    og.note = Some(left.map_or(here.to_string(), |l| format!("{l}. {here}")));
                } else {
                    og.note = left.or(said);
                }
            }
            Ok(false) => self.gear().note = said,
            Err(why) => self.gear().note = Some(why),
        }
        self.follow_roster(clean);
    }

    /// The game of the launch under way is running: the mission goes on the recent list
    fn game_started(&mut self) {
        if let Some(r) = self.pending_recent.take() {
            self.home_lines = None;
            match (self.recent_file(), self.data_dir()) {
                (Some(file), Some(dir)) => self.recent = recent::publish(&file, &self.recent, r, &dir.join("recent")).0,
                _ => self.recent = recent::push(&self.recent, r),
            }
        }
    }

    /// A PLAY that waits for its mission's plan list: started when the list is read, if the pick, the difficulty, the start
    /// options and the plan chosen are still those PLAY was pressed with (called once the frame's keys and clicks are
    /// handled, so a change in the same frame counts); dropped when any changed; said when the list could not be read
    fn run_queued_play(&mut self, ctx: &egui::Context) {
        if self.running.is_some() {
            return;
        }
        // A question up, or answered in this frame, holds the window: what waited under it does not start
        // The start the answer itself asked for waits out that frame
        if self.prompt.is_none() && self.asked_this_frame && self.queued_play.as_ref().is_some_and(|q| q.agreed.is_some()) {
            return;
        }
        if self.prompt.is_some() || self.asked_this_frame {
            return self.drop_queued();
        }
        let Some(q) = self.queued_play.take() else { return };
        let key = self.plan_key(&q.mission);
        // The mission must still be the pick the list shows (a Find that hides it, or another pick, drops it)
        let shown = self.screen != Screen::Flow(Page::Mission) || self.missions().iter().any(|m| m.id == q.mission);
        let same = self.picked.as_deref() == Some(q.mission.as_str())
            && shown
            && self.spec(&q.mission) == q.spec
            && self.roster_revision() == q.roster
            && self.screen() == q.page;
        if !same {
            if self.last.as_deref() == Some(WAITING) {
                self.last = None;
            }
            return;
        }
        if self.plan_flow.current(&key) {
            if q.pick.as_ref().is_some_and(|p| *p != self.chosen_file()) {
                self.not_started("the plan chosen is not in the folders any more".to_string());
                return;
            }
            self.skip_ok = q.agreed;
            self.play(ctx, &q.mission);
        } else if self.plan_failed.as_deref() == Some(key.as_str()) {
            self.not_started("the plan folders could not be read".to_string());
        } else {
            let mission = q.mission.clone();
            self.queued_play = Some(q);
            self.ensure_plans(&mission);
        }
    }

    /// Drops a PLAY waiting for its plan list, saying so where the line said it waits
    fn drop_queued(&mut self) {
        if self.queued_play.take().is_some() && self.last.as_deref() == Some(WAITING) {
            self.last = Some(DROPPED.to_string());
        }
    }

    /// The roster's revision: counts the player's changes of the men on it and of their kits (0 with no roster yet)
    fn roster_revision(&self) -> u64 {
        self.opsgear.as_ref().map_or(0, |og| og.revision)
    }

    /// The screen shown
    fn screen(&self) -> Screen {
        self.screen
    }

    /// A launch that did not start, said on the page and in the roster bar ahead of its other notes
    fn not_started(&mut self, why: String) {
        let text = format!("Not started: {why}");
        if let Some(og) = self.opsgear.as_mut() {
            og.note = Some(text.clone());
        }
        self.last = Some(text);
        self.last_alert = true;
    }

    /// Shows `to`. Entering the mission flow from outside marks where it started (the squad and the plan chosen) and where
    /// it was entered from; leaving it for anything but OPTIONS forgets that mark
    fn go(&mut self, to: Screen) {
        // A crosshair made or changed in the maker is in use once its page is left, however it is left
        if to != self.screen {
            self.forget_refusals();
            self.plan_flush();
            self.use_made();
        }
        if to.in_flow() && !self.screen.in_flow() {
            self.origin = match self.screen {
                Screen::Campaign => Origin::Campaign,
                Screen::Training => Origin::Training,
                // OPTIONS and MISSION RATINGS are trips out of the flow and back
                Screen::Options(_) | Screen::Ratings => self.origin,
                // A split screen's round is over: its players are still in, wherever RESULTS leads
                Screen::Results if self.results.run == results_page::Run::Couch => {
                    self.couch = true;
                    Origin::Multiplayer
                }
                _ => Origin::Home,
            };
        }
        if !to.in_flow() && !matches!(to, Screen::Options(_) | Screen::Ratings) {
            self.flow_mark = None;
            self.couch = false;
            self.campaign_leave_flow();
        }
        if let Some(og) = &mut self.opsgear {
            og.watch_ring = false;
        }
        // OPTIONS left some other way than Back has nothing to return to
        if matches!(self.screen, Screen::Options(_)) && !matches!(to, Screen::Options(_)) {
            self.options_from = None;
        }
        if to.in_flow() && self.flow_mark.is_none() {
            self.flow_mark = Some((self.roster_revision(), self.plan_choices));
            // A new planning session: BRIEFING's first show comes again
            self.bpage.new_session();
            self.plan_ask.new_session();
        }
        // The question over the roster is the MISSION page's plan list's: it is not answered from another page's trip
        if self.screen == Screen::Flow(Page::Mission) && to != self.screen {
            if let Some(c) = self.plan_confirm.take() {
                self.forget_confirm(c);
            }
        }
        // OPTIONS entered starts with the ring on its groups
        if matches!(to, Screen::Options(_)) && !matches!(self.screen, Screen::Options(_)) {
            self.opage = options_page::State::default();
            self.xpage = crosshair_page::State::default();
        }
        // A page entered again starts with OPERATORS' action row let go (a trip to OPTIONS and back keeps the page as it was)
        if to != self.screen && !matches!(self.screen, Screen::Options(_)) && !matches!(to, Screen::Options(_)) {
            if let Some(og) = self.opsgear.as_mut() {
                og.row_focus = None;
            }
        }
        // MISSION entered again opens its list on the level chosen, the ring on the levels
        if to == Screen::Flow(Page::Mission) && self.screen != to {
            self.mpage.follow = true;
            self.mpage.zone = mission_page::Zone::Levels;
            self.mpage.plan_open = false;
            self.mpage.menu = None;
            // The levels F12 opened are locked again as their files say
            self.mpage.cheat_open.clear();
        }
        // MISSION RATINGS entered reads its files again, the first picked
        if to == Screen::Ratings && self.screen != to {
            self.ratings = ratings_page::State::default();
        }
        // REPLAYS entered reads its files again, the first picked
        if to == Screen::Replays && self.screen != to {
            self.replays = replays_page::State::default();
        }
        // HOME's CONTINUE lines are read again when it is entered (a campaign or a mission may have been played)
        if to == Screen::Home && self.screen != Screen::Home {
            self.home_lines = None;
        }
        self.screen = to;
    }

    /// Does what the site map said: shows a screen, asks a question over the page, or closes the launcher
    fn apply(&mut self, b: Back) {
        match b {
            Back::To(s) => self.go(s),
            Back::Ask(a) => {
                // A navigation that asks to leave drops a start waiting for its plan list
                self.drop_queued();
                self.prompt = Some(a);
                self.prompt_at = self.frames;
            }
            Back::Quit => self.quit = true,
        }
    }

    /// Back (B, Esc) from the screen shown: OPTIONS returns to the page it was opened from, every other screen goes where
    /// the site map says (a flow page with no page of its own yet is passed over)
    fn go_back(&mut self) {
        // A later game's install has its mission list as its HOME: Back from it asks to quit
        if self.later() && self.screen == Screen::Flow(Page::Mission) {
            return self.apply(Back::Ask(Ask::Quit));
        }
        if matches!(self.screen, Screen::Options(_)) {
            let to = self.options_from.take().unwrap_or(Screen::Home);
            return self.go(to);
        }
        let dirty = self.dirty();
        let mut b = flow::back(self.screen, self.origin, dirty);
        while let Back::To(Screen::Flow(p)) = b {
            // A campaign mission's flow has the CAMPAIGN page for its MISSION page
            if p.live() && !(p == Page::Mission && self.campaign_session.is_some()) {
                break;
            }
            b = flow::back(Screen::Flow(p), self.origin, dirty);
        }
        self.apply(b);
    }

    /// The custom mission's flow, on its MISSION page (entered from outside the flow, it goes back HOME)
    fn custom_mission(&mut self) {
        let entering = !self.flow_screen().in_flow();
        self.go(Screen::Flow(Page::Mission));
        if entering {
            self.origin = Origin::Home;
        }
    }

    /// Leaves the screen shown for `to` (a changed mission asks first)
    fn leave_for(&mut self, to: Screen) {
        let b = flow::leave(self.flow_screen(), to, self.dirty());
        self.apply(b);
    }

    /// The screen shown, OPTIONS counting as the flow page it was opened from: leaving OPTIONS for another screen leaves
    /// that flow
    fn flow_screen(&self) -> Screen {
        match (self.screen, self.options_from) {
            (Screen::Options(_), Some(from)) if from.in_flow() => from,
            (s, _) => s,
        }
    }

    /// Opens OPTIONS on `group`; Back returns to the screen shown now
    fn open_options(&mut self, group: usize) {
        if !matches!(self.screen, Screen::Options(_)) {
            self.options_from = Some(self.screen);
        }
        // MODS reads the install's mods again, LIBRARY its scan; the game's pages what could not be read
        self.game_retry();
        self.modsg = mods_group::ModsState::default();
        self.libg = mods_group::LibraryState::default();
        self.go(Screen::Options(group));
    }

    /// Whether the install is a later game's (its mission list alone, no flow)
    fn later(&self) -> bool {
        self.modes.iter().any(|(m, _)| *m == Mode::Later)
    }

    /// Whether the squad, a kit or the plan chosen changed since the mission flow was entered
    fn dirty(&self) -> bool {
        self.flow_mark.as_ref().is_some_and(|(revision, choices)| *revision != self.roster_revision() || *choices != self.plan_choices)
    }

    /// The set of button pictures the prompts show: OPTIONS > CONTROLS' choice, Auto following the device used last
    pub(super) fn prompt_set(&self) -> super::prompts::Set {
        use super::prompts::Choice;
        let choice = match self.options.prompts {
            "xbox" => Choice::Xbox,
            "playstation" => Choice::PlayStation,
            "keys" => Choice::Keys,
            _ => Choice::Auto,
        };
        super::prompts::set_for_model(choice, self.device, self.pad.gamepad_type(), self.pad.ps_model())
    }

    /// A word of the game's string table (the launcher's own when the table has none, else its key)
    fn word(&self, key: &str) -> String {
        table_word(&self.strings, key)
    }

    /// Runs `f` with what the question over the page is drawn with: an Ink in the window's unit, the prompts, the
    /// question's words and YES's and NO's. None with no question
    fn with_prompt<R>(&mut self, ui: &egui::Ui, f: impl FnOnce(&super::draw::Ink, &mut super::prompts::Glyphs, super::prompts::Set, &str, [&str; 2]) -> R) -> Option<R> {
        let ask = self.prompt.clone()?;
        // An install whose string table has not the question's words (a later game's) shows the launcher's own
        let said = |key: &str, own: &str| self.strings.get(key).cloned().unwrap_or_else(|| own.to_string());
        let (text, mut yes, mut no) = (self.ask_text(&ask), said("YNND_YES", flow::OWN_YES), said("YNND_NO", flow::OWN_NO));
        if ask == Ask::DraftUnsaved {
            (yes, no) = ("Try again".to_string(), "Quit without saving".to_string());
        }
        Some(self.with_over(ui, |ink, glyphs, set| f(ink, glyphs, set, &text, [&yes, &no])))
    }

    /// Runs `f` with what is drawn over a page: an Ink in the window's unit and the prompts
    fn with_over<R>(&mut self, ui: &egui::Ui, f: impl FnOnce(&super::draw::Ink, &mut super::prompts::Glyphs, super::prompts::Set) -> R) -> R {
        let set = self.prompt_set();
        let addons = crate::portable::addons_of(&self.rr);
        let face = self.face.get_or_insert_with(|| super::bitmap_text::Typeface::new(self.dp.clone()));
        let glyphs = self.glyphs.get_or_insert_with(|| super::prompts::Glyphs::new(&addons));
        let ctx = ui.ctx().clone();
        let size = ctx.content_rect().size();
        let cx = super::draw::Cx { p: ctx.layer_painter(egui::LayerId::background()), u: super::ops_layout::unit([size.x, size.y]), origin: egui::Vec2::ZERO, ctx };
        let ink = super::draw::Ink { cx: &cx, face };
        f(&ink, glyphs, set)
    }

    /// The words of the question `ask`: the string table's, else the launcher's own
    fn ask_text(&self, ask: &Ask) -> String {
        let words = self.strings.get(ask.key()).cloned().unwrap_or_else(|| ask.own_words().to_string());
        match ask {
            // The campaign the delete removes is named under the question
            Ask::DeleteCampaign { named, .. } => format!("{words}\n{named}"),
            Ask::DeletePlan { name, .. } => format!("Delete the saved plan {name}?"),
            _ => words,
        }
    }

    /// The button of the question's second answer: Back, but X where that answer loses work
    fn no_button(&self) -> super::focus::Action {
        if self.prompt == Some(Ask::DraftUnsaved) { super::focus::Action::X } else { super::focus::Action::Back }
    }

    /// Where the question's panel and its YES and NO buttons are drawn (None: no question)
    fn prompt_rects(&mut self, ui: &egui::Ui) -> Option<(egui::Rect, egui::Rect, egui::Rect)> {
        let no = self.no_button();
        self.with_prompt(ui, |ink, g, set, text, words| widgets::yes_no_rects(ink, g, set, text, words, no))
    }

    /// The question over the page, drawn, with its answer taken from the pad, the keys or the mouse
    fn prompt_frame(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: &[super::focus::Action]) {
        ops_gear::release_focus(ctx);
        let mut acts = pad.to_vec();
        acts.extend(ctx.input(|i| super::input::key_actions(&i.events)));
        // A question asked in this frame is shown first: no key or button of its own frame answers it
        if self.prompt_at == self.frames {
            acts.clear();
        }
        // Back from this one keeps the window and the draft: neither of its buttons is that
        if self.prompt == Some(Ask::DraftUnsaved) && acts.contains(&super::focus::Action::Back) {
            self.prompt = None;
            return;
        }
        let no = self.no_button();
        // Deleting a plan starts on NO: the arrows light a button, A presses the lit one and X deletes
        let lit = matches!(self.prompt, Some(Ask::DeletePlan { .. })).then_some(self.ask_lit_yes);
        let mut by = [super::focus::Action::Confirm, no];
        if let Some(yes) = lit {
            use super::focus::{Action, Dir};
            by = if yes { [Action::Confirm, Action::Back] } else { [Action::X, Action::Confirm] };
            for a in &acts {
                match a {
                    Action::Move(Dir::Left) => self.ask_lit_yes = true,
                    Action::Move(Dir::Right) => self.ask_lit_yes = false,
                    _ => {}
                }
            }
        }
        let said = if lit.is_some() && acts.contains(&super::focus::Action::Back) {
            Some(false)
        } else {
            self.with_prompt(root, |ink, g, set, text, words| widgets::yes_no_keyed(ink, g, set, root, text, words, by, lit, &acts)).flatten()
        };
        if let Some(yes) = said {
            let ask = self.prompt.take().expect("a question is up");
            match ask {
                Ask::DraftUnsaved => {
                    if !yes {
                        self.plan_discard();
                    }
                    self.quit = true;
                }
                Ask::SwitchType(mode) if yes => self.switch_type(mode),
                Ask::StartFallback(_) if yes => self.start_fallback(ctx),
                Ask::StartFallback(_) => self.fallback = None,
                Ask::PlaySkipping(words) if yes => {
                    self.skip_ok = Some(words);
                    self.play_squad(ctx);
                    // For this start alone: a road that does not ask (a campaign's) leaves no yes behind
                    self.skip_ok = None;
                }
                Ask::ClearRatings(path) if yes => self.clear_ratings(&path),
                Ask::ChangeFolder(dir) if yes => self.library_use(&dir),
                Ask::DeleteReplay(path) if yes => self.delete_replay(&path),
                Ask::DeletePlan { path, name } if yes => self.delete_plan(&path, &name),
                Ask::DeleteCampaign { pack, folder, stem, name, .. } if yes => self.campaign_delete(&pack, &folder, &stem, &name),
                ask => {
                    if let Some(b) = flow::answer(&ask, yes) {
                        self.apply(b);
                    }
                }
            }
        }
    }

    /// HOME: the game's main menu over its own art. Up and down move the focus over the entries that open something now,
    /// A (Enter) or a click chooses, START (F) plays the last custom mission again, B (Esc) asks to quit
    fn home_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context) {
        let typing = ops_gear::typing(ctx) || self.typed_before;
        let mut acts = self.pad_acts.clone();
        if !typing {
            acts.extend(ctx.input(|i| super::input::key_actions(&i.events)));
        }
        let open = self.home_open();
        let coming: [bool; super::home::ENTRIES] = std::array::from_fn(|i| !flow::entry(i).is_some_and(|e| self.opens(e)));
        if self.home_lines.is_none() {
            self.home_lines = Some(self.make_home_lines());
            self.home_version = self.make_version();
        }
        if self.home_art.is_none() {
            self.home_art = Some(HomeArt::load(ctx, &self.dp, self.transparent, &self.root));
        }
        let colours = super::home::colours_of(&self.colours);
        let words: [String; super::home::ENTRIES] = std::array::from_fn(|i| self.word(flow::HOME[i].0));
        let version = self.home_version.clone();
        let foot = self.home_foot();
        // START waits for the mission list (the tables read) before it can check the mission is still there
        let can_start = self.last_custom().is_some() && self.tables_job.is_none();
        let lines = self.home_lines.clone().unwrap_or_default();
        let set = self.prompt_set();
        let addons = crate::portable::addons_of(&self.rr);
        let face = self.face.get_or_insert_with(|| super::bitmap_text::Typeface::new(self.dp.clone()));
        let glyphs = self.glyphs.get_or_insert_with(|| super::prompts::Glyphs::new(&addons));
        let size = ctx.content_rect().size();
        let cx = super::draw::Cx { p: root.painter().clone(), u: super::home::unit([size.x, size.y]), origin: egui::Vec2::ZERO, ctx: ctx.clone() };
        let ink = super::draw::Ink { cx: &cx, face };
        // The menu font's line height (egui's font of that height stands in when the install has no such font)
        let glyph_h = super::home::menu_line(face.named_height(ctx, super::home::MENU_FONT), ctx.pixels_per_point());
        let art = self.home_art.as_ref().expect("loaded above");
        let face_rect = art.art.as_ref().map_or(super::home::FACE, |t| super::home::face_for(t.resolution().map(|v| v as u32)));
        let mut hc = super::home::HomeCtx {
            ink: &ink,
            glyphs,
            set,
            art: art.art.as_ref(),
            logo: art.logo.as_ref(),
            publishers: &art.publishers,
            face: face_rect,
            glyph_h,
            words,
            open,
            coming,
            lines,
            version,
            foot,
            can_start,
            colours,
        };
        let menu = &mut self.home_menu;
        let focus_was = menu.focus;
        let out = egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(root, |ui| menu.show(&mut hc, ui, &acts)).inner;
        // The player moved on: the foot shows the tooltips again
        if self.home_menu.focus != focus_was {
            self.last_alert = false;
        }
        match out {
            super::home::HomeOut::Stay => {}
            super::home::HomeOut::Back => self.go_back(),
            super::home::HomeOut::PlayLast => self.play_last(ctx),
            super::home::HomeOut::Quit => {
                self.sound(HOME_SOUND);
                self.prompt = Some(Ask::Quit);
            }
            super::home::HomeOut::Credits => {
                self.sound(HOME_SOUND);
                self.play_credits(ctx);
            }
            super::home::HomeOut::Open(s) => {
                self.sound(HOME_SOUND);
                self.open_screen(s);
            }
        }
    }

    /// Opens `s` as HOME's entry for it does (the campaigns read, OPTIONS going back HOME)
    fn open_screen(&mut self, s: Screen) {
        match s {
            Screen::Campaign => self.open_campaigns(),
            Screen::Options(g) => self.open_options(g),
            Screen::Flow(Page::Mission) => {
                // CUSTOM MISSION opens on the custom missions as they were before TRAINING's route
                if let Some((mode, set, picked)) = self.before_training.take() {
                    (self.mode, self.set, self.picked) = (mode, set, picked);
                }
                self.custom_mission();
                self.roster_for_mode();
            }
            s => self.go(s),
        }
    }

    /// Whether `s` opens something in this launcher yet (its page)
    fn built(&self, s: Screen) -> bool {
        match s {
            Screen::Home => true,
            Screen::Flow(p) => p.live(),
            // RESULTS shows a game's results file
            Screen::Replays => !self.later(),
            Screen::Results => self.results.results.is_some(),
            // The MISSION page's F11 opens it
            Screen::Ratings => true,
            other => self.opens(flow::Entry::Open(other)),
        }
    }

    /// The screen shown for `s`: itself when built, else the first built screen its Back goes to (BRIEFING is passed over
    /// to MISSION as Back passes over it; the screens Back takes HOME stand in with HOME)
    fn stand_in(&self, s: Screen) -> Screen {
        let mut at = s;
        while !self.built(at) {
            at = match flow::back(at, Origin::Home, false) {
                Back::To(to) => to,
                _ => return Screen::Home,
            };
        }
        at
    }

    /// Which of HOME's entries open something now: none of those that need the program's tables while they are read
    fn home_open(&self) -> [bool; super::home::ENTRIES] {
        let reading = self.tables_job.is_some();
        std::array::from_fn(|i| {
            let Some(e) = flow::entry(i) else { return false };
            let needs_tables = matches!(e, flow::Entry::Open(Screen::Flow(Page::Mission) | Screen::Training));
            self.opens(e) && !(reading && needs_tables)
        })
    }

    /// The text in the middle of HOME's foot strip: what the launcher has to say (the tables being read, a start under
    /// way or one that failed), else the focused entry's tooltip
    fn home_foot(&self) -> String {
        let say = self.tables_job.is_some() || self.running.is_some() || self.last_alert;
        if self.menus_job.is_some() && !self.last_alert && self.running.is_none() {
            return if self.waiting_launch.is_some() { WAITING_FOR_MENUS } else { MAKING_MENUS }.to_string();
        }
        if self.no_game && !say {
            return NO_GAME.to_string();
        }
        if let Some(line) = self.warning.as_ref().filter(|_| !say) {
            return line.clone();
        }
        match &self.last {
            Some(t) if say => t.clone(),
            _ => self.word(&format!("{}_TT", flow::HOME.get(self.home_menu.focus).map_or("", |(k, _)| *k))),
        }
    }

    /// HOME's version line: the build, the install's title (its program's, else the one its files give) and the mods on
    fn make_version(&self) -> String {
        let install = crate::gamespec::program_title(&self.root).or_else(|| crate::gamespec::detect(&self.root).map(|g| g.title)).unwrap_or("");
        super::home::version_line(option_env!("GIT_HASH").unwrap_or(env!("CARGO_PKG_VERSION")), install, crate::gamedata::listed_mods(&self.root).len())
    }

    /// HOME's CONTINUE lines: the campaign RESUME enters (or the way to start one), and the last custom mission played
    fn make_home_lines(&self) -> [Option<String>; 2] {
        let words = [self.word("SPM_RECRUIT"), self.word("SPM_VETERAN"), self.word("SPM_ELITE")];
        let user = self.user.clone().unwrap_or_default();
        let packs = campaign::load(&self.root, &user, &self.strings);
        // The campaign's name, its newest mission's own name (else its map's) and its difficulty
        let resume = campaign::resume(&packs).map(|(c, m)| {
            let mission = if m.name.op.is_empty() { m.name.map.clone() } else { m.name.op.clone() };
            (c.name.clone(), mission, super::names::title_case(words.get(c.difficulty as usize).map_or("", |w| w.as_str())))
        });
        let campaign = super::home::campaign_line(resume.as_ref().map(|(n, m, d)| (n.as_str(), m.as_str(), d.as_str())));
        // A recent mission the catalog no longer lists has no line (the list is complete only once the tables are read)
        let custom = self.last_custom().filter(|r| self.tables_job.is_some() || self.mission(&r.mission).is_some()).map(|r| {
            let title = self.mission(&r.mission).map_or(r.mission.clone(), |m| m.title.clone());
            let n = super::names::level_name(&r.mission, &title, &self.strings, None);
            let mode = recent::kind_mode(&r.kind).or_else(|| mode_of(&self.catalog, &r.mission));
            let kind = mode.map(|m| self.mode_word(m)).unwrap_or_default();
            super::home::custom_line(&n.map, &n.game, &kind, &self.difficulty_name(r.difficulty))
        });
        [Some(campaign), custom]
    }

    /// How START on HOME starts `r` again: as it was started, from the squad's plan kept for it (else the plan chosen
    /// then); a kept plan that is no longer there is said
    fn recent_spec(&self, r: &Recent) -> (LaunchSpec, Option<String>) {
        // The file the game was started from: the squad's own copy, else the plan chosen (none: the mission's own)
        let exact = r.squad_plan.clone().or_else(|| r.plan.clone());
        let (plan, ask) = match exact {
            None => (None, None),
            Some(f) if readable_file(&f) => (Some(f), None),
            // It went (or was never kept): what is left is the plan chosen, else the mission's own; START asks first
            Some(_) => {
                let saved = r.plan.clone().filter(|f| r.squad_plan.is_some() && readable_plan(f).is_some());
                let title = self.mission(&r.mission).map_or(r.mission.clone(), |m| m.title.clone());
                let map = super::names::level_name(&r.mission, &title, &self.strings, None).map;
                let gone = if r.squad_plan.is_some() { "The squad you last played was not kept" } else { "The plan you last played is not there any more" };
                let with = match &saved {
                    Some(f) => format!("the plan {} and its squad", f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()),
                    None => "the mission's own plan and squad".to_string(),
                };
                (saved, Some(format!("{gone}. Start {map} with {with}?")))
            }
        };
        (LaunchSpec {
            mission: r.mission.clone(),
            difficulty: r.difficulty,
            plan,
            observe: r.observe,
            terrorists: r.terrorists,
            game_dir: self.game_dir.clone(),
            fullscreen: self.options.fullscreen,
            exit_after: self.options.return_to_launcher, results_stats: self.options.results_stats,
            ..Default::default()
        }, ask)
    }

    /// Plays an interface sound of the game's (found through the data path: a mod's over data/'s)
    fn sound(&mut self, name: &str) {
        #[cfg(test)]
        self.sounds.push(name.to_string());
        #[cfg(not(test))]
        if let Some(path) = self.dp.find(&format!("sound/{name}")) {
            if let Some(snd) = self.audio_out() {
                snd.play_path(&path, 1.0);
            }
        }
    }

    /// The sound output, opened when first wanted (None: no device)
    #[cfg(not(test))]
    fn audio_out(&mut self) -> Option<&mut crate::sound::Sound> {
        if self.audio.is_none() {
            self.audio = Some(crate::sound::Sound::open_on(&self.dp));
        }
        self.audio.as_mut().and_then(|a| a.as_mut())
    }

    /// The main menu's music, as the game's main menu plays it (its CD track, looped as its menu file says), while the
    /// launcher shows and the game's MENU MUSIC is on; stopped while a game runs or when it is turned off
    fn play_menu_music(&mut self) {
        let Some(level) = self.menu_music.filter(|_| self.running.is_none()) else {
            self.music = None;
            self.music_tried = false;
            return;
        };
        // The level as OPTIONS > SOUND has it now, so its slider is heard while it moves
        if let (Some(m), Some(Some(snd))) = (&self.music, &self.audio) {
            m.set_volume(crate::music::volume(level, snd.master));
        }
        #[cfg(not(test))]
        if self.music.is_none() && !self.music_tried {
            self.music_tried = true;
            let menus = crate::shell::layout::Menus::read(&crate::shell::layout::Menus::file_for(&self.root)).ok();
            let Some((track, looped)) = menus.and_then(|m| m.screen("main_menu").and_then(|s| s.music)) else { return };
            let Some(path) = crate::music::find_cd(&self.root).and_then(|(_, t)| t.into_iter().find(|t| t.number == track)).map(|t| t.path) else { return };
            if let Some(snd) = self.audio_out() {
                let volume = crate::music::volume(level, snd.master);
                self.music = snd.play_music(&path, volume, looped);
            }
        }
    }

    /// Whether a HOME entry opens something in this launcher yet
    fn opens(&self, e: flow::Entry) -> bool {
        match e {
            flow::Entry::Open(Screen::Training) => !self.later() && self.catalog.groups(Mode::Training).iter().any(|(_, ms)| !ms.is_empty()),
            flow::Entry::Open(s) => matches!(s, Screen::Campaign | Screen::Flow(Page::Mission) | Screen::Options(_) | Screen::Multiplayer | Screen::Replays) && !self.later(),
            flow::Entry::Quit => true,
            // The game's credits are a screen of its menus, which a later game's install has not
            flow::Entry::Credits => !self.later(),
        }
    }

    /// CREDITS: rr on the game's credits screen (its menus, opened there), with the launcher's start options
    fn play_credits(&mut self, ctx: &egui::Context) {
        self.play_credits_of("credits", ctx)
    }

    /// The credits as the menus' `state` opens them
    pub(super) fn play_credits_of(&mut self, state: &str, ctx: &egui::Context) {
        let spec = LaunchSpec { shell_return: Some(state.to_string()), game_dir: self.game_dir.clone(), fullscreen: self.options.fullscreen, exit_after: self.options.return_to_launcher, results_stats: self.options.results_stats, ..Default::default() };
        self.launch(ctx, spec, None, None);
    }

    /// MULTIPLAYER: host a team game or join one through rr's network play. Its levels are read when it is first shown
    fn multiplayer_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context) {
        let typing = ops_gear::typing(ctx) || self.typed_before;
        // The pad's Scroll is the right stick, sent every frame it is held: the page takes it as a push (`Page::stick`);
        // the keys' Scrolls (Page Up / Down) are one press each
        let mut acts: Vec<super::focus::Action> = self.pad_acts.iter().copied().filter(|a| !matches!(a, super::focus::Action::Scroll(_))).collect();
        let stick = self.pad_acts.iter().find_map(|a| match a {
            super::focus::Action::Scroll(v) if !typing => Some(*v),
            _ => None,
        });
        if !typing {
            acts.extend(ctx.input(|i| super::input::key_actions(&i.events)));
        }
        // A Start acts only on the tab and the level shown when the frame began (before the levels read and the input)
        let shown = self.mp.as_ref().map(|m| (m.tab, m.spec()));
        if self.mp.is_none() {
            let here = match crate::net::lan::own_address() {
                Some(ip) => format!("Others can join at {ip}:{}", crate::net::lan::PORT),
                None => "No network found: only this machine can join.".to_string(),
            };
            let mut page = super::multiplayer::Page::reading();
            (page.difficulty, page.terrorists, page.here) = (self.difficulty, self.terrorists, here);
            page.build = option_env!("GIT_HASH").unwrap_or("unknown").to_string();
            self.mp = Some(page);
            self.read_mp_levels();
        }
        if let Some(rx) = &self.mp_job {
            let got = match rx.try_recv() {
                Ok(levels) => Some(levels),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Vec::new()),
            };
            match got {
                Some(levels) => {
                    self.mp_job = None;
                    if let Some(mp) = self.mp.as_mut() {
                        mp.set_levels(levels);
                    }
                }
                None => ctx.request_repaint_after(std::time::Duration::from_millis(250)),
            }
        }
        self.fill_mp(ctx);
        let set = self.prompt_set();
        let strings = &self.strings;
        let Some(mp) = self.mp.as_mut() else { return };
        mp.stick(stick);
        let said = |key: &str, own: &str| strings.get(key).cloned().unwrap_or_else(|| own.to_string());
        let words = super::multiplayer::Words::from(said);
        let addons = crate::portable::addons_of(&self.rr);
        let face = self.face.get_or_insert_with(|| super::bitmap_text::Typeface::new(self.dp.clone()));
        let glyphs = self.glyphs.get_or_insert_with(|| super::prompts::Glyphs::new(&addons));
        let size = ctx.content_rect().size();
        let cx = super::draw::Cx { p: root.painter().clone(), u: super::ops_layout::unit([size.x, size.y]), origin: egui::Vec2::ZERO, ctx: ctx.clone() };
        let ink = super::draw::Ink { cx: &cx, face };
        // A start under way, or one that failed, is said on the page
        let starting = (self.running.is_some() || self.last_alert).then(|| self.last.clone()).flatten();
        let out = egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show_inside(root, |ui| mp.show(&ink, glyphs, set, ui, &words, &acts, typing, starting.as_deref())).inner;
        match out {
            super::multiplayer::Out::Stay => {}
            super::multiplayer::Out::Back => self.go_back(),
            super::multiplayer::Out::Options => self.open_options(flow::FIRST_GROUP),
            super::multiplayer::Out::Start => {
                // On JOIN a click on a game picks and joins it in one frame
                let same = |(tab, spec)| self.mp.as_ref().is_some_and(|m| m.tab == tab && (tab == super::multiplayer::Tab::Join || m.spec() == spec));
                if self.mp.as_ref().is_some_and(|m| m.tab == super::multiplayer::Tab::Split) {
                    self.open_couch();
                } else if shown.is_some_and(same) {
                    self.play_multiplayer(ctx);
                }
            }
        }
    }

    /// What MULTIPLAYER takes from the launcher: the hunts and pictures of its hunt page, the mods a joined game
    /// must match, and on JOIN the games a search of the network finds
    fn fill_mp(&mut self, ctx: &egui::Context) {
        let missions = self.catalog.of(Mode::TerroristHunt).to_vec();
        let hunts: Vec<super::multiplayer::Level> = missions.into_iter().map(|m| {
            let n = super::names::level_name(&m.id, &m.title, &self.strings, None);
            super::multiplayer::Level { cap: self.terror_cap(&m.id), sub: super::names::sub_line(&n), map: n.map, game: n.game, arg: m.id.clone() }
        }).collect();
        let art = super::multiplayer::Art {
            difficulties: self.difficulties.iter().map(|(_, n)| n.clone()).collect(),
            medals: [3, 2, 1].map(|row| self.medal_tex(ctx, row)).to_vec(),
            steppers: ["wpc_begin_btn", "wpc_back_btn", "wpc_forward_btn", "wpc_end_btn"].map(|name| self.stepper_texture(ctx, name)).to_vec(),
        };
        let mods = crate::gamedata::shared_mods(&self.dp.mods, &self.dp.roots);
        let Some(mp) = self.mp.as_mut() else { return };
        if mp.hunts != hunts {
            mp.set_hunts(hunts);
        }
        (mp.art, mp.mods) = (art, mods);
        // Searching only while JOIN shows and no game runs
        if mp.tab != super::multiplayer::Tab::Join || self.running.is_some() {
            self.mp_search = None;
            return;
        }
        if self.mp_search.is_none() {
            self.mp_search = crate::net::lan::Search::new().ok();
        }
        if let Some(search) = self.mp_search.as_mut() {
            mp.set_found(search.poll(ctx.input(|i| i.time)));
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Reads MULTIPLAYER's levels on a thread (the window never waits for the disk); the page says so meanwhile, and keeps
    /// its tab, its address and its pick
    fn read_mp_levels(&mut self) {
        let (tx, rx) = mpsc::channel();
        let (roots, strings) = (self.dp.roots.clone(), self.strings.clone());
        std::thread::spawn(move || {
            let _ = tx.send(super::multiplayer::levels(&roots, &strings));
        });
        self.mp_job = Some(rx);
        if let Some(mp) = self.mp.as_mut() {
            mp.reading = true;
        }
    }

    /// Starts rr for what the MULTIPLAYER page shows (hosting on the level picked, or joining the address typed), with
    /// the launcher's start options; one start at a time (`launch`)
    fn play_multiplayer(&mut self, ctx: &egui::Context) {
        let Some(mp) = self.mp.as_ref().filter(|m| m.can_start()) else { return };
        let spec = LaunchSpec { game_dir: self.game_dir.clone(), fullscreen: self.options.fullscreen, exit_after: self.options.return_to_launcher, results_stats: self.options.results_stats, ..mp.spec() };
        self.launch(ctx, spec, None, None);
    }

    /// Start on the crosshair page
    pub fn with_crosshair_page(mut self, on: bool) -> Launcher {
        if on && !self.later() {
            self.open_options(flow::CROSSHAIR_GROUP);
        }
        self
    }

    /// The mission kinds and the catalog from the program's tables, read again (after they were made)
    fn refresh_tables(&mut self) {
        // A later game's list comes from its own files, not the classic program's tables
        if self.later() {
            return;
        }
        let exe = crate::exe_tables::for_root(&self.root);
        // The string and colour tables again too (a mod switched since they were read gives other names)
        let tables = crate::shell::tables::Tables::load_filled(&self.dp);
        let catalog = Catalog::load_with(&self.dp, &tables.strings, &exe);
        self.take_tables(tables, exe, catalog);
    }

    /// The words, the colours, the mission kinds and the levels are these from now on
    fn take_tables(&mut self, tables: crate::shell::tables::Tables, exe: std::sync::Arc<crate::exe_tables::ExeTables>, catalog: Catalog) {
        self.exe = exe;
        self.transparent = tables.transparent();
        self.strings = tables.strings;
        self.colours = tables.colours;
        self.difficulties = crate::shell::content::DIFFICULTIES.iter().filter_map(|(key, word)| Some((Difficulty::parse(word)?, super::names::title_case(&table_word(&self.strings, key))))).collect();
        self.modsg.blanks.clear();
        self.home_lines = None;
        self.home_art = None;
        // MULTIPLAYER's levels and their names are read again (the page keeps its tab, address and pick)
        if self.mp.is_some() {
            self.read_mp_levels();
        }
        self.modes = modes_of(&self.exe, &self.strings);
        self.catalog = catalog;
        self.catalog.set_extra_hunts(self.options.hunt_extra_maps);
        if !self.modes.iter().any(|(m, _)| *m == self.mode) {
            self.mode = self.modes.first().map_or(Mode::Training, |(m, _)| *m);
        }
    }

    /// A thing to tell the player at the start (shown where the last mission's result is)
    pub fn with_tables_job_if(self, job: Option<std::sync::mpsc::Receiver<Option<String>>>) -> Launcher {
        match job {
            Some(rx) => self.with_tables_job(rx),
            None => self,
        }
    }

    pub fn with_tables_job(mut self, job: std::sync::mpsc::Receiver<Option<String>>) -> Launcher {
        self.last = Some("Reading the game's tables from its program.".to_string());
        self.tables_job = Some(job);
        self
    }

    pub fn with_no_game(mut self, none: bool) -> Launcher {
        self.no_game = none;
        self
    }

    pub fn with_warning(mut self, line: Option<String>) -> Launcher {
        self.warning = line;
        self
    }

    pub fn with_menus_job_if(self, job: Option<std::sync::mpsc::Receiver<Result<Option<crate::menus_make::Made>, crate::menus_make::Missing>>>) -> Launcher {
        match job {
            Some(rx) => self.with_menus_job(rx),
            None => self,
        }
    }

    /// The menus are being made from the game's program; the launcher goes on meanwhile
    pub fn with_menus_job(mut self, job: std::sync::mpsc::Receiver<Result<Option<crate::menus_make::Made>, crate::menus_make::Missing>>) -> Launcher {
        self.last = Some(MAKING_MENUS.to_string());
        self.menus_job = Some(job);
        self
    }

    fn menus_job_poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.menus_job else { return };
        match rx.try_recv() {
            Ok(Ok(made)) => {
                if let Some(made) = &made {
                    println!("rrlaunch: {}", made.says());
                    // what was read without the menus is read again
                    self.home_art = None;
                    self.music_tried = false;
                    if let Some(og) = self.opsgear.as_mut() {
                        og.set_medal_strip(crate::shell::layout::Menus::read(&crate::shell::layout::Menus::file_for(&self.root)).ok().and_then(|m| m.difficulty_medals()));
                    }
                }
                self.game_menus = None;
                self.game_menus_tried = false;
                self.game_menus_unread = false;
                let unread = crate::menus_make::unread_line(&self.root);
                self.last_alert = unread.is_some();
                self.menus_missing = unread.clone();
                self.last = unread.or_else(|| made.map(|_| MENUS_MADE.to_string()));
            }
            Ok(Err(why)) => self.menus_failed(why.0),
            Err(std::sync::mpsc::TryRecvError::Empty) => return ctx.request_repaint_after(std::time::Duration::from_millis(250)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.menus_failed(MENUS_STOPPED.to_string()),
        }
        self.menus_job = None;
        if let Some((spec, planned, recent)) = self.waiting_launch.take() {
            self.launch(ctx, spec, planned, recent);
        }
    }

    fn menus_failed(&mut self, why: String) {
        eprintln!("rrlaunch: {why}");
        self.menus_missing = Some(why.clone());
        self.last = Some(why);
        self.last_alert = true;
    }

    /// Start on the campaign list
    pub fn with_campaign_page(mut self, on: bool) -> Launcher {
        if on && !self.later() {
            self.open_campaigns();
        }
        self
    }

    /// Opens CAMPAIGN on the campaigns saved for the install: each pack, its campaigns and the missions each reached
    fn open_campaigns(&mut self) {
        self.campaign_read();
        self.leave_for(Screen::Campaign);
    }

    /// Start with this mission picked (for headless checks)
    pub fn with_pick(mut self, mission: Option<String>) -> Launcher {
        if let Some(m) = mission {
            self.go_to(&m);
        }
        self
    }

    fn spec(&self, mission: &str) -> LaunchSpec {
        LaunchSpec {
            mission: mission.to_string(),
            difficulty: self.difficulty,
            observe: self.observe,
            // Never more than the level takes (`custom_levels::Caps`, the game's most)
            terrorists: self.mode.takes_terrorists(&self.exe).then(|| self.terrorists.min(self.terror_cap(mission)).max(mission_page::LEAST)),
            game_dir: self.game_dir.clone(),
            fullscreen: self.options.fullscreen,
            exit_after: self.options.return_to_launcher, results_stats: self.options.results_stats,
            couch: self.couch_seats(), backup: self.couch_backup(),
            ..Default::default()
        }
    }

    /// The line to show when Steam Input holds the pad (keys come, no pad does)
    fn steam_notice(&self) -> Option<String> {
        crate::pad::steam::notice_due(self.options.pad_over_steam, self.steam == Some(true), self.pad_seen).then(|| crate::pad::steam::NOTICE.to_string())
    }

    fn play(&mut self, ctx: &egui::Context, mission: &str) {
        // One start at a time, asked before anything is written: a second request in the same frame, or while the game
        // runs, neither prepares nor replaces a plan
        // A yes to skipped orders is this call's alone, however it ends
        let agreed = self.skip_ok.take();
        // With several players PLAY is the PLAYERS page's
        if self.couch && self.screen != Screen::Flow(Page::Players) {
            return self.go(Screen::Flow(Page::Players));
        }
        if self.running.is_some() {
            return;
        }
        if self.later() {
            return self.play_plan(ctx, mission, None);
        }
        // A locked custom level does not start, from any page (the game's START does nothing on one)
        if mode_of(&self.catalog, mission).is_some_and(|m| Mode::CUSTOM.contains(&m)) && self.level_locked(mission) {
            self.queued_play = None;
            self.last = self.strings.get("CMW_LOCKED_HELP").cloned().or_else(|| Some(mission_page::LOCKED_NOTE.to_string()));
            self.last_alert = true;
            return;
        }
        // The plan PLAY starts from needs the mission's list: one still being read (or not yet asked for) is waited for, and
        // the start is made when it comes, if nothing it was asked with changed (`run_queued_play`); a list whose reading
        // failed is asked for again
        let key = self.plan_key(mission);
        if !self.plan_flow.current(&key) {
            if self.plan_failed.as_deref() == Some(key.as_str()) {
                self.plan_failed = None;
            }
            let pick = self.plan_flow.holds(&key).then(|| self.chosen_file());
            self.queued_play = Some(Queued { mission: mission.to_string(), spec: self.spec(mission), pick, roster: self.roster_revision(), page: self.screen(), agreed });
            self.ensure_plans(mission);
            self.last = Some(WAITING.to_string());
            self.last_alert = false;
            return;
        }
        self.queued_play = None;
        match self.squad_plan(mission) {
            Ok(planned) => {
                // Orders this version cannot do are said before the start, and PLAY asks
                let words = self.skipped(planned.as_ref());
                if !words.is_empty() && agreed.as_ref() != Some(&words) {
                    return self.apply(Back::Ask(Ask::PlaySkipping(words)));
                }
                self.play_plan(ctx, mission, planned)
            }
            // Said as it is: nothing about the start itself is wrong
            Err(why) if why == super::launch_plan::CANNOT_SAVE => {
                self.last = Some(why);
                self.last_alert = true;
            }
            Err(why) => self.not_started(why),
        }
    }

    /// The file of the plan chosen in the list held (None: the mission's own, with no file, or nothing)
    fn chosen_file(&self) -> Option<PathBuf> {
        self.plan_flow.list.get(self.plan_flow.pick).and_then(|e| e.path.clone())
    }

    /// Starts `rr` walking the later level `viewer` names, with the people of the game `rr` plays itself (the folder
    /// this launcher was given is the later game's where it shows that list); `hunt`, with a Terrorist Hunt on it
    fn walk(&mut self, ctx: &egui::Context, viewer: super::run::ViewerSpec, hunt: bool) {
        if self.running.is_some() {
            return;
        }
        let game_dir = self.game_dir.clone().filter(|_| !self.later());
        let mut spec = LaunchSpec { viewer: Some(viewer), walk: true, game_dir, fullscreen: self.options.fullscreen, exit_after: self.options.return_to_launcher, ..Default::default() };
        if hunt {
            (spec.hunt, spec.difficulty, spec.observe, spec.terrorists) = (true, self.difficulty, self.observe, Some(self.terrorists));
        }
        self.launch(ctx, spec, None, None);
    }

    /// Starts `rr` for `mission` on another thread, which first writes the squad's plan `planned` (the window never waits for
    /// the disk) and keeps it as the plan last played once the game runs; what it does comes back in order (`Launch`)
    fn play_plan(&mut self, ctx: &egui::Context, mission: &str, planned: Option<Planned>) {
        // One start at a time: a second request in the same frame, or while the game runs, does nothing
        if self.running.is_some() {
            return;
        }
        if self.later() {
            let Some(viewer) = self.mission(mission).and_then(|m| m.viewer.clone()) else { return };
            let spec = LaunchSpec { viewer: Some(viewer), fullscreen: self.options.fullscreen, ..Default::default() };
            return self.launch(ctx, spec, None, None);
        }
        // On the recent list once the game has started (`game_started`), as it was started: HOME's START plays it again
        // from the launcher's own copy of the squad's plan
        let spec = self.spec(mission);
        let squad_plan = planned.as_ref().and_then(|p| super::recent::squad_file(&p.data, mission));
        let r = Recent { mission: mission.to_string(), difficulty: self.difficulty, kind: recent::kind_word(self.mode).to_string(), plan: self.chosen_file().map(|f| recent::absolute(&f)), squad_plan, observe: spec.observe, terrorists: spec.terrorists };
        self.launch(ctx, spec, planned, Some(r));
    }

    /// Starts `rr` on the game's planning for `mission` with the squad's plan `planned`
    fn plan_squad(&mut self, ctx: &egui::Context, mission: &str, planned: Planned) {
        let spec = self.spec(mission);
        let state = crate::shell::LauncherPlan { mission: spec.mission.clone(), difficulty: spec.difficulty, terrorists: spec.terrorists, watch: spec.observe, file: PathBuf::new() }.state();
        // The file, which the launch thread writes, goes on the end (`run::command_line`)
        let state = state.trim_end_matches(':').to_string();
        // Leaving planning ends the program, whatever the return option says: the launcher waits for it
        let spec = LaunchSpec { shell_return: Some(state), exit_after: true, ..spec };
        self.before_plan = self.last_launch.clone().map(|l| (l, self.last_planned.clone()));
        self.launch(ctx, spec, Some(planned), None);
    }

    /// The planning and what followed it have ended: what it left is in the draft, and a mission played is kept as a
    /// PLAY of it, for RESULTS, RETRY and HOME's START
    fn planned_back(&mut self, back: PlanReturn) {
        let handed = self.last_planned.take();
        if let Some(said) = &back.unread {
            if let Some(p) = &mut self.plan_tab.page {
                p.message = Some(said.clone());
            }
            self.publish_note = Some(said.clone());
        }
        let mission = self.last_launch.as_ref().map(|(spec, _)| spec.mission.clone());
        if let (Some(left), Some(handed), Some(mission)) = (&back.left, &handed, &mission) {
            // Men changed in the planning are the roster's
            if left.base.members != handed.plan.members {
                // Nobody is left off: MEN PER TEAM goes up to hold them
                if let Some(size) = self.opsgear.as_ref().map(|og| og.size_holding(&left.base.members)) {
                    if size > self.men {
                        self.set_men(size);
                    }
                }
                if let Some(og) = &mut self.opsgear {
                    og.put_roster(left.base.members.clone());
                }
            }
            // Left as it was handed over: nothing changes
            if handed.doc.as_ref() != Some(left) {
                self.plan_came_back(mission, handed.edit.unwrap_or(self.difficulty), handed.doc.as_ref(), left.clone());
            }
        }
        let data = self.data_dir();
        let ran = data.as_ref().is_some_and(|d| crate::results_file::read_last_for(d, self.launched_at, Some(&self.attempt)).is_some());
        let before = self.before_plan.take();
        let (Some(data), Some((spec, _)), Some(handed), true) = (data, self.last_launch.clone(), handed, ran) else {
            // Nothing was played: the last start is the one before
            self.start_kind = StartKind::Planning;
            (self.last_launch, self.last_planned) = match before {
                Some((launch, planned)) => (Some(launch), planned),
                None => (None, None),
            };
            return;
        };
        let play = LaunchSpec { shell_return: None, plan: None, exit_after: self.options.return_to_launcher, ..spec };
        let recent = Recent { mission: play.mission.clone(), difficulty: play.difficulty, kind: recent::kind_word(self.mode).to_string(), plan: self.chosen_file().map(|f| recent::absolute(&f)), squad_plan: back.squad_plan, observe: play.observe, terrorists: play.terrorists };
        self.last_launch = Some((play, Some(recent.clone())));
        let doc = back.left.or(handed.doc);
        let plan = doc.as_ref().map_or(handed.plan, |d| d.plain_plan());
        self.last_planned = Some(Planned { plan, data, doc, edit: None });
        self.pending_recent = Some(recent);
        self.game_started();
    }

    /// RETRY ACTION on the RESULTS page: the last start made again as it was made (a mission from the launcher as HOME's
    /// START plays it, from the squad's plan kept for it; a campaign mission from the same squad's plan, written again)
    fn retry_last(&mut self, ctx: &egui::Context) {
        match self.retry_start() {
            Some((was, Some(r), _)) => {
                let (spec, ask) = self.recent_spec(&r);
                // The same players at one screen
                let spec = LaunchSpec { couch: was.couch, backup: was.backup, ..spec };
                match ask {
                    None => self.launch(ctx, spec, None, Some(r)),
                    Some(why) => self.last = Some(why),
                }
            }
            Some((spec, None, planned)) => self.launch(ctx, spec, planned, None),
            None => self.last = Some("Nothing to retry: no game was started from here".to_string()),
        }
    }

    /// The start RETRY makes again: the one the RESULTS shown are of, else the last one made
    fn retry_start(&self) -> Option<(LaunchSpec, Option<Recent>, Option<Planned>)> {
        let shown = (self.screen == Screen::Results).then(|| self.results.start.clone()).flatten();
        shown.map(|s| (s.spec, s.recent, s.planned)).or_else(|| self.last_launch.clone().map(|(spec, recent)| (spec, recent, self.last_planned.clone())))
    }

    /// The recording `file` played back in rr
    fn watch_replay(&mut self, ctx: &egui::Context, file: &Path) {
        let spec = LaunchSpec { play: Some(file.to_path_buf()), game_dir: self.game_dir.clone(), fullscreen: self.options.fullscreen, exit_after: self.options.return_to_launcher, results_stats: self.options.results_stats, ..Default::default() };
        self.launch(ctx, spec, None, None);
    }

    /// The newest mission of the recent list that is not a training course: what START plays and CUSTOM MISSION's line
    /// names
    fn last_custom(&self) -> Option<&Recent> {
        self.recent.iter().find(|r| recent::kind_mode(&r.kind).or_else(|| mode_of(&self.catalog, &r.mission)) != Some(Mode::Training))
    }

    /// START's question answered yes: what is left of the last mission is started, and goes on the recent list as played
    fn start_fallback(&mut self, ctx: &egui::Context) {
        let Some((spec, played, asked, offered)) = self.fallback.take() else { return };
        // The plan offered is read again: one that changed or went since the question is not played, it is asked again
        let now = spec.plan.as_deref().and_then(readable_plan);
        if now != offered {
            return self.ask_start(asked, "The plan offered changed while the question was up. ");
        }
        // The mission's own plan: rr's as it is. A saved plan: a copy of what was offered is staged for the game
        let Some(text) = now else { return self.launch(ctx, spec, None, Some(played)) };
        let plan = crate::plan::parse(&String::from_utf8_lossy(&text));
        match (plan, self.data_dir()) {
            (Ok(plan), Some(data)) => self.launch(ctx, LaunchSpec { plan: None, ..spec }, Some(Planned { plan, data, doc: None, edit: None }), Some(played)),
            (Err(e), _) => self.not_started(format!("the plan offered could not be read: {e}")),
            (_, None) => self.not_started("No folder to keep the plan in".to_string()),
        }
    }

    /// START's question over what is left of `r`, its words after `lead`
    fn ask_start(&mut self, r: Recent, lead: &str) {
        let (spec, ask) = self.recent_spec(&r);
        let words = ask.unwrap_or_else(|| "Start the mission played last?".to_string());
        let offered = spec.plan.as_deref().and_then(readable_plan);
        let played = Recent { plan: spec.plan.clone(), squad_plan: None, ..r.clone() };
        self.fallback = Some((spec, played, r, offered));
        self.apply(Back::Ask(Ask::StartFallback(format!("{lead}{words}"))));
    }

    /// Plays the mission played last again, as HOME's START asks: as it was started, from the plans it kept
    fn play_last(&mut self, ctx: &egui::Context) {
        if self.running.is_some() {
            return;
        }
        // The mission list is complete only once the tables are read: START waits for it
        if self.tables_job.is_some() {
            return;
        }
        let Some(r) = self.last_custom().cloned() else { return };
        if self.mission(&r.mission).is_none() {
            let map = super::names::level_name(&r.mission, &r.mission, &self.strings, None).map;
            return self.not_started(format!("{map} is not in the mission list now (the mod it came from may be off)"));
        }
        match self.recent_spec(&r) {
            (spec, None) => self.launch(ctx, spec, None, Some(r)),
            // The exact squad or plan is gone: asked before what is left is used
            (_, Some(_)) => self.ask_start(r, ""),
        }
    }

    /// Starts `rr` with `spec` on another thread, which first writes the squad's plan `planned` (the window never waits
    /// for the disk) and, once the game runs, keeps it as the plan last played and as `recent`'s squad's plan; `recent`
    /// goes on the recent list then. What it does comes back in order (`Launch`)
    fn launch(&mut self, ctx: &egui::Context, spec: LaunchSpec, planned: Option<Planned>, recent: Option<Recent>) {
        if self.running.is_some() {
            return;
        }
        // the game reads the menus and the program's tables too: they are waited for
        if self.menus_job.is_some() || self.tables_job.is_some() {
            self.waiting_launch = Some((spec, planned, recent));
            self.last = Some(if self.menus_job.is_some() { WAITING_FOR_MENUS } else { WAITING_FOR_TABLES }.to_string());
            self.last_alert = false;
            return;
        }
        self.use_made();
        // A course's start says it is one, so that the game shows its name whole
        let spec = LaunchSpec { course: recent.as_ref().is_some_and(|r| recent::kind_mode(&r.kind) == Some(Mode::Training)), ..spec };
        // The launcher's own crosshair baked for the window the game starts in, the HUD's size and the mods now
        self.read_game_window(ctx);
        self.kenney_rebake();
        #[cfg(test)]
        self.specs.push(spec.clone());
        self.start_kind = StartKind::of(&spec);
        // A results file older than this start is an earlier game's
        self.launched_at = std::time::SystemTime::now();
        // The last start's reason for not joining is not this one's
        #[cfg(not(test))]
        if let Some(f) = crate::net::lan::why_file() {
            let _ = std::fs::remove_file(f);
        }
        self.last_launch = Some((spec.clone(), recent.clone()));
        self.last_planned = planned.clone();
        // This start's attempt: rr writes its results under it (see `results_file::ATTEMPT_VAR`); the last start's
        // pointer, if it is still there, goes
        if let Some(d) = self.data_dir() {
            crate::results_file::forget(&d, Some(&self.attempt));
        }
        self.attempt = new_attempt();
        let attempt = self.attempt.clone();
        let keep = recent.as_ref().and_then(|r| r.squad_plan.clone()).filter(|_| planned.is_some());
        self.pending_recent = recent;
        let (tx, rx) = mpsc::channel();
        let (rr, ctx2, mission) = (self.rr.clone(), ctx.clone(), spec.mission.clone());
        let launched_at = self.launched_at;
        #[cfg(test)]
        let hold = self.publish_hold.take();
        #[cfg(not(test))]
        let hold: Option<mpsc::Receiver<()>> = None;
        std::thread::spawn(move || {
            let mut spec = spec;
            let mut written = None;
            if let Some(Planned { plan, data, doc, .. }) = &planned {
                let made = match doc {
                    Some(doc) => super::launch_plan::write_launched_doc(doc, data, &mission),
                    None => super::launch_plan::write_launched(plan, data, &mission),
                };
                match made {
                    Ok(file) => {
                        spec.plan = Some(file.clone());
                        written = Some(file);
                    }
                    Err(why) => {
                        let _ = tx.send(Launch::Refused(why));
                        ctx2.request_repaint();
                        return;
                    }
                }
            }
            // The plan is the one last played only once the game is running: the window hears of the start first, then of
            // the plan last played (what could not be kept is said with how the game ended)
            let outcome = run::launch_with(&spec, &rr, &attempt, || {
                // The squad's plan kept for HOME's START, before the window hears the game runs
                if let (Some(file), Some(keep)) = (&written, &keep) {
                    // One that could not be kept stays named in its entry, its file missing: START asks before playing
                    // anything else
                    let _ = super::recent::keep_squad(file, keep);
                }
                let _ = tx.send(Launch::Started);
                ctx2.request_repaint();
                if let Some(hold) = &hold {
                    let _ = hold.recv();
                }
                if let Some(Planned { plan, data, doc, edit: None }) = &planned {
                    let kept = match doc {
                        Some(doc) => super::launch_plan::record_last_played_doc(doc, data),
                        None => super::launch_plan::record_last_played(plan, data),
                    };
                    let _ = tx.send(Launch::Published(kept.err()));
                    ctx2.request_repaint();
                }
            });
            // What planning left of the plan, before its file goes
            if let (Some(file), Some(Planned { data, doc: Some(doc), edit: Some(at), .. })) = (&written, &planned) {
                if matches!(outcome, Outcome::Finished { .. }) {
                    let mut unread = None;
                    let left = super::launch_plan::returned(doc, file).unwrap_or_else(|why| {
                        eprintln!("the edited plan was not read back: {why}");
                        let kept = super::launch_plan::keep_returned(file, data, &mission, *at).map_err(|e| eprintln!("what came back was not kept: {e}"));
                        unread = Some(unread_words(kept.ok().as_deref()));
                        None
                    });
                    // The mission played to its results: its plan kept for HOME's START, as PLAY keeps one
                    let squad_plan = crate::results_file::read_last_for(data, launched_at, Some(&attempt)).and_then(|_| {
                        let keep = super::recent::squad_file(data, &mission)?;
                        super::recent::keep_squad(file, &keep).ok().map(|()| keep)
                    });
                    let _ = tx.send(Launch::Planned(PlanReturn { left, unread, squad_plan }));
                }
            }
            // The squad's plan was this launch's own: the game that read it has ended, or never started (a plan START
            // was given is the launcher's kept one, and stays)
            if let Some(file) = &written {
                super::launch_plan::remove_launched(file);
            }
            let _ = tx.send(Launch::Ended(outcome));
            ctx2.request_repaint();
        });
        // The window stays, saying so, while the launch files are written and the game starts: it hides once the game runs
        // (`Launch::Started`), and comes back when the start fails
        self.running = Some(rx);
        // A picture run is not left beside the game
        (self.xframes, self.hudg.frames) = (None, None);
        // The game's windows take the controllers, and this window may draw no frame while it is hidden
        self.close_players_pads();
        self.hold_pictures();
        self.publish_note = None;
        self.last = Some("Starting…".to_string());
        self.last_alert = false;
    }

    /// Picks the mission `id`, showing its type (and its skill set, for a training course)
    fn go_to(&mut self, id: &str) {
        // The level's file as the catalog spells it (a name asked in another case is the same level)
        let id = &all(&self.catalog).find(|m| m.id == id).or_else(|| all(&self.catalog).find(|m| m.id.eq_ignore_ascii_case(id))).map_or_else(|| id.to_string(), |m| m.id.clone());
        if let Some(mode) = mode_of(&self.catalog, id) {
            self.mode = mode;
        }
        if let Some(set) = self.catalog.set_of(id) {
            self.set = set;
        }
        self.picked = Some(id.to_string());
    }

    /// The list's missions: the type's, or the skill set's courses for training
    fn shown(&self) -> Vec<&MissionRef> {
        if matches!(self.mode, Mode::Training | Mode::Later) {
            self.catalog.group(self.mode, self.set)
        } else {
            self.catalog.of(self.mode)
        }
    }

    fn missions(&self) -> Vec<&MissionRef> {
        let f = self.filter.to_lowercase();
        self.shown().into_iter().filter(|m| f.is_empty() || m.title.to_lowercase().contains(&f) || m.id.to_lowercase().contains(&f)).collect()
    }

    fn mission(&self, id: &str) -> Option<&MissionRef> {
        self.catalog.of(self.mode).into_iter().find(|m| m.id == id).or_else(|| all(&self.catalog).find(|m| m.id == id))
    }

    fn texture(&mut self, ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
        if !self.textures.contains_key(name) {
            let t = briefing::picture_rgba(&self.dp, name).map(|(w, h, px)| {
                let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
                ctx.load_texture(name, img, egui::TextureOptions::LINEAR)
            });
            self.textures.insert(name.to_string(), t);
        }
        self.textures.get(name).cloned().flatten()
    }

    /// The picture rr made of `mission`'s start, for a mission the game has no picture for: read
    /// from the cache folder, or asked for once (None until it is made, or when it cannot be)
    fn rendered(&mut self, ctx: &egui::Context, mission: &str) -> Option<egui::TextureHandle> {
        let key = format!("rr:{}", mission.to_lowercase());
        if let Some(t) = self.textures.get(&key) {
            return t.clone();
        }
        let dir = self.thumbs_dir()?;
        let file = thumbs::path_in(&dir, mission);
        if let Some((w, h, px)) = std::fs::read(&file).ok().and_then(|b| thumbs::decode(&b)) {
            let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
            let t = Some(ctx.load_texture(&key, img, egui::TextureOptions::LINEAR));
            self.textures.insert(key, t.clone());
            return t;
        }
        let (rr, game_dir, wake) = (self.rr.clone(), self.game_dir.clone(), ctx.clone());
        self.renderer.get_or_insert_with(|| Renderer::start(rr, game_dir, dir, move || wake.request_repaint())).ask(mission);
        None
    }

    /// No mission picture is started while a game started from here loads or runs
    fn hold_pictures(&self) {
        if let Some(r) = &self.renderer {
            r.hold(self.running.is_some());
        }
    }

    /// A mission's own picture, else the one rr made of it
    fn picture_of(&mut self, ctx: &egui::Context, m: &MissionRef) -> Option<egui::TextureHandle> {
        if m.mode == Mode::Later {
            return None;
        }
        match m.picture.as_deref() {
            Some(p) => self.texture(ctx, p),
            None => self.rendered(ctx, &m.id),
        }
    }

    fn briefing_of(&mut self, id: &str) -> Option<Briefing> {
        if self.briefing.as_ref().map(|((m, d), _)| (m.as_str(), *d)) != Some((id, self.difficulty)) {
            self.briefing = Some(((id.to_string(), self.difficulty), briefing::load(&self.dp, &self.strings, id, self.difficulty, &[])));
        }
        self.briefing.as_ref().and_then(|(_, b)| b.clone())
    }

    fn difficulty_name(&self, d: Difficulty) -> String {
        self.difficulties.iter().find(|(x, _)| *x == d).map(|(_, n)| n.clone()).unwrap_or_default()
    }

    fn mode_word(&self, mode: Mode) -> String {
        self.modes.iter().find(|(m, _)| *m == mode).map(|(_, n)| n.clone()).unwrap_or_default()
    }

    fn style(&mut self, ctx: &egui::Context) {
        if self.styled {
            return;
        }
        self.styled = true;
        let mut v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.extreme_bg_color = RAISED;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = SELECTED;
        v.selection.stroke = egui::Stroke::new(2.0, ACCENT);
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, DIM);
        v.widgets.hovered.weak_bg_fill = SELECTED;
        v.widgets.active.weak_bg_fill = SELECTED;
        ctx.set_visuals(v);
        ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = Vec2::new(8.0, 6.0);
            s.spacing.button_padding = Vec2::new(12.0, 6.0);
            s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
            s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(15.0));
            s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(28.0));
            s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
        });
    }

    /// Up and down pick in the list, Enter plays, Esc clears the search (then the pick)
    fn keys(&mut self, ctx: &egui::Context) {
        let ids: Vec<String> = self.missions().iter().map(|m| m.id.clone()).collect();
        if !ids.is_empty() {
            self.picked = reconcile_pick(self.picked.as_deref(), &ids);
        }
        let (enter, up, down, esc) = mission_keys(ctx, &self.pad_acts.clone(), self.typed_before);
        if self.later_controls(ctx, enter, up, down, esc) {
            return;
        }
        if up || down {
            let at = self.picked.as_ref().and_then(|p| ids.iter().position(|i| i == p));
            let next = match (at, down) {
                (None, _) => 0,
                (Some(i), true) => (i + 1).min(ids.len().saturating_sub(1)),
                (Some(i), false) => i.saturating_sub(1),
            };
            self.picked = ids.get(next).cloned();
            // The arrows worked the mission list: the keyboard is the list's again, and the next fresh Enter plays its pick
            if self.picked.is_some() {
                self.native_taken = false;
            }
        }
        // Esc clears the search first, then goes back (`flow::back`)
        if esc && self.filter.is_empty() {
            self.go_back();
            return;
        }
        if esc {
            self.filter.clear();
        }
        // Only a pick the list shows is played
        if enter && self.enter_ok {
            if let Some(m) = self.picked.clone().filter(|m| ids.contains(m)) {
                self.play(ctx, &m);
            }
        }
    }

    fn save_options(&mut self) {
        if let Some(Err(e)) = self.options_file().map(|p| options::save(&p, &self.options)) {
            self.last = Some(format!("The options were not saved: {e}"));
            self.last_alert = true;
        }
    }

    /// MEN PER TEAM as the game saved it (its own options change it too): the roster's teams take it. MORE HUNT TERRORISTS
    /// with it
    fn reread_men(&mut self) {
        self.hunt_uncapped = hunt_uncapped(&self.config);
        self.menu_music = menu_music_level(&self.config);
        let Some(size) = crate::config::saved_value(&self.config, "team_size").map(|v| crate::plan::size_of_setting(&v)) else { return };
        if size == self.men {
            return;
        }
        self.men = size;
        // A training course's roster keeps its four places a team
        let course = self.campaign_session.is_none() && self.custom_gear.is_some();
        let own = self.custom_gear.as_mut().and_then(Option::as_mut);
        for og in own.into_iter().chain(self.opsgear.as_mut().filter(|_| !course)) {
            og.set_team_size(size);
        }
    }

    /// The folder rr's pictures of this game's levels are kept in
    fn thumbs_dir(&self) -> Option<PathBuf> {
        thumbs::dir().map(|d| thumbs::set_dir(&d, &self.dp.roots))
    }

    fn modes_column(&mut self, ui: &mut egui::Ui) {
        // The foot first, at the column's bottom: what is drawn above it gets only the room left (a scroll when it is
        // more), so nothing runs under the switches
        let whole = ui.max_rect();
        let foot = ui.scope_builder(egui::UiBuilder::new().max_rect(whole).layout(egui::Layout::bottom_up(egui::Align::LEFT)), |ui| self.modes_foot(ui)).response.rect;
        let above = egui::Rect::from_min_max(whole.min, egui::pos2(whole.max.x, foot.top()));
        let mut recent_rect = egui::Rect::NOTHING;
        ui.scope_builder(egui::UiBuilder::new().max_rect(above), |ui| {
            let out = egui::ScrollArea::vertical().id_salt("modes-column").auto_shrink([false, true]).show(ui, |ui| {
                // What of the list shows: the part inside the scroll's window
                recent_rect = self.modes_top(ui).intersect(ui.clip_rect());
            });
            crate::launcher::mouse::scroll_area(ui.ctx(), &out);
        });
        #[cfg(test)]
        {
            self.sidebar_rects = (recent_rect, foot);
        }
        #[cfg(not(test))]
        let _ = (recent_rect, foot);
    }

    /// The column's top: the title, the flow's pages, the types (a later game's packs under its list) and the recent list,
    /// whose rectangle it gives (none when it is not shown)
    fn modes_top(&mut self, ui: &mut egui::Ui) -> egui::Rect {
        ui.add_space(20.0);
        ui.label(RichText::new("OPEN-RSE").size(20.0).strong());
        ui.add_space(22.0);
        // The two screens beside the missions: the operators and their gear
        if !self.later() {
            for page in [Page::Operators, Page::Gear] {
                if row_button(ui, false, page.word(), "").clicked() {
                    self.go(Screen::Flow(page));
                }
            }
            ui.add_space(14.0);
        }
        for (mode, label) in self.modes.clone() {
            let n = self.catalog.of(mode).len();
            let on = self.mode == mode;
            if row_button(ui, on && self.screen == Screen::Flow(Page::Mission), &label, &n.to_string()).clicked() {
                self.choose_type(mode);
            }
            // A later game's list opens on its packs (TRAINING's skill sets are on its own page)
            if mode == Mode::Later && on && !matches!(self.screen, Screen::Options(_)) {
                let out = egui::ScrollArea::vertical().id_salt("mission-packs").show(ui, |ui: &mut egui::Ui| {
                    for (k, (name, courses)) in self.catalog.groups(mode).iter().enumerate() {
                        if sub_row(ui, self.set == k, name, &courses.len().to_string()).clicked() {
                            self.set = k;
                            self.filter.clear();
                            self.picked = None;
                        }
                    }
                });
                crate::launcher::mouse::scroll_area(ui.ctx(), &out);
            }
        }
        // Not on OPTIONS: the mission behind it is not changed from there
        let mut recent_rect = egui::Rect::NOTHING;
        if !self.recent.is_empty() && !matches!(self.screen, Screen::Options(_)) {
            recent_rect = ui.scope(|ui| {
                ui.add_space(24.0);
                ui.label(RichText::new("RECENT").small().strong().color(DIM));
                ui.add_space(4.0);
                for r in self.recent.clone() {
                    let title = self.mission(&r.mission).map(|m| m.title.clone()).unwrap_or_else(|| r.mission.clone());
                    let text = format!("{title} · {}", self.difficulty_name(r.difficulty));
                    if ui.add(egui::Label::new(RichText::new(text).color(DIM)).sense(egui::Sense::click()).truncate()).clicked() {
                        self.go_to(&r.mission);
                        self.difficulty = r.difficulty;
                    }
                }
            }).response.rect;
        }
        recent_rect
    }

    /// The column's foot, laid out from the bottom up: Campaign, Crosshair and the keys' line (a later game's list: its
    /// keys; the start options are OPTIONS' own)
    fn modes_foot(&mut self, ui: &mut egui::Ui) {
        let later = self.later();
        ui.add_space(16.0);
        if later {
            self.later_prompts(ui);
            return;
        }
        ui.label(RichText::new("Up/Down pick    Enter play    Esc clear").small().color(DIM));
        ui.add_space(12.0);
        let set = crosshair::set_label(&self.reticle_set).to_string();
        if row_button(ui, false, "Crosshair", &set).clicked() {
            self.open_options(flow::CROSSHAIR_GROUP);
        }
        if row_button(ui, self.screen == Screen::Campaign, "Campaign", "").clicked() {
            self.sidebar_campaign();
        }
    }

    /// The answer yes to `Ask::SwitchType`: the changed mission is left (the squad, kits and plan stay as they are, and
    /// are the flow's start from now on), MISSION shows the type `mode`
    fn switch_type(&mut self, mode: Mode) {
        self.show_type(mode);
        self.flow_mark = Some((self.roster_revision(), self.plan_choices));
    }

    /// The sidebar's Campaign button
    fn sidebar_campaign(&mut self) {
        // On CAMPAIGN it is the page shown: nothing to open
        if self.screen != Screen::Campaign {
            self.open_campaigns();
        }
    }

    /// A mission type's row in the sidebar: the mission flow's MISSION page on that type
    fn choose_type(&mut self, mode: Mode) {
        // From OPTIONS over a changed mission, another type abandons it: asked first, changed only after a yes
        if self.mode != mode && matches!(self.screen, Screen::Options(_)) && self.dirty() {
            return self.apply(Back::Ask(Ask::SwitchType(mode)));
        }
        self.show_type(mode);
    }

    /// MISSION on the type `mode` (the pick kept when it is one of the type's)
    fn show_type(&mut self, mode: Mode) {
        // A type chosen by hand (or confirmed) is CUSTOM MISSION's from now on: TRAINING's route has nothing to put back
        if self.mode != mode {
            self.before_training = None;
        }
        let on = self.mode == mode;
        self.custom_mission();
        if !on {
            self.mode = mode;
            self.filter.clear();
            if self.picked.as_deref().is_some_and(|p| !self.catalog.pick_matches_mode(p, mode)) {
                self.picked = None;
            }
        }
    }

    /// The later list's keys at the column's foot, each clickable: B (Esc) Quit, A (Enter) Play, O Options
    fn later_prompts(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let size = ctx.content_rect().size();
        let u = super::ops_layout::unit([size.x, size.y]);
        let font = egui::TextStyle::Small.resolve(ui.style());
        let gap = ui.spacing().item_spacing.x;
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), super::prompts::KEYCAP_H * u), egui::Sense::hover());
        let set = self.prompt_set();
        let addons = crate::portable::addons_of(&self.rr);
        let face = self.face.get_or_insert_with(|| super::bitmap_text::Typeface::new(self.dp.clone()));
        let glyphs = self.glyphs.get_or_insert_with(|| super::prompts::Glyphs::new(&addons));
        let cx = super::draw::Cx { p: ui.painter().clone(), u, origin: egui::Vec2::ZERO, ctx: ctx.clone() };
        let ink = super::draw::Ink { cx: &cx, face };
        use super::focus::Action;
        let mut x = row.left();
        let mut used = None;
        let items: &[(Action, &str)] = &[(Action::Back, "Quit"), (Action::Confirm, "Play"), (Action::Options, "Options")];
        for &(act, label) in items {
            let kw = super::prompts::draw(&ink, glyphs, set, egui::Pos2::new(x, row.top()), act, super::input::binding(act).label, false);
            let g = ui.painter().layout_no_wrap(label.to_string(), font.clone(), DIM);
            let w = kw + gap + g.size().x;
            ui.painter().galley(egui::Pos2::new(x + kw + gap, row.center().y - g.size().y / 2.0), g, DIM);
            let hit = egui::Rect::from_min_size(egui::Pos2::new(x, row.top()), Vec2::new(w, row.height()));
            if ui.interact(hit, egui::Id::new(("later-prompt", label)), egui::Sense::click()).clicked() {
                used = Some(act);
            }
            x += w + gap * 2.0;
        }
        match used {
            Some(Action::Back) => self.go_back(),
            Some(Action::Options) => self.open_options(flow::FIRST_GROUP),
            Some(_) => {
                if let Some(m) = self.picked.clone() {
                    self.play(&ctx, &m);
                }
            }
            None => {}
        }
    }

    /// Saves `set` as the game's reticle set (rr reads it at its next start)
    fn choose_set(&mut self, set: &str) {
        // This choice is the latest: one made before it is not put over it
        self.xpage.made = None;
        let result = self.config.clone().and_then(|path| crate::config::set_values(&path, &[("reticle_set", set)]));
        match result {
            Ok(()) => {
                self.reticle_set = set.to_string();
                self.crosshair_note = None;
            }
            Err(e) => self.crosshair_note = Some(e),
        }
    }

    /// Makes the Kenney set from `shape` with the choices made, and chooses it: from its vectors, baked for the game's
    /// window, else from its PNG file
    fn choose_shape(&mut self, shape: &super::kenney::Entry) {
        let list = self.dp.find("kit/reticules.txt").and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
        let Some(list) = list else {
            self.crosshair_note = Some("The game's reticle list (kit/reticules.txt) was not found.".to_string());
            return;
        };
        let size = crosshair::SIZES[self.shape_size].1;
        let colour = self.kenney_look().colour;
        // Written to the engine's data folder, never into the user's install
        let Some(ours) = self.our_sets() else {
            self.crosshair_note = Some("No user data folder to keep the crosshair in (HOME is not set).".to_string());
            return;
        };
        let (look, bake, markers) = (self.kenney_look(), self.kenney_bake(), self.shape_markers);
        let mut save = self.set_saver(crosshair::SET);
        let written = match &shape.source {
            super::kenney::Source::Png(path) => crosshair::write_set(&ours, &list, path, size, colour, markers, &mut save),
            super::kenney::Source::Vector(v) => match bake {
                Some(bake) => crosshair::write_vector_set(&ours, &list, v, &look, bake, &mut save),
                None => Err(anyhow::anyhow!("the game's screen size is not known yet")),
            },
        };
        match written {
            Ok(()) => self.now_uses(crosshair::SET),
            Err(e) => self.crosshair_note = Some(format!("Could not make the crosshair: {e:#}.")),
        }
    }

    fn list_column(&mut self, ui: &mut egui::Ui) {
        ui.add_space(16.0);
        let find = egui::TextEdit::singleline(&mut self.filter).hint_text("Find a mission…").desired_width(f32::INFINITY).margin(Vec2::new(10.0, 8.0));
        ui.add(find);
        ui.add_space(8.0);
        let list: Vec<MissionRef> = self.missions().into_iter().cloned().collect();
        self.list_rows.clear();
        if list.is_empty() {
            ui.label(RichText::new("No mission matches.").color(DIM));
            return;
        }
        let ctx = ui.ctx().clone();
        let moved = ctx.input(|i| i.key_pressed(egui::Key::ArrowUp) || i.key_pressed(egui::Key::ArrowDown));
        let mut chosen = None;
        let mut start = None;
        let out = egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW_H, list.len(), |ui, range| {
            for m in &list[range] {
                let on = self.picked.as_deref() == Some(m.id.as_str());
                let thumb = self.picture_of(&ctx, m);
                let kind = self.mode_word(m.mode);
                let r = mission_row(ui, on, &m.title, &kind, thumb.as_ref());
                self.list_ids.insert(r.id);
                self.list_rows.insert(r.id, m.id.clone());
                if on && moved {
                    r.scroll_to_me(None);
                }
                if r.clicked() {
                    chosen = Some(m.id.clone());
                }
                if r.double_clicked() {
                    start = Some(m.id.clone());
                }
            }
        });
        crate::launcher::mouse::scroll_area(ui.ctx(), &out);
        if let Some(c) = chosen {
            self.picked = Some(c);
        }
        if let Some(s) = start {
            self.play(&ctx, &s);
        }
    }

    fn detail_column(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(m) = self.picked.clone().and_then(|id| self.mission(&id).cloned()) else {
            ui.centered_and_justified(|ui| ui.label(RichText::new("Pick a mission").size(18.0).color(DIM)));
            return;
        };
        if m.mode == Mode::Later {
            ui.add_space(24.0);
            ui.label(RichText::new(&m.title).heading().strong());
            ui.label(RichText::new(&m.id).color(DIM));
            ui.add_space(12.0);
            if let Some(viewer) = &m.viewer {
                if let Some(name) = viewer.map.file_name() {
                    ui.label(name.to_string_lossy());
                }
                if ctx.input(|i| i.pointer.any_pressed()) {
                    self.later_ring = None;
                }
                let open = ui.button("Open map viewer");
                self.ring_on(ui, LaterControl::Viewer, open.rect);
                if open.clicked() {
                    self.play(&ctx, &m.id);
                }
                ui.add_space(12.0);
                let walk = ui.checkbox(&mut self.options.walk_later_levels, "Walk these maps (in progress)");
                self.ring_on(ui, LaterControl::WalkSetting, walk.rect);
                if walk.changed() {
                    self.save_options();
                }
                if self.options.walk_later_levels {
                    let (why_walk, why_hunt) = self.later_refusals(&viewer);
                    ui.horizontal(|ui| {
                        let walk = ui.add_enabled(why_walk.is_none(), egui::Button::new("Walk"));
                        self.ring_on(ui, LaterControl::Walk, walk.rect);
                        if walk.clicked() {
                            self.walk(&ctx, viewer.clone(), false);
                        }
                        let hunt = ui.add_enabled(why_hunt.is_none(), egui::Button::new("Terrorist Hunt"));
                        self.later_hunt_button = Some(hunt.id);
                        self.ring_on(ui, LaterControl::Hunt, hunt.rect);
                        if hunt.clicked() {
                            self.walk(&ctx, viewer.clone(), true);
                        }
                    });
                    // A level that cannot be walked or hunted on says why, and its button is greyed
                    if let Some(why) = why_walk.as_ref().or(why_hunt.as_ref()) {
                        ui.label(RichText::new(why).color(DIM));
                    }
                    if why_hunt.is_none() {
                        ui.add_space(12.0);
                        ui.label(RichText::new("Terrorist Hunt is played by Rogue Spear's rules.").color(DIM));
                        ui.label(RichText::new("DIFFICULTY").small().strong().color(DIM));
                        let row = ui.horizontal(|ui| self.difficulty_buttons(ui, &ctx));
                        self.ring_on(ui, LaterControl::Difficulty, row.response.rect);
                        let watch = self.watch_box(ui, &ctx);
                        self.ring_on(ui, LaterControl::Watch, watch);
                        let slider = self.terrorist_slider(ui, &ctx);
                        self.ring_on(ui, LaterControl::Terrorists, slider);
                    }
                }
            } else {
                ui.label(RichText::new("Map file could not be resolved.").color(DIM));
            }
            if let Some(last) = &self.last {
                ui.label(RichText::new(last).color(DIM));
            }
            return;
        }
        let b = self.briefing_of(&m.id);
        // The bottom bar first, so the pictures and the briefing take what is left
        egui::Panel::bottom("play").show_separator_line(false).frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 16))).show_inside(ui, |ui| {
            self.options(ui, &ctx, &m);
        });
        let full = ui.available_width();
        // The main picture, then beside it the second mission picture and the recon pictures
        let pics: Vec<String> = match &b {
            Some(b) => b.pictures.iter().take(2).chain(b.recon.iter()).cloned().collect(),
            None => m.picture.iter().cloned().collect(),
        };
        let main = match pics.first() {
            Some(p) => self.texture(&ctx, p),
            None => self.rendered(&ctx, &m.id),
        };
        let pic_h = (ui.available_height() * 0.55).min(full * 0.75);
        let pic_w = pic_h * 4.0 / 3.0;
        let side_w = (full - pic_w - 20.0).max(0.0);
        ui.add_space(24.0);
        ui.horizontal_top(|ui| {
            match &main {
                Some(t) => {
                    ui.add(egui::Image::new(t).fit_to_exact_size(Vec2::new(pic_w, pic_h)).corner_radius(6.0));
                }
                None => {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(pic_w, pic_h), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 6.0, RAISED);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "No picture", egui::FontId::proportional(15.0), DIM);
                }
            }
            if side_w >= SIDE_MIN {
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    let mut left = pic_h;
                    let draw_w = side_w.min(pic_w * 0.6);
                    for p in pics.iter().skip(1) {
                        let Some(t) = self.texture(&ctx, p) else { continue };
                        let [w, h] = t.size();
                        let draw_h = draw_w * h as f32 / w.max(1) as f32;
                        if draw_h > left {
                            continue;
                        }
                        ui.add(egui::Image::new(&t).fit_to_exact_size(Vec2::new(draw_w, draw_h)).corner_radius(4.0));
                        left -= draw_h + 8.0;
                    }
                });
            }
        });
        ui.add_space(18.0);
        ui.label(RichText::new(&m.title).heading().strong());
        let mut meta = vec![self.mode_word(m.mode).to_uppercase()];
        if let Some(b) = &b {
            meta.extend(b.keys_text[1..].iter().filter(|s| !s.is_empty()).cloned());
        }
        meta.push(m.id.clone());
        ui.label(RichText::new(meta.join("   ·   ")).color(DIM));
        ui.add_space(12.0);
        let out = egui::ScrollArea::vertical().id_salt("brief").auto_shrink([false, false]).show(ui, |ui| match &b {
            Some(b) if b.briefs.iter().all(|x| x.text.is_empty()) => {
                ui.label(RichText::new("No briefing text for this mission.").color(DIM));
            }
            None => {
                ui.label(RichText::new("No briefing for this mission.").color(DIM));
            }
            Some(b) => {
                let briefs: Vec<_> = b.briefs.iter().filter(|x| !x.text.is_empty()).collect();
                if full >= pic_w * 2.0 && briefs.len() >= 2 {
                    ui.columns(2, |cols| {
                        for (i, br) in briefs.iter().enumerate() {
                            brief_block(&mut cols[i % 2], &br.label, &br.text);
                        }
                    });
                } else {
                    for br in briefs {
                        brief_block(ui, &br.label, &br.text);
                    }
                }
            }
        });
        crate::launcher::mouse::scroll_area(ui.ctx(), &out);
    }

    /// The PLAN choice: the mission's own plan, the last played and the saved ones, one row each. A row takes the focus
    /// from the keyboard (Tab) or the pad (X), then up and down move, Confirm (Enter, A) chooses, Back leaves
    fn plan_rows(&mut self, ui: &mut egui::Ui, mission: &str) {
        self.ensure_plans(mission);
        // The mission's own plan alone is no choice; the list of another mission (the next one is being read) is not shown
        if self.plan_flow.list.len() < 2 || !self.plan_flow.holds(&self.plan_key(mission)) {
            return;
        }
        ui.label(RichText::new("PLAN").small().strong().color(DIM));
        let (pick, cursor) = (self.plan_flow.pick, self.plan_flow.cursor);
        let ring = plan_flow::focused_row(ui.ctx().memory(|m| m.focused()), &self.plan_flow.list).is_some();
        let mut chosen = None;
        let fresh = ui.ctx().input(|i| i.pointer.any_released() || i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter | egui::Key::Space, pressed: true, repeat: false, .. })));
        let out = egui::ScrollArea::vertical().id_salt("plans").max_height(PLAN_LIST_H).auto_shrink([false, true]).show(ui, |ui| {
            for (i, e) in self.plan_flow.list.iter().enumerate() {
                let (label, right) = match (&e.plan, e.kind) {
                    (Err(why), k) if k != Kind::Default || e.path.is_some() => (e.name.clone(), format!("cannot be used: {why}")),
                    (_, Kind::Default) => (e.name.clone(), if e.plan.is_ok() { e.summary() } else { String::new() }),
                    // A plan of another kind of mission came with the game: its date says nothing
                    (_, Kind::Map) => (e.name.clone(), e.summary()),
                    (_, _) => {
                        let when = e.modified.map(plan_pick::date_text).unwrap_or_default();
                        (e.name.clone(), format!("{}  ·  {when}", e.summary()))
                    }
                };
                let r = ui.add_enabled_ui(e.usable(), |ui| plan_row(ui, plan_flow::row_id(&self.plan_flow.list, i), pick == i, ring && cursor == i, &label, &right)).inner;
                if ring && cursor == i && self.plan_scroll {
                    r.scroll_to_me(None);
                }
                // A click, or a fresh press of Enter or Space: a held key's repeats choose nothing
                if r.clicked() && fresh {
                    chosen = Some(i);
                }
            }
        });
        crate::launcher::mouse::scroll_area(ui.ctx(), &out);
        self.plan_scroll = false;
        if let Some(i) = chosen.filter(|_| !self.plan_rehomed) {
            self.plan_flow.cursor = i;
            self.choose_plan(i);
        }
        ui.add_space(8.0);
    }

    fn difficulty_buttons(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        for (i, (d, name)) in self.difficulties.clone().into_iter().enumerate() {
            let on = self.difficulty == d;
            let text = RichText::new(name).color(if on { ON_ACCENT } else { TEXT });
            let text = if on { text.strong() } else { text };
            // Ids that do not depend on what else is drawn (the plan list above comes and goes), so the focus stays on them
            let button = ui.push_id(("difficulty", i), |ui| ui.add(egui::Button::new(text).fill(if on { ACCENT } else { RAISED }).min_size(Vec2::new(110.0, 34.0)))).inner;
            ops_gear::native_control(ctx, button.id, "difficulty");
            if button.clicked() {
                self.difficulty = d;
            }
        }
    }

    fn watch_box(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> egui::Rect {
        let watch = ui.push_id("watch", |ui| ui.checkbox(&mut self.observe, "Watch mode")).inner.on_hover_text("Watch the mission played by the AI instead of playing it yourself");
        ops_gear::native_control(ctx, watch.id, "watch");
        watch.rect
    }

    fn terrorist_slider(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> egui::Rect {
        let (least, most) = (crate::shell::TERRORISTS.0, self.slider_most());
        let slider = ui.push_id("terrorists", |ui| ui.add(egui::Slider::new(&mut self.terrorists, least..=most).text("Terrorists"))).inner;
        ops_gear::native_control(ctx, slider.id, "terrorists");
        slider.rect
    }

    /// Another mission's page is opened
    fn refusals_follow_pick(&mut self) {
        if self.refused_for != self.picked {
            if self.refused_for.is_some() {
                self.forget_refusals();
            }
            self.refused_for = self.picked.clone();
        }
    }

    /// The later maps' refusals are worked out again when a mission's page is next shown: what they go by may have
    /// changed since
    fn forget_refusals(&mut self) {
        self.walk_refusals.clear();
        self.hunt_refusals.clear();
        self.no_hunt_roster = None;
    }

    /// Why the later map at `map` cannot be walked, and why it cannot be hunted on, each read once while its page is open
    fn later_refusals(&mut self, viewer: &super::run::ViewerSpec) -> (Option<String>, Option<String>) {
        // (A click in the list picks the mission in the same frame its page is drawn)
        self.refusals_follow_pick();
        let walk = self.walk_refusals.entry(viewer.map.clone()).or_insert_with(|| crate::rse::level::walk_refusal_of(&viewer.map)).clone();
        if !self.hunt_refusals.contains_key(&viewer.mission) {
            let none = self.no_hunt_roster();
            let why = crate::rse::level::hunt_refusal_of(&viewer.map, &viewer.install.join(&viewer.mission), none);
            self.hunt_refusals.insert(viewer.mission.clone(), why);
        }
        (walk, self.hunt_refusals[&viewer.mission].clone())
    }

    /// Whether the `rr` this launcher starts on a later map, which is given no `--game-dir`, finds no hunt roster
    fn no_hunt_roster(&mut self) -> bool {
        let config = &self.config;
        *self.no_hunt_roster.get_or_insert_with(|| {
            let saved = config.as_ref().ok().and_then(|p| crate::config::saved_game_dir(p));
            let install = crate::gamedata::find_install(None, saved.as_deref()).ok().flatten();
            crate::mission::hunt_roster_of(install.as_deref()).is_empty()
        })
    }

    /// The most terrorists the slider offers: the menu's, or with MORE HUNT TERRORISTS as many as the engine starts
    fn slider_most(&self) -> u32 {
        if self.hunt_uncapped { crate::mission::HUNT_MOST as u32 } else { crate::shell::TERRORISTS.1 }
    }

    /// The frame round the later page's control the pad or the keys are on
    fn ring_on(&self, ui: &egui::Ui, control: LaterControl, rect: egui::Rect) {
        if self.later_ring == Some(control as usize) && self.later_ring_of == self.picked {
            ui.painter().rect_stroke(rect.expand(3.0), 4.0, egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Outside);
        }
    }

    /// The pad and the keys on a later map's controls: Right goes into them from the mission list, Up and Down move
    /// between them, Confirm presses one, Left and Right set a value, Back (or Left elsewhere) returns to the list.
    /// Whether this frame's input was theirs
    fn later_controls(&mut self, ctx: &egui::Context, enter: bool, up: bool, down: bool, esc: bool) -> bool {
        use super::focus::{Action, Dir};
        self.refusals_follow_pick();
        let row = self.picked.as_deref().and_then(|p| self.mission(p)).filter(|m| m.mode == Mode::Later).map(|m| (m.id.clone(), m.viewer.clone()));
        let Some((id, Some(viewer))) = row.filter(|_| !ops_gear::typing(ctx) && !self.typed_before) else {
            self.later_ring = None;
            return false;
        };
        let keys = ctx.input(|i| super::input::key_actions(&i.events));
        let has = |a: Action| self.pad_acts.contains(&a) || keys.contains(&a);
        let (left, right) = (has(Action::Move(Dir::Left)), has(Action::Move(Dir::Right)));
        let Some(at) = self.later_ring.filter(|_| self.later_ring_of.as_ref() == Some(&id)) else {
            self.later_ring = None;
            if right {
                (self.later_ring, self.later_ring_of) = (Some(0), Some(id.clone()));
            }
            return right;
        };
        let (why_walk, why_hunt) = if self.options.walk_later_levels { self.later_refusals(&viewer) } else { (None, None) };
        let last = match (self.options.walk_later_levels, &why_hunt) {
            (false, _) => LaterControl::WalkSetting,
            (true, Some(_)) => LaterControl::Hunt,
            (true, None) => LaterControl::Terrorists,
        } as usize;
        if up {
            self.later_ring = Some(at.saturating_sub(1));
        }
        if down {
            self.later_ring = Some((at + 1).min(last));
        }
        // Past the last control (the page has lost some since) there is none
        let control = (at <= last).then(|| LaterControl::ALL[at]);
        let step: i32 = i32::from(right) - i32::from(left);
        match control {
            _ if esc => self.later_ring = None,
            Some(LaterControl::Difficulty) if step != 0 => {
                let now = self.difficulties.iter().position(|(d, _)| *d == self.difficulty).unwrap_or(0);
                let next = now.saturating_add_signed(step as isize).min(self.difficulties.len().saturating_sub(1));
                if let Some((d, _)) = self.difficulties.get(next) {
                    self.difficulty = *d;
                }
            }
            Some(LaterControl::Terrorists) if step != 0 => {
                let (least, most) = (crate::shell::TERRORISTS.0, self.slider_most());
                self.terrorists = self.terrorists.saturating_add_signed(step).clamp(least, most);
            }
            _ if left => self.later_ring = None,
            Some(LaterControl::Viewer) if enter => self.play(ctx, &id),
            Some(LaterControl::WalkSetting) if enter => {
                self.options.walk_later_levels = !self.options.walk_later_levels;
                self.save_options();
            }
            Some(LaterControl::Walk) if enter && why_walk.is_none() => self.walk(ctx, viewer, false),
            Some(LaterControl::Hunt) if enter && why_hunt.is_none() => self.walk(ctx, viewer, true),
            Some(LaterControl::Watch) if enter => self.observe = !self.observe,
            _ => {}
        }
        true
    }

    fn options(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, m: &MissionRef) {
        self.plan_rows(ui, &m.id);
        ui.label(RichText::new("DIFFICULTY").small().strong().color(DIM));
        ui.horizontal(|ui| {
            self.difficulty_buttons(ui, ctx);
            ui.add_space(24.0);
            self.watch_box(ui, ctx);
            if m.mode.takes_terrorists(&self.exe) {
                ui.add_space(24.0);
                self.terrorist_slider(ui, ctx);
            }
        });
        ui.add_space(12.0);
        let label = format!("PLAY    {}  ·  {}", m.title, self.difficulty_name(self.difficulty));
        let play = egui::Button::new(RichText::new(label).size(20.0).strong().color(ON_ACCENT)).fill(ACCENT).corner_radius(8.0);
        let play = ui.push_id("play", |ui| ui.add_sized(Vec2::new(ui.available_width(), 64.0), play)).inner;
        ops_gear::native_control(ctx, play.id, "play");
        if play.clicked() {
            self.play(ctx, &m.id);
        }
        ui.horizontal(|ui| {
            if let Some(last) = &self.last {
                ui.label(RichText::new(last).color(DIM));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("Enter to play").small().color(DIM));
            });
        });
    }
}

/// A later map's controls, in the order the pad and the keys go through them
#[derive(Clone, Copy)]
enum LaterControl {
    Viewer,
    WalkSetting,
    Walk,
    Hunt,
    Difficulty,
    Watch,
    Terrorists,
}

impl LaterControl {
    const ALL: [LaterControl; 7] = [Self::Viewer, Self::WalkSetting, Self::Walk, Self::Hunt, Self::Difficulty, Self::Watch, Self::Terrorists];
}

/// Whether `f` is a regular file that can be opened
fn readable_file(f: &Path) -> bool {
    f.is_file() && std::fs::File::open(f).is_ok()
}

/// The bytes of the plan file `f` when it is a regular file that reads as a plan
fn readable_plan(f: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(f).ok().filter(|_| f.is_file())?;
    crate::plan::parse(&String::from_utf8_lossy(&bytes)).ok().map(|_| bytes)
}

/// A word of the string table `strings`: the launcher's own (`flow::own_word`) when the table has not the key, else the key
fn table_word(strings: &HashMap<String, String>, key: &str) -> String {
    strings.get(key).cloned().or_else(|| flow::own_word(key).map(str::to_string)).unwrap_or_else(|| key.to_string())
}


/// A LONE WOLF or TERRORIST HUNT entered from the campaign screen: the custom mission it opened, its type, and the
/// campaign mission's five default kits (planning.md 11.14.3)
#[derive(Clone, Debug, PartialEq)]
pub(super) struct HuntKits {
    pub id: String,
    pub mode: Mode,
    pub kits: Vec<String>,
}

/// Whether the game's settings in `config` have MORE HUNT TERRORISTS on
fn hunt_uncapped(config: &Result<PathBuf, String>) -> bool {
    crate::config::saved_value(config, "hunt_uncapped").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// How loud the settings in `config` have the menus' music, 0 to 1, None when MENU MUSIC is off. A setting not there yet is
/// as the game starts: on, at full
fn menu_music_level(config: &Result<PathBuf, String>) -> Option<f32> {
    let saved = |name| crate::config::saved_value(config, name);
    if saved("menu_music").is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("false")) {
        return None;
    }
    Some(saved("menu_music_volume").and_then(|v| v.parse::<f32>().ok()).filter(|n| n.is_finite()).map_or(1.0, |n| n.clamp(0.0, 1.0)))
}

/// The campaign kits a flow's added men and AUTO KIT read: the hunt's, while its mission is the one picked in its type
pub(super) fn hunt_kits_for(h: Option<&HuntKits>, picked: Option<&str>, mode: Mode) -> Option<Vec<String>> {
    h.filter(|h| h.mode == mode && picked.is_some_and(|p| p.eq_ignore_ascii_case(&h.id))).map(|h| h.kits.clone())
}

/// What the line under PLAY says while a PLAY waits for the plan folders
const WAITING: &str = "Starting as soon as the plan folders are read.";
const DROPPED: &str = "The start waiting for the plan folders was dropped.";

/// Whether the pad's X puts the ring on the plan list: only with a choice of plans, and not while a text field is typed in
fn x_enters_plans(pad: &[super::focus::Action], rows: usize, typing: bool) -> bool {
    pad.contains(&super::focus::Action::X) && rows > 1 && !typing
}

/// What the pad and Steam say of each other: a new pad (or none) starts the count of what it did afresh, and only then
/// are this frame's actions counted, so the first action of a Steam pad is not lost
fn note_pad(steam: &mut Option<bool>, seen: &mut bool, reported: bool, pad: &[super::focus::Action]) {
    if *steam != Some(reported) {
        *steam = Some(reported);
        *seen = false;
    }
    *seen |= pad.iter().any(|a| !matches!(a, super::focus::Action::Scroll(_)));
}

/// Which path claimed a press of A: Enter, or the pad's A
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClaimBy {
    Keys,
    Pad,
}

/// One press of a button some pads send both as the pad's A and as Enter (Steam's desktop layout does), on its press or
/// on its release, maybe frames apart from A. One physical button cycle has one owner. The pad owns a press its A shows
/// (alone, or in the frame Enter comes): its length decides tap or hold, and an Enter in that cycle, or in the frame
/// after A's release when no Enter came during it (a mapping that sends Enter on release), is the same press, dropped.
/// An Enter that comes first, with no A down, is the keys' press, and the pad's confirm and held A in its cycle are
/// dropped. Two confirms in one frame are one press as well
#[derive(Debug, Default)]
struct ConfirmClaim {
    by: Option<ClaimBy>,
    /// An Enter came during the pad's cycle
    key_seen: bool,
    /// The pad's cycle ended last frame with no Enter in it: an Enter now is its late half
    tail: bool,
}

impl ConfirmClaim {
    /// One frame: Enter's confirm (`key_confirm`, a fresh press) and whether it is down, the pad's actions and whether
    /// its A is down. Drops the pad's confirm and held A from `pad` when the press is the keys'; returns whether Enter's
    /// confirm stands
    fn sort(&mut self, key_confirm: bool, key_down: bool, pad: &mut Vec<super::focus::Action>, pad_down: bool) -> bool {
        use super::focus::Action;
        let pad_confirm = pad.iter().any(|a| matches!(a, Action::Confirm | Action::Menu));
        let pad_active = pad_down || pad_confirm;
        let tail = std::mem::take(&mut self.tail);
        if self.by.is_none() && tail && key_confirm && !pad_active {
            return false;
        }
        let claimed_now = self.by.is_none() && (key_confirm || pad_active);
        if claimed_now {
            self.by = Some(if pad_active { ClaimBy::Pad } else { ClaimBy::Keys });
            self.key_seen = false;
        }
        let keep_key = match self.by {
            Some(ClaimBy::Keys) => {
                pad.retain(|a| !matches!(a, Action::Confirm | Action::Menu));
                key_confirm && claimed_now
            }
            Some(ClaimBy::Pad) => {
                self.key_seen |= key_confirm || key_down;
                false
            }
            None => key_confirm,
        };
        if !key_down && !pad_down {
            self.tail = self.by == Some(ClaimBy::Pad) && !self.key_seen;
            self.by = None;
        }
        keep_key
    }
}

/// The line the roster bar shows: the Steam notice, unless the last start failed (that is the line to read)
fn bar_line(notice: Option<String>, last: Option<String>, alert: bool) -> Option<String> {
    if alert && last.is_some() { last } else { notice.or(last) }
}

/// A pick that is not in the list any more is no pick (the list changed under it)
fn reconcile_pick(picked: Option<&str>, ids: &[String]) -> Option<String> {
    picked.filter(|p| ids.iter().any(|i| i == p)).map(String::from)
}

/// The mission screen's keys this frame, read through the launcher's one map: Enter or F (first press only), the
/// arrows and Esc. While a text field is
/// being typed in, Enter, the arrows and Esc are the field's (an input method may send an Esc to cancel a candidate),
/// not the list's. `typed_before`: the field had the focus when the last frame ended; egui takes the focus off it on an
/// Esc before this frame reads its keys (and the pad's buttons take it off too), so every key of this frame's batch was
/// typed in the field: none of them is the list's, and a key for the list is a fresh press in a later frame.
fn mission_keys(ctx: &egui::Context, pad: &[super::focus::Action], typed_before: bool) -> (bool, bool, bool, bool) {
    use super::focus::{Action, Dir};
    let typing = ops_gear::typing(ctx) || typed_before;
    // The keys through the launcher's one map, none while a text box is typed in or was when the last frame ended
    let keys = if typing { Vec::new() } else { ctx.input(|i| super::input::key_actions(&i.events)) };
    let has = |a: Action| pad.contains(&a) || keys.contains(&a);
    (has(Action::Confirm) || has(Action::Start), has(Action::Move(Dir::Up)), has(Action::Move(Dir::Down)), has(Action::Back))
}

/// The window's own scale, from its height in pixels and not from the system's setting: a 4K screen shows the page of a
/// 1080 one twice as large, its lists, buttons and letters alike. It holds from the next frame on
fn fit_scale(ctx: &egui::Context) {
    let now = ctx.pixels_per_point();
    let size = ctx.content_rect().size() * now;
    let wanted = super::ops_layout::screen_scale([size.x, size.y]);
    if (wanted - now).abs() > SCALE_STEP {
        ctx.set_pixels_per_point(wanted);
    }
}

/// A smaller change of the window's scale than this is not followed
const SCALE_STEP: f32 = 0.005;

impl eframe::App for Launcher {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        self.pointer_events(input);
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        fit_scale(root.ctx());
        self.frame(root, None);
    }
}

impl Launcher {
    /// How many plan rows the screen shows: those of the picked mission's list, none while another mission's is held
    fn live_rows(&self) -> usize {
        self.live_list().len()
    }

    /// The plan rows the screen shows (see `live_rows`)
    fn live_list(&self) -> &[plan_pick::PlanEntry] {
        match self.picked.as_deref() {
            Some(m) if self.plan_flow.holds(&self.plan_key(m)) => &self.plan_flow.list,
            _ => &[],
        }
    }

    /// Whether `id` is one of the launcher's own rings: a row of the mission list or of the plan list
    fn is_ring(&self, id: egui::Id) -> bool {
        self.list_ids.contains(&id) || plan_flow::focused_row(Some(id), self.live_list()).is_some()
    }

    /// One frame of the window: the policy for the keyboard focus, the pad (`scripted_pad`: the actions a test gives
    /// it instead of the device's), the keys, then the page
    fn frame(&mut self, root: &mut egui::Ui, scripted_pad: Option<Vec<super::focus::Action>>) {
        self.typed_before = self.typed_at_end;
        // The setting may have changed: the hunt list follows it
        self.catalog.set_extra_hunts(self.options.hunt_extra_maps);
        self.frame_body(root, scripted_pad);
        self.plan_keep(root.ctx());
        self.keep_sorts();
        self.keep_count(root.ctx());
        self.follow_pick();
        self.pointer_draw(root.ctx());
        // A waiting PLAY goes only now, once the page has handled this frame's keys and clicks: an Esc, an arrow, another
        // mission or difficulty in the frame its list came drops it instead
        self.run_queued_play(root.ctx());
        self.typed_at_end = ops_gear::typing(&root.ctx().clone());
        // A press of A or X begun on one page, or under no menu, is not let go on another: it is dropped
        let mp = self.mp.as_ref().filter(|_| self.screen == Screen::Multiplayer).map(|m| (m.input_owner(), self.typed_at_end));
        let owner = (self.screen, self.prompt.is_some(), self.opsgear.as_ref().map(|o| o.input_owner()), mp);
        if owner != self.owner_seen {
            self.pad.cancel_gestures();
            self.owner_seen = owner;
        }
    }

    /// A new pick of a level not played yet (none on the recent list) takes OPTIONS' difficulty for a new pick; with
    /// none set (Stock) the last pick's difficulty stays, as the game's screen keeps it
    fn follow_pick(&mut self) {
        if self.picked == self.pick_seen {
            return;
        }
        self.pick_seen = self.picked.clone();
        let Some(id) = self.picked.as_deref() else { return };
        if let Some(d) = self.options.difficulty_default {
            if !self.recent.iter().any(|r| r.mission.eq_ignore_ascii_case(id)) {
                self.difficulty = d;
            }
        }
    }

    fn frame_body(&mut self, root: &mut egui::Ui, scripted_pad: Option<Vec<super::focus::Action>>) {
        let ctx = &root.ctx().clone();
        self.roster_for_mode();
        self.style(ctx);
        // One input policy. On the MISSION screen the native controls (the check boxes, the slider, the difficulty and PLAY
        // buttons) keep the keyboard focus and work by keyboard, Tab walking every one of them; while one holds it its Enter
        // is its own and never a PLAY. The other screens keep egui's focus only on a text field and their combo boxes
        // After a click on a control the keyboard is the launcher's again: the control lets go of the focus (an open list
        // keeps it)
        if std::mem::take(&mut self.clicked_before) && !egui::Popup::is_any_open(ctx) {
            if let Some(id) = ops_gear::native_focus(ctx, &|id| self.is_ring(id)) {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
            // The click was the launcher's own action: what the control held is over
            self.native_taken = false;
        }
        self.clicked_before = ctx.input(|i| i.pointer.any_released());
        if !self.columns() {
            ops_gear::input_policy(ctx, &|id| self.is_ring(id));
        }
        self.frames += 1;
        if let Some(path) = self.screenshot.clone() {
            ctx.request_repaint();
            if self.shot_due() {
                let ctx2 = ctx.clone();
                ctx.request_screenshot(move |image| {
                    let [w, h] = image.size();
                    let rgb: Vec<u8> = image.pixels().iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();
                    if let Err(e) = crate::png::write_png(&path, w as u32, h as u32, &rgb) {
                        eprintln!("rrlaunch: {}: {e}", path.display());
                    }
                    ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
        }
        // A picture rr could not make is not asked for again; one it made is read on the next frame
        if let Some(r) = &self.renderer {
            for mission in r.finished() {
                let made = self.thumbs_dir().is_some_and(|d| thumbs::path_in(&d, &mission).exists());
                if !made {
                    self.textures.insert(format!("rr:{}", mission.to_lowercase()), None);
                }
            }
        }
        // The window's close button asks as Back does on HOME (a changed mission asks to leave it first), a launch being
        // started included; once a quit was answered yes the close goes through, as does a headless picture's own close
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing && self.screenshot.is_none() {
            self.use_made();
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.prompt.is_none() {
                let ask = if self.flow_screen().in_flow() && self.dirty() { Ask::CancelAndQuit } else { Ask::Quit };
                self.apply(Back::Ask(ask));
            }
        }
        self.hold_pictures();
        // What the launch thread said, in its order: a start and an end that come in one frame are both read
        while let Some(rx) = &self.running {
            match rx.try_recv() {
                Ok(Launch::Started) => {
                    self.game_started();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                }
                // Said with how the game ended
                Ok(Launch::Published(note)) => {
                    self.publish_note = note.map(|why| format!("The plan last played was not kept: {why}"));
                }
                Ok(Launch::Planned(back)) => self.planned_back(back),
                Ok(Launch::Refused(why)) => {
                    self.running = None;
                    self.pending_recent = None;
                    self.not_started(why);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                Ok(Launch::Ended(outcome)) => {
                    self.last_alert = !matches!(outcome, Outcome::Finished { code: 0 });
                    self.plan_failed = None;
                    let why = crate::net::lan::why_file().and_then(|f| std::fs::read_to_string(f).ok());
                    let mut said = end_line(&self.start_kind, &outcome, why.as_deref());
                    if let Some(note) = self.publish_note.take() {
                        said = format!("{said} {note}");
                        self.last_alert = true;
                    }
                    self.last = Some(said);
                    self.pending_recent = None;
                    self.running = None;
                    // The game may have written plans and campaign saves: look at the folders again
                    self.plan_flow.mark_stale();
                    // and the levels' locks and medals
                    self.mpage.marks = None;
                    self.reread_men();
                    self.home_lines = None;
                    // and its crosshair may be another now
                    self.reread_reticle_set();
                    // A campaign mission played: its campaign page, read again (rr wrote the saves of what it reached). One
                    // that crashed, and the game's controls opened from its flow, leave the flow and its squad as they were
                    let back_to = self.screen;
                    let state = self.last_launch.as_ref().and_then(|(spec, _)| spec.shell_return.as_deref()).unwrap_or_default();
                    let play = state.starts_with(super::campaign::PLAY_STATE) || state.starts_with(super::campaign::WATCH_STATE);
                    let campaign = self.campaign_session.clone().filter(|_| play);
                    if let Some(s) = campaign.as_ref().filter(|_| outcome == Outcome::Finished { code: 0 }) {
                        self.campaign_read();
                        self.go(Screen::Campaign);
                        // On the campaign and mission played (the next one, when rr reached it)
                        self.campaign_reselect(&s.pack, &s.folder, &s.mission);
                    }
                    // A mission's results file newer than its start: the RESULTS page, CONTINUE going on to where the
                    // launcher would have been; none (a crash, a quit before the end), the line above says how it ended
                    if matches!(self.start_kind, StartKind::Mission | StartKind::Couch) {
                        let to = if campaign.is_some() { Screen::Campaign } else { back_to };
                        self.results_after_game(to);
                    }
                    // Still in the campaign's flow: the plan it starts from may be another now
                    if self.campaign_session.is_some() {
                        self.campaign_base = self.campaign_base_plan();
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                // Nothing more to read: the frame ends here while the launch runs, the menu music and the advisor's
                // voice stopped first
                Err(mpsc::TryRecvError::Empty) => {
                    self.play_menu_music();
                    self.bpage.voice.leave();
                    return;
                }
                // The launch thread ended without saying how the game ended: the window comes back and says so
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.running = None;
                    self.pending_recent = None;
                    self.plan_flow.mark_stale();
                    self.last = Some("The launch stopped without saying how it went.".to_string());
                    self.last_alert = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
        }
        // Let go in the frame the game's end is read
        self.hold_pictures();
        if let Some(rx) = &self.tables_job {
            match rx.try_recv() {
                Ok(note) => {
                    if let Some(n) = &note {
                        eprintln!("rrlaunch: {n}");
                    }
                    crate::exe_tables::reload();
                    self.refresh_tables();
                    // with nothing of its own to say, the missing menus' sentence stays
                    self.last_alert = self.menus_missing.is_some();
                    self.last = match (self.menus_missing.clone(), note) {
                        (Some(menus), Some(note)) => Some(format!("{menus} {note}")),
                        (menus, note) => menus.or(note),
                    };
                    self.tables_job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(250)),
                // The job ended without a word: HOME's lines are made again from the list as it is
                Err(_) => {
                    self.tables_job = None;
                    self.home_lines = None;
                }
            }
            if self.tables_job.is_none() {
                if let Some((spec, planned, recent)) = self.waiting_launch.take() {
                    self.launch(ctx, spec, planned, recent);
                }
            }
        }
        self.menus_job_poll(ctx);
        self.mods_reread_poll(ctx);
        self.play_menu_music();
        // The pad and the shoulder keys, on every page, while the window has the focus (an idle window wakes to look)
        let focused = ctx.input(|i| i.focused);
        if focused && !self.had_focus {
            self.pad_pointer = mouse::saved_on(&self.config);
            self.plan_flow.mark_stale();
            self.plan_failed = None;
        }
        self.had_focus = focused;
        // Only now, with the game's end and the window's return already marking the folders as changed, is the answer of the
        // plan list being read taken (on every page): one read before either is not
        self.drop_stale_confirm();
        self.poll_plans();
        if self.plan_job.is_some() || self.queued_play.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        self.pad.set_split(self.screen == Screen::Flow(Page::Plan));
        self.pad.set_list(self.plan_tab.page.as_ref().is_some_and(|p| p.on_list()));
        self.pointer_menu(ctx);
        let scripted = scripted_pad.is_some();
        // The headless picture of the pointer (`--proof pointer`): the right stick pushed a while from the ring
        if self.screenshot.is_some() && self.pointer_proof {
            self.scripted_state = Some(crate::pad::PadState { rx: 0.7, ry: 0.35, now: ctx.input(|i| i.time), ..crate::pad::PadState::default() });
        }
        if !self.couch_reads() {
            self.close_players_pads();
        }
        let mut pad = match (self.scripted_state.take(), scripted_pad) {
            (Some(s), _) => self.pad.step_state(&s),
            (None, Some(acts)) => acts,
            // Every player's controller is read on the PLAYERS page, and none while the game has them
            (None, None) if self.couch_reads() => self.players_pads(focused),
            (None, None) => self.pad.poll(focused),
        };
        self.pointer_read(ctx);
        let edge = scripted || self.pad.fresh_move();
        let scroll_edge = scripted || self.pad.fresh_scroll();
        let own = ctx.input(|i| self.own_events(&i.events));
        self.device = ops_gear::device_after(self.device, &pad, &own, edge, scroll_edge);
        // The pointer is the pad's, though it gives the pages no action
        if self.pad.pointer_at().is_some() {
            self.device = Device::Pad;
        }
        crate::launcher::mouse::showing(ctx, self.pad.pointer_at().is_some());
        note_pad(&mut self.steam, &mut self.pad_seen, self.pad.steam_virtual(), &pad);
        // The pad has no key to type with: its buttons take it out of the Find box (that press does nothing else). The
        // campaign's name entry takes them as its own (A is ENTER, B CANCEL)
        if ops_gear::typing(ctx) && self.campaign.entry.is_none() && pad.iter().any(|a| matches!(a, super::focus::Action::Back | super::focus::Action::Confirm | super::focus::Action::Start | super::focus::Action::X)) {
            ops_gear::release_focus(ctx);
            pad.clear();
        }
        // One press of A that comes both as Enter and as the pad's A (or two confirms in one frame) is one press: the
        // path that showed it first keeps it until both are up, the other's confirm is dropped before any page reads it
        let (key_confirm, key_down) = ctx.input(|i| (super::input::key_actions(&i.events).contains(&super::focus::Action::Confirm), i.key_down(egui::Key::Enter)));
        // A pad lost (unplugged, or the window away) holds nothing: its press is over
        if self.pad.take_lost() {
            self.claim = ConfirmClaim::default();
        }
        let pad_down = self.pad.confirm_held();
        if !self.claim.sort(key_confirm, key_down, &mut pad, pad_down) && key_confirm && !ops_gear::typing(ctx) && !self.typed_before {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        }
        // Esc (or the pad's B) first drops a PLAY waiting for its plan list, and does nothing else (an Esc typed in the Find
        // box is the box's)
        if self.queued_play.is_some() && !ops_gear::typing(ctx) && !self.typed_before {
            let esc = ctx.input(|i| super::input::key_actions(&i.events).contains(&super::focus::Action::Back));
            if esc || pad.contains(&super::focus::Action::Back) {
                self.queued_play = None;
                self.last = Some(DROPPED.to_string());
                self.last_alert = false;
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                pad.retain(|a| *a != super::focus::Action::Back);
            }
        }
        if self.screen != self.last_screen {
            // A new page starts with the keys free: no control of the old one keeps the focus
            ops_gear::release_focus(ctx);
            self.last_screen = self.screen;
        }
        if let Some(every) = self.pad.cadence().filter(|_| focused) {
            ctx.request_repaint_after(every);
        }
        // A question over the page has the frame's keys, buttons and clicks while it is up, and in the frame it is
        // answered: the page under it is drawn, but takes nothing
        // The mission flow the launcher opens on is entered with its first frame
        if self.screen.in_flow() && self.flow_mark.is_none() {
            self.flow_mark = Some((self.roster_revision(), self.plan_choices));
            self.bpage.new_session();
            self.plan_ask.new_session();
        }
        self.plan_ask_keep();
        let asked = self.prompt.is_some();
        // "Start from a plan?" holds the page under it as a question does
        let planq = !asked && self.plan_ask.up.is_some();
        self.asked_this_frame = asked || planq;
        if asked {
            self.prompt_frame(root, ctx, &pad);
            pad.clear();
        } else if planq {
            self.plan_ask_frame(root, ctx, &pad, edge);
            pad.clear();
        } else if !matches!(self.screen, Screen::Options(_) | Screen::Flow(Page::Operators | Page::Gear | Page::Plan | Page::Players)) && !ops_gear::typing(ctx) && !self.typed_before
            // The campaign's name entry has every key and button until ENTER or CANCEL
            && !(self.screen == Screen::Campaign && self.campaign.entry.is_some())
        {
            // O opens OPTIONS from every page (OPERATORS and GEAR take it as their own action row's)
            let key = ctx.input(|i| super::input::key_actions(&i.events).contains(&super::focus::Action::Options));
            if key || pad.contains(&super::focus::Action::Options) {
                self.open_options(flow::FIRST_GROUP);
                pad.clear();
            }
        }
        // The ground under every page that has no Back of its own for the mouse: a right-click on it is a Back
        let ground_screen = self.screen;
        let ground = matches!(ground_screen, Screen::Home | Screen::Flow(Page::Mission | Page::Briefing) | Screen::Campaign | Screen::Options(_) | Screen::Ratings | Screen::Replays | Screen::Training)
            .then(|| root.interact(ctx.content_rect(), egui::Id::new("launcher-ground"), egui::Sense::click()));
        let held = asked || planq;
        let saved = held.then(|| ctx.input_mut(|i| (std::mem::take(&mut i.events), std::mem::take(&mut i.pointer))));
        root.add_enabled_ui(!held, |ui| self.page_body(ui, ctx, pad));
        if let Some((events, pointer)) = saved {
            ctx.input_mut(|i| {
                i.events = events;
                i.pointer = pointer;
            });
        }
        if let Some(g) = ground {
            let typing = ops_gear::typing(ctx) || self.typed_before;
            if g.secondary_clicked() && !held && self.prompt.is_none() && !typing && self.screen == ground_screen {
                self.go_back();
            }
        }
        self.asked_this_frame |= self.prompt.is_some();
        if self.prompt.is_some() != asked {
            ctx.request_repaint();
        }
        if std::mem::take(&mut self.quit) {
            // A draft that cannot be written keeps the window, and asks
            if self.plan_flush() || self.screenshot.is_some() {
                self.closing = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.prompt = Some(Ask::DraftUnsaved);
                self.prompt_at = self.frames;
                ctx.request_repaint();
            }
        }
    }

    /// Whether the screen is drawn with today's columns (the mission types and the missions, or the crosshair page beside
    /// them), whose native controls keep the keyboard focus
    fn columns(&self) -> bool {
        self.screen == Screen::Flow(Page::Mission) && !self.custom_page()
    }

    /// The page of the screen shown, with the frame's pad actions
    fn page_body(&mut self, root: &mut egui::Ui, ctx: &egui::Context, mut pad: Vec<super::focus::Action>) {
        self.pad_acts = pad.clone();
        // The advisor's voice is BRIEFING's alone: any other page, or a game running, stops it
        if self.screen != Screen::Flow(Page::Briefing) || self.running.is_some() {
            self.bpage.voice.leave();
        }
        match self.screen {
            Screen::Flow(Page::Briefing) => return self.briefing_page(root, ctx, pad),
            Screen::Flow(Page::Plan) => return self.plan_tab_page(root, ctx, pad),
            Screen::Flow(Page::Players) => return self.players_page(root, ctx, pad),
            Screen::Flow(Page::Operators | Page::Gear) => {
                self.pad_now = pad;
                self.tabs_page(root, ctx);
                return;
            }
            Screen::Flow(Page::Mission) if self.custom_page() => return self.mission_page(root, ctx, pad),
            Screen::Home => return self.home_page(root, ctx),
            Screen::Multiplayer => return self.multiplayer_page(root, ctx),
            Screen::Ratings => return self.ratings_page(root, ctx, pad),
            Screen::Options(_) => return self.options_page(root, ctx, pad),
            Screen::Training => return self.training_page(root, ctx, pad),
            Screen::Campaign => return self.campaign_page(root, ctx, pad),
            Screen::Results => return self.results_page(root, ctx, pad),
            Screen::Replays => return self.replays_page(root, ctx, pad),
            Screen::Flow(Page::Mission) => {}
        }
        if !ops_gear::typing(ctx) {
            pad.extend(ctx.input(|i| ops_gear::shoulders(&i.events)));
        }
        if let Some(to) = ops_gear::tab_for(Page::Mission, &pad).filter(|_| !self.later() && self.screen == Screen::Flow(Page::Mission)) {
            self.go(Screen::Flow(to));
            return;
        }
        // The plan list takes keys only while one of its rows has the focus; Enter starts the game only from the mission list
        // (or with nothing focused): a native control that holds the focus takes the Enter itself
        let mut focused_id = ctx.memory(|m| m.focused());
        // The plan row the ring was on has gone (its file went when the list was read again): the ring goes to the row the
        // list put it on and the plan list keeps the keys; a confirm in this frame chooses nothing (the row was not shown)
        self.plan_rehomed = false;
        if focused_id.is_some() && focused_id == self.plan_focus_id && plan_flow::focused_row(focused_id, self.live_list()).is_none() && self.live_rows() > 1 {
            let id = plan_flow::row_id(&self.plan_flow.list, self.plan_flow.cursor);
            ctx.memory_mut(|m| m.request_focus(id));
            focused_id = Some(id);
            self.plan_rehomed = true;
            self.plan_scroll = true;
        }
        let mut native = ops_gear::native_focus(ctx, &|id| self.is_ring(id));
        // Enter plays only when the launcher's own ring (or nothing) had the focus and nothing since took it: a control that
        // held the focus, or a Tab, keeps Enter from being a PLAY until the mouse, the arrows, Esc or the pad act (the
        // control may lose the focus after its Enter, and the next Enter is still not a PLAY)
        let tabbed = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Tab, pressed: true, .. })));
        if ctx.input(|i| i.pointer.any_pressed()) || focused_id.is_some_and(|id| self.is_ring(id)) {
            self.native_taken = false;
        }
        if native.is_some() || tabbed {
            self.native_taken = true;
        }
        self.enter_ok = plan_flow::enter_launches(focused_id, &self.list_ids) && !self.native_taken;
        self.list_ids.clear();
        // Tab can put the focus on a row of the mission list: the pick is the row shown with the ring
        if focused_id != self.list_focus_seen && self.screen == Screen::Flow(Page::Mission) {
            if let Some(m) = focused_id.and_then(|id| self.list_rows.get(&id)) {
                self.picked = Some(m.clone());
            }
        }
        let focus_row = plan_flow::focused_row(focused_id, self.live_list());
        if let Some(id) = native {
            // Esc lets go of the control. The pad's own ring is the mission list: its first press takes the focus off the
            // control (that press starts nothing) and is read as the pad's
            let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            let pad_used = self.pad_acts.iter().any(|a| !matches!(a, super::focus::Action::Scroll(_)));
            if esc || pad_used {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
            // On the crosshair and campaign screens Esc is also the way out: it lets go and leaves in one press
            if (pad_used && !esc) || (esc && matches!(self.screen, Screen::Campaign | Screen::Options(_))) {
                native = None;
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) || self.pad_acts.iter().any(|a| !matches!(a, super::focus::Action::Scroll(_))) {
            self.native_taken = false;
        }
        // Tab can put the focus on a row the ring is not on: the ring follows it, so the row Enter chooses is the row shown
        if let Some(i) = focus_row.filter(|i| self.plan_focus_seen != Some(*i)) {
            self.plan_flow.cursor = i;
        }
        if !self.later() && self.screen == Screen::Flow(Page::Mission) {
            let mut acts = pad.clone();
            if focus_row.is_some() {
                use super::focus::{Action, Dir};
                ctx.input(|i| {
                    for (k, a) in [(egui::Key::ArrowUp, Action::Move(Dir::Up)), (egui::Key::ArrowDown, Action::Move(Dir::Down)), (egui::Key::ArrowLeft, Action::Move(Dir::Left)), (egui::Key::ArrowRight, Action::Move(Dir::Right)), (egui::Key::Escape, Action::Back)] {
                        if i.key_pressed(k) {
                            acts.push(a);
                        }
                    }
                });
            } else if x_enters_plans(&pad, self.live_rows(), ops_gear::typing(ctx)) {
                // The pad's way into the list: X puts the ring on the row chosen
                ctx.memory_mut(|m| m.request_focus(plan_flow::row_id(&self.plan_flow.list, self.plan_flow.pick)));
                self.plan_flow.cursor = self.plan_flow.pick;
                self.plan_scroll = true;
            }
            let rehomed = self.plan_rehomed;
            for nav in plan_flow::navs(focus_row.is_some(), &acts).into_iter().filter(|n| !(rehomed && *n == plan_flow::Nav::Pick)) {
                self.gear();
                let og = self.opsgear.as_mut().expect("made above");
                match nav {
                    plan_flow::Nav::Leave => {
                        if let Some(i) = focus_row {
                            ctx.memory_mut(|m| m.surrender_focus(plan_flow::row_id(&self.plan_flow.list, i)));
                        }
                    }
                    nav => {
                        if nav == plan_flow::Nav::Pick {
                            let at = self.plan_flow.cursor;
                            self.choose_plan(at);
                        } else if let Some(why) = self.plan_flow.apply(nav, og) {
                            og.note = Some(why);
                        }
                        let at = self.plan_flow.cursor;
                        ctx.memory_mut(|m| m.request_focus(plan_flow::row_id(&self.plan_flow.list, at)));
                        self.plan_scroll = true;
                    }
                }
            }
        }
        self.plan_focus_seen = plan_flow::focused_row(ctx.memory(|m| m.focused()), self.live_list());
        self.plan_focus_id = self.plan_focus_seen.and_then(|_| ctx.memory(|m| m.focused()));
        if focus_row.is_none() && native.is_none() {
            self.keys(ctx);
            // The arrows moved the pick: the ring on a row of the list goes with it, so what is drawn is what Enter plays
            let at = ctx.memory(|m| m.focused()).filter(|id| self.list_rows.contains_key(id));
            if let (Some(on), Some(picked)) = (at, self.picked.clone()) {
                if self.list_rows.get(&on) != Some(&picked) {
                    if let Some(id) = self.list_rows.iter().find(|(_, m)| **m == picked).map(|(id, _)| *id) {
                        ctx.memory_mut(|m| m.request_focus(id));
                    }
                }
            }
        }
        self.list_focus_seen = ctx.memory(|m| m.focused()).filter(|id| self.list_rows.contains_key(id));
        egui::Panel::left("modes").exact_size(MODES_W).resizable(false).frame(egui::Frame::new().fill(PANEL).inner_margin(egui::Margin::symmetric(14, 0))).show_inside(root, |ui| self.modes_column(ui));
        let list_w = (root.available_width() * LIST_SHARE).clamp(LIST_W[0], LIST_W[1]);
        egui::Panel::left("missions").exact_size(list_w).resizable(false).frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(12, 0))).show_inside(root, |ui| self.list_column(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(28, 0))).show_inside(root, |ui| self.detail_column(ui));
    }
}

/// Every mission of the catalog
fn all(c: &Catalog) -> impl Iterator<Item = &MissionRef> {
    c.custom.iter().flat_map(|(_, missions)| missions.iter()).chain(
        c.groups(Mode::Training).iter().chain(c.groups(Mode::Later))
            .flat_map(|(_, missions)| missions.iter()),
    )
}

fn mode_of(c: &Catalog, id: &str) -> Option<Mode> {
    all(c).find(|m| m.id == id).map(|m| m.mode)
}

/// A full-width row with a label on the left and a count on the right; the chosen one is raised
/// and outlined with the accent
/// A skill set under Training: indented, smaller, with its course count
fn sub_row(ui: &mut egui::Ui, on: bool, label: &str, right: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), SUB_H), egui::Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(rect.shrink2(Vec2::new(SUB_INDENT / 2.0, 0.0)).translate(Vec2::new(SUB_INDENT / 2.0, 0.0)), 6.0, RAISED);
    } else if r.hovered() {
        p.rect_filled(rect.shrink2(Vec2::new(SUB_INDENT / 2.0, 0.0)).translate(Vec2::new(SUB_INDENT / 2.0, 0.0)), 6.0, PANEL);
    }
    if on {
        p.circle_filled(rect.left_center() + Vec2::new(SUB_INDENT + 10.0, 0.0), 3.0, ACCENT);
    }
    p.text(rect.left_center() + Vec2::new(SUB_INDENT + 22.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), if on { TEXT } else { DIM });
    p.text(rect.right_center() - Vec2::new(16.0, 0.0), egui::Align2::RIGHT_CENTER, right, egui::FontId::proportional(13.0), DIM);
    r
}

/// A plan under PLAN: its name, then what it holds and when it was saved, each kept to its own side of the row; the
/// whole line shows when the pointer rests on it
fn plan_row(ui: &mut egui::Ui, id: egui::Id, on: bool, ring: bool, label: &str, right: &str) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), PLAN_ROW_H), egui::Sense::hover());
    let r = ui.interact(rect, id, egui::Sense::click()).on_hover_text(format!("{label}   {right}"));
    if ring {
        // The arrows and Escape stay with the row while it has the focus
        ui.ctx().memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, ..Default::default() }));
    }
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 5.0, RAISED);
        p.circle_filled(rect.left_center() + Vec2::new(10.0, 0.0), 3.0, ACCENT);
    } else if r.hovered() {
        p.rect_filled(rect, 5.0, PANEL);
    }
    if ring {
        p.rect_stroke(rect, 5.0, egui::Stroke::new(2.0, FOCUS), egui::StrokeKind::Inside);
    }
    let dim = !ui.is_enabled();
    let split = rect.left() + rect.width() * PLAN_LABEL_SHARE;
    let left = p.with_clip_rect(egui::Rect::from_min_max(rect.min, egui::pos2(split, rect.max.y)));
    left.text(rect.left_center() + Vec2::new(22.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), if on { TEXT } else { DIM });
    let side = p.with_clip_rect(egui::Rect::from_min_max(egui::pos2(split, rect.min.y), rect.max));
    side.text(rect.right_center() - Vec2::new(12.0, 0.0), egui::Align2::RIGHT_CENTER, right, egui::FontId::proportional(13.0), if dim { ops_gear::LINE } else { DIM });
    r
}

fn row_button(ui: &mut egui::Ui, on: bool, label: &str, right: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), egui::Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 6.0, SELECTED);
        p.rect_stroke(rect, 6.0, egui::Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
    } else if r.hovered() {
        p.rect_filled(rect, 6.0, RAISED);
    }
    if r.has_focus() {
        p.rect_stroke(rect, 6.0, egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
    }
    p.text(rect.left_center() + Vec2::new(16.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(16.0), if on { TEXT } else { DIM });
    p.text(rect.right_center() - Vec2::new(12.0, 0.0), egui::Align2::RIGHT_CENTER, right, egui::FontId::proportional(14.0), DIM);
    r
}

/// One mission in the list: its picture, its name and its type
fn mission_row(ui: &mut egui::Ui, on: bool, title: &str, kind: &str, thumb: Option<&egui::TextureHandle>) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), egui::Sense::click());
    let p = ui.painter().clone();
    let card = rect.shrink2(Vec2::new(0.0, 4.0));
    if on {
        p.rect_filled(card, 8.0, SELECTED);
        p.rect_stroke(card, 8.0, egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
    } else if r.hovered() {
        p.rect_filled(card, 8.0, PANEL);
    }
    if r.has_focus() {
        // The arrows are the launcher's: they move the pick and the ring with it, not egui's own jump to another widget
        ui.ctx().memory_mut(|m| m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        // The ring the keyboard's Tab and the pad put on the row
        p.rect_stroke(card, 8.0, egui::Stroke::new(2.0, FOCUS), egui::StrokeKind::Outside);
    }
    let pic = egui::Rect::from_min_size(card.left_top() + Vec2::new(8.0, (card.height() - THUMB_H) / 2.0), Vec2::new(THUMB_H * 4.0 / 3.0, THUMB_H));
    match thumb {
        Some(t) => egui::Image::new(t).corner_radius(4.0).paint_at(ui, pic),
        None => {
            p.rect_filled(pic, 4.0, RAISED);
        }
    }
    let x = pic.right() + 12.0;
    p.text(egui::pos2(x, card.center().y - 9.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(16.0), TEXT);
    p.text(egui::pos2(x, card.center().y + 11.0), egui::Align2::LEFT_CENTER, kind, egui::FontId::proportional(12.0), DIM);
    r
}

/// A brief: its label small and dim, then its text
fn brief_block(ui: &mut egui::Ui, label: &str, text: &str) {
    if !label.is_empty() {
        ui.label(RichText::new(label.to_uppercase()).small().strong().color(DIM));
    }
    ui.label(RichText::new(text).size(16.0).color(BODY));
    ui.add_space(14.0);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use eframe::egui::Color32;

    fn press(key: egui::Key, repeat: bool) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat, modifiers: egui::Modifiers::NONE }
    }

    fn frame<R>(ctx: &egui::Context, events: Vec<egui::Event>, mut f: impl FnMut(&mut egui::Ui) -> R) -> R {
        let mut out = None;
        let input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        ctx.run_ui(input, |ui| out = Some(f(ui)));
        out.unwrap()
    }

    #[test]
    fn enter_plays_once_per_press_and_not_while_the_find_box_is_typed_in() {
        let ctx = egui::Context::default();
        // A held Enter plays on its first press only
        assert_eq!(frame(&ctx, vec![press(egui::Key::Enter, false)], |ui| mission_keys(ui.ctx(), &[], false)).0, true);
        assert_eq!(frame(&ctx, vec![press(egui::Key::Enter, true)], |ui| mission_keys(ui.ctx(), &[], false)).0, false);
        // With the Find box focused, Enter and the arrows are the box's
        let mut text = String::new();
        let id = egui::Id::new("find");
        for _ in 0..2 {
            frame(&ctx, vec![], |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut text).id(id));
                    r.request_focus();
                });
            });
        }
        let (enter, up, down, _) = frame(&ctx, vec![press(egui::Key::Enter, false), press(egui::Key::ArrowUp, false), press(egui::Key::ArrowDown, false)], |ui| mission_keys(ui.ctx(), &[], false));
        assert_eq!((enter, up, down), (false, false, false));
    }

    #[test]
    fn the_mission_screen_reads_the_one_key_map() {
        let ctx = egui::Context::default();
        assert!(frame(&ctx, vec![press(egui::Key::F, false)], |ui| mission_keys(ui.ctx(), &[], false)).0, "F is PLAY, as on the pad's Start");
        assert!(frame(&ctx, vec![press(egui::Key::ArrowDown, true)], |ui| mission_keys(ui.ctx(), &[], false)).2, "a held arrow repeats");
        let ctrl = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::CTRL };
        assert!(!frame(&ctx, vec![ctrl], |ui| mission_keys(ui.ctx(), &[], false)).0, "Ctrl+Enter is another command");
    }

    #[test]
    fn the_pad_moves_the_pick_confirms_plays_and_backs_out_on_the_mission_screen() {
        use super::super::focus::{Action, Dir};
        let ctx = egui::Context::default();
        let keys = |acts: &[Action]| frame(&ctx, vec![], |ui| mission_keys(ui.ctx(), acts, false));
        assert_eq!(keys(&[Action::Move(Dir::Down)]), (false, false, true, false));
        assert_eq!(keys(&[Action::Move(Dir::Up)]), (false, true, false, false));
        assert_eq!(keys(&[Action::Confirm]).0, true);
        assert_eq!(keys(&[Action::Start]).0, true);
        assert_eq!(keys(&[Action::Back]).3, true);
    }


    // ---------------------------------------------------------------- the window, frame by frame

    fn release(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    /// One frame of the whole window over `events`, the pad doing nothing
    pub(super) fn step(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>) {
        step_with(l, ctx, events, Vec::new());
    }

    pub(super) fn step_with(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>, pad: Vec<super::super::focus::Action>) {
        let input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
    }

    /// A launcher over an empty install, its files under the folder `dir`, one mission (`M`) picked
    pub(super) fn launcher(dir: &Path) -> Launcher {
        let mut l = Launcher::new_in(dir.join("no-such-rr"), None, dir, Some(dir.join("scratch")));
        l.mode = Mode::Assault;
        l.catalog.custom = vec![(Mode::Assault, vec![MissionRef { id: "M".into(), title: "Mission".into(), mode: Mode::Assault, picture: None, viewer: None }])];
        // No picture of it is asked for
        l.textures.insert("rr:m".to_string(), None);
        l.picked = Some("M".to_string());
        l.filter.clear();
        l.difficulty = Difficulty::Medium;
        // The flow's tests are not about the locks: every level is open
        l.options = Options { unlock_all_levels: true, ..Options::default() };
        // The tests of the mission flow start on its MISSION page (the window opens on HOME)
        l.screen = Screen::Flow(Page::Mission);
        l.last_screen = l.screen;
        l.owner_seen.0 = l.screen;
        l
    }

    #[test]
    fn the_extra_hunts_are_listed_as_the_setting_says() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let hunt = MissionRef { id: "X_lwf_tht".into(), title: "X".into(), mode: Mode::TerroristHunt, picture: None, viewer: None };
        l.catalog = Catalog::default();
        l.catalog.custom = vec![(Mode::TerroristHunt, Vec::new())];
        l.catalog.extra_hunts = vec![hunt];
        let ctx = egui::Context::default();
        for on in [true, false, true] {
            l.options.hunt_extra_maps = on;
            frame(&ctx, Vec::new(), |ui| l.frame(ui, Some(Vec::new())));
            assert_eq!(l.catalog.of(Mode::TerroristHunt).len(), usize::from(on), "{on}");
        }
    }

    #[test]
    fn the_flow_headers_mission_block_names_the_map_without_its_code() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        l.catalog.custom = vec![(Mode::Assault, vec![MissionRef { id: "CL02_ASL".into(), title: "CL02 Mansion".into(), mode: Mode::Assault, picture: None, viewer: None }])];
        l.picked = Some("CL02_ASL".to_string());
        l.screen = Screen::Flow(Page::Gear);
        // owner 2026-12-18: map name without its code everywhere (custom-1-unlocked.png's header: MANSION)
        assert_eq!(l.flow_prep().mission, "Mansion");
    }

    #[test]
    fn the_headers_watch_toggle_sets_the_launchs_watch_mode_and_home_goes_to_the_missions() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        l.screen = Screen::Flow(Page::Operators);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert!(!l.observe);
        step(&mut l, &ctx, vec![press(egui::Key::V, false), release(egui::Key::V)]);
        assert!(l.observe, "V on the flow's page turns watch mode on");
        assert!(l.spec("M").observe, "the launch asks for watch mode");
        step(&mut l, &ctx, vec![press(egui::Key::V, false), release(egui::Key::V)]);
        assert!(!l.observe);
        // The crumb starts at the margin, in the tabs' band
        let u = super::super::ops_layout::unit([1280.0, 800.0]);
        let at = egui::Pos2::new(super::super::ops_layout::MARGIN * u + 4.0, 40.0 * u);
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(at)], vec![click(true)], vec![click(false)]] {
            step(&mut l, &ctx, events);
        }
        assert_eq!(l.screen, Screen::Home, "the HOME crumb leaves the flow");
    }

    pub(super) fn man(name: &str, team: i32, slot: i32) -> crate::plan::Member {
        crate::plan::Member { id: format!("TeamMember{slot}{team}"), name: name.to_string(), actor: format!("{name}.act"), face: "x.bmp".to_string(), team, slot, kit: "Custom Kit".to_string(), kind: "TEAM MEMBER".to_string(), designation: "[ No Designation ]".to_string(), rating: "3".to_string(), tail: vec!["0".to_string(); 3], head_lines: vec!["none.bmp".to_string(), "dummy.txt".to_string()], labels: vec!["Primary+".to_string(), "Secondary+".to_string()], weapons: vec!["pw_m4.wpn".to_string(), "none.wpn".to_string()], magazines: vec![5, 0], ammo: vec!["556".to_string(), String::new()], uniform: "team_hrt".to_string(), models: vec!["black_M_a".to_string()], equipment: vec![("medium_black.eq".to_string(), 1), ("ex_frag.eq".to_string(), 3), ("none.eq".to_string(), 1)], ..Default::default() }
    }

    /// A launcher with the saved plan `mine` chosen, its man on the roster, and a plan last played already on disk
    pub(super) fn squad_launcher(dir: &Path) -> (Launcher, PathBuf) {
        let mut l = launcher(dir);
        let plan = crate::plan::parse("a.map\nA\nA.THT\n1\n\"TeamMember0\" \"Own, Man\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n").unwrap();
        let entry = |kind, name: &str, path: &str| plan_pick::PlanEntry { kind, name: name.to_string(), path: Some(PathBuf::from(path)), modified: None, plan: Ok(plan.clone()) };
        let list = vec![entry(Kind::Default, "Default plan", "d.pln"), entry(Kind::Saved, "mine", "mine.pln"), entry(Kind::Saved, "other", "other.pln")];
        let key = format!("M/{:?}", l.difficulty);
        l.plan_flow.refresh(&key, || list, None);
        l.gear();
        let og = l.opsgear.as_mut().unwrap();
        l.plan_flow.select(1, og).unwrap();
        og.load_roster(vec![man("Chavez", 0, 0)]);
        let last = crate::plan::write::milestone_in(&l.data_dir().unwrap());
        std::fs::create_dir_all(last.parent().unwrap()).unwrap();
        std::fs::write(&last, b"the plan played before").unwrap();
        (l, last)
    }

    /// `squad_launcher` on GEAR, frames run so the header is drawn
    fn gear_launcher(dir: &Path, ctx: &egui::Context) -> Launcher {
        let (mut l, _) = squad_launcher(dir);
        l.open_screen(Screen::Flow(Page::Gear));
        step(&mut l, ctx, vec![]);
        l
    }


    #[test]
    fn the_pads_ring_reaches_the_watch_toggle_on_mission_and_briefing() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (mut l, _) = squad_launcher(dir.path());
        for page in [Page::Mission, Page::Briefing] {
            l.open_screen(Screen::Flow(page));
            step(&mut l, &ctx, vec![]);
            assert_eq!(l.screen, Screen::Flow(page));
            let was = l.observe;
            for _ in 0..40 {
                step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Up)]);
            }
            step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
            assert_eq!((l.observe, l.screen), (!was, Screen::Flow(page)), "A on the toggle, {page:?}");
            step_with(&mut l, &ctx, vec![], vec![Action::Back]);
            assert_eq!(l.screen, Screen::Flow(page), "B goes back into the page");
            step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
            assert_eq!(l.observe, !was, "A is the page's again, {page:?}");
        }
    }

    #[test]
    fn the_wheel_moves_a_long_plan_list_under_the_mouse() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (mut l, _) = squad_launcher(dir.path());
        let one = l.plan_flow.list[1].clone();
        let list: Vec<_> = (0..14).map(|k| plan_pick::PlanEntry { name: format!("p{k}"), path: Some(PathBuf::from(format!("p{k}.pln"))), ..one.clone() }).collect();
        l.open_screen(Screen::Flow(Page::Mission));
        ring_plan_row(&mut l, &ctx, 1);
        l.plan_flow.list = list;
        step(&mut l, &ctx, vec![]);
        let row = |ctx: &egui::Context, k: usize| ctx.read_response(egui::Id::new(("mission-plan-list-row", k))).map(|r| r.rect);
        let over = row(&ctx, 3).expect("the fourth row shows").center();
        assert!(row(&ctx, 13).is_none(), "the last one is below");
        for _ in 0..20 {
            step(&mut l, &ctx, vec![egui::Event::PointerMoved(over), egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, -3.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]);
        }
        assert!(row(&ctx, 13).is_some(), "the wheel shows the last plan");
        assert_eq!(l.plan_flow.cursor, 1, "the ring stays on its row");
        // The wheel runs out, then the ring moves: the list follows it again
        for _ in 0..30 {
            step(&mut l, &ctx, vec![]);
        }
        step_with(&mut l, &ctx, vec![], vec![super::super::focus::Action::Move(super::super::focus::Dir::Down)]);
        step(&mut l, &ctx, vec![]);
        assert!(row(&ctx, 2).is_some() && row(&ctx, 13).is_none(), "the ring's row shows");
    }

    /// The Find box's centre on the MISSION page of the tests' 1280x800 window
    fn find_centre() -> egui::Pos2 {
        let f = super::super::mission_layout::layout([1280.0, 800.0], 6, 2, 0.0, false).find;
        egui::pos2(f.x + f.w / 2.0, f.y + f.h / 2.0)
    }

    /// Opens the PLAN row's list (the pad's Y) and moves its ring with the pad to row `at`
    fn ring_plan_row(l: &mut Launcher, ctx: &egui::Context, at: usize) {
        use super::super::focus::{Action, Dir};
        step(l, ctx, vec![]);
        if !l.mpage.plan_open {
            step_with(l, ctx, vec![], vec![Action::Y]);
        }
        assert!(l.mpage.plan_open, "Y opens the plan list");
        for _ in 0..12 {
            if l.plan_flow.cursor == at {
                break;
            }
            let d = if l.plan_flow.cursor < at { Dir::Down } else { Dir::Up };
            step_with(l, ctx, vec![], vec![Action::Move(d)]);
        }
        assert_eq!(l.plan_flow.cursor, at, "the ring reached plan row {at}");
    }

    fn launched_nothing(l: &Launcher, last: &Path, before: &[u8]) {
        assert!(l.running.is_none(), "the game was started");
        assert_eq!(std::fs::read(last).unwrap(), before, "the plan last played was replaced");
        assert!(!last.parent().unwrap().parent().unwrap().join("launch-plans").exists(), "a squad's plan was written");
    }

    #[test]
    fn enter_on_the_difficulty_rows_starts_nothing_and_writes_no_plan() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        step(&mut l, &ctx, vec![]);
        to_difficulty(&mut l, &ctx);
        // The arrows on the difficulty rows choose one
        step(&mut l, &ctx, vec![press(egui::Key::ArrowDown, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::ArrowDown)]);
        assert_eq!(l.difficulty, Difficulty::Hard, "Down on the rows chose the next difficulty");
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
        launched_nothing(&l, &last, &before);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "Enter on the rows goes back to the levels, nowhere else");
        assert_eq!(l.mpage.zone, mission_page::Zone::Levels);
    }

    /// The keys' ring on the difficulty rows: left from the levels to the types, then down past the last type
    fn to_difficulty(l: &mut Launcher, ctx: &egui::Context) {
        for _ in 0..12 {
            if l.mpage.zone == mission_page::Zone::Difficulty {
                return;
            }
            let k = if l.mpage.zone == mission_page::Zone::Levels { egui::Key::ArrowLeft } else { egui::Key::ArrowDown };
            step(l, ctx, vec![press(k, false)]);
            step(l, ctx, vec![release(k)]);
        }
        assert_eq!(l.mpage.zone, mission_page::Zone::Difficulty, "the arrows never reached the difficulty rows");
    }

    #[test]
    fn the_pad_and_start_do_not_start_the_game_from_the_find_box_the_keyboard_holds() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::Slash, false), egui::Event::Text("/".to_string())]);
        step(&mut l, &ctx, vec![release(egui::Key::Slash)]);
        assert!(ops_gear::typing(&ctx));
        // The first press takes the focus off the box and starts nothing
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        launched_nothing(&l, &last, &before);
        assert_eq!(ctx.memory(|m| m.focused()), None, "the pad took the keyboard's box off the focus");
    }

    #[test]
    fn the_keys_reach_every_zone_and_the_plans_and_work_each() {
        use mission_page::Zone;
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        step(&mut l, &ctx, vec![]);
        // The arrows walk the zones: left to the types, down to the difficulty, right back to the levels, right to the
        // PLAN row, down to the action row, down to the bar
        let mut seen = vec![l.mpage.zone];
        for k in [egui::Key::ArrowLeft, egui::Key::ArrowDown, egui::Key::ArrowDown, egui::Key::ArrowDown, egui::Key::ArrowDown, egui::Key::ArrowDown, egui::Key::ArrowDown, egui::Key::ArrowRight, egui::Key::ArrowRight, egui::Key::ArrowDown, egui::Key::ArrowDown] {
            step(&mut l, &ctx, vec![press(k, false)]);
            step(&mut l, &ctx, vec![release(k)]);
            if seen.last() != Some(&l.mpage.zone) {
                seen.push(l.mpage.zone);
            }
        }
        assert_eq!(seen, [Zone::Levels, Zone::Type, Zone::Difficulty, Zone::Levels, Zone::Plan, Zone::Buttons, Zone::Bar], "{seen:?}");
        launched_nothing(&l, &last, &before);
        // T (the pad's Y) opens the plan list from the PLAN row; Esc closes it
        step(&mut l, &ctx, vec![press(egui::Key::ArrowUp, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::ArrowUp)]);
        step(&mut l, &ctx, vec![press(egui::Key::T, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::T)]);
        assert!(l.mpage.plan_open, "T opens the plans");
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert!(!l.mpage.plan_open, "Esc closes them");
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "and does not leave the page");
        launched_nothing(&l, &last, &before);
        // V is watch mode, as on the header
        step(&mut l, &ctx, vec![press(egui::Key::V, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::V)]);
        assert!(l.observe, "V turned watch mode on");
        assert!(l.running.is_none());
        // A type with terrorists: down from the difficulty rows reaches them, and the arrows step the count
        let mut l = hunt_launcher(dir.path());
        l.terrorists = 12;
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        to_difficulty(&mut l, &ctx);
        for _ in 0..3 {
            if l.mpage.zone == Zone::Terrorists {
                break;
            }
            step(&mut l, &ctx, vec![press(egui::Key::ArrowDown, false)]);
            step(&mut l, &ctx, vec![release(egui::Key::ArrowDown)]);
        }
        assert_eq!(l.mpage.zone, Zone::Terrorists, "the arrows reach the terrorists");
        step(&mut l, &ctx, vec![press(egui::Key::ArrowRight, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::ArrowRight)]);
        assert_eq!(l.terrorists, 13);
    }

    #[test]
    fn the_plan_lists_ring_moves_to_a_row_and_enter_chooses_that_row() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        l.plan_flow.pick = 0;
        l.plan_flow.cursor = 0;
        ring_plan_row(&mut l, &ctx, 2);
        assert_eq!(l.plan_flow.cursor, 2, "the ring is on the row moved to");
        // The pad's confirm and the keyboard's Enter choose the one row the ring shows
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
        assert_eq!(l.plan_flow.pick, 2);
        assert_eq!(l.plan_flow.cursor, 2);
        assert!(l.running.is_none(), "the Enter that chose a plan row started no game, with the old plan or any");
        let (mut l2, _) = squad_launcher(dir.path());
        let ctx2 = egui::Context::default();
        step(&mut l2, &ctx2, vec![]);
        l2.plan_flow.pick = 0;
        l2.plan_flow.cursor = 0;
        ring_plan_row(&mut l2, &ctx2, 2);
        step_with(&mut l2, &ctx2, vec![], vec![super::super::focus::Action::Confirm]);
        assert_eq!(l2.plan_flow.pick, 2, "the pad's A chose the row the ring is on");
    }

    /// A plan of the mission M with one man
    const PLAN_M: &str = "a.map\nA\nM.THT\n1\n\"TeamMember0\" \"Own, Man\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n";

    /// Two missions in the list, M and N
    fn two_missions(dir: &Path) -> Launcher {
        let mut l = launcher(dir);
        l.catalog.custom = vec![(Mode::Assault, vec![
            MissionRef { id: "M".into(), title: "Mission".into(), mode: Mode::Assault, picture: None, viewer: None },
            MissionRef { id: "N".into(), title: "Next".into(), mode: Mode::Assault, picture: None, viewer: None },
        ])];
        l.textures.insert("rr:n".to_string(), None);
        l
    }

    #[test]
    fn the_ring_on_a_level_is_the_pick_and_f_plays_that_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        l.rr = PathBuf::from("/bin/true");
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.picked.as_deref(), Some("M"));
        assert_eq!(l.mpage.zone, mission_page::Zone::Levels, "the ring starts on the levels, at the pick");
        step(&mut l, &ctx, vec![press(egui::Key::ArrowDown, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::ArrowDown)]);
        assert_eq!(l.picked.as_deref(), Some("N"), "the ring went down with the pick");
        step(&mut l, &ctx, vec![press(egui::Key::F, false)]);
        wait_ended(&mut l, &ctx);
        assert_eq!(l.recent.first().map(|r| r.mission.as_str()), Some("N"), "the level the ring is on was played, not the old pick");
    }

    #[test]
    fn a_plan_row_chosen_over_a_roster_the_player_built_asks_before_it_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        // The player edits what the pick brought
        let og = l.opsgear.as_mut().unwrap();
        og.load_roster(vec![man("Chavez", 0, 0), man("Price", 0, 1)]);
        assert!(og.remove_member(1));
        assert!(!og.from_pick());
        l.choose_plan(2);
        assert_eq!(l.plan_flow.pick, 1, "the first ask changes nothing");
        assert_eq!(l.opsgear.as_ref().unwrap().plan_members().len(), 1);
        assert!(l.opsgear.as_ref().unwrap().note.as_deref().is_some_and(|n| n.contains("replaces the roster")), "{:?}", l.opsgear.as_ref().unwrap().note);
        l.choose_plan(2);
        assert_eq!(l.plan_flow.pick, 1, "the same frame's second ask is the same press");
        l.frames += 1;
        l.choose_plan(2);
        assert_eq!(l.plan_flow.pick, 2, "the second ask of the same row, in a later frame, replaces it");
        // Another row in between starts the question again
        let (mut l, _) = squad_launcher(dir.path());
        let og = l.opsgear.as_mut().unwrap();
        og.load_roster(vec![man("Chavez", 0, 0), man("Price", 0, 1)]);
        og.remove_member(1);
        l.choose_plan(2);
        l.choose_plan(1);
        assert_eq!(l.plan_flow.pick, 1);
        l.choose_plan(2);
        assert_eq!(l.plan_flow.pick, 1, "asked again");
        // The mission's own plan brings its men as any row does, so it asks too
        l.choose_plan(0);
        assert_eq!(l.plan_flow.pick, 1);
        l.frames += 1;
        l.choose_plan(0);
        assert_eq!(l.plan_flow.pick, 0);
        assert_eq!(l.opsgear.as_ref().unwrap().plan_members()[0].name, "Own, Man");
    }

    #[test]
    fn the_plan_folders_are_read_off_the_windows_thread_when_the_mission_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let plans = dir.path().join("scratch/data/plan");
        std::fs::create_dir_all(&plans).unwrap();
        std::fs::write(plans.join("M_mine.pln"), PLAN_M).unwrap();
        let key = l.plan_key("M");
        l.ensure_plans("M");
        assert!(!l.plan_flow.current(&key), "the call returned without having read the folder");
        assert!(l.plan_job.is_some());
        for _ in 0..3000 {
            l.ensure_plans("M");
            if l.plan_flow.current(&key) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(l.plan_flow.current(&key), "the list never came");
        assert!(l.plan_flow.list.iter().any(|e| e.name == "M_mine"), "{:?}", l.plan_flow.list.iter().map(|e| e.name.clone()).collect::<Vec<_>>());
        // Another mission's list is not shown while it is being read
        l.ensure_plans("N");
        assert!(!l.plan_flow.holds(&l.plan_key("N")));
    }

    #[test]
    fn an_input_methods_preedit_and_a_raw_esc_leave_the_search_alone_and_enter_plays_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let at = find_centre();
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![]] {
            step(&mut l, &ctx, events);
        }
        assert!(ops_gear::typing(&ctx));
        step(&mut l, &ctx, vec![egui::Event::Ime(egui::ImeEvent::Preedit { text: "m".to_string(), active_range_chars: None })]);
        step(&mut l, &ctx, vec![egui::Event::Ime(egui::ImeEvent::Commit("mis".to_string()))]);
        assert_eq!(l.filter, "mis", "the committed text reached the box");
        // A candidate cancelled: the method also sends an Esc, which is the box's
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert!(l.running.is_none());
        assert_eq!(l.filter, "mis", "the search was cleared");
        assert_eq!(l.picked.as_deref(), Some("M"), "the pick was cleared");
    }

    #[test]
    fn a_second_enter_after_choosing_a_difficulty_by_keyboard_starts_nothing_either() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        to_difficulty(&mut l, &ctx);
        // The first Enter leaves the rows for the levels; the next is NEXT, never a start
        for _ in 0..2 {
            step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
            step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
            step(&mut l, &ctx, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(30));
            step(&mut l, &ctx, vec![]);
            ops_gear::release_focus(&ctx);
        }
        launched_nothing(&l, &last, &before);
    }

    #[test]
    fn tab_and_enter_in_one_batch_with_nothing_focused_start_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::Tab, false), press(egui::Key::Enter, false)]);
        launched_nothing(&l, &last, &before);
    }

    #[test]
    fn after_a_click_on_a_control_the_keyboard_is_the_launchers_again_and_f_plays() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let r = super::super::mission_layout::layout([1280.0, 800.0], 6, 1, 0.0, false).difficulties[0];
        let at = egui::pos2(r.x + r.w / 2.0, r.y + r.h / 2.0);
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        step(&mut l, &ctx, vec![egui::Event::PointerMoved(at)]);
        step(&mut l, &ctx, vec![click(true)]);
        step(&mut l, &ctx, vec![click(false)]);
        assert_eq!(l.difficulty, Difficulty::Easy, "the click chose the row");
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::F, false)]);
        assert_eq!(l.difficulty, Difficulty::Easy, "F did not change it");
        assert!(l.running.is_some() || l.queued_play.is_some(), "F plays, as PLAY's key says");
    }

    #[test]
    fn the_pad_leaves_the_find_box_and_the_search_stays() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let at = find_centre();
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![egui::Event::Text("mis".to_string())], vec![]] {
            step(&mut l, &ctx, events);
        }
        assert!(ops_gear::typing(&ctx));
        for button in [Action::Back, Action::Confirm, Action::Start, Action::X] {
            step_with(&mut l, &ctx, vec![], vec![button]);
            assert!(!ops_gear::typing(&ctx), "{button:?} left the box");
            assert_eq!(l.filter, "mis");
            assert!(l.running.is_none(), "{button:?} started a game from the box");
            for events in [vec![egui::Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![]] {
                step(&mut l, &ctx, events);
            }
            assert!(ops_gear::typing(&ctx));
        }
    }

    #[test]
    fn a_game_that_started_is_the_plan_last_played_and_no_half_written_file_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        l.rr = PathBuf::from("/bin/true");
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        l.play(&ctx, "M");
        for _ in 0..3000 {
            step(&mut l, &ctx, vec![]);
            if l.running.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(l.running.is_none());
        assert_ne!(std::fs::read(&last).unwrap(), before, "the game ran: its plan is the one last played");
        let mut left: Vec<_> = std::fs::read_dir(last.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        left.sort();
        // The milestone plan and our copy of it
        assert_eq!(left, [crate::plan::last_played::FILE, "mileston.pln"], "{left:?}");
    }

    #[test]
    fn men_per_team_changes_its_own_line_of_the_settings_and_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let cfg = dir.path().join("scratch/rr.cfg");
        std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        // A settings file that is not UTF-8 throughout, as every other reader takes it
        std::fs::write(&cfg, b"bind x \"say \xe9\"\nteam_size 4\nr_fog 0\n").unwrap();
        l.set_men(5);
        let text = String::from_utf8_lossy(&std::fs::read(&cfg).unwrap()).into_owned();
        assert!(text.contains("bind x") && text.contains("r_fog 0") && text.contains("team_size 5"), "{text:?}");
        assert!(!text.contains("team_size 4"), "{text:?}");
        // One that cannot be read is left as it is, and the player is told
        std::fs::remove_file(&cfg).unwrap();
        std::fs::create_dir(&cfg).unwrap();
        l.set_men(6);
        assert!(l.last.as_deref().is_some_and(|t| t.contains("Could not")), "{:?}", l.last);
    }

    #[test]
    fn the_plan_picked_again_puts_its_men_back_on_an_emptied_roster() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        assert!(l.gear().remove_member(0));
        assert_eq!((l.plan_flow.pick, l.gear().members()), (1, 0));
        l.choose_plan(1);
        assert_eq!(l.gear().members(), 1, "the plan's men did not come back: {:?}", l.gear().note);
        assert!(l.gear().note.as_deref().is_some_and(|n| n.contains("yours to change")), "{:?}", l.gear().note);
    }

    #[test]
    fn the_men_a_chosen_plan_brings_past_the_team_size_are_named() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = plan_list_launcher(dir.path(), &["five"]);
        let plan = l.plan_flow.list[1].plan.as_mut().unwrap();
        plan.members = ["One", "Two", "Three", "Four", "Fifth"].iter().enumerate().map(|(i, n)| man(n, 0, i as i32)).collect();
        l.choose_plan(1);
        assert_eq!(l.gear().members(), 4);
        let note = l.gear().note.clone().unwrap_or_default();
        assert!(note.contains("FIFTH") && note.contains("left the roster") && note.contains("yours to change"), "{note:?}");
    }

    #[test]
    fn a_plan_the_new_difficulty_does_not_list_is_said_to_be_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = plan_list_launcher(dir.path(), &["mine"]);
        l.choose_plan(1);
        l.gear().note = None;
        let answer = |l: &mut Launcher, d: Difficulty, files: &[&str]| {
            l.difficulty = d;
            let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
            l.plan_job = Some((l.plan_key("M"), rx));
            l.plan_job_at = l.plan_flow.generation;
            tx.send(plans_named(files)).unwrap();
            l.poll_plans();
        };
        answer(&mut l, Difficulty::Hard, &["other", "mine"]);
        assert_eq!((l.plan_flow.pick, l.gear().members()), (2, 1), "the same file is in the new list: it stays the choice");
        assert_eq!(l.gear().note, None);
        answer(&mut l, Difficulty::Easy, &["other"]);
        assert_eq!((l.plan_flow.pick, l.gear().members()), (0, 0));
        assert!(l.gear().note.as_deref().is_some_and(|n| n.contains("mine")), "{:?}", l.gear().note);
        assert!(l.last.as_deref().is_some_and(|n| n.contains("mine")), "said on MISSION too: {:?}", l.last);
    }

    #[test]
    fn the_missions_pictures_wait_while_a_started_game_runs() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = with_man(dir.path());
        l.renderer = Some(Renderer::start(dir.path().join("no-rr"), None, dir.path().join("thumbs"), || {}));
        let held = |l: &Launcher| l.renderer.as_ref().unwrap().held();
        let (tx, rx) = mpsc::channel();
        l.running = Some(rx);
        step(&mut l, &ctx, vec![]);
        assert!(held(&l), "while the game loads and runs");
        tx.send(Launch::Ended(Outcome::Finished { code: 0 })).unwrap();
        step(&mut l, &ctx, vec![]);
        assert!(!held(&l), "let go when it has ended");
    }

    #[test]
    fn the_team_size_the_game_saved_is_taken_when_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = with_man(dir.path());
        assert_eq!((l.men, l.gear().team_size), (4, 4));
        std::fs::create_dir_all(dir.path().join("scratch")).unwrap();
        std::fs::write(dir.path().join("scratch/rr.cfg"), "team_size 6\n").unwrap();
        let (tx, rx) = mpsc::channel();
        l.running = Some(rx);
        tx.send(Launch::Ended(Outcome::Finished { code: 0 })).unwrap();
        step(&mut l, &ctx, vec![]);
        assert!(l.running.is_none());
        assert_eq!((l.men, l.gear().team_size), (6, 6));
        assert_eq!(l.gear().members(), 1, "the men stay");
    }

    #[test]
    fn an_options_or_orders_file_that_cannot_be_written_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        for f in ["options.txt", "sorts.txt"] {
            std::fs::create_dir_all(dir.path().join("scratch").join(f)).unwrap();
        }
        l.save_options();
        assert!(l.last.take().is_some_and(|t| t.contains("not saved")), "the options");
        l.mpage.sort = super::mission_page::Sort::Name;
        l.keep_sorts();
        assert!(l.last.take().is_some_and(|t| t.contains("not saved")), "the orders");
    }

    #[test]
    fn a_plan_list_whose_thread_died_is_not_started_again_every_frame() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let key = l.plan_key("M");
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        drop(tx);
        l.plan_job = Some((key.clone(), rx));
        l.ensure_plans("M");
        assert!(l.plan_job.is_none());
        l.ensure_plans("M");
        assert!(l.plan_job.is_none(), "another thread was started for the same list");
        // Another mission is another list
        l.ensure_plans("N");
        assert!(l.plan_job.is_some());
    }

    #[test]
    fn a_new_list_is_not_started_while_an_old_one_is_still_being_read() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        l.plan_job = Some((l.plan_key("M"), rx));
        l.ensure_plans("N");
        assert_eq!(l.plan_job.as_ref().map(|(k, _)| k.clone()), Some(l.plan_key("M")), "one thread at a time");
        drop(tx);
    }

    #[test]
    fn the_question_over_a_built_roster_is_said_on_the_mission_screen_and_forgotten_with_the_mission() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        let og = l.opsgear.as_mut().unwrap();
        og.load_roster(vec![man("Chavez", 0, 0), man("Price", 0, 1)]);
        og.remove_member(1);
        l.choose_plan(2);
        assert!(l.last.as_deref().is_some_and(|t| t.contains("replaces the roster")), "{:?}", l.last);
        assert!(l.plan_confirm.is_some());
        l.difficulty = Difficulty::Hard;
        l.ensure_plans("M");
        assert!(l.plan_confirm.is_none(), "another difficulty is another list: the question is dropped");
    }

    #[test]
    fn the_plan_rows_of_the_last_mission_are_not_rings_once_another_is_picked() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        let row = plan_flow::row_id(&l.plan_flow.list, 1);
        assert!(l.is_ring(row));
        l.catalog.custom[0].1.push(MissionRef { id: "N".into(), title: "Next".into(), mode: Mode::Assault, picture: None, viewer: None });
        l.picked = Some("N".to_string());
        assert!(!l.is_ring(row), "the list held is the old mission's");
    }

    #[test]
    fn one_esc_leaves_the_crosshair_page_even_with_a_control_focused() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        l.open_options(flow::CROSSHAIR_GROUP);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        // Tab gives no native control the focus here (the page has none); one Esc leaves, in its column too
        step(&mut l, &ctx, vec![press(egui::Key::Tab, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Tab)]);
        step_with(&mut l, &ctx, vec![], vec![super::super::focus::Action::Move(super::super::focus::Dir::Right)]);
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "the first Esc left the page for the one OPTIONS was opened from");
    }

    #[test]
    fn a_second_start_asked_while_one_runs_writes_no_plan() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        let (_tx, rx) = mpsc::channel::<Launch>();
        l.running = Some(rx);
        l.play(&ctx, "M");
        assert_eq!(std::fs::read(&last).unwrap(), before, "the plan last played was replaced");
        assert!(!dir.path().join("scratch/data/launch-plans").exists(), "a squad's plan was written");
    }

    #[test]
    fn a_start_that_fails_leaves_the_plan_last_played_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        l.play(&ctx, "M");
        assert!(l.running.is_some(), "the start was tried");
        for _ in 0..200 {
            step(&mut l, &ctx, vec![]);
            if l.running.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(l.running.is_none(), "the failed start was never reported");
        assert!(l.last.as_deref().is_some_and(|t| t.starts_with("Not started: ")), "{:?}", l.last);
        assert_eq!(std::fs::read(&last).unwrap(), before, "a game that did not start is not the plan last played");
        // With none played before, none is left
        std::fs::remove_file(&last).unwrap();
        l.play(&ctx, "M");
        for _ in 0..200 {
            step(&mut l, &ctx, vec![]);
            if l.running.is_none() && l.queued_play.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!last.exists());
    }

    /// An install with the campaign pack "Rainbow Six": its list's campaign is CL01, CL02, CL03, and the install's own
    /// campaign camp0000 "RAINBOW" (veteran) has reached CL01 and CL02; the launcher on its CAMPAIGN page
    fn campaign_launcher(dir: &Path) -> Launcher {
        campaign_launcher_with(dir, true)
    }

    /// CL02's own plan: no men, one team with a start and a step
    pub(super) fn campaign_plan() -> crate::plan::Plan {
        let team = crate::plan::Team { number: 0, starts: vec![([1.0, 2.0, 3.0], 0)], orders: vec![crate::plan::Step::MoveTo { at: [1.0, 2.0, 3.0], flag: 0 }], has_plan: true, ..Default::default() };
        crate::plan::Plan { map: "cl02.map".into(), dir: "CL02".into(), mission: "CL02.MIS".into(), teams: vec![team], ..Default::default() }
    }

    /// RAINBOW's newest mission (CL02) entered by RESUME (the pad's A), Bravo's saved health `bravo`: the flow's first page
    fn campaign_flow(dir: &Path, bravo: u32) -> (Launcher, egui::Context) {
        let mut l = campaign_launcher_roster(dir, true, bravo);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![super::super::focus::Action::Confirm]);
        assert!(l.screen.in_flow(), "RESUME enters the flow: {:?} {:?}", l.screen, l.last);
        (l, ctx)
    }

    /// The place in the roster screens' operatives of the man of actor file `actor`
    pub(super) fn op_at(l: &Launcher, actor: &str) -> usize {
        l.opsgear.as_ref().unwrap().ops.iter().position(|o| o.actor.eq_ignore_ascii_case(actor)).unwrap()
    }

    #[test]
    fn campaign_flow_play_starts_rr_with_the_squad_plan_state() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx) = campaign_flow(dir.path(), 0);
        let s = l.campaign_session.clone().expect("the campaign mission the flow is for");
        assert_eq!((s.pack.as_str(), s.folder.as_str(), s.mission.as_str(), s.roster.len()), ("Rainbow Six", "camp0000", "CL02.mis", 2), "the save's roster");
        assert_eq!(s.kits, ["k1.kit", "k2.kit", "k3.kit", "k4.kit", "k5.kit"], "the mission list record's kits");
        // Nobody on the roster: nothing to play
        assert!(l.campaign_squad().is_err());
        let k = op_at(&l, "Alpha.act");
        l.opsgear.as_mut().unwrap().ops_primary(k);
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1, "{:?}", l.opsgear.as_ref().unwrap().note);
        let name = l.opsgear.as_ref().unwrap().ops[k].name.clone();
        // The squad's plan: the mission's own plan with the roster built here, for rr's campaign state
        let (spec, planned) = l.campaign_squad().expect("a squad to play");
        assert_eq!(planned.plan.members.iter().map(|m| m.name.clone()).collect::<Vec<_>>(), [name]);
        assert_eq!(planned.plan.teams.len(), 1, "the mission's teams");
        assert_eq!((spec.mission.as_str(), spec.shell_return.as_deref()), ("CL02", Some("campaign:play:Rainbow Six:camp0000:CL02.mis")));
        // PLAY starts rr with it
        l.rr = PathBuf::from("true");
        l.play_squad(&ctx);
        assert_eq!(l.specs.last().and_then(|s| s.shell_return.clone()).as_deref(), Some("campaign:play:Rainbow Six:camp0000:CL02.mis"));
        // Once the game has ended the campaign's page shows again, read again
        for _ in 0..3000 {
            step(&mut l, &ctx, vec![]);
            if l.running.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(l.running.is_none());
        assert_eq!(l.screen, Screen::Campaign, "{:?}", l.last);
        assert!(l.campaign_session.is_none());
    }

    #[test]
    fn dead_men_from_the_save_cannot_be_added() {
        for (bravo, word) in [(3, "dead"), (2, "incapacitated")] {
            let dir = tempfile::tempdir().unwrap();
            let (mut l, _ctx) = campaign_flow(dir.path(), bravo);
            let (a, b) = (op_at(&l, "Alpha.act"), op_at(&l, "Bravo.act"));
            let og = l.opsgear.as_mut().unwrap();
            assert_eq!(og.ops[b].health as u32, bravo, "the save's health on his face");
            assert!(!super::super::roster_model::fit(&og.ops[b]), "{word}: unfit");
            og.ops_primary(b);
            assert_eq!(og.members(), 0, "a {word} man cannot be added");
            og.ops_primary(a);
            assert_eq!(og.members(), 1, "a healthy one can");
        }
    }

    #[test]
    fn the_campaign_flow_back_returns_to_campaign() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx) = campaign_flow(dir.path(), 3);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Campaign, "Back passes over the custom mission's page");
        assert!(l.campaign_session.is_none(), "the campaign mission is left");
        let b = op_at(&l, "Bravo.act");
        assert_eq!(l.opsgear.as_ref().unwrap().ops[b].health, 0, "out of the campaign everyone is offered well again");
        // With a man added, Back asks first, and its YES goes to the campaign
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx) = campaign_flow(dir.path(), 0);
        let a = op_at(&l, "Alpha.act");
        let og = l.opsgear.as_mut().unwrap();
        og.ops_primary(a);
        // counted as a change, as a frame of OPERATORS counts one
        og.revision += 1;
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.prompt, Some(Ask::CancelMission { to: Screen::Campaign }));
        // The MISSION tab (LB) leaves for the campaign too
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx) = campaign_flow(dir.path(), 0);
        step_with(&mut l, &ctx, vec![], vec![Action::LB]);
        assert_eq!(l.screen, Screen::Campaign, "LB");
    }

    /// `campaign_launcher`, with the install's own campaign RAINBOW only when `shipped`
    fn campaign_launcher_with(dir: &Path, shipped: bool) -> Launcher {
        campaign_launcher_roster(dir, shipped, 0)
    }

    /// `campaign_launcher_with`, RAINBOW's saves holding two men, Alpha (healthy) and Bravo with the health state `bravo`
    /// (0 healthy .. 3 dead), both available; CL02 has a plan of its own
    pub(super) fn campaign_launcher_roster(dir: &Path, shipped: bool, bravo: u32) -> Launcher {
        let write = |rel: &str, text: &[u8]| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let kits = "\"k1.kit\"\t\"k2.kit\"\t\"k3.kit\"\t\"k4.kit\"\t\"k5.kit\"\n";
        let mut lst = String::from("// h\n3\t// total\n3\t// campaign\n");
        for m in ["CL01", "CL02", "CL03"] {
            lst += &format!("\"{m}.mis\"\n\"{m}.brf\"\n\"{m}.int\"\n\"{m}.spl\"\n{kits}");
        }
        write("mods/Rainbow Six/mission/mission.lst", lst.as_bytes());
        write("ModsSettings.txt", b"\"\\mods\\Rainbow Six\"\n");
        write("mods/Rainbow Six/actor/Alpha.act", b"\"Ace, Al\"\t// actor name\n82\t// stamina\n");
        write("mods/Rainbow Six/actor/Bravo.act", b"\"Bee, Bo\"\t// actor name\n50\t// stamina\n");
        write("mods/Rainbow Six/mission/CL02.mis", b"\"cl02.map\"\n\"CL02\"\nMSN_CL02\n\"cl02.pln\"\t// default plan\nBeginTeams\n");
        let plan_file = dir.join("mods/Rainbow Six/plan/cl02.pln");
        std::fs::create_dir_all(plan_file.parent().unwrap()).unwrap();
        crate::plan::write::save(&campaign_plan(), &plan_file).unwrap();
        if shipped {
            let record = crate::campaign_save::CampaignRecord { name: "RAINBOW".into(), folder: "camp0000".into(), difficulty: 1, flag: true, tail: "0".into() };
            write("mods/Rainbow Six/save/camp0000.cmp", record.to_text().as_bytes());
            let man = |name: &str, health: u32| crate::campaign_save::RosterEntry { name: name.into(), health, wound: 0, carry_a: 0, fatigued: false, carry_b: 0, went_last: false, available: true };
            for f in ["CL01", "CL02"] {
                let sav = crate::campaign_save::SaveFile { mission: format!("{f}.MIS"), campaign_file: "camp0000.cmp".into(), roster_second: 0, roster: vec![man("Alpha.act", 0), man("Bravo.act", bravo)], results: None };
                write(&format!("mods/Rainbow Six/save/camp0000/{f}.sav"), &sav.to_bytes().unwrap());
            }
        }
        let mut l = home_launcher(dir);
        l.open_campaigns();
        l
    }

    #[test]
    fn the_newest_mission_focuses_resume_and_dims_the_five() {
        use campaign_page::{Choice, Zone};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.screen, Screen::Campaign);
        assert_eq!(l.campaign_packs.len(), 1, "{:?}", l.campaign_packs);
        let (c, m) = l.campaign_chosen().expect("RAINBOW is chosen");
        assert_eq!((c.name.as_str(), m.file.as_str()), ("RAINBOW", "CL02.mis"), "the newest mission the campaign reached");
        assert_eq!((l.campaign.zone, l.campaign.choice), (Zone::Choices, Choice::Resume), "RESUME has the focus");
        // LONE WOLF and TERRORIST HUNT are never shown in this game; the other choices are there, dimmed
        assert_eq!(l.campaign_choices(), [(Choice::Resume, true), (Choice::Practice, false), (Choice::ViewResults, false), (Choice::Branch, false)]);
    }

    #[test]
    fn an_older_mission_focuses_practice() {
        use super::super::focus::{Action, Dir};
        use campaign_page::{Choice, Zone};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        // B goes back to the missions, Up picks the older one
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.campaign.zone, Zone::Missions, "B from the choices: the missions");
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Up)]);
        assert_eq!(l.campaign_chosen().map(|(_, m)| m.file.clone()).as_deref(), Some("CL01.mis"));
        assert_eq!(l.campaign.choice, Choice::Practice, "the older mission's first choice");
        assert_eq!(l.campaign_choices(), [(Choice::Resume, false), (Choice::Practice, true), (Choice::ViewResults, false), (Choice::Branch, true)], "VIEW MISSION RESULTS waits for the RESULTS page");
        assert_eq!(campaign_page::off_note(Choice::ViewResults, campaign_page::row_rights(l.campaign_chosen().unwrap().0, 0)), campaign_page::RESULTS_NOTE);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!((l.campaign.zone, l.campaign.choice), (Zone::Choices, Choice::Practice), "A goes to the choices on PRACTICE");
        // A locked mission (not reached) has no choice on
        step_with(&mut l, &ctx, vec![], vec![Action::Back, Action::Move(Dir::Down), Action::Move(Dir::Down)]);
        assert_eq!(l.campaign_chosen().map(|(_, m)| m.file.clone()).as_deref(), Some("CL03.mis"));
        assert!(l.campaign_choices().iter().all(|(_, on)| !on), "{:?}", l.campaign_choices());
        // B from the missions goes HOME
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Home);
    }

    #[test]
    fn y_resumes_in_the_games_planning_with_its_state() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let state = |l: &Launcher| l.specs.last().and_then(|s| s.shell_return.clone());
        // The pad's Y
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Y]);
        assert_eq!(state(&l).as_deref(), Some("campaign:plan:Rainbow Six:camp0000:CL02.mis"));
        // The keyboard's T
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::T, false)]);
        assert_eq!(state(&l).as_deref(), Some("campaign:plan:Rainbow Six:camp0000:CL02.mis"), "T");
        // On an older mission RESUME is off: Y starts nothing
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Back, Action::Move(Dir::Up)]);
        step_with(&mut l, &ctx, vec![], vec![Action::Y]);
        assert_eq!(state(&l), None, "an older mission is not resumed");
    }

    #[test]
    fn a_enters_the_flow_on_briefing_with_the_campaigns_roster() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let next = Screen::Flow(Page::Briefing);
        // The pad's A on RESUME
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.screen, next, "NEXT: BRIEFING");
        assert_eq!(l.origin, Origin::Campaign);
        assert_eq!(l.campaign_session.as_ref().map(|s| (s.pack.as_str(), s.folder.as_str(), s.mission.as_str())), Some(("Rainbow Six", "camp0000", "CL02.mis")), "the campaign mission the flow is for");
        assert!(l.specs.is_empty(), "nothing started yet");
        // Enter does the same; the mouse on NEXT: BRIEFING too
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.screen, next, "Enter");
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        let at = l.campaign.primary_rect.expect("the primary is drawn").center();
        click_at(&mut l, &ctx, at);
        assert_eq!(l.screen, next, "a click on NEXT: BRIEFING");
    }

    #[test]
    fn pad_mouse_and_keys_reach_every_choice() {
        use super::super::focus::{Action, Dir};
        use campaign_page::{Choice, Zone};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let older = |l: &mut Launcher, ctx: &egui::Context| {
            step(l, ctx, vec![]);
            step_with(l, ctx, vec![], vec![Action::Back, Action::Move(Dir::Up), Action::Confirm]);
            step(l, ctx, vec![]);
        };
        let on = [Choice::Practice, Choice::Branch];
        // The pad: down through the choices that are on, A uses the focused one
        let mut l = campaign_launcher(dir.path());
        older(&mut l, &ctx);
        let mut seen = vec![l.campaign.choice];
        for _ in 0..4 {
            step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
            seen.push(l.campaign.choice);
        }
        assert_eq!(seen, [Choice::Practice, Choice::Branch, Choice::Branch, Choice::Branch, Choice::Branch], "the pad stops at the last");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.campaign.used, Some(Choice::Branch), "A uses BRANCH");
        assert!(l.campaign.entry.as_ref().is_some_and(|e| e.branch_of.is_some()), "BRANCH opens the name entry");
        // The keys: arrows and Enter
        let mut l = campaign_launcher(dir.path());
        older(&mut l, &ctx);
        step(&mut l, &ctx, vec![press(egui::Key::ArrowDown, false)]);
        assert_eq!(l.campaign.choice, Choice::Branch);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.campaign.used, Some(Choice::Branch), "Enter");
        // The mouse: a click on each choice that is on uses it; one that is off does nothing
        let mut l = campaign_launcher(dir.path());
        older(&mut l, &ctx);
        // (PRACTICE last: its start is under way after it)
        for c in on.into_iter().rev() {
            let at = l.campaign.choice_rects.iter().find(|(k, _)| *k == c).map(|(_, r)| r.center()).expect("drawn");
            click_at(&mut l, &ctx, at);
            assert_eq!((l.campaign.zone, l.campaign.choice, l.campaign.used), (Zone::Choices, c, Some(c)), "a click on {c:?}");
            // BRANCH's name entry closed again, PRACTICE's start forgotten
            l.campaign.entry = None;
            l.specs.clear();
        }
        l.campaign.used = None;
        let at = l.campaign.choice_rects.iter().find(|(k, _)| *k == Choice::Resume).map(|(_, r)| r.center()).expect("drawn");
        click_at(&mut l, &ctx, at);
        assert_eq!(l.campaign.used, None, "RESUME is off on an older mission");
        // The newest mission's RESUME by the mouse: NEXT: BRIEFING
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        let at = l.campaign.choice_rects.iter().find(|(k, _)| *k == Choice::Resume).map(|(_, r)| r.center()).expect("drawn");
        click_at(&mut l, &ctx, at);
        assert_eq!(l.origin, Origin::Campaign);
        assert!(l.screen.in_flow(), "a click on RESUME enters the flow");
        // A click on a mission row chooses it, on a campaign row chooses the campaign
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        let at = l.campaign.mission_rects.first().map(|r| r.center()).expect("drawn");
        click_at(&mut l, &ctx, at);
        assert_eq!((l.campaign.zone, l.campaign.mission), (Zone::Missions, 0));
        assert_eq!(l.campaign.choice, Choice::Practice);
    }

    /// The user data folder's save area of the campaign launcher's pack
    fn user_roots(l: &Launcher, dir: &Path) -> crate::campaign_save::SaveRoots {
        crate::campaign_save::SaveRoots::for_pack(dir, "Rainbow Six", l.user.as_deref().expect("a user data folder"))
    }

    #[test]
    fn delete_asks_and_removes_only_user_campaigns() {
        use super::super::focus::{Action, Dir};
        use campaign_page::Zone;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher(dir.path());
        let roots = user_roots(&l, dir.path());
        crate::campaign_save::new_campaign(&roots, "MINE", 0).unwrap();
        l.campaign_read();
        step(&mut l, &ctx, vec![]);
        let names: Vec<String> = campaign_page::flat(&l.campaign_packs).iter().map(|c| c.name.clone()).collect();
        assert_eq!(names, ["MINE", "RAINBOW"], "the user data folder's first");
        // The install's own campaign: DELETE is off, with why
        l.campaign.zone = Zone::Campaigns;
        let all = campaign_page::flat(&l.campaign_packs).into_iter().cloned().collect::<Vec<_>>();
        l.campaign.choose_campaign(1, &all.iter().collect::<Vec<_>>(), &campaign_page::shown(campaign_page::LONE_WOLF_HUNT_SHOWN));
        assert_eq!(l.campaign_delete_note(), Some(campaign_page::SHIPPED_NOTE));
        l.campaign.left = 3;
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.prompt, None, "no question for the install's own campaign");
        assert!(dir.path().join("mods/Rainbow Six/save/camp0000.cmp").exists());
        // The player's own, chosen from DELETE with left and right (no other campaign passed on the way): A asks; NO keeps it
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Left)]);
        assert_eq!(l.campaign_chosen().map(|(c, _)| c.name.clone()).as_deref(), Some("MINE"));
        assert_eq!(l.campaign_delete_note(), None);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Right), Action::Move(Dir::Right)]);
        assert_eq!(l.campaign_chosen().map(|(c, _)| c.name.clone()).as_deref(), Some("MINE"), "right goes round");
        assert_eq!(l.campaign.left, 3, "DELETE keeps the focus");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(matches!(&l.prompt, Some(Ask::DeleteCampaign { pack, folder, .. }) if pack == "Rainbow Six" && folder == "camp0001"), "{:?}", l.prompt);
        assert_eq!(l.prompt.as_ref().map(|a| a.key()), Some("SPM_PROMPT_TEXT"), "the game's question");
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.prompt, None);
        assert!(roots.user.join("camp0001.cmp").exists(), "NO keeps it");
        // YES removes its file and folder; the install's own stays listed
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        step(&mut l, &ctx, vec![]);
        assert!(!roots.user.join("camp0001.cmp").exists() && !roots.user.join("camp0001").exists());
        assert_eq!(campaign_page::flat(&l.campaign_packs).iter().map(|c| c.name.clone()).collect::<Vec<_>>(), ["RAINBOW"]);
        // The pack's last campaign, the player's own: the click on DELETE asks, YES leaves "No campaign yet" and NEW focused
        let dir = tempfile::tempdir().unwrap();
        let mut l = campaign_launcher_with(dir.path(), false);
        let roots = user_roots(&l, dir.path());
        crate::campaign_save::new_campaign(&roots, "MINE", 0).unwrap();
        l.campaign_read();
        step(&mut l, &ctx, vec![]);
        let at = l.campaign.delete_rect.expect("DELETE is drawn").center();
        click_at(&mut l, &ctx, at);
        assert!(matches!(&l.prompt, Some(Ask::DeleteCampaign { pack, folder, .. }) if pack == "Rainbow Six" && folder == "camp0000"), "a click on DELETE asks");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        step(&mut l, &ctx, vec![]);
        assert!(campaign_page::flat(&l.campaign_packs).is_empty());
        assert_eq!((l.campaign.zone, l.campaign.left), (Zone::Campaigns, 0), "NEW has the focus");
    }

    /// Waits for the launch thread to end (at most half a minute: a busy machine is slow to start it)
    fn wait_launch(l: &mut Launcher, ctx: &egui::Context) {
        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_secs(30) {
            step(l, ctx, vec![]);
            if l.running.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(l.running.is_none(), "the launch never ended");
    }

    #[test]
    fn after_a_campaign_play_the_campaign_played_is_chosen_again() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx) = campaign_flow(dir.path(), 0);
        // Another campaign that the page would open on (the last listed with a mission reached)
        let roots = user_roots(&l, dir.path());
        let zed = crate::campaign_save::new_campaign(&roots, "ZED", 0).unwrap();
        let sav = crate::campaign_save::SaveFile { mission: "CL01.MIS".into(), campaign_file: format!("{}.cmp", zed.stem), roster_second: 0, roster: Vec::new(), results: None };
        crate::campaign_save::write_sav(&roots, &zed, "CL01.mis", &sav).unwrap();
        let k = op_at(&l, "Alpha.act");
        l.opsgear.as_mut().unwrap().ops_primary(k);
        l.rr = PathBuf::from("true");
        l.play_squad(&ctx);
        wait_launch(&mut l, &ctx);
        assert_eq!(l.screen, Screen::Campaign);
        assert_eq!(l.campaign_chosen().map(|(c, m)| (c.name.clone(), m.file.clone())), Some(("RAINBOW".to_string(), "CL02.mis".to_string())), "the campaign and mission played");
    }

    #[test]
    fn with_no_user_data_folder_new_makes_nothing_and_says_why() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher_with(dir.path(), false);
        step(&mut l, &ctx, vec![]);
        l.user = None;
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        l.campaign.entry.as_mut().expect("NEW's entry").set_name("Bravo");
        l.campaign.entry.as_mut().unwrap().focus = campaign_dialogs::Field::Enter;
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        let e = l.campaign.entry.clone().expect("the entry stays");
        assert!(e.failed.is_some(), "why nothing was made");
        assert!(!std::path::Path::new("saves").exists(), "no relative save folder is made");
        assert!(l.campaign_session.is_none());
    }

    #[test]
    fn the_delete_question_names_the_campaign_and_yes_checks_it_is_still_that_one() {
        use super::super::focus::Action;
        use campaign_page::Zone;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher(dir.path());
        let roots = user_roots(&l, dir.path());
        crate::campaign_save::new_campaign(&roots, "MINE", 0).unwrap();
        l.campaign_read();
        step(&mut l, &ctx, vec![]);
        l.campaign.zone = Zone::Campaigns;
        let all = campaign_page::flat(&l.campaign_packs).into_iter().cloned().collect::<Vec<_>>();
        let n = all.len();
        l.campaign.choose_campaign(0, &all.iter().collect::<Vec<_>>(), &campaign_page::shown(campaign_page::LONE_WOLF_HUNT_SHOWN));
        l.campaign.left = n + 1;
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        let ask = l.prompt.clone().expect("DELETE asks");
        let text = l.ask_text(&ask);
        for part in ["MINE", "Rainbow Six"] {
            assert!(text.contains(part), "{text:?} names {part}");
        }
        assert!(text.to_uppercase().contains(&l.campaign_difficulty(0).to_uppercase()), "{text:?} names the difficulty");
        // The record is replaced before YES: another campaign now has that file
        std::fs::write(roots.user.join("camp0001.cmp"), "//-- CAMPAIGN --\r\n\"OTHER\"\r\ncamp0001\r\n0\r\n1\r\n0\r\n").unwrap();
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        step(&mut l, &ctx, vec![]);
        assert!(roots.user.join("camp0001.cmp").exists(), "OTHER is not the campaign asked about: kept");
    }

    #[test]
    fn delete_keeps_its_target_in_view() {
        // On DELETE the left list follows the campaign DELETE removes
        assert_eq!(campaign_page::follow_row(campaign_page::Zone::Campaigns, 7, 3, 6), Some(3));
        assert_eq!(campaign_page::follow_row(campaign_page::Zone::Campaigns, 2, 3, 6), Some(2));
        assert_eq!(campaign_page::follow_row(campaign_page::Zone::Missions, 2, 3, 6), None);
    }

    #[test]
    fn new_can_be_made_in_a_pack_with_no_campaign() {
        use super::super::focus::{Action, Dir};
        use campaign_page::Zone;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher(dir.path());
        let kits = "\"k1.kit\"\t\"k2.kit\"\t\"k3.kit\"\t\"k4.kit\"\t\"k5.kit\"\n";
        let lst = format!("// h\n1\t// total\n1\t// campaign\n\"TD01.mis\"\n\"TD01.brf\"\n\"TD01.int\"\n\"TD01.spl\"\n{kits}");
        std::fs::create_dir_all(dir.path().join("mods/Take Down/mission")).unwrap();
        std::fs::write(dir.path().join("mods/Take Down/mission/mission.lst"), lst).unwrap();
        l.campaign_read();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.campaign_packs.iter().map(|(p, cs)| (p.clone(), cs.len())).collect::<Vec<_>>(), [("Rainbow Six".to_string(), 1), ("Take Down".to_string(), 0)]);
        // NEW has the focus; right chooses the pack it makes the campaign in
        let n = campaign_page::flat(&l.campaign_packs).len();
        l.campaign.zone = Zone::Campaigns;
        l.campaign.left = n;
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Right)]);
        assert_eq!((l.campaign.zone, l.campaign.left), (Zone::Campaigns, n), "NEW keeps the focus");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.campaign.entry.as_ref().map(|e| e.pack.clone()).as_deref(), Some("Take Down"));
    }

    #[test]
    fn a_campaign_flows_roster_is_its_packs_men_only() {
        let dir = tempfile::tempdir().unwrap();
        // Take Down's man is in the menus' set, not in the Rainbow Six campaign's
        std::fs::create_dir_all(dir.path().join("mods/Take Down/actor")).unwrap();
        std::fs::write(dir.path().join("mods/Take Down/actor/Tango.act"), b"\"Tan, Go\"\t// actor name\n60\t// stamina\n").unwrap();
        let (l, _ctx) = campaign_flow(dir.path(), 0);
        let actors: Vec<String> = l.opsgear.as_ref().unwrap().ops.iter().map(|o| o.actor.clone()).collect();
        assert!(!actors.iter().any(|a| a.eq_ignore_ascii_case("Tango.act")), "{actors:?}");
        assert!(actors.iter().any(|a| a.eq_ignore_ascii_case("Alpha.act")), "{actors:?}");
    }

    #[test]
    fn a_campaign_missions_flow_takes_nothing_from_the_custom_pick() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = campaign_launcher_roster(dir.path(), true, 0);
        // The level last picked is a LONE WOLF one, its own plan starting every team
        l.catalog.custom = vec![(Mode::LoneWolf, vec![MissionRef { id: "W_LWF".into(), title: "Wolf".into(), mode: Mode::LoneWolf, picture: None, viewer: None }])];
        l.textures.insert("rr:w_lwf".to_string(), None);
        l.mode = Mode::LoneWolf;
        l.picked = Some("W_LWF".into());
        let mut own = campaign_plan();
        own.members = vec![man("Wolf", 0, 0)];
        own.teams = (0..4).map(|n| crate::plan::Team { number: n, ..own.teams[0].clone() }).collect();
        let key = l.plan_key("W_LWF");
        l.plan_flow.refresh(&key, || vec![plan_pick::PlanEntry { kind: Kind::Default, name: "Default plan".into(), path: None, modified: None, plan: Ok(own) }], None);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.campaign_session.is_some());
        l.go(Screen::Flow(Page::Operators));
        step(&mut l, &ctx, vec![]);
        let og = l.opsgear.as_ref().unwrap();
        assert_eq!(og.level_cap(), None, "LONE WOLF's one man is not the campaign mission's");
        assert_eq!(og.auto_mission, Some(("CL02".to_string(), Difficulty::Medium)), "AUTO builds for the campaign mission");
        assert!(og.auto_men.is_empty(), "the campaign's own plan has no men: {:?}", og.auto_men);
        assert_eq!([0, 1, 2, 3].map(|t| og.can_start(t)), [true, false, false, false], "the campaign plan's own starts");
    }

    #[test]
    fn game_controls_and_a_crash_keep_a_campaign_flows_squad() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx) = campaign_flow(dir.path(), 0);
        let k = op_at(&l, "Alpha.act");
        l.opsgear.as_mut().unwrap().ops_primary(k);
        l.open_options(super::super::settings::CONTROLS);
        let options = l.screen;
        l.rr = PathBuf::from("true");
        l.play_game_controls(&ctx);
        wait_launch(&mut l, &ctx);
        assert_eq!(l.screen, options, "back where the controls were opened");
        assert!(l.campaign_session.is_some());
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1, "the squad stays");
        assert!(l.last.as_deref().is_some_and(|t| t.contains("controls") && !t.contains("mission")), "{:?}", l.last);
        // A campaign mission that crashes: the flow as it was
        l.go(Screen::Flow(Page::Operators));
        l.rr = PathBuf::from("false");
        l.play_squad(&ctx);
        wait_launch(&mut l, &ctx);
        assert_eq!(l.screen, Screen::Flow(Page::Operators));
        assert!(l.campaign_session.is_some());
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1, "a crash keeps the squad");
        assert!(l.last.as_deref().is_some_and(|t| t.contains("crash.log")), "{:?}", l.last);
    }

    #[test]
    fn the_custom_squad_is_back_when_a_campaign_flow_is_left() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = campaign_launcher(dir.path());
        let ctx = egui::Context::default();
        l.gear().load_roster(vec![man("Chavez", 0, 0), man("Price", 1, 0)]);
        l.gear().plan.members[0].kit = "Built by hand".into();
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.campaign_session.is_some());
        assert_eq!(l.gear().members(), 0, "the campaign's squad is its own");
        // On to the campaign's next planning without leaving the flow
        let (c, m) = l.campaign_chosen().map(|(c, m)| (c.clone(), m.clone())).unwrap();
        l.campaign_resume(&c, &m);
        l.men = 6;
        l.go(Screen::Home);
        assert!(l.campaign_session.is_none());
        let og = l.gear();
        assert_eq!(og.plan.members.iter().map(|m| (m.name.as_str(), m.kit.as_str())).collect::<Vec<_>>(), [("Chavez", "Built by hand"), ("Price", "Custom Kit")]);
        assert_eq!(og.team_size, 6, "at MEN PER TEAM as it is now");
        assert!(!l.dirty());
    }

    #[test]
    fn watch_reaches_a_campaign_play() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _ctx) = campaign_flow(dir.path(), 0);
        let k = op_at(&l, "Alpha.act");
        l.opsgear.as_mut().unwrap().ops_primary(k);
        l.observe = true;
        let (spec, _) = l.campaign_squad().expect("a squad");
        assert_eq!(spec.shell_return.as_deref(), Some("campaign:watch:Rainbow Six:camp0000:CL02.mis"));
        l.observe = false;
        let (spec, _) = l.campaign_squad().expect("a squad");
        assert_eq!(spec.shell_return.as_deref(), Some("campaign:play:Rainbow Six:camp0000:CL02.mis"));
    }

    #[test]
    fn options_waits_while_the_name_entry_is_up() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher_with(dir.path(), false);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        l.campaign.entry.as_mut().unwrap().focus = campaign_dialogs::Field::Radio(1);
        ops_gear::release_focus(&ctx);
        step_with(&mut l, &ctx, vec![], vec![Action::Options]);
        assert_eq!(l.screen, Screen::Campaign, "OPTIONS does not open over the entry");
        assert!(l.campaign.entry.is_some());
    }

    #[test]
    fn the_campaign_pages_roster_strip_draws_the_prompt_set_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher(dir.path());
        l.options.prompts = "playstation";
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.screen, Screen::Campaign);
        // One prompt set for the whole page: the strip's AUTO showed the keyboard's G under PlayStation pictures
        assert_eq!(l.opsgear.as_ref().map(|og| og.prompt_set), Some(super::super::prompts::Set::PlayStation));
    }

    #[test]
    fn a_proof_never_shows_a_players_own_campaign_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = campaign_launcher(dir.path());
        let roots = user_roots(&l, dir.path());
        crate::campaign_save::new_campaign(&roots, "MY SECRET", 0).unwrap();
        l.campaign_read();
        let all = campaign_page::flat(&l.campaign_packs).into_iter().cloned().collect::<Vec<_>>();
        let own = all.iter().find(|c| !c.shipped).unwrap();
        let shipped = all.iter().find(|c| c.shipped).unwrap();
        assert_eq!(l.campaign_shown_name(own), "MY SECRET", "a player sees his own name");
        l.screenshot = Some(dir.path().join("proof.png"));
        assert!(!l.campaign_shown_name(own).contains("SECRET"), "a proof hides it");
        assert_eq!(l.campaign_shown_name(shipped), "RAINBOW", "the shipped names stay");
    }

    #[test]
    fn a_resume_whose_save_cannot_be_read_says_why_on_the_campaign_page() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher(dir.path());
        // CL02's save is not a save any more
        std::fs::write(dir.path().join("mods/Rainbow Six/save/camp0000/CL02.sav"), b"broken").unwrap();
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.screen, Screen::Campaign, "nothing is entered");
        assert!(l.campaign_note().is_some_and(|n| n.contains("CL02")), "{:?}", l.campaign_note());
        // The install's own campaign's DELETE note says Stock
        assert_eq!(campaign_page::SHIPPED_NOTE, "Stock campaign");
    }

    #[test]
    fn practice_starts_rr_on_the_practice_state() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Back, Action::Move(Dir::Up), Action::Confirm]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.specs.last().and_then(|s| s.shell_return.clone()).as_deref(), Some("campaign:practice:Rainbow Six:camp0000:CL01.mis"));
        assert_eq!(l.screen, Screen::Campaign);
    }

    #[test]
    fn new_opens_the_name_entry_and_enter_goes_into_the_flow_on_its_first_mission() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher_with(dir.path(), false);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        let e = l.campaign.entry.clone().expect("NEW opens the name entry");
        assert_eq!((e.pack.as_str(), e.branch_of.clone(), e.difficulty), ("Rainbow Six", None, 1));
        // The box takes typed text (a keyboard, or the on-screen keyboard typing into it)
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![egui::Event::Text("Bravo".into())]);
        assert_eq!(l.campaign.entry.as_ref().map(|e| e.name.clone()).as_deref(), Some("Bravo"));
        // CANCEL by the mouse leaves it, nothing made
        let at = l.campaign.entry_rects.as_ref().expect("drawn").cancel.center();
        click_at(&mut l, &ctx, at);
        assert!(l.campaign.entry.is_none(), "CANCEL");
        assert!(campaign_page::flat(&l.campaign_packs).is_empty());
        // Again, ENTER: the campaign, its first mission's save, the three questions on, and the flow on that mission
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        l.campaign.entry.as_mut().unwrap().set_name("Bravo");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.campaign.entry.is_none());
        assert_eq!(campaign_page::flat(&l.campaign_packs).iter().map(|c| (c.name.clone(), c.difficulty, c.reached)).collect::<Vec<_>>(), [("Bravo".to_string(), 1, 1)]);
        assert_eq!(l.campaign_session.as_ref().map(|s| (s.pack.as_str(), s.folder.as_str(), s.mission.as_str())), Some(("Rainbow Six", "camp0000", "CL01.mis")));
        assert_eq!(l.origin, Origin::Campaign);
        assert!(l.screen.in_flow(), "{:?}", l.screen);
        assert!(l.specs.is_empty(), "nothing started");
        let cfg = l.config.clone().unwrap();
        for cvar in ["prompt_default_plan", "prompt_execute", "start_prompt"] {
            assert_eq!(crate::config::saved_value(&Ok(cfg.clone()), cvar).as_deref(), Some("1"), "{cvar}");
        }
    }

    #[test]
    fn branch_makes_the_campaign_and_stays_on_its_mission() {
        use super::super::focus::{Action, Dir};
        use campaign_page::{Choice, Zone};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = campaign_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Back, Action::Move(Dir::Up), Action::Confirm]);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        assert_eq!(l.campaign.choice, Choice::Branch);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        let e = l.campaign.entry.clone().expect("the name entry");
        assert_eq!((e.branch_of.clone(), e.difficulty), (Some(("camp0000".to_string(), "CL01.mis".to_string())), 1), "the source's difficulty");
        // A taken name: the game's notice, nothing made
        l.campaign.entry.as_mut().unwrap().set_name("Rainbow");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.campaign.entry.as_ref().is_some_and(|e| e.taken), "SPM_STATUS_TEXT");
        l.campaign.entry.as_mut().unwrap().set_name("Fork");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.campaign.entry.is_none(), "{:?}", l.campaign.entry);
        let (c, m) = l.campaign_chosen().expect("the branch is chosen");
        assert_eq!((c.name.as_str(), c.folder.as_str(), c.difficulty, m.file.as_str()), ("Fork", "camp0001", 1, "CL01.mis"));
        assert_eq!((l.screen, l.campaign.zone, l.campaign.choice), (Screen::Campaign, Zone::Choices, Choice::Resume), "the player RESUMEs it");
    }

    #[test]
    fn esc_and_the_pads_x_are_the_find_boxs_while_it_is_typed_in() {
        use super::super::focus::Action;
        let ctx = egui::Context::default();
        let mut text = String::new();
        let id = egui::Id::new("find");
        for _ in 0..2 {
            frame(&ctx, vec![], |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut text).id(id)).request_focus();
                });
            });
        }
        assert!(ops_gear::typing(&ctx));
        // egui takes the focus off the field on an Esc before the frame reads its keys: that Esc was the field's
        let esc = frame(&ctx, vec![press(egui::Key::Escape, false)], |ui| mission_keys(ui.ctx(), &[], true)).3;
        assert!(!esc, "Esc is not Back while the field is typed in");
        assert!(!ops_gear::typing(&ctx), "the Esc took the focus off the field");
        assert!(frame(&ctx, vec![], |ui| mission_keys(ui.ctx(), &[Action::Back], true)).3, "the pad's B still goes back");
        assert!(!x_enters_plans(&[Action::X], 3, true));
        assert!(x_enters_plans(&[Action::X], 3, false));
        assert!(!x_enters_plans(&[Action::X], 1, false), "no choice of plans, no list to enter");
        // Out of the field, Esc is the list's again (let go and pressed anew: a held Esc does not repeat Back)
        release_all(&ctx);
        let up = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE };
        assert!(frame(&ctx, vec![up, press(egui::Key::Escape, false)], |ui| mission_keys(ui.ctx(), &[], false)).3);
    }

    #[test]
    fn esc_typed_in_the_find_box_does_not_clear_the_search_or_the_pick() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        // A click in the box, then the word typed
        let at = find_centre();
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![egui::Event::Text("mis".to_string())], vec![]] {
            step(&mut l, &ctx, events);
        }
        assert!(ops_gear::typing(&ctx), "the click put the cursor in the Find box");
        assert_eq!(l.filter, "mis");
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert_eq!(l.filter, "mis", "the Esc was the box's");
        assert_eq!(l.picked.as_deref(), Some("M"));
        // With the box left, Esc clears the search
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        assert_eq!(l.filter, "");
    }

    fn release_all(ctx: &egui::Context) {
        ops_gear::release_focus(ctx);
        frame(ctx, vec![], |_| ());
    }

    #[test]
    fn a_steam_pads_first_action_counts_and_the_notice_never_hides_a_failed_start() {
        use super::super::focus::Action;
        let (mut steam, mut seen) = (None, false);
        // A Steam pad shows up in the same frame as its first press: the press is not wiped by the reset
        note_pad(&mut steam, &mut seen, true, &[Action::Confirm]);
        assert!(seen && steam == Some(true));
        // A stick drifting says nothing
        let (mut steam, mut seen) = (Some(true), false);
        note_pad(&mut steam, &mut seen, true, &[Action::Scroll(0.2)]);
        assert!(!seen);
        // Another device appears: the count starts again
        note_pad(&mut steam, &mut seen, false, &[]);
        assert_eq!((steam, seen), (Some(false), false));
        let notice = Some("Steam Input is controlling your pad".to_string());
        let crash = Some("rr exited with code 1; see crash.log in the data folder.".to_string());
        assert_eq!(bar_line(notice.clone(), crash.clone(), true), crash);
        assert_eq!(bar_line(notice.clone(), crash.clone(), false), notice);
        assert_eq!(bar_line(notice.clone(), None, true), notice);
        assert_eq!(bar_line(None, crash.clone(), false), crash);
    }

    #[test]
    fn a_pick_the_list_no_longer_has_is_dropped() {
        let ids = vec!["a".to_string(), "b".to_string()];
        assert_eq!(reconcile_pick(Some("b"), &ids), Some("b".to_string()));
        assert_eq!(reconcile_pick(Some("gone"), &ids), None);
        assert_eq!(reconcile_pick(None, &ids), None);
    }

    // ---------------------------------------------------------------- the third review's findings

    /// Frames until a start was tried (the game is running, or it could not be started); false when none came
    fn wait_tried(l: &mut Launcher, ctx: &egui::Context) -> bool {
        for _ in 0..3000 {
            step(l, ctx, vec![]);
            if l.running.is_some() || l.last.as_deref().is_some_and(|t| t.starts_with("Not started: ")) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    /// Frames until the game started by the test has ended and what it did is read
    pub(super) fn wait_ended(l: &mut Launcher, ctx: &egui::Context) {
        for _ in 0..3000 {
            step(l, ctx, vec![]);
            if l.running.is_none() && l.queued_play.is_none() && l.last.is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the start never ended: {:?}", l.last);
    }

    pub(super) fn files_in(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        v.sort();
        v
    }

    /// A launcher with the Find box typed in ("mis", which keeps M shown and picked)
    fn typing_in_find(l: &mut Launcher, ctx: &egui::Context) {
        step(l, ctx, vec![]);
        let at = find_centre();
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![egui::Event::Text("mis".to_string())], vec![]] {
            step(l, ctx, events);
        }
        assert!(ops_gear::typing(ctx));
        assert_eq!(l.picked.as_deref(), Some("M"));
    }

    #[test]
    fn esc_and_enter_in_one_batch_from_the_find_box_start_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        typing_in_find(&mut l, &ctx);
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false), press(egui::Key::Enter, false)]);
        launched_nothing(&l, &last, &before);
        assert_eq!(l.filter, "mis", "the Esc was the box's");
    }

    #[test]
    fn the_pads_confirm_and_a_keyboard_enter_in_one_batch_from_the_find_box_start_nothing() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        typing_in_find(&mut l, &ctx);
        step_with(&mut l, &ctx, vec![press(egui::Key::Enter, false)], vec![Action::Confirm]);
        launched_nothing(&l, &last, &before);
        // A fresh press of PLAY's key after it plays
        step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
        step(&mut l, &ctx, vec![press(egui::Key::F, false)]);
        assert!(l.running.is_some() || l.queued_play.is_some(), "a fresh F out of the box plays");
    }

    /// A launcher whose roster the player built, the ring Tabbed onto the saved plan `other` (row 2)
    fn edited_roster_on_row_2(dir: &Path, ctx: &egui::Context) -> Launcher {
        let (mut l, _last) = squad_launcher(dir);
        let og = l.opsgear.as_mut().unwrap();
        og.load_roster(vec![man("Chavez", 0, 0), man("Price", 0, 1)]);
        assert!(og.remove_member(1));
        ring_plan_row(&mut l, ctx, 2);
        assert_eq!(l.plan_flow.pick, 1);
        l
    }

    #[test]
    fn one_press_that_comes_as_the_pads_a_and_an_enter_only_asks_about_the_roster() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = edited_roster_on_row_2(dir.path(), &ctx);
        step_with(&mut l, &ctx, vec![press(egui::Key::Enter, false)], vec![Action::Confirm]);
        assert_eq!(l.plan_flow.pick, 1, "the roster was replaced before the question was seen");
        assert_eq!(l.opsgear.as_ref().unwrap().plan_members().len(), 1);
        assert!(l.last.as_deref().is_some_and(|t| t.contains("replaces the roster")), "{:?}", l.last);
        // A fresh press in a later batch is the answer
        step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.plan_flow.pick, 2, "the second press replaced it");
    }

    fn a_state(down: bool, now: f64) -> crate::pad::PadState {
        crate::pad::PadState { buttons: if down { crate::pad::Btn::South.bit() } else { 0 }, now, ..Default::default() }
    }

    /// One frame with the pad in state `s`, read through the pad's own mapping
    fn step_pad(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>, s: crate::pad::PadState) {
        l.scripted_state = Some(s);
        step(l, ctx, events);
    }

    #[test]
    fn one_dual_mapped_press_enter_on_its_press_and_the_pads_a_on_its_release_only_asks_about_the_roster() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = edited_roster_on_row_2(dir.path(), &ctx);
        // One button that is both Enter and the pad's A: Enter comes on its press, A's confirm on its release. The pad
        // owns the press (its length decides tap or hold): the question comes once, on the release
        step_pad(&mut l, &ctx, vec![press(egui::Key::Enter, false)], a_state(true, 10.0));
        assert_eq!(l.plan_flow.pick, 1);
        step_pad(&mut l, &ctx, vec![], a_state(true, 10.05));
        step_pad(&mut l, &ctx, vec![release(egui::Key::Enter)], a_state(false, 10.1));
        assert_eq!(l.plan_flow.pick, 1, "the one press both asked and answered");
        assert!(l.last.as_deref().is_some_and(|t| t.contains("replaces the roster")), "{:?}", l.last);
        assert_eq!(l.opsgear.as_ref().unwrap().plan_members().len(), 1);
        // A fresh press is the answer
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.plan_flow.pick, 2);
    }

    #[test]
    fn one_dual_mapped_press_seen_first_on_the_pad_only_asks_about_the_roster() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = edited_roster_on_row_2(dir.path(), &ctx);
        // A goes down first; the press's Enter comes a frame later; A's release confirms
        step_pad(&mut l, &ctx, vec![], a_state(true, 10.0));
        step_pad(&mut l, &ctx, vec![press(egui::Key::Enter, false)], a_state(true, 10.02));
        step_pad(&mut l, &ctx, vec![release(egui::Key::Enter)], a_state(false, 10.1));
        assert_eq!(l.plan_flow.pick, 1, "one press both asked and answered");
        assert!(l.last.as_deref().is_some_and(|t| t.contains("replaces the roster")), "{:?}", l.last);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.plan_flow.pick, 2, "a fresh press answers");
    }

    /// A launcher on OPERATORS with three operatives to pick from
    fn ops_launcher(dir: &Path) -> Launcher {
        let mut l = launcher(dir);
        let og = l.gear();
        og.ops = ["Able", "Baker", "Cole"].iter().map(|n| crate::shell::roster_page::Operative { name: format!("{n}, X"), actor: format!("{n}.act"), specialty: "ASSAULT".to_string(), headshot: n.to_lowercase(), ..Default::default() }).collect();
        og.headings = ["ASSAULT", "SNIPER", "RECON", "DEMOLITIONS", "ELECTRONICS"].iter().map(|s| s.to_string()).collect();
        l.screen = Screen::Flow(Page::Operators);
        l
    }

    #[test]
    fn the_operators_page_knows_the_teams_the_chosen_plan_can_start() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // The chosen plan starts BLUE only
        let (mut l, _last) = squad_launcher(dir.path());
        l.screen = Screen::Flow(Page::Operators);
        step(&mut l, &ctx, vec![]);
        let og = l.opsgear.as_ref().unwrap();
        assert!(og.can_start(0));
        assert_eq!(og.team_hint(1), Some("No start in this mission's plan"));
    }

    #[test]
    fn the_operators_page_asks_for_the_picked_missions_plan_list() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        let key = format!("M/{:?}", l.difficulty);
        step(&mut l, &ctx, vec![]);
        assert!(l.plan_job.as_ref().is_some_and(|(k, _)| *k == key) || l.plan_flow.holds(&key), "the teams it can start are never known");
    }

    #[test]
    fn a_roster_asked_for_fills_only_the_teams_the_chosen_plan_can_start() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        l.opsgear.as_mut().unwrap().ops = (0..10).map(|k| crate::shell::roster_page::Operative { name: format!("M{k}, X"), actor: format!("M{k}.act"), specialty: "ASSAULT".to_string(), ..Default::default() }).collect();
        // The list read: its plan starts BLUE only
        let key = format!("M/{:?}", l.difficulty);
        let plan = crate::plan::parse("a.map\nA\nA.THT\n0\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n").unwrap();
        let entry = plan_pick::PlanEntry { kind: Kind::Default, name: "Default plan".to_string(), path: Some(PathBuf::from("d.pln")), modified: None, plan: Ok(plan) };
        l.plan_flow.refresh(&key, || vec![entry], None);
        l.fill_roster = Some(8);
        step(&mut l, &ctx, vec![]);
        let bar = super::super::roster_model::bar(&l.opsgear.as_ref().unwrap().plan);
        assert_eq!(bar.iter().map(Vec::len).collect::<Vec<_>>(), [4, 0, 0, 0]);
    }

    #[test]
    fn letting_go_of_a_and_pressing_enter_in_one_frame_adds_the_card_once() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        step_pad(&mut l, &ctx, vec![], a_state(true, 1.0));
        step_pad(&mut l, &ctx, vec![press(egui::Key::Enter, false)], a_state(false, 1.1));
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1, "two confirms in one frame added him and took him off");
    }

    #[test]
    fn an_a_held_across_a_page_change_or_a_menu_opening_does_nothing_when_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        l.opsgear.as_mut().unwrap().fill_roster(1);
        l.screen = Screen::Flow(Page::Gear);
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        step_pad(&mut l, &ctx, vec![], a_state(true, 1.0));
        step(&mut l, &ctx, vec![press(egui::Key::Q, false)]);
        assert_eq!(l.screen, Screen::Flow(Page::Operators), "Q went back a tab");
        step_pad(&mut l, &ctx, vec![release(egui::Key::Q)], a_state(false, 1.2));
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1, "the A begun on GEAR acted on OPERATORS");
        // An item menu opening under a held A
        let og = l.opsgear.as_mut().unwrap();
        og.of.zone = super::super::focus::OpsZone::Bar;
        og.of.cell = 0;
        step(&mut l, &ctx, vec![]);
        step_pad(&mut l, &ctx, vec![], a_state(true, 2.0));
        step(&mut l, &ctx, vec![press(egui::Key::M, false)]);
        assert!(l.opsgear.as_ref().unwrap().item_menu.is_some(), "M opened the menu");
        step_pad(&mut l, &ctx, vec![release(egui::Key::M)], a_state(false, 2.2));
        assert!(l.opsgear.as_ref().unwrap().item_menu.is_some(), "the A begun before the menu picked in it");
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1);
    }

    #[test]
    fn a_release_side_enter_a_frame_after_the_pads_a_is_the_same_press() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = edited_roster_on_row_2(dir.path(), &ctx);
        // A down, A up (the pad's confirm asks), then the mapping's Enter a frame late
        step_pad(&mut l, &ctx, vec![], a_state(true, 10.0));
        step_pad(&mut l, &ctx, vec![], a_state(false, 10.1));
        assert!(l.last.as_deref().is_some_and(|t| t.contains("replaces the roster")), "{:?}", l.last);
        step_pad(&mut l, &ctx, vec![press(egui::Key::Enter, false), release(egui::Key::Enter)], a_state(false, 10.12));
        assert_eq!(l.plan_flow.pick, 1, "the late Enter of the same press answered the question");
        // A keyboard Enter later, with no pad A about, is the keyboard's
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.plan_flow.pick, 2);
    }

    /// GEAR with three men on the roster, the ring on BLUE's second man
    fn gear_on_bakers_cell(dir: &Path, ctx: &egui::Context) -> Launcher {
        let mut l = ops_launcher(dir);
        l.opsgear.as_mut().unwrap().fill_roster(3);
        l.screen = Screen::Flow(Page::Gear);
        step(&mut l, ctx, vec![]);
        step(&mut l, ctx, vec![]);
        let og = l.opsgear.as_mut().unwrap();
        og.gf.zone = super::super::focus::GearZone::Bar;
        og.gf.cell = super::super::focus::cell_at(0, 1, og.team_size);
        step(&mut l, ctx, vec![]);
        l
    }

    #[test]
    fn a_steam_layout_tap_on_a_gear_roster_face_opens_his_kit_once_and_a_hold_opens_the_menu() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // Tap: Enter and A down together, both up 0.1 s later
        let mut l = gear_on_bakers_cell(dir.path(), &ctx);
        assert_eq!(l.opsgear.as_ref().unwrap().member, 0);
        step_pad(&mut l, &ctx, vec![press(egui::Key::Enter, false)], a_state(true, 5.0));
        step_pad(&mut l, &ctx, vec![release(egui::Key::Enter)], a_state(false, 5.1));
        let og = l.opsgear.as_ref().unwrap();
        assert_eq!((og.member, og.kit_pop), (0, Some(1)), "a tap opens Baker's kit");
        assert!(og.item_menu.is_none());
        // Hold: Enter and A down together, held past the hold time
        let dir2 = tempfile::tempdir().unwrap();
        let ctx2 = egui::Context::default();
        let mut l = gear_on_bakers_cell(dir2.path(), &ctx2);
        step_pad(&mut l, &ctx2, vec![press(egui::Key::Enter, false)], a_state(true, 5.0));
        step_pad(&mut l, &ctx2, vec![], a_state(true, 5.3));
        step_pad(&mut l, &ctx2, vec![], a_state(true, 5.6));
        let og = l.opsgear.as_ref().unwrap();
        assert!(og.item_menu.is_some(), "the hold opens the item menu");
        assert_eq!(og.member, 0, "the Enter of the press selected him first");
        step_pad(&mut l, &ctx2, vec![release(egui::Key::Enter)], a_state(false, 5.7));
        assert!(l.opsgear.as_ref().unwrap().item_menu.is_some(), "letting go picks nothing in the menu");
    }

    #[test]
    fn a_plain_keyboard_enter_still_confirms_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1);
    }

    #[test]
    fn a_pad_lost_with_a_held_leaves_enter_working() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step_pad(&mut l, &ctx, vec![], a_state(true, 1.0));
        step_pad(&mut l, &ctx, vec![], a_state(true, 1.1));
        // Unplugged with A down, no pad after
        l.pad.lose_pad();
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1, "Enter was taken as the lost pad's press");
    }

    #[test]
    fn a_held_a_does_nothing_when_give_becomes_save_kit_under_it() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = gear_on_bakers_cell(dir.path(), &ctx);
        l.opsgear.as_mut().unwrap().give = Some(super::super::ops_gear::GiveMenu { sel: 0 });
        step(&mut l, &ctx, vec![]);
        step_pad(&mut l, &ctx, vec![], a_state(true, 3.0));
        // The mouse picks Save kit while A is held: Give becomes the kit picker
        let og = l.opsgear.as_mut().unwrap();
        og.give = None;
        og.kits = Some(super::super::ops_gear::KitMenu { save: true, sel: 0, confirm: None });
        step(&mut l, &ctx, vec![]);
        let before = format!("{:?}", l.opsgear.as_ref().unwrap().kits);
        step_pad(&mut l, &ctx, vec![], a_state(false, 3.2));
        assert_eq!(format!("{:?}", l.opsgear.as_ref().unwrap().kits), before, "the A begun in Give acted in the kit picker");
    }

    #[test]
    fn a_held_enter_only_asks_about_the_roster() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = edited_roster_on_row_2(dir.path(), &ctx);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.plan_flow.pick, 1);
        for _ in 0..3 {
            step(&mut l, &ctx, vec![press(egui::Key::Enter, true)]);
        }
        assert_eq!(l.plan_flow.pick, 1, "the key's repeat answered the question");
        assert!(l.running.is_none());
    }

    #[test]
    fn enter_on_the_difficulty_rows_gives_the_keys_back_to_the_levels() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        to_difficulty(&mut l, &ctx);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
        assert!(l.running.is_none(), "the Enter on the rows was not a PLAY");
        assert_eq!(l.mpage.zone, mission_page::Zone::Levels, "it gave the keys back to the levels");
        // The arrows move the pick on the level list, and F plays what it shows
        step(&mut l, &ctx, vec![press(egui::Key::ArrowDown, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::ArrowDown)]);
        assert_eq!(l.picked.as_deref(), Some("N"));
        step(&mut l, &ctx, vec![press(egui::Key::F, false)]);
        assert!(wait_tried(&mut l, &ctx), "F, PLAY's key, played nothing");
    }

    #[test]
    fn the_question_is_for_one_file_and_goes_when_the_list_or_the_mission_changes() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        let og = l.opsgear.as_mut().unwrap();
        og.load_roster(vec![man("Chavez", 0, 0), man("Price", 0, 1)]);
        og.remove_member(1);
        l.choose_plan(2);
        assert_eq!(l.plan_flow.pick, 1);
        // The folders are read again: a newer save comes before `other`, at the row the question was asked for
        let plan = l.plan_flow.list[1].plan.clone();
        let entry = |name: &str| plan_pick::PlanEntry { kind: Kind::Saved, name: name.to_string(), path: Some(PathBuf::from(format!("{name}.pln"))), modified: None, plan: plan.clone() };
        let list = vec![l.plan_flow.list[0].clone(), entry("mine"), entry("newer"), entry("other")];
        let key = l.plan_key("M");
        l.plan_flow.mark_stale();
        l.plan_flow.refresh(&key, || list, None);
        assert_eq!(l.plan_flow.list[2].name, "newer");
        l.frames += 1;
        l.choose_plan(2);
        assert_eq!(l.plan_flow.pick, 1, "the answer to a question about `other` replaced the roster with `newer`");
        // The question's words go with it: another difficulty is another list
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert!(l.last.as_deref().is_some_and(|t| t.contains("replaces the roster")));
        l.difficulty = Difficulty::Hard;
        step(&mut l, &ctx, vec![]);
        assert!(!l.last.as_deref().is_some_and(|t| t.contains("replaces the roster")), "{:?}", l.last);
        assert!(!l.opsgear.as_ref().unwrap().note.as_deref().is_some_and(|t| t.contains("replaces the roster")));
    }

    #[test]
    fn play_while_another_list_is_read_keeps_that_reader_and_starts_when_its_own_list_comes() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        let ctx = egui::Context::default();
        // M's folders are slow: its reader has not answered
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        l.plan_job = Some((l.plan_key("M"), rx));
        l.picked = Some("N".to_string());
        l.play(&ctx, "N");
        assert_eq!(l.plan_job.as_ref().map(|(k, _)| k.clone()), Some(l.plan_key("M")), "PLAY dropped the reader under way");
        assert!(l.running.is_none());
        // M's answer comes: N's list is read, then N is started
        tx.send(Vec::new()).unwrap();
        assert!(wait_tried(&mut l, &ctx), "the PLAY asked was never started");
    }

    #[test]
    fn play_whose_list_could_not_be_read_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        l.plan_job = Some((l.plan_key("N"), rx));
        l.picked = Some("N".to_string());
        l.play(&ctx, "N");
        drop(tx);
        for _ in 0..5 {
            step(&mut l, &ctx, vec![]);
        }
        assert!(l.running.is_none());
        assert!(l.last.as_deref().is_some_and(|t| t.starts_with("Not started")), "{:?}", l.last);
    }

    #[test]
    fn a_list_read_before_the_folders_changed_does_not_count_as_new() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let key = l.plan_key("M");
        l.ensure_plans("M");
        // The reader has finished, its answer waits; the window comes back and the folders may have changed
        std::thread::sleep(std::time::Duration::from_millis(300));
        l.plan_flow.mark_stale();
        l.ensure_plans("M");
        assert!(!l.plan_flow.current(&key), "the answer read before the change was taken as up to date");
    }

    #[test]
    fn a_finished_list_is_taken_on_a_page_that_does_not_show_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        l.ensure_plans("M");
        l.screen = Screen::Flow(Page::Operators);
        l.last_screen = Screen::Flow(Page::Operators);
        for _ in 0..30 {
            step(&mut l, &ctx, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(l.plan_job.is_none(), "the answer was left waiting");
        assert!(l.plan_flow.current(&l.plan_key("M")));
    }

    #[test]
    fn a_start_with_no_program_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        let before = std::fs::read(&last).unwrap();
        l.play(&ctx, "M");
        wait_ended(&mut l, &ctx);
        assert!(l.last.as_deref().is_some_and(|t| t.starts_with("Not started: ")), "{:?}", l.last);
        assert_eq!(std::fs::read(&last).unwrap(), before);
        assert!(!dir.path().join("scratch/recent.txt").exists(), "a mission that never started is in the recent list");
        assert_eq!(files_in(&dir.path().join("scratch/data/launch-plans")), Vec::<String>::new(), "the squad's plan was left");
        assert_eq!(files_in(last.parent().unwrap()), ["mileston.pln"]);
    }

    #[test]
    fn a_started_game_is_in_the_recent_list_and_its_plan_is_not_left_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        l.rr = PathBuf::from("/bin/true");
        let ctx = egui::Context::default();
        l.play(&ctx, "M");
        wait_ended(&mut l, &ctx);
        assert_eq!(l.recent.first().map(|r| r.mission.as_str()), Some("M"));
        assert!(dir.path().join("scratch/recent.txt").exists());
        assert_eq!(files_in(&dir.path().join("scratch/data/launch-plans")), Vec::<String>::new());
        // The milestone plan and our copy of it
        assert_eq!(files_in(last.parent().unwrap()), [crate::plan::last_played::FILE, "mileston.pln"]);
    }

    #[test]
    fn a_plan_last_played_that_could_not_be_kept_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        l.rr = PathBuf::from("/bin/true");
        std::fs::remove_file(&last).unwrap();
        std::fs::create_dir_all(last.join("in-the-way")).unwrap();
        let ctx = egui::Context::default();
        l.play(&ctx, "M");
        wait_ended(&mut l, &ctx);
        assert!(l.last.as_deref().is_some_and(|t| t.contains("not kept")), "{:?}", l.last);
        assert!(l.last_alert);
        assert_eq!(files_in(last.parent().unwrap()), ["mileston.pln"], "a part was left");
    }

    // ---------------------------------------------------------------- the recheck's findings

    fn step_focus(l: &mut Launcher, ctx: &egui::Context, focused: bool, events: Vec<egui::Event>) {
        let input = egui::RawInput { events, focused, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        ctx.run_ui(input, |ui| l.frame(ui, Some(Vec::new())));
    }

    /// Whether a start was tried (the game runs, or it could not be started)
    fn tried(l: &Launcher) -> bool {
        l.running.is_some() || l.last.as_deref().is_some_and(|t| t.starts_with("Not started: "))
    }

    /// A PLAY of M queued behind M's list, whose reader answers when the test sends
    fn queued_m(l: &mut Launcher, ctx: &egui::Context) -> mpsc::Sender<Vec<plan_pick::PlanEntry>> {
        step(l, ctx, vec![]);
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        l.plan_flow.mark_stale();
        l.plan_job = Some((l.plan_key("M"), rx));
        l.plan_job_at = l.plan_flow.generation;
        l.play(ctx, "M");
        assert!(!tried(l), "PLAY waits for the list");
        tx
    }

    #[test]
    fn a_queued_play_is_dropped_when_the_difficulty_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        let tx = queued_m(&mut l, &ctx);
        l.difficulty = Difficulty::Hard;
        tx.send(Vec::new()).unwrap();
        for _ in 0..30 {
            step(&mut l, &ctx, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!tried(&l), "M was started at a difficulty PLAY was not pressed for");
    }

    #[test]
    fn a_list_that_comes_in_the_frame_of_an_esc_does_not_start_what_the_esc_left() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        let tx = queued_m(&mut l, &ctx);
        tx.send(Vec::new()).unwrap();
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        // The Esc drops the waiting PLAY and does nothing else
        assert!(l.queued_play.is_none(), "the Esc left the PLAY waiting");
        assert_eq!(l.picked.as_deref(), Some("M"));
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "the Esc that dropped the PLAY did nothing else");
        for _ in 0..5 {
            step(&mut l, &ctx, vec![]);
        }
        assert!(!tried(&l), "the mission the Esc left was started");
    }

    #[test]
    fn a_list_that_comes_in_the_frame_of_an_arrow_does_not_start_the_mission_left() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        let ctx = egui::Context::default();
        let tx = queued_m(&mut l, &ctx);
        tx.send(Vec::new()).unwrap();
        step(&mut l, &ctx, vec![press(egui::Key::ArrowDown, false)]);
        assert_eq!(l.picked.as_deref(), Some("N"));
        step(&mut l, &ctx, vec![release(egui::Key::ArrowDown)]);
        assert!(!tried(&l), "M was started after the arrow left it");
    }

    #[test]
    fn the_questions_words_go_when_it_is_answered_or_withdrawn() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        let og = l.opsgear.as_mut().unwrap();
        og.load_roster(vec![man("Chavez", 0, 0), man("Price", 0, 1)]);
        og.remove_member(1);
        let asked = |l: &Launcher| l.last.as_deref().is_some_and(|t| t.contains("replaces the roster")) || l.opsgear.as_ref().unwrap().note.as_deref().is_some_and(|t| t.contains("replaces the roster"));
        l.choose_plan(2);
        assert!(asked(&l));
        l.frames += 1;
        l.choose_plan(2);
        assert_eq!(l.plan_flow.pick, 2);
        assert!(!asked(&l), "answered, the question is still shown: {:?}", l.last);
        // Withdrawn: the plan already chosen is chosen again
        let (mut l, _last) = squad_launcher(dir.path());
        let og = l.opsgear.as_mut().unwrap();
        og.load_roster(vec![man("Chavez", 0, 0), man("Price", 0, 1)]);
        og.remove_member(1);
        l.choose_plan(2);
        l.frames += 1;
        l.choose_plan(1);
        assert_eq!(l.plan_flow.pick, 1);
        assert!(!asked(&l), "withdrawn, the question is still shown: {:?} {:?}", l.last, l.opsgear.as_ref().unwrap().note);
    }

    #[test]
    fn a_list_read_before_the_window_came_back_is_not_taken_on_the_frame_it_comes_back() {
        let old = || vec![plan_pick::PlanEntry { kind: Kind::Saved, name: "read-before".to_string(), path: Some(PathBuf::from("old.pln")), modified: None, plan: Err("x".to_string()) }];
        // Browsing: M picked, its list read while the window was away waits in the channel when the window comes back
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        while l.plan_job.is_some() {
            step(&mut l, &ctx, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        step_focus(&mut l, &ctx, false, vec![]);
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        l.plan_flow.mark_stale();
        l.plan_job = Some((l.plan_key("M"), rx));
        l.plan_job_at = l.plan_flow.generation;
        tx.send(old()).unwrap();
        step_focus(&mut l, &ctx, true, vec![]);
        assert!(!l.plan_flow.list.iter().any(|e| e.name == "read-before"), "the list read before the window came back was taken");
        // A PLAY of M waiting for that list: the frame the window comes back on starts nothing from it
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let tx = queued_m(&mut l, &ctx);
        step_focus(&mut l, &ctx, false, vec![]);
        tx.send(old()).unwrap();
        step_focus(&mut l, &ctx, true, vec![]);
        assert!(!l.plan_flow.list.iter().any(|e| e.name == "read-before"), "the waiting PLAY took the list read before the window came back");
        assert!(!tried(&l), "the waiting PLAY started from the list read before the window came back: {:?}", l.last);
    }

    #[test]
    fn a_game_that_ends_at_once_keeps_its_recent_entry_and_its_warning() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        // The start and the end come before the window looks: both are read, in their order
        let (tx, rx) = mpsc::channel::<Launch>();
        l.pending_recent = Some(Recent { mission: "M".to_string(), difficulty: Difficulty::Medium, ..Default::default() });
        l.running = Some(rx);
        tx.send(Launch::Started).unwrap();
        tx.send(Launch::Published(Some("disk full".to_string()))).unwrap();
        tx.send(Launch::Ended(Outcome::Finished { code: 0 })).unwrap();
        step(&mut l, &ctx, vec![]);
        assert!(l.running.is_none());
        assert_eq!(l.recent.first().map(|r| r.mission.as_str()), Some("M"), "the game ran: it is a recent one");
        assert!(l.last.as_deref().is_some_and(|t| t.contains("not kept")), "{:?}", l.last);
    }

    // A game that crashed (or was quit) wrote no results of its own: the launcher shows no RESULTS page, not even the
    // results an earlier game left, and its line says how the game ended. One that wrote them gets the page, CONTINUE
    // going back to the page it was started from
    #[test]
    fn no_results_file_after_a_crash_shows_no_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let data = dir.path().join("scratch/data");
        let r = crate::results_file::Results { mission: "M.asl".into(), difficulty: "medium".into(), men: vec![crate::results_file::Man { name: "A".into(), ..Default::default() }], ..Default::default() };
        l.attempt = "t-crash".into();
        crate::results_file::write_for(&data.join("sessions/s1"), &data, &r, Some("t-crash")).unwrap();
        let end = |l: &mut Launcher, code: i32| {
            let (tx, rx) = mpsc::channel::<Launch>();
            l.running = Some(rx);
            tx.send(Launch::Started).unwrap();
            tx.send(Launch::Ended(Outcome::Finished { code })).unwrap();
            step(l, &ctx, vec![]);
        };
        // This start crashed: the results there are another start's (another attempt), not this one's
        l.attempt = "t-crashed-start".into();
        let before = l.screen;
        end(&mut l, 139);
        assert_ne!(l.screen, Screen::Results, "no page after a crash");
        assert_eq!(l.screen, before);
        assert!(l.last.as_deref().is_some_and(|t| t.contains("139")), "the exit code is said: {:?}", l.last);
        // A game that wrote its results: the page, on the first man
        l.attempt = "t-crash".into();
        end(&mut l, 0);
        assert_eq!(l.screen, Screen::Results);
        assert_eq!((l.results.picked(), l.results.back_to), (Some(0), Some(before)));
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.screen, Screen::Results, "the page draws");
    }

    /// The RESULTS page of a game just ended (the results file rr wrote, one man), opened as the end of the start
    /// `last_launch` opens it
    fn results_shown(l: &mut Launcher, dir: &Path, r: crate::results_file::Results) {
        let data = dir.join("scratch/data");
        l.attempt = "t-shown".into();
        crate::results_file::write_for(&data.join("sessions/s1"), &data, &r, Some("t-shown")).unwrap();
        l.launched_at = std::time::UNIX_EPOCH;
        assert!(l.results_after_game(l.screen));
        assert_eq!(l.screen, Screen::Results);
    }

    fn one_man(outcome: crate::results_file::Outcome) -> crate::results_file::Results {
        crate::results_file::Results { mission: "M.asl".into(), difficulty: "medium".into(), outcome, men: vec![crate::results_file::Man { name: "A".into(), ..Default::default() }], ..Default::default() }
    }

    // RETRY (X) opens the game's RETRY window; its RETRY ACTION makes the start again exactly: a custom mission from the
    // plan and squad it was started from, a campaign mission from the same squad's plan on rr's campaign path
    #[test]
    fn retry_action_starts_the_same_spec_again() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let squad = dir.path().join("scratch/squad-m.pln");
        std::fs::write(&squad, b"the squad").unwrap();
        let played = Recent { mission: "M".into(), difficulty: Difficulty::Medium, kind: "assault".into(), plan: Some(PathBuf::from("mine.pln")), squad_plan: Some(squad.clone()), ..Default::default() };
        l.last_launch = Some((l.spec("M"), Some(played.clone())));
        results_shown(&mut l, dir.path(), one_man(crate::results_file::Outcome::Failed));
        let before = l.specs.len();
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        assert_eq!(l.results.window, Some(results_page::Window::Retry), "X opens the RETRY window");
        assert_eq!(l.specs.len(), before, "nothing started yet");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        let again = l.specs.last().cloned().expect("RETRY ACTION starts the game");
        assert_eq!((again.mission.as_str(), again.plan.as_deref()), ("M", Some(squad.as_path())), "the same mission from the squad's own plan");
        assert_eq!(l.last_launch.as_ref().and_then(|(_, r)| r.clone()), Some(played), "the same start, kept for the next RETRY");
        // A campaign mission: the same state and the same squad's plan, written again for the game
        l.running = None;
        let plan = crate::plan::parse("a.map\nA\nA.THT\n1\n\"TeamMember0\" \"Own, Man\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n").unwrap();
        let spec = LaunchSpec { mission: "CL02".into(), shell_return: Some("campaign:play:Alpha:camp0000:CL02.mis".into()), ..Default::default() };
        l.last_launch = Some((spec.clone(), None));
        l.last_planned = Some(Planned { plan: plan.clone(), data: dir.path().join("scratch/data"), doc: None, edit: None });
        let won = crate::results_file::Results { campaign: Some(crate::results_file::Campaign { pack: "Alpha".into(), folder: "camp0000".into(), mission: Some("CL02.mis".into()), next_mission: None, last: false, continued: false }), ..one_man(crate::results_file::Outcome::Failed) };
        results_shown(&mut l, dir.path(), won);
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.specs.last(), Some(&spec), "the campaign mission's start again");
        assert_eq!(l.last_planned.as_ref().map(|p| &p.plan), Some(&plan), "from the same squad's plan");
    }

    #[test]
    fn a_split_screens_results_go_back_to_the_players_and_retry_has_them_all_again() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let squad = dir.path().join("scratch/squad-m.pln");
        std::fs::write(&squad, b"the squad").unwrap();
        let couch = vec![(0, crate::pad::detect::PadId("one".into())), (2, crate::pad::detect::PadId("two".into()))];
        let spec = LaunchSpec { couch: couch.clone(), backup: crate::net::seats::Backup::Partner, ..l.spec("M") };
        assert_eq!(StartKind::of(&spec), StartKind::Couch);
        l.last_launch = Some((spec, Some(Recent { mission: "M".into(), squad_plan: Some(squad), ..Default::default() })));
        results_shown(&mut l, dir.path(), one_man(crate::results_file::Outcome::Complete));
        assert_eq!(l.results.run, results_page::Run::Couch);
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        let again = l.specs.last().unwrap();
        assert_eq!((&again.couch, again.backup), (&couch, crate::net::seats::Backup::Partner));
    }

    #[test]
    fn a_split_screens_results_lead_back_into_multiplayer_by_every_way() {
        use super::super::focus::Action;
        for way in ["continue", "retry plan", "back"] {
            let dir = tempfile::tempdir().unwrap();
            let (mut l, _last) = squad_launcher(dir.path());
            let ctx = egui::Context::default();
            l.open_couch();
            l.go(Screen::Flow(Page::Players));
            step(&mut l, &ctx, vec![]);
            let spec = LaunchSpec { couch: vec![(0, crate::pad::detect::PadId("one".into()))], ..l.spec("M") };
            l.last_launch = Some((spec, Some(Recent { mission: "M".into(), ..Default::default() })));
            results_shown(&mut l, dir.path(), one_man(crate::results_file::Outcome::Complete));
            assert_eq!(l.screen, Screen::Results);
            match way {
                "continue" => step_with(&mut l, &ctx, vec![], vec![Action::Confirm]),
                "retry plan" => l.retry_plan(&ctx),
                _ => l.go(Screen::Flow(Page::Players)),
            }
            assert!(l.screen.in_flow(), "{way}: {:?}", l.screen);
            assert_eq!((l.couch, l.origin), (true, Origin::Multiplayer), "{way}");
            l.go(Screen::Home);
            assert!(!l.couch, "{way}: HOME leaves it");
        }
    }

    // RETRY PLAN, as the game's: the mission's planning anew on BRIEFING (its first show: brief 1 and its voice), nothing
    // of the run carried: the roster empty, the PLAN row on the mission's own plan. The plan just played stays the one
    // last played
    #[test]
    fn retry_plan_returns_to_briefing_with_nothing_carried() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.plan_flow.pick, 1);
        l.bpage.sel.seen = true;
        let played = Recent { mission: "M".into(), difficulty: Difficulty::Medium, kind: "assault".into(), plan: Some(PathBuf::from("mine.pln")), ..Default::default() };
        l.last_launch = Some((l.spec("M"), Some(played)));
        l.picked = Some("other".into());
        results_shown(&mut l, dir.path(), one_man(crate::results_file::Outcome::Aborted));
        let before = l.specs.len();
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down), Action::Confirm]);
        assert_eq!(l.specs.len(), before, "nothing started");
        assert_eq!(l.screen, Screen::Flow(Page::Briefing));
        assert_eq!(l.picked.as_deref(), Some("M"), "the mission played");
        assert!(!l.bpage.sel.seen, "BRIEFING shows its first show again");
        assert_eq!(l.plan_flow.pick, 0, "the PLAN row on the mission's own plan");
        assert!(l.opsgear.as_ref().is_some_and(|og| og.plan.members.is_empty()), "the roster empty");
        assert_eq!(std::fs::read(&last).unwrap(), b"the plan played before", "the plan last played is kept");
        // A campaign mission plans again on its campaign's path; a practice is practised again; a course with a
        // mission file opens its flow again
        let camp = results_page::Run::Campaign { pack: "Alpha".into(), folder: "camp0000".into(), mission: "CL02.mis".into(), won: false, next: None, last: false, continued: false };
        assert_eq!(results_page::replan(&camp, "CL02"), results_page::Replan::Campaign { pack: "Alpha".into(), folder: "camp0000".into(), mission: "CL02.mis".into() });
        assert_eq!(results_page::replan(&results_page::Run::Practice, "CL02"), results_page::Replan::Again);
        assert_eq!(results_page::replan(&results_page::Run::Training { plan: false }, "m00_x"), results_page::Replan::Course("m00_x".into()));
        assert_eq!(results_page::replan(&results_page::Run::Custom, "M"), results_page::Replan::Flow("M".into()));
    }

    #[test]
    fn retry_plan_plans_the_run_as_it_was_played() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = hunt_launcher(dir.path());
        let ctx = egui::Context::default();
        // A new pick would take the option's difficulty: the run's own mission is no new pick
        l.options.difficulty_default = Some(Difficulty::Medium);
        l.picked = None;
        step(&mut l, &ctx, vec![]);
        let spec = LaunchSpec { mission: "T_THT".into(), difficulty: Difficulty::Hard, terrorists: Some(22), observe: true, ..Default::default() };
        l.last_launch = Some((spec, Some(Recent { mission: "T_THT".into(), difficulty: Difficulty::Hard, kind: "terrorist_hunt".into(), ..Default::default() })));
        l.recent.clear();
        l.difficulty = Difficulty::Easy;
        l.observe = false;
        l.terrorists = 5;
        results_shown(&mut l, dir.path(), one_man(crate::results_file::Outcome::Aborted));
        l.retry_plan(&ctx);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.screen, Screen::Flow(Page::Briefing));
        assert_eq!((l.picked.as_deref(), l.difficulty, l.observe, l.terrorists), (Some("T_THT"), Difficulty::Hard, true, 22));
        let again = l.spec("T_THT");
        assert_eq!((again.difficulty, again.observe, again.terrorists), (Difficulty::Hard, true, Some(22)));
    }

    // SELECTION MENU (B, Esc) opens the game's SELECT window: RETRY ACTION, RETRY PLAN, MAIN MENU (REPLAYS MENU after
    // a replay), EXIT and CANCEL. MAIN MENU and EXIT ask first, with the game's own questions; CANCEL asks nothing
    #[test]
    fn selection_menu_asks_before_exit() {
        use super::super::focus::{Action, Dir};
        use results_page::{Pick, Run, Window};
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        l.last_launch = Some((l.spec("M"), Some(Recent { mission: "M".into(), ..Default::default() })));
        results_shown(&mut l, dir.path(), one_man(crate::results_file::Outcome::Complete));
        assert_eq!(results_page::picks(Window::Selection, &Run::Custom), [(Pick::RetryAction, true), (Pick::RetryPlan, true), (Pick::MainMenu, true), (Pick::Exit, true), (Pick::Cancel, true)]);
        assert_eq!(results_page::picks(Window::Selection, &Run::Replay)[2], (Pick::ReplaysMenu, true), "after a replay");
        // EXIT
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.results.window, Some(Window::Selection));
        assert!(l.prompt.is_none());
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down); 3].into_iter().chain([Action::Confirm]).collect());
        assert_eq!(l.prompt, Some(Ask::Quit), "EXIT asks first");
        assert_eq!(l.screen, Screen::Results);
        // MAIN MENU
        l.prompt = None;
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down), Action::Move(Dir::Down), Action::Confirm]);
        assert_eq!(l.prompt, Some(Ask::Text { key: "PROMPT_MAIN_MENU".into(), yes: Some(Screen::Home) }));
        assert_eq!(results_page::ask_of(Pick::ReplaysMenu), Some(Ask::Text { key: "PROMPT_REPLAYS_MENU".into(), yes: Some(Screen::Replays) }));
        // CANCEL: the window closes, nothing asked
        l.prompt = None;
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down); 4].into_iter().chain([Action::Confirm]).collect());
        assert_eq!((l.prompt.clone(), l.results.window, l.screen), (None, None, Screen::Results));
    }

    // The launcher shows only the results of its own start: another rr's results written meanwhile, under another
    // attempt, are not this start's
    #[test]
    fn results_of_another_attempt_are_not_shown() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let data = dir.path().join("scratch/data");
        crate::results_file::write_for(&data.join("sessions/other"), &data, &one_man(crate::results_file::Outcome::Complete), Some("other-rr")).unwrap();
        l.attempt = "mine".into();
        l.launched_at = std::time::UNIX_EPOCH;
        assert!(!l.results_after_game(Screen::Home), "another attempt's results");
        // Each start is a new attempt, and rr is told its word
        let spec = l.spec("M");
        l.launch(&ctx, spec, None, None);
        assert!(crate::results_file::attempt_word(&l.attempt).is_some_and(|w| w != "mine"), "{}", l.attempt);
    }

    // The RESULTS keep the start they are of: CREDITS (or a replay) started from them and closed, RETRY still makes
    // that start again
    #[test]
    fn retry_after_credits_keeps_the_runs_start() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let played = Recent { mission: "M".into(), difficulty: Difficulty::Medium, kind: "assault".into(), ..Default::default() };
        l.last_launch = Some((l.spec("M"), Some(played)));
        results_shown(&mut l, dir.path(), one_man(crate::results_file::Outcome::Failed));
        l.play_credits(&ctx);
        assert_eq!(l.specs.last().and_then(|s| s.shell_return.clone()).as_deref(), Some("credits"));
        l.running = None;
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        let again = l.specs.last().cloned().unwrap();
        assert_eq!((again.mission.as_str(), again.shell_return), ("M", None), "the mission again, not the credits");
    }

    // CONTINUE after the campaign's last mission, won: the credits and the final movie after them
    #[test]
    fn the_campaigns_end_goes_to_the_credits_with_the_final_movie() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let played = Recent { mission: "CL14".into(), difficulty: Difficulty::Medium, kind: "assault".into(), ..Default::default() };
        let spec = LaunchSpec { shell_return: Some("campaign:play:Alpha:camp0000:CL14.mis".into()), ..l.spec("CL14") };
        l.last_launch = Some((spec, Some(played)));
        let mut won = one_man(crate::results_file::Outcome::Complete);
        won.campaign = Some(crate::results_file::Campaign { pack: "Alpha".into(), folder: "camp0000".into(), mission: Some("CL14.mis".into()), next_mission: None, last: true, continued: false });
        results_shown(&mut l, dir.path(), won);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.specs.last().and_then(|s| s.shell_return.clone()).as_deref(), Some("credits:final"));
    }

    // The launcher takes its start's results whatever the clocks say (they are its attempt's own), and then removes
    // the pointer: nothing of a finished start is left to be read again
    #[test]
    fn a_read_result_is_cleared_and_a_late_clock_hides_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let data = dir.path().join("scratch/data");
        l.attempt = "late".into();
        crate::results_file::write_for(&data.join("sessions/s"), &data, &one_man(crate::results_file::Outcome::Complete), Some("late")).unwrap();
        l.launched_at = std::time::SystemTime::now() + std::time::Duration::from_secs(600);
        assert!(l.results_after_game(Screen::Home), "a clock ahead hides nothing");
        assert!(!crate::results_file::pointer_file(&data, Some("late")).exists(), "the pointer removed once read");
    }

    /// Frames until the REPLAYS page has its list (it is read off the window's thread)
    fn replays_read_now(l: &mut Launcher, ctx: &egui::Context) {
        for _ in 0..500 {
            step(l, ctx, vec![]);
            if l.replays.replays.is_some() && !l.replays.reading() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the replays were never read");
    }

    /// A recording in rr's data folder of the tests' launcher, made `when` seconds after 1970
    fn recording_at(l: &Launcher, name: &str, when: u64) -> PathBuf {
        let rec = l.data_dir().unwrap().join("recordings").join(name);
        std::fs::create_dir_all(rec.parent().unwrap()).unwrap();
        std::fs::write(&rec, b"a recording").unwrap();
        std::fs::File::options().write(true).open(&rec).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(when)).unwrap();
        rec
    }

    // DELETE (Y) asks the game's question first: NO keeps the file, YES deletes it with its comment, and the list is read
    // again
    #[test]
    fn delete_asks_then_removes() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let rec = recording_at(&l, "a.rrd", 2_000);
        let other = recording_at(&l, "b.rrd", 1_000);
        replays_page::write_comment(&rec, "keep me?", &replays_page::Roots { data: l.data_dir(), game: None }).unwrap();
        l.go(Screen::Replays);
        replays_read_now(&mut l, &ctx);
        assert_eq!(l.screen, Screen::Replays);
        assert_eq!(l.replays.replays.as_ref().map(Vec::len), Some(2), "both listed");
        step_with(&mut l, &ctx, vec![], vec![Action::Y]);
        assert_eq!(l.prompt, Some(Ask::DeleteReplay(rec.clone())), "DELETE asks first");
        assert_eq!(l.prompt.as_ref().map(|a| a.key().to_string()).as_deref(), Some("REP_PROMPT"));
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.prompt, None);
        assert!(rec.exists(), "NO keeps the file");
        step_with(&mut l, &ctx, vec![], vec![Action::Y]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        replays_read_now(&mut l, &ctx);
        assert!(!rec.exists() && !replays_page::comment_path(&rec).exists(), "YES deletes it and its comment");
        assert_eq!(l.replays.replays.as_ref().map(|r| r.iter().map(|r| r.path.clone()).collect::<Vec<_>>()), Some(vec![other]), "the list read again");
        assert_eq!(l.screen, Screen::Replays);
    }

    // HOME's REPLAYS opens the page; VIEW (A) plays the picked recording in rr, and the replay's RESULTS offer REPLAYS
    // MENU back to it
    #[test]
    fn view_starts_rr_play_with_the_file() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert!(l.opens(flow::Entry::Open(Screen::Replays)), "HOME's REPLAYS opens");
        let rec = recording_at(&l, "a.rrd", 1_000);
        l.go(Screen::Replays);
        replays_read_now(&mut l, &ctx);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        let spec = l.specs.last().cloned().expect("VIEW starts rr");
        assert_eq!(spec.play.as_deref(), Some(rec.as_path()), "rr --play with the file");
        // The replay's RESULTS: a replay's run, whose SELECTION MENU offers REPLAYS MENU
        l.running = None;
        results_shown(&mut l, dir.path(), one_man(crate::results_file::Outcome::Failed));
        assert_eq!(l.results.run, results_page::Run::Replay);
        assert_eq!(l.results.back_to, Some(Screen::Replays), "started from REPLAYS");
    }

    #[test]
    fn play_leaves_writing_the_launch_files_to_the_launch_thread() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        // The folder for the squad's plan cannot be made: found out on the launch thread, not on the window's
        std::fs::create_dir_all(dir.path().join("scratch/data")).unwrap();
        std::fs::write(dir.path().join("scratch/data/launch-plans"), b"in the way").unwrap();
        l.play(&ctx, "M");
        assert!(l.running.is_some(), "the window prepared the launch itself: {:?}", l.last);
        for _ in 0..200 {
            step(&mut l, &ctx, vec![]);
            if l.running.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(l.running.is_none());
        assert!(l.last.as_deref().is_some_and(|t| t.starts_with("Not started")), "{:?}", l.last);
    }

    // ---------------------------------------------------------------- the second recheck's findings

    /// Frames until the queued PLAY's list has come and been taken (or 30 frames)
    fn settle(l: &mut Launcher, ctx: &egui::Context) {
        for _ in 0..30 {
            step(l, ctx, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_queued_play_is_dropped_when_fullscreen_is_toggled() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        let tx = queued_m(&mut l, &ctx);
        l.options.fullscreen = !l.options.fullscreen;
        tx.send(Vec::new()).unwrap();
        settle(&mut l, &ctx);
        assert!(!tried(&l), "M was started with a fullscreen choice PLAY was not pressed with");
        // The same for returning to the launcher
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let tx = queued_m(&mut l, &ctx);
        l.options.return_to_launcher = !l.options.return_to_launcher;
        tx.send(Vec::new()).unwrap();
        settle(&mut l, &ctx);
        assert!(!tried(&l), "M was started with a return choice PLAY was not pressed with");
    }

    #[test]
    fn a_queued_play_is_dropped_when_the_page_changes() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        let tx = queued_m(&mut l, &ctx);
        tx.send(Vec::new()).unwrap();
        // The list comes in the frame the shoulder button goes to the next page
        step_with(&mut l, &ctx, vec![], vec![Action::RB]);
        assert_ne!(l.screen, Screen::Flow(Page::Mission), "the shoulder button turned the page");
        settle(&mut l, &ctx);
        assert!(!tried(&l), "the PLAY of the page left was started");
    }

    #[test]
    fn a_queued_play_is_dropped_when_the_find_box_hides_its_mission() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        let tx = queued_m(&mut l, &ctx);
        l.filter = "zzz".to_string();
        tx.send(Vec::new()).unwrap();
        settle(&mut l, &ctx);
        assert!(!tried(&l), "M was started though the list no longer shows it");
    }

    #[test]
    fn a_queued_play_is_dropped_when_a_man_is_removed_in_the_frame_its_list_comes() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        l.opsgear.as_mut().unwrap().load_roster(vec![man("Chavez", 0, 0), man("Price", 0, 1)]);
        l.screen = Screen::Flow(Page::Gear);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        // The roster bar's first face lit on GEAR
        let og = l.opsgear.as_mut().unwrap();
        og.gf.zone = super::super::focus::GearZone::Bar;
        og.gf.cell = 0;
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        let list = l.plan_flow.list.clone();
        l.plan_flow.mark_stale();
        l.plan_job = Some((l.plan_key("M"), rx));
        l.plan_job_at = l.plan_flow.generation;
        l.play(&ctx, "M");
        assert!(!tried(&l), "PLAY waits for the list");
        tx.send(list).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        // The list's answer and the Remove are read in one frame
        step_with(&mut l, &ctx, vec![], vec![Action::Remove]);
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1, "the Remove took a man off");
        settle(&mut l, &ctx);
        assert!(!tried(&l), "the squad PLAY was pressed for was started without a man it had");
    }

    #[test]
    fn a_list_reader_of_before_the_window_came_back_that_died_does_not_stop_the_new_read() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        while l.plan_job.is_some() {
            step(&mut l, &ctx, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // M is browsed while an old reader of its list is still at work; the window loses the focus and the reader dies
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        l.plan_flow.mark_stale();
        l.plan_job = Some((l.plan_key("M"), rx));
        l.plan_job_at = l.plan_flow.generation;
        step_focus(&mut l, &ctx, false, vec![]);
        drop(tx);
        step_focus(&mut l, &ctx, true, vec![]);
        assert_eq!(l.plan_failed, None, "the old reader's death was counted against the new folders");
        let since = std::time::Instant::now();
        while !l.plan_flow.current(&l.plan_key("M")) && since.elapsed().as_secs() < 30 {
            step(&mut l, &ctx, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(l.plan_flow.current(&l.plan_key("M")), "M's list was never read again");
    }

    /// One frame, and the window commands it gave
    fn step_cmds(l: &mut Launcher, ctx: &egui::Context) -> Vec<egui::ViewportCommand> {
        let input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let out = ctx.run_ui(input, |ui| l.frame(ui, Some(Vec::new())));
        out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.commands.clone()).unwrap_or_default()
    }

    fn hides(cmds: &[egui::ViewportCommand]) -> bool {
        cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Visible(false)))
    }

    fn shows(cmds: &[egui::ViewportCommand]) -> bool {
        cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Visible(true)))
    }

    #[test]
    fn the_launcher_stays_shown_until_the_game_has_started() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        // PLAY in a frame: the launch files are being written, nothing runs yet
        let input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let out = ctx.run_ui(input, |ui| l.play(ui.ctx(), "M"));
        let cmds = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.commands.clone()).unwrap_or_default();
        assert!(l.running.is_some());
        assert!(!hides(&cmds), "the launcher hid before the game started: {cmds:?}");
        assert_eq!(l.last.as_deref(), Some("Starting…"));
        // The launch thread is held by the test: it says the game started, and the launcher hides then
        let (tx, rx) = mpsc::channel::<Launch>();
        l.running = Some(rx);
        assert!(!hides(&step_cmds(&mut l, &ctx)), "the launcher hid while the launch files were written");
        tx.send(Launch::Started).unwrap();
        assert!(hides(&step_cmds(&mut l, &ctx)), "the started game did not hide the launcher");
    }

    #[test]
    fn a_launch_thread_that_stops_without_a_word_brings_the_launcher_back_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let (tx, rx) = mpsc::channel::<Launch>();
        l.running = Some(rx);
        l.pending_recent = Some(Recent { mission: "M".to_string(), difficulty: Difficulty::Medium, ..Default::default() });
        tx.send(Launch::Started).unwrap();
        step(&mut l, &ctx, vec![]);
        drop(tx);
        let cmds = step_cmds(&mut l, &ctx);
        assert!(l.running.is_none());
        assert!(shows(&cmds), "the launcher stayed hidden: {cmds:?}");
        assert!(l.last_alert && l.last.is_some(), "no word of the stopped launch: {:?}", l.last);
    }

    /// The menu music is dropped (and looked for again afterwards) on every frame a launch runs, the frames with no word
    /// from the launch thread included. Tests open no sound device, so the decision is read from `music_tried`, which
    /// only the stop clears
    #[test]
    fn a_running_launch_stops_the_menu_music() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        l.menu_music = Some(1.0);
        step(&mut l, &ctx, vec![]);
        // As if the music was looked for and plays
        l.music_tried = true;
        let (tx, rx) = mpsc::channel::<Launch>();
        l.running = Some(rx);
        step(&mut l, &ctx, vec![]);
        assert!(!l.music_tried, "the music was kept while a launch was starting");
        l.music_tried = true;
        tx.send(Launch::Started).unwrap();
        step(&mut l, &ctx, vec![]);
        assert!(!l.music_tried, "the music was kept after the game started");
        l.music_tried = true;
        step(&mut l, &ctx, vec![]);
        assert!(!l.music_tried, "the music was kept while the game runs");
        assert!(l.running.is_some());
    }

    /// A launcher whose list is the mission's own plan and the saved `files` (by name), the mission's own chosen and the
    /// roster empty
    fn plan_list_launcher(dir: &Path, files: &[&str]) -> Launcher {
        let mut l = launcher(dir);
        let key = l.plan_key("M");
        l.plan_flow.refresh(&key, || plans_named(files), None);
        l.gear();
        l
    }

    fn plans_named(files: &[&str]) -> Vec<plan_pick::PlanEntry> {
        let plan = crate::plan::parse(PLAN_M).unwrap();
        let mut v = vec![plan_pick::PlanEntry { kind: Kind::Default, name: "Default plan".to_string(), path: None, modified: None, plan: Ok(plan.clone()) }];
        v.extend(files.iter().map(|f| plan_pick::PlanEntry { kind: Kind::Saved, name: f.to_string(), path: Some(PathBuf::from(format!("{f}.pln"))), modified: None, plan: Ok(plan.clone()) }));
        v
    }

    /// The plan list read again (the folders changed), as a reader brings it
    fn reread(l: &mut Launcher, ctx: &egui::Context, files: &[&str]) {
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        l.plan_flow.mark_stale();
        l.plan_job = Some((l.plan_key("M"), rx));
        l.plan_job_at = l.plan_flow.generation;
        tx.send(plans_named(files)).unwrap();
        step(l, ctx, vec![]);
        step(l, ctx, vec![]);
    }

    fn picked_name(l: &Launcher) -> String {
        l.plan_flow.list[l.plan_flow.pick].name.clone()
    }

    /// Tabs to the saved plan `name`'s row
    fn tab_to_plan(l: &mut Launcher, ctx: &egui::Context, name: &'static str) {
        let at = l.plan_flow.list.iter().position(|e| e.name == name).expect("the plan is listed");
        ring_plan_row(l, ctx, at);
    }

    #[test]
    fn enter_and_a_choose_the_plan_the_ring_is_on_after_a_list_with_one_more_above() {
        use super::super::focus::Action;
        for pad in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut l = plan_list_launcher(dir.path(), &["a"]);
            let ctx = egui::Context::default();
            tab_to_plan(&mut l, &ctx, "a");
            // A newer plan b comes in above a
            reread(&mut l, &ctx, &["b", "a"]);
            assert_eq!(l.plan_flow.list[l.plan_flow.cursor].name, "a", "the ring left a");
            if pad {
                step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
            } else {
                step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
                step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
            }
            assert_eq!(picked_name(&l), "a", "{} chose another plan than the ring's", if pad { "A" } else { "Enter" });
            assert!(l.running.is_none());
        }
    }

    #[test]
    fn enter_and_a_choose_the_plan_the_ring_is_on_after_a_list_with_two_fewer_above() {
        use super::super::focus::Action;
        for pad in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut l = plan_list_launcher(dir.path(), &["x", "y", "a"]);
            let ctx = egui::Context::default();
            tab_to_plan(&mut l, &ctx, "a");
            // x and y are gone, a stays
            reread(&mut l, &ctx, &["a"]);
            assert_eq!(l.plan_flow.list[l.plan_flow.cursor].name, "a", "the ring left a");
            if pad {
                step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
            } else {
                step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
                step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
            }
            assert_eq!(picked_name(&l), "a", "{} did not choose the plan the ring is on", if pad { "A" } else { "Enter" });
            assert!(l.running.is_none(), "{} started the game", if pad { "A" } else { "Enter" });
        }
    }

    #[test]
    fn a_plan_whose_file_went_while_the_ring_was_on_it_keeps_the_ring_on_the_plan_list_and_a_and_enter_start_nothing() {
        use super::super::focus::Action;
        for pad in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut l = plan_list_launcher(dir.path(), &["a", "b"]);
            let ctx = egui::Context::default();
            // a chosen, the ring on b
            let og = l.opsgear.as_mut().unwrap();
            l.plan_flow.select(1, og).unwrap();
            tab_to_plan(&mut l, &ctx, "b");
            // b is replaced on disk by c: the same number of rows. The press comes in the frame the list does
            let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
            l.plan_flow.mark_stale();
            l.plan_job = Some((l.plan_key("M"), rx));
            l.plan_job_at = l.plan_flow.generation;
            tx.send(plans_named(&["a", "c"])).unwrap();
            for _ in 0..2 {
                if pad {
                    step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
                    step(&mut l, &ctx, vec![]);
                } else {
                    step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
                    step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
                }
                let how = if pad { "A" } else { "Enter" };
                assert!(!tried(&l), "{how} started the mission");
                assert!(l.mpage.plan_open, "{how}: the ring left the plan list");
            }
        }
    }

    #[test]
    fn a_press_in_the_frame_the_ring_left_a_gone_plan_chooses_nothing_and_the_next_chooses_the_row_shown() {
        use super::super::focus::Action;
        for pad in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut l = plan_list_launcher(dir.path(), &["a", "b"]);
            let ctx = egui::Context::default();
            tab_to_plan(&mut l, &ctx, "b");
            let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
            l.plan_flow.mark_stale();
            l.plan_job = Some((l.plan_key("M"), rx));
            l.plan_job_at = l.plan_flow.generation;
            tx.send(plans_named(&["a", "c"])).unwrap();
            let press_once = |l: &mut Launcher| {
                if pad {
                    step_with(l, &ctx, vec![], vec![Action::Confirm]);
                    step(l, &ctx, vec![]);
                } else {
                    step(l, &ctx, vec![press(egui::Key::Enter, false)]);
                    step(l, &ctx, vec![release(egui::Key::Enter)]);
                }
            };
            let how = if pad { "A" } else { "Enter" };
            press_once(&mut l);
            assert_eq!(l.plan_flow.list[l.plan_flow.cursor].name, "a", "{how}: the ring is not on the nearest plan that stayed");
            assert_eq!(l.plan_flow.pick, 0, "{how} chose a plan the ring had not been shown on");
            press_once(&mut l);
            assert_eq!(picked_name(&l), "a", "{how} did not choose the row the ring is on");
            assert!(!tried(&l));
        }
    }

    #[test]
    fn a_press_in_the_frame_the_plan_rows_went_does_not_start_the_mission() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = plan_list_launcher(dir.path(), &["b"]);
        let ctx = egui::Context::default();
        tab_to_plan(&mut l, &ctx, "b");
        // b went: only the mission's own plan is left, and no plan rows are shown. A comes in the frame the list does
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        l.plan_flow.mark_stale();
        l.plan_job = Some((l.plan_key("M"), rx));
        l.plan_job_at = l.plan_flow.generation;
        tx.send(plans_named(&[])).unwrap();
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.plan_flow.list.len(), 1);
        assert!(!tried(&l), "A pressed on the plan list started the mission");
    }

    #[test]
    fn the_first_play_of_another_mission_after_an_imported_roster_starts_with_that_missions_own_plan() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        let ctx = egui::Context::default();
        // M's saved plan a chosen: its men are on the roster, untouched
        let key = l.plan_key("M");
        l.plan_flow.refresh(&key, || plans_named(&["a"]), None);
        l.gear();
        let og = l.opsgear.as_mut().unwrap();
        l.plan_flow.select(1, og).unwrap();
        assert!(l.opsgear.as_ref().unwrap().from_pick());
        step(&mut l, &ctx, vec![]);
        // N picked, and PLAY pressed before N's first list has been read
        l.picked = Some("N".to_string());
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        l.plan_job = Some((l.plan_key("N"), rx));
        l.plan_job_at = l.plan_flow.generation;
        l.play(&ctx, "N");
        assert!(!tried(&l), "PLAY waits for N's list");
        tx.send(plans_named(&[])).unwrap();
        assert!(wait_tried(&mut l, &ctx), "the PLAY of N was dropped: {:?}", l.last);
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 0, "M's imported men went with M");
    }

    #[test]
    fn the_launcher_hides_and_the_game_is_recent_before_the_plan_last_played_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, last) = squad_launcher(dir.path());
        // A program that starts at once, whatever it is given
        l.rr = PathBuf::from("true");
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let (release_it, hold) = mpsc::channel::<()>();
        l.publish_hold = Some(hold);
        l.play(&ctx, "M");
        assert!(l.running.is_some(), "{:?}", l.last);
        let mut hidden = false;
        for _ in 0..3000 {
            if hides(&step_cmds(&mut l, &ctx)) {
                hidden = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(hidden, "the launcher waited for the plan last played to be written: {:?}", l.last);
        assert_eq!(l.recent.first().map(|r| r.mission.as_str()), Some("M"), "the started game is not recent yet");
        assert_eq!(std::fs::read(&last).unwrap(), b"the plan played before", "the test's hold did not hold");
        release_it.send(()).unwrap();
        wait_ended(&mut l, &ctx);
        assert_ne!(std::fs::read(&last).unwrap(), b"the plan played before", "the plan last played was not written");
        assert!(!l.last_alert, "{:?}", l.last);
    }

    #[test]
    fn esc_and_b_drop_a_queued_play_before_anything_else() {
        use super::super::focus::Action;
        for pad in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut l = launcher(dir.path());
            l.filter = "Miss".to_string();
            let ctx = egui::Context::default();
            let tx = queued_m(&mut l, &ctx);
            if pad {
                step_with(&mut l, &ctx, vec![], vec![Action::Back]);
            } else {
                step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
                step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
            }
            let how = if pad { "B" } else { "Esc" };
            assert!(l.queued_play.is_none(), "{how} left the PLAY waiting");
            assert_eq!(l.filter, "Miss", "{how} did more than drop the PLAY");
            assert!(l.last.as_deref().is_some_and(|t| t.contains("dropped")), "{how}: no word of it: {:?}", l.last);
            tx.send(Vec::new()).unwrap();
            settle(&mut l, &ctx);
            assert!(!tried(&l), "{how}: the PLAY was started");
        }
    }

    #[test]
    fn a_test_launchers_kits_go_to_its_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        l.screen = Screen::Flow(Page::Gear);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.opsgear.as_ref().unwrap().kit_dir.as_deref(), Some(dir.path().join("scratch/data").as_path()));
    }

    #[test]
    fn a_test_launcher_puts_right_its_own_crosshair_folder_from_the_start_and_never_the_users() {
        let dir = tempfile::tempdir().unwrap();
        // A change of the set that stopped half way, in the test's own user data folder
        let rets = dir.path().join("scratch/user/rets");
        let old = rets.join(crate::gamedata::SET_WORK).join(crate::gamedata::set_work_name(crosshair::SET, crate::gamedata::SET_OLD, "1-0"));
        std::fs::create_dir_all(old.join("data")).unwrap();
        let l = launcher(dir.path());
        assert_eq!(l.user.as_deref(), Some(dir.path().join("scratch/user").as_path()));
        assert!(rets.join(crosshair::SET).join("data").is_dir(), "the start did not put the test's own set back");
        assert!(l.crosshair_note.is_some());
        assert_eq!(l.config.as_ref().ok(), Some(&dir.path().join("scratch/rr.cfg")));
    }

    // ---------------------------------------------------------------- the site map

    /// One frame, with the pad's actions, and the window commands it gave
    pub(super) fn step_out(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>, pad: Vec<super::super::focus::Action>) -> Vec<egui::ViewportCommand> {
        let input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let out = ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
        out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.commands.clone()).unwrap_or_default()
    }

    pub(super) fn closes(cmds: &[egui::ViewportCommand]) -> bool {
        cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Close))
    }

    /// A click of the left button at `at`, over three frames; the window commands of the last
    fn click_at(l: &mut Launcher, ctx: &egui::Context, at: egui::Pos2) -> Vec<egui::ViewportCommand> {
        let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        step(l, ctx, vec![egui::Event::PointerMoved(at)]);
        step(l, ctx, vec![b(true)]);
        step_out(l, ctx, vec![b(false)], Vec::new())
    }

    /// The middles of the question's YES and NO buttons, as the window lays them out
    fn prompt_buttons(l: &mut Launcher, ctx: &egui::Context) -> (egui::Pos2, egui::Pos2) {
        let input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let mut out = None;
        ctx.run_ui(input, |ui| out = l.prompt_rects(ui));
        let (_, yes, no) = out.expect("a question is up");
        (yes.center(), no.center())
    }

    /// The middle of the item for `act` in OPERATORS' action row, as the page lays it out in the test window
    fn ops_row_item(l: &Launcher, ctx: &egui::Context, act: super::super::focus::Action) -> egui::Pos2 {
        let og = l.opsgear.as_ref().unwrap();
        let size = [1280.0, 800.0];
        frame(ctx, vec![], |ui| {
            let cx = super::super::draw::Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: super::super::ops_layout::unit(size), origin: egui::Vec2::ZERO };
            let ink = og.ink(&cx);
            let mut g = og.glyphs.borrow_mut();
            let row = cx.rect(&super::super::ops_layout::ops(size).action);
            let shown = og.ops_row_shown(&ink, &mut g, row);
            let items = super::super::widgets::row_items(&ink, &mut g, og.prompt_set, row, None, &shown, None);
            items.iter().find(|it| it.act == act).map(|it| it.rect.center()).expect("the item in the row")
        })
    }

    #[test]
    fn options_from_a_flow_page_returns_to_that_page_with_its_pick() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = gear_on_bakers_cell(dir.path(), &ctx);
        let state = |l: &Launcher| {
            let og = l.opsgear.as_ref().unwrap();
            (og.plan.members.clone(), og.gf, og.revision, l.plan_flow.pick, l.picked.clone())
        };
        let before = state(&l);
        // The keyboard: O opens OPTIONS, Esc comes back
        step(&mut l, &ctx, vec![press(egui::Key::O, false)]);
        assert_eq!(l.screen, Screen::Options(flow::FIRST_GROUP), "O on GEAR opened OPTIONS");
        assert_eq!(l.options_from, Some(Screen::Flow(Page::Gear)));
        step(&mut l, &ctx, vec![release(egui::Key::O)]);
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert_eq!(l.screen, Screen::Flow(Page::Gear), "Esc went back to GEAR");
        assert!(l.prompt.is_none(), "nothing asked inside the flow");
        assert_eq!(state(&l), before, "the roster, the focus and the pick were kept");
        // The pad: B leaves OPTIONS for the page it was opened from
        step(&mut l, &ctx, vec![press(egui::Key::O, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::O)]);
        assert_eq!(l.screen, Screen::Options(flow::FIRST_GROUP));
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Flow(Page::Gear), "B went back to GEAR");
        assert_eq!(state(&l), before);
        // The mouse: the OPTIONS item of OPERATORS' action row
        l.go(Screen::Flow(Page::Operators));
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        let at = ops_row_item(&l, &ctx, Action::Options);
        click_at(&mut l, &ctx, at);
        assert_eq!(l.screen, Screen::Options(flow::FIRST_GROUP), "the row's OPTIONS opened OPTIONS");
        assert_eq!(l.options_from, Some(Screen::Flow(Page::Operators)));
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Flow(Page::Operators));
        assert_eq!(l.options_from, None);
        // OPTIONS opened from no page goes back HOME
        l.go(Screen::Options(flow::FIRST_GROUP));
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Home);
    }

    #[test]
    fn back_follows_the_site_map_and_home_asks_quit_once() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        // Nothing changed: Esc on MISSION goes HOME at once
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert_eq!(l.screen, Screen::Home);
        assert!(l.prompt.is_none());
        // HOME's B asks to quit; a second B is no: HOME stays, the launcher stays open
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.prompt, Some(Ask::Quit));
        let out = step_out(&mut l, &ctx, vec![], vec![Action::Back]);
        assert!(l.prompt.is_none() && !closes(&out));
        assert_eq!(l.screen, Screen::Home);
        // Esc on the question is no too
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        let out = step_out(&mut l, &ctx, vec![press(egui::Key::Escape, false)], Vec::new());
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert!(l.prompt.is_none() && !closes(&out), "Esc on the question closed the launcher");
        assert_eq!(l.screen, Screen::Home);
        // The mouse: NO keeps HOME, YES closes the launcher
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        step(&mut l, &ctx, vec![]);
        let (yes, no) = prompt_buttons(&mut l, &ctx);
        let out = click_at(&mut l, &ctx, no);
        assert!(l.prompt.is_none() && !closes(&out), "NO closed the launcher");
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        step(&mut l, &ctx, vec![]);
        assert!(closes(&click_at(&mut l, &ctx, yes)), "YES did not close the launcher");
        // The pad's A and Enter say yes
        for (events, pad) in [(vec![], vec![Action::Confirm]), (vec![press(egui::Key::Enter, false)], vec![])] {
            l.prompt = None;
            step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
            step_with(&mut l, &ctx, vec![], vec![Action::Back]);
            assert_eq!(l.prompt, Some(Ask::Quit));
            assert!(closes(&step_out(&mut l, &ctx, events, pad)));
        }
        // HOME's CUSTOM MISSION, by the pad, opens the mission flow from HOME
        l.prompt = None;
        step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(super::super::focus::Dir::Down)]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission));
        assert_eq!(l.origin, Origin::Home);
    }

    #[test]
    fn leaving_a_changed_flow_asks_the_cancel_prompt_and_no_keeps_the_squad() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        // A man added on OPERATORS
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1);
        // B inside the flow asks nothing: OPERATORS goes to BRIEFING, BRIEFING to MISSION
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Flow(Page::Briefing));
        assert!(l.prompt.is_none());
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission));
        assert!(l.prompt.is_none());
        // Out of the flow it asks the game's question
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.prompt, Some(Ask::CancelMission { to: Screen::Home }));
        assert_eq!(l.screen, Screen::Flow(Page::Mission));
        // No (B) keeps the mission and its squad
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert!(l.prompt.is_none());
        assert_eq!(l.screen, Screen::Flow(Page::Mission));
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1);
        // Esc asks again; yes (Enter) leaves for HOME
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert_eq!(l.prompt, Some(Ask::CancelMission { to: Screen::Home }));
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
        assert_eq!(l.screen, Screen::Home);
        assert!(l.prompt.is_none());
        // Entered again: what is on the roster now is the start, so leaving asks nothing
        l.go(Screen::Flow(Page::Mission));
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Home);
        assert!(l.prompt.is_none());
        // The HOME crumb out of a changed flow asks too
        l.go(Screen::Flow(Page::Operators));
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.dirty());
        l.leave_for(Screen::Home);
        assert_eq!(l.prompt, Some(Ask::CancelMission { to: Screen::Home }));
        assert_eq!(l.screen, Screen::Flow(Page::Operators));
    }

    #[test]
    fn a_click_on_the_page_under_a_question_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        let at = ops_row_item(&l, &ctx, super::super::focus::Action::Options);
        l.prompt = Some(Ask::Quit);
        step(&mut l, &ctx, vec![]);
        click_at(&mut l, &ctx, at);
        assert_eq!(l.screen, Screen::Flow(Page::Operators), "the click reached the page under the question");
        assert_eq!(l.prompt, Some(Ask::Quit));
    }

    #[test]
    fn the_pad_reaches_options_through_the_operators_action_row() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        l.opsgear.as_mut().unwrap().fill_roster(2);
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        let og = l.opsgear.as_mut().unwrap();
        og.of.zone = super::super::focus::OpsZone::Bar;
        og.of.cell = 0;
        step(&mut l, &ctx, vec![]);
        let state = |l: &Launcher| {
            let og = l.opsgear.as_ref().unwrap();
            (og.plan.members.clone(), og.of, og.revision, l.plan_flow.pick)
        };
        // Down from the bar, the last zone, puts the ring on the action row; Right along it to OPTIONS
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        assert_eq!(l.opsgear.as_ref().unwrap().row_focus, Some(0), "Down from the bar entered the row");
        // OPTIONS is the row's first item, kept when a narrow row leaves out its last ones
        let n = l.opsgear.as_ref().unwrap().ops_row().iter().position(|(a, _)| *a == Action::Options);
        assert_eq!(n, Some(0), "OPTIONS first in the row");
        let n = 0;
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Right)]);
        assert_eq!(l.opsgear.as_ref().unwrap().row_focus, Some(1), "Right moved along the row");
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Left)]);
        assert_eq!(l.opsgear.as_ref().unwrap().row_focus, Some(n));
        let before = state(&l);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.screen, Screen::Options(flow::FIRST_GROUP), "A on the row's OPTIONS opened OPTIONS");
        assert_eq!(l.options_from, Some(Screen::Flow(Page::Operators)));
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Flow(Page::Operators), "B came back to OPERATORS");
        assert_eq!(state(&l), before, "the roster and the focus were kept");
        assert_eq!(l.opsgear.as_ref().unwrap().row_focus, Some(n), "the ring is still on OPTIONS");
        // B leaves the row for the bar it came from
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        let og = l.opsgear.as_ref().unwrap();
        assert_eq!(og.row_focus, None);
        assert_eq!(og.of.zone, super::super::focus::OpsZone::Bar);
        assert_eq!(l.screen, Screen::Flow(Page::Operators), "the B that left the row did not leave the page");
    }

    #[test]
    fn a_changed_mission_left_from_options_still_asks_and_keeps_its_origin() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // The Campaign row of the modes column, drawn on OPTIONS opened from a changed flow
        let mut l = ops_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.dirty());
        l.open_options(flow::FIRST_GROUP);
        l.open_campaigns();
        assert_eq!(l.prompt, Some(Ask::CancelMission { to: Screen::Campaign }), "OPTIONS let a changed mission go without the question");
        assert_eq!(l.screen, Screen::Options(flow::FIRST_GROUP));
        // A mission-type row on that OPTIONS returns to the same flow: its origin and mark stay
        l.prompt = None;
        l.origin = Origin::Campaign;
        l.custom_mission();
        assert_eq!(l.screen, Screen::Flow(Page::Mission));
        assert_eq!(l.origin, Origin::Campaign, "the flow's origin was lost");
        assert!(l.dirty(), "the flow's mark was lost");
    }

    #[test]
    fn the_flow_mark_is_taken_when_the_flow_is_entered() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // A launcher whose roster and plan were set before its first frame: that is the flow as entered
        let (mut l, _last) = squad_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        assert!(!l.dirty(), "the squad the flow opened with counts as a change");
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert_eq!(l.screen, Screen::Home);
        assert!(l.prompt.is_none());
    }

    #[test]
    fn a_campaign_hunt_takes_its_missions_campaign_kits() {
        let kits: Vec<String> = ["dk_recon02.kit", "dk_assault02.kit", "dk_demo02.kit", "dk_elec02.kit", "dk_sniper02.kit"].map(String::from).to_vec();
        let h = HuntKits { id: "m02_tht".to_string(), mode: Mode::TerroristHunt, kits: kits.clone() };
        assert_eq!(hunt_kits_for(Some(&h), Some("m02_tht"), Mode::TerroristHunt), Some(kits), "planning.md 11.14.3: the picked campaign mission's kits");
        assert_eq!(hunt_kits_for(Some(&h), Some("m03_tht"), Mode::TerroristHunt), None, "another mission picked since");
        assert_eq!(hunt_kits_for(Some(&h), Some("m02_tht"), Mode::LoneWolf), None);
        assert_eq!(hunt_kits_for(None, Some("m02_tht"), Mode::TerroristHunt), None, "a plain custom hunt: ASL");
    }

    // ---------------------------------------------------------------- HOME

    /// The test launcher on HOME
    pub(super) fn home_launcher(dir: &Path) -> Launcher {
        let mut l = launcher(dir);
        l.screen = Screen::Home;
        l.last_screen = Screen::Home;
        l.owner_seen.0 = Screen::Home;
        l
    }

    fn centre(r: egui::Rect) -> egui::Pos2 {
        r.center()
    }

    fn made() -> crate::menus_make::Made {
        crate::menus_make::Made { program: "game.exe".into(), file: "data/menus.toml".into(), screens: Vec::new() }
    }

    #[test]
    fn menus_being_made_are_said_and_a_failure_is_one_sentence_after() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        let mut l = home_launcher(dir.path()).with_menus_job(rx);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.home_foot(), MAKING_MENUS);
        tx.send(Err(crate::menus_make::Missing("The game's menus could not be made.".into()))).unwrap();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.home_foot(), "The game's menus could not be made.");
        assert!(l.menus_job.is_none());
    }

    #[test]
    fn menus_made_in_the_background_are_read_again_and_a_failure_outlasts_the_tables() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        let mut l = home_launcher(dir.path()).with_menus_job(rx);
        l.game_menus_tried = true;
        tx.send(Ok(Some(made()))).unwrap();
        step(&mut l, &ctx, vec![]);
        assert!(!l.game_menus_tried && l.menus_job.is_none() && !l.last_alert);
        assert_eq!(l.last.as_deref(), Some(MENUS_MADE));
        // the tables' job ending later does not take the failure's sentence away
        let (tx, rx) = mpsc::channel();
        let (tables, tables_rx) = mpsc::channel();
        let mut l = home_launcher(dir.path()).with_tables_job(tables_rx).with_menus_job(rx);
        tx.send(Err(crate::menus_make::Missing("No menus.".into()))).unwrap();
        step(&mut l, &ctx, vec![]);
        tables.send(Some("No tables.".to_string())).unwrap();
        step(&mut l, &ctx, vec![]);
        assert!(l.home_foot().starts_with("No menus."), "{}", l.home_foot());
    }

    #[test]
    fn a_worker_that_ends_with_no_answer_is_a_failure_and_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel::<Result<Option<crate::menus_make::Made>, crate::menus_make::Missing>>();
        let mut l = home_launcher(dir.path()).with_menus_job(rx);
        drop(tx);
        step(&mut l, &ctx, vec![]);
        assert!(l.home_foot().contains("could not be made"), "{}", l.home_foot());
    }

    #[test]
    fn a_start_while_the_tables_are_read_waits_for_them() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // the job answers, or ends with no word
        for answers in [true, false] {
            let (tx, rx) = mpsc::channel();
            let mut l = launcher(dir.path()).with_tables_job(rx);
            l.play_credits(&ctx);
            step(&mut l, &ctx, vec![]);
            assert!(l.specs.is_empty() && l.running.is_none(), "started while they were read");
            assert_eq!(l.last.as_deref(), Some("The game starts when its tables are read."));
            if answers {
                tx.send(None).unwrap();
            }
            drop(tx);
            step(&mut l, &ctx, vec![]);
            assert_eq!(l.specs.len(), 1, "{answers}");
        }
    }

    #[test]
    fn play_while_the_menus_are_made_waits_for_them() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        let mut l = launcher(dir.path()).with_menus_job(rx);
        let spec = l.spec("M");
        l.launch(&ctx, spec, None, None);
        step(&mut l, &ctx, vec![]);
        assert!(l.specs.is_empty() && l.running.is_none(), "started while they were made");
        assert_eq!(l.last.as_deref(), Some(WAITING_FOR_MENUS));
        tx.send(Ok(None)).unwrap();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.specs.len(), 1);
    }

    #[test]
    fn with_no_game_home_says_where_to_choose_one() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path()).with_no_game(true);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.home_foot(), NO_GAME);
    }

    #[test]
    fn home_keeps_saying_a_portable_copy_cannot_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path()).with_warning(Some("Portable: not written".into()));
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.home_foot(), "Portable: not written");
    }

    #[test]
    fn the_launcher_opens_on_home() {
        let dir = tempfile::tempdir().unwrap();
        let l = Launcher::new_in(dir.path().join("no-such-rr"), None, dir.path(), Some(dir.path().join("scratch")));
        assert_eq!(l.screen, Screen::Home);
    }

    #[test]
    fn the_pad_keys_and_mouse_all_choose_an_entry() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // The pad: Down, then A
        let mut l = home_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.home_menu.focus, 0, "CAMPAIGN MODE has the focus first");
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "the pad's A on CUSTOM MISSION");
        assert_eq!(l.sounds, ["I_Mode.wav"], "the main menu's choose sound");
        // The keys: Down, then Enter
        let mut l = home_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::ArrowDown, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::ArrowDown)]);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "Enter on CUSTOM MISSION");
        assert_eq!(l.sounds, ["I_Mode.wav"]);
        // The mouse: a click on the entry
        let mut l = home_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        let at = centre(l.home_menu.rects[1]);
        click_at(&mut l, &ctx, at);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "a click on CUSTOM MISSION");
        assert_eq!(l.sounds, ["I_Mode.wav"]);
        assert_eq!(l.home_menu.focus, 1, "the entry used is the one HOME comes back to");
        // Back HOME: the focus is on the entry used last
        l.go_back();
        step(&mut l, &ctx, vec![]);
        assert_eq!((l.screen, l.home_menu.focus), (Screen::Home, 1));
    }

    #[test]
    fn custom_and_training_are_greyed_while_tables_are_read() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        let mut l = home_launcher(dir.path()).with_tables_job(rx);
        step(&mut l, &ctx, vec![]);
        let open = l.home_open();
        assert!(open[0] && !open[1] && !open[3], "{open:?}");
        assert!(l.home_foot().contains("Reading the game's tables"), "{}", l.home_foot());
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        assert_ne!(l.home_menu.focus, 1, "the focus went onto a greyed entry");
        // A click on the greyed entry does nothing
        let at = centre(l.home_menu.rects[1]);
        click_at(&mut l, &ctx, at);
        assert_eq!(l.screen, Screen::Home);
        // The tables read: CUSTOM MISSION opens again, and the foot shows the focused entry's tooltip
        tx.send(None).unwrap();
        step(&mut l, &ctx, vec![]);
        assert!(l.home_open()[1]);
        assert_eq!(l.home_foot(), l.word(&format!("{}_TT", flow::HOME[l.home_menu.focus].0)));
    }

    #[test]
    fn start_on_home_plays_the_last_custom_mission_with_its_plan() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let plan = dir.path().join("kept plan.pln");
        std::fs::write(&plan, b"a plan").unwrap();
        let squad = dir.path().join("squad.pln");
        std::fs::write(&squad, b"the squad's plan").unwrap();
        let mut l = home_launcher(dir.path());
        let last = Recent { mission: "M".into(), difficulty: Difficulty::Hard, kind: "Assault".into(), plan: Some(plan.clone()), squad_plan: None, observe: true, terrorists: None };
        let (spec, ask) = l.recent_spec(&last);
        assert_eq!((spec.mission.as_str(), spec.difficulty, spec.plan.clone(), spec.observe, ask), ("M", Difficulty::Hard, Some(plan.clone()), true, None));
        // The squad's plan is the one the game was started from: it comes first
        let with_squad = Recent { squad_plan: Some(squad.clone()), ..last.clone() };
        assert_eq!(l.recent_spec(&with_squad), (LaunchSpec { plan: Some(squad.clone()), ..l.recent_spec(&last).0 }, None));
        // F (the pad's Start) on HOME starts it: there is no rr here, and the foot says so
        l.recent = vec![last.clone()];
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::F, false)]);
        wait_ended(&mut l, &ctx);
        assert!(l.home_foot().starts_with("Not started: "), "{}", l.home_foot());
        assert_eq!(l.screen, Screen::Home);
        assert!(plan.exists(), "the kept plan was deleted by the launch");
        // A plan file that went: nothing starts before the question is answered; no starts nothing
        std::fs::remove_file(&plan).unwrap();
        step_with(&mut l, &ctx, vec![release(egui::Key::F)], vec![Action::Start]);
        assert!(l.running.is_none());
        assert!(matches!(l.prompt, Some(Ask::StartFallback(_))), "{:?}", l.prompt);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert!(l.running.is_none() && l.prompt.is_none());
        // The mouse: the START prompt in the foot strip
        std::fs::write(&plan, b"a plan").unwrap();
        l.last = None;
        step(&mut l, &ctx, vec![]);
        let at = centre(l.home_menu.start.expect("a START prompt while a mission was played"));
        click_at(&mut l, &ctx, at);
        assert!(wait_tried(&mut l, &ctx), "a click on START started nothing");
        wait_ended(&mut l, &ctx);
        // Nothing played: no START
        l.recent.clear();
        l.last = None;
        step(&mut l, &ctx, vec![]);
        assert!(l.home_menu.start.is_none());
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert!(l.running.is_none() && l.last.is_none(), "START with nothing played did something");
    }

    #[test]
    fn a_started_game_keeps_its_squad_and_plan_for_homes_start() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        l.rr = PathBuf::from("/bin/true");
        let ctx = egui::Context::default();
        l.play(&ctx, "M");
        wait_ended(&mut l, &ctx);
        let r = l.recent.first().expect("on the recent list").clone();
        assert_eq!(r.plan, Some(recent::absolute(Path::new("mine.pln"))), "the plan chosen, as a whole path");
        let squad = r.squad_plan.clone().expect("the squad's plan kept");
        let text = std::fs::read_to_string(&squad).expect("the squad's plan file");
        assert!(text.contains("Chavez"), "{text}");
        assert_eq!(recent::load(&dir.path().join("scratch/recent.txt")).first(), Some(&r), "kept in the file");
        assert_eq!(l.recent_spec(&r).0.plan, Some(squad));
        assert_eq!(files_in(&dir.path().join("scratch/data/launch-plans")), Vec::<String>::new());
    }

    // ---------------------------------------------------------------- HOME, fix round 1

    #[test]
    fn the_custom_line_names_the_map_its_game_type_and_difficulty() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = home_launcher(dir.path());
        l.catalog.custom[0].1[0].title = "RS01 The Met".into();
        l.modes = vec![(Mode::Assault, "Assault".to_string())];
        l.difficulties = vec![(Difficulty::Medium, "Medium".to_string())];
        l.recent = vec![Recent { mission: "M".into(), difficulty: Difficulty::Medium, kind: "assault".into(), ..Default::default() }];
        assert_eq!(l.make_home_lines()[1].as_deref(), Some("Last: The Met, Rogue Spear \u{b7} Assault, Medium"));
    }

    #[test]
    fn moving_homes_focus_brings_the_tooltip_back() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        l.last = Some("Not started: no rr".into());
        l.last_alert = true;
        assert_eq!(l.home_foot(), "Not started: no rr");
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        assert_eq!(l.home_foot(), l.word(&format!("{}_TT", flow::HOME[l.home_menu.focus].0)));
    }

    #[test]
    fn start_asks_before_it_plays_the_saved_plan_or_the_missions_own_for_a_squad_not_kept() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path());
        let plan = dir.path().join("chosen.pln");
        std::fs::write(&plan, PLAN_M).unwrap();
        let r = Recent { mission: "M".into(), kind: "assault".into(), plan: Some(plan.clone()), squad_plan: Some(dir.path().join("gone.pln")), ..Default::default() };
        let (spec, ask) = l.recent_spec(&r);
        assert_eq!(spec.plan, Some(plan.clone()), "what is left is the saved plan");
        let words = ask.expect("a squad not kept is asked about");
        assert!(words.contains("chosen"), "the question names the saved plan: {words}");
        let both_gone = Recent { plan: Some(dir.path().join("gone too.pln")), ..r.clone() };
        let (spec, ask) = l.recent_spec(&both_gone);
        assert_eq!(spec.plan, None, "what is left is the mission's own plan");
        assert!(ask.is_some_and(|w| w.contains("own plan")));
        // START asks; no starts nothing, yes starts what is left, and the recent list says what was played
        l.recent = vec![r.clone()];
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert!(l.specs.is_empty(), "START used the saved plan before asking");
        assert!(matches!(l.prompt, Some(Ask::StartFallback(_))), "{:?}", l.prompt);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert!(l.specs.is_empty() && l.prompt.is_none(), "no started something");
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.specs.last().is_some_and(|s| s.plan.as_ref() != Some(&plan)), "yes started the saved plan itself, not a copy");
        assert!(l.running.is_some(), "yes started nothing");
        assert_eq!(l.pending_recent.as_ref().map(|r| r.squad_plan.clone()), Some(None), "the entry names no squad: the saved plan's was played");
    }

    #[test]
    fn a_squad_plan_that_could_not_be_kept_is_recorded_and_start_asks() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _last) = squad_launcher(dir.path());
        l.rr = PathBuf::from("/bin/true");
        // A file where the folder of kept plans goes
        std::fs::write(dir.path().join("scratch/data/recent"), b"in the way").unwrap();
        let ctx = egui::Context::default();
        l.play(&ctx, "M");
        wait_ended(&mut l, &ctx);
        let r = l.recent.first().expect("on the recent list").clone();
        let lost = r.squad_plan.clone().expect("the squad's plan that could not be kept is recorded");
        assert!(!lost.exists());
        assert_eq!(r.plan, Some(recent::absolute(Path::new("mine.pln"))));
        assert!(l.recent_spec(&r).1.is_some(), "START would play the saved plan's squad without asking");
    }

    #[test]
    fn start_and_the_custom_line_skip_training_courses() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = home_launcher(dir.path());
        let course = Recent { mission: "T1".into(), kind: "training".into(), ..Default::default() };
        let custom = Recent { mission: "M".into(), kind: "assault".into(), ..Default::default() };
        l.recent = vec![course.clone(), custom.clone()];
        assert_eq!(l.last_custom(), Some(&custom));
        assert!(l.make_home_lines()[1].as_deref().is_some_and(|t| t.starts_with("Last: Mission")), "{:?}", l.make_home_lines()[1]);
        l.recent = vec![course];
        assert_eq!(l.last_custom(), None);
        assert_eq!(l.make_home_lines()[1], None);
    }

    #[test]
    fn training_from_home_leaves_custom_missions_type_alone() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path());
        l.catalog.training = vec![("Basics".into(), vec![MissionRef { id: "T1".into(), title: "Course".into(), mode: Mode::Training, picture: None, viewer: None }])];
        l.textures.insert("rr:t1".to_string(), None);
        step(&mut l, &ctx, vec![]);
        // TRAINING, the fourth entry
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down), Action::Move(Dir::Down), Action::Move(Dir::Down)]);
        assert_eq!(l.home_menu.focus, 3);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.screen, Screen::Training, "TRAINING opens its page");
        // LOAD on the course (a mission file): the flow on it
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!((l.screen.in_flow(), l.mode, l.picked.as_deref()), (true, Mode::Training, Some("T1")));
        // Back to TRAINING and HOME, then CUSTOM MISSION: the custom missions as they were
        l.go(Screen::Flow(Page::Mission));
        l.go_back();
        assert_eq!(l.screen, Screen::Training);
        l.go_back();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.screen, Screen::Home);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Up), Action::Move(Dir::Up)]);
        assert_eq!(l.home_menu.focus, 1, "TRAINING to CUSTOM MISSION, over MULTIPLAYER");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!((l.screen, l.mode, l.picked.as_deref()), (Screen::Flow(Page::Mission), Mode::Assault, Some("M")));
    }

    // Terrorist Hunt stands beside Walk, and the pad, the keys and the mouse all reach it and its options
    #[test]
    fn a_later_maps_refusals_are_worked_out_again_when_its_page_is_opened() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = later_page(dir.path(), &ctx);
        let mission = l.hunt_refusals.keys().next().unwrap().clone();
        let stale = Some("Stale.".to_string());
        // Another mission picked and back, and another screen and back
        for away in [true, false] {
            l.hunt_refusals.insert(mission.clone(), stale.clone());
            step(&mut l, &ctx, vec![]);
            assert_eq!(l.hunt_refusals[&mission], stale, "kept while the page stays open");
            if away {
                l.picked = Some("B".into());
                step(&mut l, &ctx, vec![]);
                l.picked = Some("A".into());
            } else {
                let here = l.screen;
                l.go(Screen::Options(super::super::flow::FIRST_GROUP));
                l.go(here);
            }
            step(&mut l, &ctx, vec![]);
            assert_ne!(l.hunt_refusals.get(&mission), Some(&stale), "away {away}");
        }
    }

    // A click in the list draws the newly picked page before the frame's controls are read
    #[test]
    fn a_later_page_drawn_with_a_new_pick_shows_no_old_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = later_page(dir.path(), &ctx);
        let mission = l.hunt_refusals.keys().next().unwrap().clone();
        let viewer = l.mission("A").and_then(|m| m.viewer.clone()).unwrap();
        let stale = Some("Stale.".to_string());
        l.hunt_refusals.insert(mission.clone(), stale.clone());
        l.picked = Some("B".into());
        assert_ne!(l.later_refusals(&viewer).1, stale);
    }

    #[test]
    fn a_later_maps_hunt_is_started_by_pad_keys_and_mouse() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        later_tree(dir.path());
        let viewer = super::super::run::ViewerSpec { install: dir.path().into(), map: "m.map".into(), mission: "a.mis".into() };
        let fresh = |ctx: &egui::Context| {
            let mut l = Launcher::new_in(dir.path().join("no-such-rr"), None, dir.path(), Some(dir.path().join("scratch")));
            l.catalog.later = vec![("Pack".into(), vec![MissionRef { id: "A".into(), title: "Mission A".into(), mode: Mode::Later, picture: None, viewer: Some(viewer.clone()) }])];
            l.picked = Some("A".into());
            l.options.walk_later_levels = true;
            l.walk_refusals.insert(viewer.map.clone(), None);
            l.hunt_refusals.insert(viewer.mission.clone(), None);
            (l.difficulty, l.terrorists, l.observe) = (Difficulty::Medium, 10, false);
            step(&mut l, ctx, vec![]);
            l
        };
        // The pad: Right goes into the buttons, Down to each, A starts; Left and Right set a value
        let ctx = egui::Context::default();
        let mut l = fresh(&ctx);
        let pad = |l: &mut Launcher, a: Action| {
            step_with(l, &ctx, vec![], vec![a]);
        };
        pad(&mut l, Action::Move(Dir::Right));
        // Viewer, the walk setting, Walk, Terrorist Hunt, Difficulty, Watch mode, Terrorists
        for _ in 0..4 {
            pad(&mut l, Action::Move(Dir::Down));
        }
        pad(&mut l, Action::Move(Dir::Right));
        pad(&mut l, Action::Move(Dir::Down));
        pad(&mut l, Action::Confirm);
        pad(&mut l, Action::Move(Dir::Down));
        pad(&mut l, Action::Move(Dir::Right));
        assert_eq!((l.difficulty, l.observe, l.terrorists), (Difficulty::Hard, true, 11));
        for _ in 0..3 {
            pad(&mut l, Action::Move(Dir::Up));
        }
        assert!(l.specs.is_empty());
        pad(&mut l, Action::Confirm);
        let spec = l.specs.last().expect("A starts the hunt");
        assert!(spec.walk && spec.hunt && spec.observe);
        assert_eq!((spec.difficulty, spec.terrorists), (Difficulty::Hard, Some(11)));
        // Back leaves the buttons for the list, and asks no question
        let mut l = fresh(&ctx);
        pad(&mut l, Action::Move(Dir::Right));
        pad(&mut l, Action::Back);
        assert_eq!((l.later_ring, l.prompt.clone()), (None, None));
        // The keys
        let mut l = fresh(&ctx);
        for key in [egui::Key::ArrowRight, egui::Key::ArrowDown, egui::Key::ArrowDown, egui::Key::ArrowDown, egui::Key::Enter] {
            step(&mut l, &ctx, vec![press(key, false)]);
            step(&mut l, &ctx, vec![release(key)]);
        }
        assert!(l.specs.last().is_some_and(|s| s.hunt), "Enter on Terrorist Hunt");
        // The mouse
        let mut l = fresh(&ctx);
        step(&mut l, &ctx, vec![]);
        let at = ctx.read_response(l.later_hunt_button.expect("drawn")).expect("it was drawn").rect.center();
        click_at(&mut l, &ctx, at);
        assert!(l.specs.last().is_some_and(|s| s.hunt), "a click");
        // A map that cannot be hunted on starts nothing
        let mut l = fresh(&ctx);
        l.hunt_refusals.insert(viewer.mission.clone(), Some("Terrorists have nowhere to start on this level.".into()));
        for a in [Action::Move(Dir::Right), Action::Move(Dir::Down), Action::Move(Dir::Down), Action::Move(Dir::Down), Action::Confirm] {
            pad(&mut l, a);
        }
        assert!(l.specs.is_empty());
    }

    /// A launcher on a later map's page with two missions, A picked, its walk and hunt both allowed
    fn later_page(dir: &Path, ctx: &egui::Context) -> Launcher {
        later_tree(dir);
        let viewer = super::super::run::ViewerSpec { install: dir.into(), map: "m.map".into(), mission: "a.mis".into() };
        let mut l = Launcher::new_in(dir.join("no-such-rr"), None, dir, Some(dir.join("scratch")));
        let row = |id: &str| MissionRef { id: id.into(), title: id.into(), mode: Mode::Later, picture: None, viewer: Some(viewer.clone()) };
        l.catalog.later = vec![("Pack".into(), vec![row("A"), row("B")])];
        l.picked = Some("A".into());
        l.options.walk_later_levels = true;
        l.walk_refusals.insert(viewer.map.clone(), None);
        l.hunt_refusals.insert(viewer.mission.clone(), None);
        step(&mut l, ctx, vec![]);
        l
    }

    #[test]
    fn a_later_maps_focus_frame_returns_to_the_list_when_the_mission_changes() {
        use super::super::focus::{Action, Dir};
        let (dir, ctx) = (tempfile::tempdir().unwrap(), egui::Context::default());
        let mut l = later_page(dir.path(), &ctx);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Right)]);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        assert_eq!(l.later_ring, Some(1));
        // Picked by some other way than the pad
        l.picked = Some("B".into());
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!((l.later_ring, l.options.walk_later_levels), (None, true));
    }

    #[test]
    fn a_focus_past_the_last_control_presses_nothing() {
        use super::super::focus::{Action, Dir};
        let (dir, ctx) = (tempfile::tempdir().unwrap(), egui::Context::default());
        let mut l = later_page(dir.path(), &ctx);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Right)]);
        // Walking turned off by the mouse with the frame further down
        l.later_ring = Some(6);
        l.options.walk_later_levels = false;
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(!l.options.walk_later_levels && l.specs.is_empty());
    }

    // The later page offers the terrorists the mission page's slider does with the same settings
    #[test]
    fn with_more_hunt_terrorists_on_the_slider_goes_to_120() {
        use super::super::focus::{Action, Dir};
        for (saved, most) in [("hunt_uncapped 1\n", 120), ("hunt_uncapped 0\n", 30)] {
            let (dir, ctx) = (tempfile::tempdir().unwrap(), egui::Context::default());
            std::fs::create_dir_all(dir.path().join("scratch")).unwrap();
            std::fs::write(dir.path().join("scratch/rr.cfg"), saved).unwrap();
            let mut l = later_page(dir.path(), &ctx);
            l.terrorists = 30;
            step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Right)]);
            for _ in 0..6 {
                step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
            }
            step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Right)]);
            step(&mut l, &ctx, vec![]);
            assert_eq!(l.terrorists, most.min(31), "{saved}");
            l.terrorists = 500;
            step(&mut l, &ctx, vec![]);
            assert_eq!(l.terrorists, most, "{saved}");
        }
    }

    // ---------------------------------------------------------------- HOME degrades: later installs, missing art, gone missions

    /// A later-family game's install (its files alone) under `dir`
    fn later_tree(dir: &Path) {
        for f in ["Data/Shell/IKE.RES", "Data/Textures/a.rsb", "Mods/Origmiss/ModsCont.txt", "Mods/Origmiss/CommandMaps/m.rsb"] {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
    }

    #[test]
    fn a_later_install_keeps_its_list_as_home() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        later_tree(dir.path());
        let ctx = egui::Context::default();
        let mut l = Launcher::new_in(dir.path().join("no-such-rr"), None, dir.path(), Some(dir.path().join("scratch")));
        assert_eq!((l.screen, l.mode), (Screen::Flow(Page::Mission), Mode::Later), "a later install opens on its list");
        let row = |id: &str| MissionRef { id: id.into(), title: format!("Mission {id}"), mode: Mode::Later, picture: None, viewer: None };
        l.catalog.later = vec![("Pack".into(), vec![row("A"), row("B")])];
        l.picked = Some("A".into());
        step(&mut l, &ctx, vec![]);
        // The pad: Down picks the next mission; its shoulders open no flow tab
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        assert_eq!(l.picked.as_deref(), Some("B"), "the pad's Down");
        step_with(&mut l, &ctx, vec![], vec![Action::RB]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "a later install has no flow");
        // The keys: Up picks the mission before
        step(&mut l, &ctx, vec![press(egui::Key::ArrowUp, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::ArrowUp)]);
        assert_eq!(l.picked.as_deref(), Some("A"), "the key Up");
        // The mouse: a click on a row picks it
        let id = l.list_rows.iter().find(|(_, m)| m.as_str() == "B").map(|(id, _)| *id).expect("B's row is drawn");
        let at = ctx.read_response(id).expect("it was drawn").rect.center();
        click_at(&mut l, &ctx, at);
        assert_eq!(l.picked.as_deref(), Some("B"), "a click on a row");
        // Back (the pad's B, Esc) from the list is Back from HOME: the quit question, never the classic HOME
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!((l.screen, l.prompt.clone()), (Screen::Flow(Page::Mission), Some(Ask::Quit)), "the pad's B");
        // The question in words even with no string table: NO keeps the list
        let input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let mut words = None;
        ctx.run_ui(input, |ui| words = l.with_prompt(ui, |_, _, _, text, [yes, no]| (text.to_string(), yes.to_string(), no.to_string())));
        let words = words.expect("a question is up");
        assert!(!words.0.contains('_') && !words.1.contains('_') && !words.2.contains('_'), "string keys on screen: {words:?}");
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!((l.screen, l.prompt.clone()), (Screen::Flow(Page::Mission), None), "NO keeps the list");
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert_eq!((l.screen, l.prompt.clone()), (Screen::Flow(Page::Mission), Some(Ask::Quit)), "Esc");
    }

    /// Every shape of a frame's output, groups opened
    fn flat(shapes: Vec<egui::epaint::ClippedShape>) -> Vec<egui::Shape> {
        fn open(s: egui::Shape, out: &mut Vec<egui::Shape>) {
            match s {
                egui::Shape::Vec(v) => v.into_iter().for_each(|s| open(s, out)),
                s => out.push(s),
            }
        }
        let mut out = Vec::new();
        shapes.into_iter().for_each(|c| open(c.shape, &mut out));
        out
    }

    #[test]
    fn home_without_main_menu_art_still_draws_its_entries() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // An install with no mm_bg00, no mm_logo, no menu font and no colour table
        let mut l = home_launcher(dir.path());
        let win = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput { focused: true, screen_rect: Some(win), ..Default::default() };
            shapes = flat(ctx.run_ui(input, |ui| l.frame(ui, Some(Vec::new()))).shapes);
        }
        assert!(l.home_art.as_ref().is_some_and(|a| a.art.is_none() && a.logo.is_none()), "the test install has art");
        assert_eq!(l.home_menu.rects.len(), super::super::home::ENTRIES);
        assert!(l.home_menu.rects.iter().all(|r| win.contains_rect(*r)), "{:?}", l.home_menu.rects);
        // The ground colour across the window, not black
        let grounds: Vec<Color32> = shapes.iter().filter_map(|s| match s {
            egui::Shape::Rect(r) if r.rect.contains_rect(win) && r.fill.a() == 255 => Some(r.fill),
            _ => None,
        }).collect();
        assert_eq!(grounds, [BG], "the window's ground");
        // Every entry not focused is written in TEXT
        let texts: Vec<(String, Color32)> = shapes.iter().filter_map(|s| match s {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.job.sections.first().map_or(t.fallback_color, |s| s.format.color))),
            _ => None,
        }).collect();
        for i in (0..super::super::home::ENTRIES).filter(|i| *i != l.home_menu.focus && l.home_open()[*i]) {
            let word = l.word(flow::HOME[i].0);
            assert!(texts.iter().any(|(t, c)| *t == word && *c == TEXT), "{word} not in TEXT: {texts:?}");
        }
    }

    #[test]
    fn a_recent_mission_no_longer_listed_drops_its_line() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path());
        // A mission a mod gave, the mod turned off since
        l.recent = vec![Recent { mission: "GONE".into(), difficulty: Difficulty::Medium, kind: "assault".into(), ..Default::default() }];
        assert_eq!(l.make_home_lines()[1], None, "a CONTINUE line for a mission not listed");
        step(&mut l, &ctx, vec![]);
        assert!(l.home_menu.rects.len() == super::super::home::ENTRIES);
        // START (the pad's, and F) starts nothing, and the foot says why
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert!(l.running.is_none(), "START started a mission that is not listed");
        assert!(l.home_foot().starts_with("Not started: ") && l.home_foot().contains("GONE"), "{}", l.home_foot());
        l.last = None;
        step(&mut l, &ctx, vec![press(egui::Key::F, false)]);
        assert!(l.running.is_none());
        assert!(l.home_foot().contains("GONE"), "{}", l.home_foot());
        // Listed again (the mod back on): the line and START come back
        l.catalog.custom[0].1[0].id = "GONE".into();
        assert!(l.make_home_lines()[1].is_some());
    }

    /// A launcher on the MULTIPLAYER page with two levels to host on
    fn mp_launcher(dir: &Path) -> Launcher {
        use super::super::multiplayer::{Level, Page as Mp};
        let mut l = launcher(dir);
        let level = |arg: &str, map: &str| Level { arg: arg.into(), map: map.into(), sub: String::new(), game: String::new(), cap: 0 };
        let mut mp = Mp::new(vec![level("Arena/arena", "Arena"), level("Bern/bern", "Bern")]);
        mp.kind = crate::net::lan::Kind::Team;
        l.mp = Some(mp);
        l.screen = Screen::Multiplayer;
        l.last_screen = l.screen;
        l.owner_seen.0 = l.screen;
        l.game_dir = Some(PathBuf::from("g"));
        l
    }

    fn mp_click(l: &mut Launcher, ctx: &egui::Context, at: egui::Pos2) {
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![]] {
            step(l, ctx, events);
        }
    }

    #[test]
    fn home_s_multiplayer_and_credits_open_now() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        l.screen = Screen::Home;
        let open = l.home_open();
        assert!(open[2] && open[6], "MULTIPLAYER and CREDITS open something: {open:?}");
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        // MULTIPLAYER opens its page; Back goes HOME
        l.home_menu.focus = 2;
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.screen, Screen::Multiplayer);
        step(&mut l, &ctx, vec![]);
        assert!(l.mp.is_some(), "the page was made when shown");
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Home);
        // CREDITS starts rr on the game's credits screen, with the launcher's start options
        l.options.fullscreen = true;
        l.game_dir = Some(PathBuf::from("g"));
        l.home_menu.focus = 6;
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.running.is_some(), "rr was started");
        assert_eq!(l.last.as_deref(), Some("Starting…"), "the window says so until the game runs");
        let spec = l.specs.last().expect("a start");
        assert_eq!(spec.shell_return.as_deref(), Some("credits"));
        assert_eq!((spec.game_dir.clone(), spec.fullscreen), (Some(PathBuf::from("g")), true));
    }

    #[test]
    fn no_second_start_while_rr_runs() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = mp_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let (_tx, rx) = mpsc::channel();
        l.running = Some(rx);
        l.last = None;
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert!(l.specs.is_empty() && l.last.is_none(), "a second rr was started from MULTIPLAYER");
        l.screen = Screen::Home;
        step(&mut l, &ctx, vec![]);
        l.home_menu.focus = 6;
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.specs.is_empty(), "a second rr was started for the credits");
        // The game ended: a start goes
        l.running = None;
        l.screen = Screen::Multiplayer;
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        let spec = l.specs.last().expect("a start");
        assert!(spec.host && spec.level.as_deref() == Some("Arena/arena"));
        assert_eq!(spec.game_dir, Some(PathBuf::from("g")));
    }

    #[test]
    fn the_join_box_takes_letters_and_the_pad_leaves_it() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = mp_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        // RB to JOIN: the box has the ring; A puts the keys in it
        step_with(&mut l, &ctx, vec![], vec![Action::RB]);
        assert_eq!(l.mp.as_ref().unwrap().tab, super::super::multiplayer::Tab::Join);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        step(&mut l, &ctx, vec![]);
        assert!(ops_gear::typing(&ctx), "A put the keys in the box");
        // Letters go to the box, Q and E among them (not the tabs')
        step(&mut l, &ctx, vec![egui::Event::Text("r".to_string())]);
        step(&mut l, &ctx, vec![press(egui::Key::Q, false), egui::Event::Text("q".to_string()), release(egui::Key::Q)]);
        let mp = l.mp.as_ref().unwrap();
        assert_eq!((mp.address.as_str(), mp.tab), ("rq", super::super::multiplayer::Tab::Join));
        // The pad's B leaves the box, and only the box
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert!(!ops_gear::typing(&ctx), "B left the box");
        assert_eq!(l.screen, Screen::Multiplayer);
        assert_eq!(l.mp.as_ref().unwrap().address, "rq");
        // A click on the box puts the keys back in it
        let at = l.mp.as_ref().unwrap().box_rect.expect("the box is drawn").center();
        mp_click(&mut l, &ctx, at);
        assert!(ops_gear::typing(&ctx), "the click put the keys in the box");
        // The keys: Esc leaves the box, Enter in it starts nothing
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert!(!ops_gear::typing(&ctx));
        assert_eq!(l.screen, Screen::Multiplayer, "the Esc that left the box did not leave the page");
        assert!(l.specs.is_empty());
        // F joins what was typed
        l.mp.as_mut().unwrap().address = "server:4000".into();
        step(&mut l, &ctx, vec![press(egui::Key::F, false), release(egui::Key::F)]);
        assert_eq!(l.specs.last().and_then(|s| s.connect.clone()).as_deref(), Some("server:4000"));
    }

    #[test]
    fn the_multiplayer_page_works_by_keys_and_mouse() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = mp_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        // E and Q switch the tabs; the arrows move over the levels
        step(&mut l, &ctx, vec![press(egui::Key::E, false), release(egui::Key::E)]);
        assert_eq!(l.mp.as_ref().unwrap().tab, super::super::multiplayer::Tab::Join);
        step(&mut l, &ctx, vec![press(egui::Key::Q, false), release(egui::Key::Q)]);
        assert_eq!(l.mp.as_ref().unwrap().tab, super::super::multiplayer::Tab::Host);
        step(&mut l, &ctx, vec![press(egui::Key::ArrowDown, false), release(egui::Key::ArrowDown)]);
        assert_eq!(l.mp.as_ref().unwrap().level.as_deref(), Some("Bern/bern"));
        // A click on a level picks it, a click on a tab shows it
        let first = l.mp.as_ref().unwrap().level_rects[0].center();
        mp_click(&mut l, &ctx, first);
        assert_eq!(l.mp.as_ref().unwrap().level.as_deref(), Some("Arena/arena"));
        let join = l.mp.as_ref().unwrap().tab_rects[1].center();
        mp_click(&mut l, &ctx, join);
        assert_eq!(l.mp.as_ref().unwrap().tab, super::super::multiplayer::Tab::Join);
        let host = l.mp.as_ref().unwrap().tab_rects[0].center();
        mp_click(&mut l, &ctx, host);
        // A click on the primary hosts the level picked
        let primary = l.mp.as_ref().unwrap().primary_rect.expect("the primary is drawn").center();
        mp_click(&mut l, &ctx, primary);
        let spec = l.specs.last().expect("a start");
        assert!(spec.host && spec.level.as_deref() == Some("Arena/arena"));
        // Esc goes HOME
        l.running = None;
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false), release(egui::Key::Escape)]);
        assert_eq!(l.screen, Screen::Home);
    }

    #[test]
    fn the_pad_reaches_options_through_the_multiplayer_action_row() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let mut l = mp_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        // Down past the last level puts the ring on the action row, OPTIONS first
        for _ in 0..2 {
            step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        }
        assert_eq!(l.mp.as_ref().unwrap().row_focus, super::super::multiplayer::row_item(Action::Options), "Down from the last level entered the row on OPTIONS");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.screen, Screen::Options(flow::FIRST_GROUP), "A on the row's OPTIONS opened OPTIONS");
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Multiplayer, "B came back to MULTIPLAYER");
        // Right to the primary, A hosts
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Right)]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.specs.last().is_some_and(|s| s.host), "A on the primary hosted");
        // B leaves the row, not the page
        l.running = None;
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!((l.screen, l.mp.as_ref().unwrap().row_focus), (Screen::Multiplayer, None));
    }

    #[test]
    fn the_main_menu_item_and_a_right_click_go_home() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = mp_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let back = l.mp.as_ref().unwrap().back_rect.expect("the row's MAIN MENU is drawn").center();
        mp_click(&mut l, &ctx, back);
        assert_eq!(l.screen, Screen::Home, "a click on MAIN MENU went HOME");
        // A right-click on the page's ground goes HOME too; one on a level does not
        l.screen = Screen::Multiplayer;
        step(&mut l, &ctx, vec![]);
        let right = |pressed, at| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
        let row = l.mp.as_ref().unwrap().level_rects[1].center();
        for events in [vec![egui::Event::PointerMoved(row)], vec![right(true, row)], vec![right(false, row)], vec![]] {
            step(&mut l, &ctx, events);
        }
        assert_eq!(l.screen, Screen::Multiplayer, "a right-click on a level is not a Back");
        let ground = egui::pos2(640.0, 500.0);
        for events in [vec![egui::Event::PointerMoved(ground)], vec![right(true, ground)], vec![right(false, ground)], vec![]] {
            step(&mut l, &ctx, events);
        }
        assert_eq!(l.screen, Screen::Home, "a right-click on the ground went HOME");
        assert!(l.specs.is_empty());
    }

    #[test]
    fn thirty_levels_scroll_a_page_follow_the_ring_and_take_the_wheel() {
        use super::super::focus::{Action, Dir};
        use super::super::multiplayer::Level;
        let dir = tempfile::tempdir().unwrap();
        let mut l = mp_launcher(dir.path());
        let levels: Vec<Level> = (0..30).map(|k| Level { arg: format!("L/l{k:02}"), map: format!("Level {k:02}"), sub: String::new(), game: String::new(), cap: 0 }).collect();
        let mut mp = super::super::multiplayer::Page::new(levels);
        mp.show_kind(crate::net::lan::Kind::Team);
        l.mp = Some(mp);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let first_shown = |l: &Launcher| l.mp.as_ref().unwrap().first_shown();
        let shown = l.mp.as_ref().unwrap().level_rects.len();
        assert!(shown < 30, "a window of 800 shows part of the list ({shown})");
        // Scroll (the right stick, PgDn) moves the ring a page; the list follows it
        step_with(&mut l, &ctx, vec![], vec![Action::Scroll(1.0)]);
        step(&mut l, &ctx, vec![]);
        let mp = l.mp.as_ref().unwrap();
        assert_eq!(mp.cursor, shown);
        assert!(first_shown(&l) <= mp.cursor && mp.cursor < first_shown(&l) + shown, "the ring's row is in sight");
        step(&mut l, &ctx, vec![press(egui::Key::PageUp, false), release(egui::Key::PageUp)]);
        step(&mut l, &ctx, vec![]);
        assert_eq!((l.mp.as_ref().unwrap().cursor, first_shown(&l)), (0, 0));
        // Down past the shown rows: the list follows
        for _ in 0..shown {
            step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        }
        step(&mut l, &ctx, vec![]);
        assert_eq!(first_shown(&l), 1);
        // The wheel over the list scrolls it, the ring stays
        let over = l.mp.as_ref().unwrap().level_rects[0].center();
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -300.0), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel };
        step(&mut l, &ctx, vec![egui::Event::PointerMoved(over), wheel]);
        for _ in 0..30 {
            step(&mut l, &ctx, vec![]);
        }
        assert!(first_shown(&l) > 1, "the wheel scrolled ({})", first_shown(&l));
        assert_eq!(l.mp.as_ref().unwrap().cursor, shown, "the ring stayed");
    }

    #[test]
    fn the_levels_are_read_on_a_thread_and_the_page_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = mp_launcher(dir.path());
        l.mp = None;
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert!(l.mp.as_ref().is_some_and(|m| m.reading), "the page shows while its levels are read");
        // (up to 30 s: a machine under load is slow to get to the thread)
        for _ in 0..3000 {
            step(&mut l, &ctx, vec![]);
            if l.mp.as_ref().is_some_and(|m| !m.reading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(l.mp.as_ref().is_some_and(|m| !m.reading), "the levels came");
        // The tables read again: the levels are read again, the address and the pick kept
        let mp = l.mp.as_mut().unwrap();
        mp.address = "server:4000".into();
        mp.tab = super::super::multiplayer::Tab::Join;
        l.refresh_tables();
        let mp = l.mp.as_ref().expect("the page is kept");
        assert!(mp.reading);
        assert_eq!((mp.address.as_str(), mp.tab), ("server:4000", super::super::multiplayer::Tab::Join));
    }

    #[test]
    fn the_end_line_is_worded_by_the_kind_of_start() {
        let ok = Outcome::Finished { code: 0 };
        assert_eq!(end_line(&StartKind::Mission, &ok, None), "The mission ended.");
        assert_eq!(end_line(&StartKind::Host, &ok, None), "The network game ended.");
        assert_eq!(end_line(&StartKind::Join("server:4000".into()), &ok, None), "The network game ended.");
        assert_eq!(end_line(&StartKind::Credits, &ok, None), "The credits ended.");
        assert_eq!(end_line(&StartKind::Controls, &ok, None), "The game's controls were closed.");
        let two = Outcome::Finished { code: 2 };
        let join = end_line(&StartKind::Join("server:4000".into()), &two, None);
        assert!(join.contains("server:4000") && !join.contains("crash.log"), "{join}");
        // rr ends with 1 when the server does not answer or refuses the game: a join's line too
        let join = end_line(&StartKind::Join("server:4000".into()), &Outcome::Finished { code: 1 }, None);
        assert!(join.contains("could not join") && join.contains("server:4000") && !join.contains("crash.log"), "{join}");
        // A network game that could not start says why
        use crate::net::lan;
        let code = |code| Outcome::Finished { code };
        let join = StartKind::Join("server:4000".into());
        assert!(end_line(&join, &code(lan::EXIT_NO_ANSWER), None).contains("firewall"));
        assert!(end_line(&join, &code(lan::EXIT_OTHER_BUILD), None).contains("another version"));
        assert_eq!(end_line(&join, &code(lan::EXIT_OTHER_MODS), Some("Only this machine has: C.")), "Could not join: Only this machine has: C.");
        assert!(end_line(&StartKind::Host, &code(lan::EXIT_NO_SERVER), None).contains("hosted"));
        assert!(end_line(&StartKind::Mission, &two, None).contains("crash.log"));
        assert!(end_line(&StartKind::Host, &Outcome::FailedToStart("x".into()), None).starts_with("Not started: "));
    }

    #[test]
    fn holding_the_stick_pages_the_levels_once() {
        use super::super::focus::Action;
        use super::super::multiplayer::Level;
        let dir = tempfile::tempdir().unwrap();
        let mut l = mp_launcher(dir.path());
        let levels: Vec<Level> = (0..30).map(|k| Level { arg: format!("L/l{k:02}"), map: format!("Level {k:02}"), sub: String::new(), game: String::new(), cap: 0 }).collect();
        let mut mp = super::super::multiplayer::Page::new(levels);
        mp.show_kind(crate::net::lan::Kind::Team);
        l.mp = Some(mp);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let shown = l.mp.as_ref().unwrap().level_rects.len();
        for _ in 0..5 {
            step_with(&mut l, &ctx, vec![], vec![Action::Scroll(0.7)]);
        }
        assert_eq!(l.mp.as_ref().unwrap().cursor, shown, "the stick held over five frames paged once");
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::PageDown, false), release(egui::Key::PageDown)]);
        assert_eq!(l.mp.as_ref().unwrap().cursor, 2 * shown, "Page Down pages");
    }

    // ---------------------------------------------------------------- headless pages (`rrlaunch --page <word>`)

    #[test]
    fn a_shoulder_does_not_open_a_plan_tab_that_is_not_shown() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = home_launcher(dir.path()).with_page(page_screen("gear"), None, None, None, None);
        l.picked = None;
        l.header_out(&egui::Context::default(), ops_gear::Out::Tab(Page::Plan));
        assert_eq!(l.screen, Screen::Flow(Page::Gear));
    }

    #[test]
    fn with_page_opens_every_screen_named() {
        let dir = tempfile::tempdir().unwrap();
        // Each word names its screen
        let named = [
            ("home", Screen::Home),
            ("mission", Screen::Flow(Page::Mission)),
            ("briefing", Screen::Flow(Page::Briefing)),
            ("operators", Screen::Flow(Page::Operators)),
            ("gear", Screen::Flow(Page::Gear)),
            ("campaign", Screen::Campaign),
            ("training", Screen::Training),
            ("options", Screen::Options(flow::FIRST_GROUP)),
            ("multiplayer", Screen::Multiplayer),
            ("replays", Screen::Replays),
            ("results", Screen::Results),
            ("ratings", Screen::Ratings),
            ("plan", Screen::Flow(Page::Plan)),
            ("players", Screen::Flow(Page::Players)),
        ];
        assert_eq!(PAGE_WORDS.len(), named.len(), "every word is tested");
        for (word, screen) in named {
            assert_eq!(page_screen(word), Some(screen), "{word}");
        }
        // A page that is built opens itself; one not built yet opens its stand-in: TRAINING with no courses and RESULTS with no results go where their Back goes (HOME)
        let shown = [
            ("home", Screen::Home),
            ("mission", Screen::Flow(Page::Mission)),
            ("briefing", Screen::Flow(Page::Briefing)),
            ("operators", Screen::Flow(Page::Operators)),
            ("gear", Screen::Flow(Page::Gear)),
            ("campaign", Screen::Campaign),
            ("training", Screen::Home),
            ("options", Screen::Options(flow::FIRST_GROUP)),
            ("multiplayer", Screen::Multiplayer),
            ("replays", Screen::Replays),
            ("results", Screen::Home),
            ("ratings", Screen::Ratings),
            ("plan", Screen::Flow(Page::Plan)),
            ("players", Screen::Flow(Page::Players)),
        ];
        for (word, screen) in shown {
            let l = home_launcher(dir.path()).with_page(page_screen(word), None, None, None, None);
            assert_eq!(l.screen, screen, "--page {word}");
        }
        // OPTIONS opened this way goes back HOME
        let mut l = home_launcher(dir.path()).with_page(page_screen("options"), None, None, None, None);
        l.go_back();
        assert_eq!(l.screen, Screen::Home, "Back from OPTIONS");
        // TRAINING with a course opens its page, as HOME's TRAINING does
        let mut l = home_launcher(dir.path());
        l.catalog.training = vec![("Basics".into(), vec![MissionRef { id: "T".into(), title: "Course".into(), mode: Mode::Training, picture: None, viewer: None }])];
        let l = l.with_page(page_screen("training"), None, None, None, None);
        assert_eq!(l.screen, Screen::Training);
        // No page asked: the window opens where it was going to
        assert_eq!(home_launcher(dir.path()).with_page(None, None, None, None, None).screen, Screen::Home);
        // A later game's install has no flow: every word leaves it on its list
        let later = tempfile::tempdir().unwrap();
        later_tree(later.path());
        for (word, _) in PAGE_WORDS {
            let l = Launcher::new_in(later.path().join("no-such-rr"), None, later.path(), Some(later.path().join("scratch"))).with_page(page_screen(word), None, None, None, None);
            assert_eq!((l.screen, l.mode), (Screen::Flow(Page::Mission), Mode::Later), "--page {word} on a later install");
        }
    }

    #[test]
    fn an_unknown_page_word_is_a_usage_error_naming_the_words() {
        for word in ["", "nope", "Home", "crosshair", "Ratings"] {
            assert_eq!(page_screen(word), None, "{word:?}");
        }
        let usage = page_usage(Some("nope"));
        assert!(usage.contains("--page") && usage.contains("nope"), "the usage names the option and the word: {usage:?}");
        assert!(page_usage(None).contains("--page"));
        for word in ["home", "mission", "briefing", "operators", "gear", "campaign", "training", "options", "multiplayer", "replays", "results", "ratings"] {
            assert!(usage.contains(word), "the usage names {word}: {usage}");
        }
    }

    // ---------------------------------------------------------------- the group's review: fixes

    /// The middle of the HOME crumb in the flow's header, in the test window
    fn crumb_at() -> egui::Pos2 {
        let u = super::super::ops_layout::unit([1280.0, 800.0]);
        egui::Pos2::new(super::super::ops_layout::MARGIN * u + 4.0, 40.0 * u)
    }

    fn button(at: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE }
    }

    /// A right-click at `at`, over three frames
    fn right_click_at(l: &mut Launcher, ctx: &egui::Context, at: egui::Pos2) {
        step(l, ctx, vec![egui::Event::PointerMoved(at)]);
        step(l, ctx, vec![button(at, egui::PointerButton::Secondary, true)]);
        step(l, ctx, vec![button(at, egui::PointerButton::Secondary, false)]);
        step(l, ctx, vec![]);
    }

    #[test]
    fn a_queued_play_is_dropped_when_the_crumb_asks_to_leave_in_the_frame_its_list_comes() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.dirty(), "a man added changes the mission");
        let tx = queued_m(&mut l, &ctx);
        let at = crumb_at();
        step(&mut l, &ctx, vec![egui::Event::PointerMoved(at)]);
        step(&mut l, &ctx, vec![button(at, egui::PointerButton::Primary, true)]);
        // The list comes in the frame the crumb asks
        tx.send(Vec::new()).unwrap();
        step(&mut l, &ctx, vec![button(at, egui::PointerButton::Primary, false)]);
        assert_eq!(l.prompt, Some(Ask::CancelMission { to: Screen::Home }), "the crumb asked");
        for _ in 0..5 {
            step(&mut l, &ctx, vec![]);
        }
        assert!(!tried(&l), "the queued PLAY started under the question");
        assert!(l.queued_play.is_none(), "the question kept the PLAY waiting");
        // An open question blocks a start queued under it
        l.queued_play = Some(Queued { mission: "M".into(), spec: l.spec("M"), pick: None, roster: l.roster_revision(), page: l.screen(), agreed: None });
        let key = l.plan_key("M");
        l.plan_flow.refresh(&key, Vec::new, None);
        step(&mut l, &ctx, vec![]);
        assert!(!tried(&l), "a start ran under an open question");
    }

    #[test]
    fn the_default_plan_read_after_the_flow_was_entered_is_no_change() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        let (tx, rx) = mpsc::channel::<Vec<plan_pick::PlanEntry>>();
        l.plan_job = Some((l.plan_key("M"), rx));
        l.plan_job_at = l.plan_flow.generation;
        step(&mut l, &ctx, vec![]);
        // The mission's own plan, with its file, comes after the flow was entered
        let plan = crate::plan::parse(PLAN_M).unwrap();
        tx.send(vec![plan_pick::PlanEntry { kind: Kind::Default, name: "Default plan".into(), path: Some(PathBuf::from("d.pln")), modified: None, plan: Ok(plan) }]).unwrap();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.chosen_file(), Some(PathBuf::from("d.pln")), "the list was taken");
        assert!(!l.dirty(), "the default plan resolving counts as a change");
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert_eq!((l.screen, l.prompt.clone()), (Screen::Home, None), "an untouched mission asked before leaving");
    }

    fn recon(l: &mut Launcher) {
        l.catalog.custom.push((Mode::Recon, vec![MissionRef { id: "R".into(), title: "Recon".into(), mode: Mode::Recon, picture: None, viewer: None }]));
        l.textures.insert("rr:r".to_string(), None);
    }

    #[test]
    fn another_type_chosen_from_options_over_a_changed_mission_asks_first() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        recon(&mut l);
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.dirty());
        l.open_options(flow::FIRST_GROUP);
        step(&mut l, &ctx, vec![]);
        l.choose_type(Mode::Recon);
        assert_eq!(l.prompt, Some(Ask::SwitchType(Mode::Recon)), "the type switch asked nothing");
        assert_eq!((l.mode, l.picked.as_deref(), l.screen), (Mode::Assault, Some("M"), Screen::Options(flow::FIRST_GROUP)), "changed before the answer");
        // No keeps it all
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!((l.mode, l.picked.as_deref(), l.prompt.clone()), (Mode::Assault, Some("M"), None));
        // Yes switches
        l.choose_type(Mode::Recon);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!((l.mode, l.picked.as_deref(), l.screen), (Mode::Recon, None, Screen::Flow(Page::Mission)));
        // An untouched mission switches at once
        let mut l = launcher(dir.path());
        recon(&mut l);
        step(&mut l, &ctx, vec![]);
        l.open_options(flow::FIRST_GROUP);
        step(&mut l, &ctx, vec![]);
        l.choose_type(Mode::Recon);
        assert_eq!((l.prompt.clone(), l.mode, l.screen), (None, Mode::Recon, Screen::Flow(Page::Mission)));
    }

    #[test]
    fn a_roster_question_left_through_options_is_asked_again() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = edited_roster_on_row_2(dir.path(), &ctx);
        l.choose_plan(2);
        assert!(l.plan_confirm.is_some(), "asked");
        l.open_options(flow::FIRST_GROUP);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission));
        assert!(l.plan_confirm.is_none(), "the question outlived its page");
        l.frames += 1;
        l.choose_plan(2);
        assert_eq!(l.plan_flow.pick, 1, "the first choice after the trip replaced the roster");
    }

    #[test]
    fn a_right_click_on_empty_ground_is_back_and_the_campaign_button_stays() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let ground = egui::Pos2::new(3.0, 3.0);
        // HOME asks to quit
        let mut l = home_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        right_click_at(&mut l, &ctx, ground);
        assert_eq!(l.prompt, Some(Ask::Quit), "HOME");
        // MISSION goes HOME
        let mut l = launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        right_click_at(&mut l, &ctx, ground);
        assert_eq!(l.screen, Screen::Home, "MISSION");
        // CAMPAIGN goes HOME
        let mut l = home_launcher(dir.path());
        l.open_campaigns();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.screen, Screen::Campaign);
        l.sidebar_campaign();
        assert_eq!(l.screen, Screen::Campaign, "the sidebar's Campaign button left CAMPAIGN");
        right_click_at(&mut l, &ctx, ground);
        assert_eq!(l.screen, Screen::Home, "CAMPAIGN");
        // OPTIONS goes back where it was opened from
        let mut l = launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        l.open_options(flow::FIRST_GROUP);
        step(&mut l, &ctx, vec![]);
        right_click_at(&mut l, &ctx, ground);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "OPTIONS");
    }

    /// One frame in which the window's close button was pressed; its window commands
    fn close_request(l: &mut Launcher, ctx: &egui::Context) -> Vec<egui::ViewportCommand> {
        let mut input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() });
        let out = ctx.run_ui(input, |ui| l.frame(ui, Some(Vec::new())));
        out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.commands.clone()).unwrap_or_default()
    }

    fn cancels(cmds: &[egui::ViewportCommand]) -> bool {
        cmds.iter().any(|c| matches!(c, egui::ViewportCommand::CancelClose))
    }

    #[test]
    fn the_windows_close_button_asks_and_a_yes_closes_once() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        let out = close_request(&mut l, &ctx);
        assert!(cancels(&out), "the window closed without asking");
        assert_eq!(l.prompt, Some(Ask::Quit));
        // Yes closes; the close that follows is let through, not asked again
        assert!(closes(&step_out(&mut l, &ctx, vec![], vec![Action::Confirm])));
        let out = close_request(&mut l, &ctx);
        assert!(!cancels(&out) && l.prompt.is_none(), "the accepted quit asked again");
        // A changed mission asks the cancel question
        let mut l = ops_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(cancels(&close_request(&mut l, &ctx)));
        assert_eq!(l.prompt, Some(Ask::CancelAndQuit));
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!((l.prompt.clone(), l.screen), (None, Screen::Flow(Page::Operators)), "no keeps the mission");
        assert!(cancels(&close_request(&mut l, &ctx)));
        assert!(closes(&step_out(&mut l, &ctx, vec![], vec![Action::Confirm])), "yes closes");
    }

    #[test]
    fn start_waits_for_the_mission_list_and_checks_it() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        let mut l = home_launcher(dir.path()).with_tables_job(rx);
        l.recent = vec![Recent { mission: "GONE_ASL".into(), kind: "assault".into(), ..Default::default() }];
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert!(l.specs.is_empty() && l.running.is_none(), "START ran before the mission list was read");
        tx.send(None).unwrap();
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert!(l.specs.is_empty(), "a mission the list has not was started");
        assert!(l.home_foot().starts_with("Not started: "), "{}", l.home_foot());
    }

    #[test]
    fn the_launchers_own_words_stand_in_for_a_missing_string_table() {
        let dir = tempfile::tempdir().unwrap();
        let l = home_launcher(dir.path());
        assert!(l.strings.is_empty(), "the test install has no string table");
        for (key, _) in flow::HOME {
            let w = l.word(key);
            assert!(!w.is_empty() && w != key, "{key} shows as {w:?}");
            let tip = l.word(&format!("{key}_TT"));
            assert!(!tip.contains("_TT") && !tip.contains("MMW_"), "{key}'s tip shows as {tip:?}");
        }
        for ask in [Ask::CancelMission { to: Screen::Home }, Ask::CancelAndQuit, Ask::SwitchType(Mode::Recon)] {
            assert!(!ask.own_words().contains("PMBW_"), "{ask:?}: {}", ask.own_words());
        }
        assert!(!l.home_foot().contains("MMW_"), "{}", l.home_foot());
    }

    #[test]
    fn each_launch_keeps_its_own_squad_file_and_a_dropped_entry_takes_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (mut l, _last) = squad_launcher(dir.path());
        l.rr = PathBuf::from("/bin/true");
        l.play(&ctx, "M");
        wait_ended(&mut l, &ctx);
        let first = l.recent[0].squad_plan.clone().expect("kept");
        // The folders as they were (the game's end marks them to be read again)
        let (key, list) = (l.plan_key("M"), l.plan_flow.list.clone());
        l.plan_flow.refresh(&key, || list, None);
        l.play(&ctx, "M");
        assert!(l.running.is_some(), "the second launch did not go");
        wait_ended(&mut l, &ctx);
        let second = l.recent[0].squad_plan.clone().expect("kept");
        assert_ne!(first, second, "two launches share one squad file");
        let kept = dir.path().join("scratch/data/recent");
        assert_eq!(files_in(&kept), vec![second.file_name().unwrap().to_string_lossy().into_owned()], "the entry the list dropped left its file");
        // START plays the kept file again: the file stays with the entry
        l.screen = Screen::Home;
        l.play_last(&ctx);
        wait_ended(&mut l, &ctx);
        assert_eq!(l.recent[0].squad_plan.as_ref(), Some(&second));
        assert!(second.exists(), "START's own squad file was taken away");
    }

    #[test]
    fn a_start_in_the_frame_the_host_pick_goes_does_nothing() {
        use super::super::focus::{Action, Dir};
        use super::super::multiplayer::Level;
        let dir = tempfile::tempdir().unwrap();
        let mut l = mp_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        assert_eq!(l.mp.as_ref().unwrap().level.as_deref(), Some("Bern/bern"));
        // The levels are read again; Start while they are read does nothing
        let (tx, rx) = mpsc::channel();
        l.mp_job = Some(rx);
        l.mp.as_mut().unwrap().reading = true;
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert!(l.specs.is_empty(), "HOST started while its levels were read");
        // Bern went: the list comes in the frame of a Start
        tx.send(vec![Level { arg: "Arena/arena".into(), map: "Arena".into(), sub: String::new(), game: String::new(), cap: 0 }]).unwrap();
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert!(l.specs.is_empty(), "the Start hosted a level the player did not pick");
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert!(l.specs.is_empty(), "a level the player did not pick was hosted");
    }

    #[test]
    fn a_held_a_does_not_cross_from_host_to_join() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = mp_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        step_pad(&mut l, &ctx, vec![], a_state(true, 1.0));
        // E (JOIN) while A is down
        step_pad(&mut l, &ctx, vec![press(egui::Key::E, false), release(egui::Key::E)], a_state(true, 1.05));
        assert_eq!(l.mp.as_ref().unwrap().tab, super::super::multiplayer::Tab::Join);
        step_pad(&mut l, &ctx, vec![], a_state(false, 1.1));
        step(&mut l, &ctx, vec![]);
        assert!(!ops_gear::typing(&ctx), "the A begun on HOST put the keys in JOIN's box");
    }

    #[test]
    fn a_first_player_starts_a_new_campaign_by_pad_keys_and_mouse() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let new = |l: &Launcher| l.campaign.entry.as_ref().is_some_and(|e| e.branch_of.is_none() && e.pack == "Rainbow Six") && l.specs.is_empty();
        // The pad: with no campaign the focus is on NEW, and A uses it; X is NEW from anywhere on the page
        let mut l = campaign_launcher_with(dir.path(), false);
        step(&mut l, &ctx, vec![]);
        assert!(l.campaign_packs.iter().all(|(_, c)| c.is_empty()), "{:?}", l.campaign_packs);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(new(&l), "A on NEW");
        let mut l = campaign_launcher_with(dir.path(), false);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        assert!(new(&l), "X");
        // The keys
        let mut l = campaign_launcher_with(dir.path(), false);
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert!(new(&l), "Enter on NEW");
        // The mouse: one click on NEW
        let mut l = campaign_launcher_with(dir.path(), false);
        step(&mut l, &ctx, vec![]);
        let at = l.campaign.new_rect.expect("NEW is drawn").center();
        click_at(&mut l, &ctx, at);
        assert!(new(&l), "a click on NEW");
        // An install with no campaign pack: NEW has nowhere to make one
        let dir = tempfile::tempdir().unwrap();
        let mut l = home_launcher(dir.path());
        l.open_campaigns();
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        assert!(l.campaign.entry.is_none() && l.specs.is_empty());
    }

    /// Every text HOME draws, with where, at a window `size` points big and `ppp` pixels to a point
    fn home_texts(l: &mut Launcher, size: [f32; 2], ppp: f32) -> Vec<(String, egui::Rect)> {
        let ctx = egui::Context::default();
        let win = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]));
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let mut input = egui::RawInput { focused: true, screen_rect: Some(win), ..Default::default() };
            input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(ppp), ..Default::default() });
            shapes = flat(ctx.run_ui(input, |ui| l.frame(ui, Some(Vec::new()))).shapes);
        }
        shapes.iter().filter_map(|s| match s {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.visual_bounding_rect())),
            _ => None,
        }).filter(|(t, r)| !t.trim().is_empty() && r.width() > 0.0).collect()
    }

    #[test]
    fn homes_lines_fit_narrow_and_hidpi_windows() {
        let dir = tempfile::tempdir().unwrap();
        for size in [[1024.0, 768.0], [1280.0, 1024.0]] {
            for ppp in [1.0, 2.0] {
                let mut l = home_launcher(dir.path());
                l.catalog.custom[0].1[0].title = "RS01 The Very Long Name Of A Mod Mission That Never Seems To End At All".into();
                l.recent = vec![Recent { mission: "M".into(), kind: "assault".into(), ..Default::default() }];
                l.home_menu.focus = 1;
                l.last = Some("Not started: /a/very/long/path/to/the/program/that/could/not/be/started/rr: No such file or directory (os error 2)".into());
                l.last_alert = true;
                let texts = home_texts(&mut l, size, ppp);
                let win = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1])).expand(0.5);
                let at = format!("{size:?} at {ppp}");
                assert!(texts.iter().any(|(t, _)| t.starts_with("Last: ")), "{at}: no CONTINUE line: {texts:?}");
                for (t, r) in &texts {
                    assert!(win.contains_rect(*r), "{at}: {t:?} {r:?} leaves the window");
                }
                for (i, (a, ra)) in texts.iter().enumerate() {
                    for (b, rb) in texts.iter().skip(i + 1) {
                        assert!(!ra.shrink(0.5).intersects(rb.shrink(0.5)), "{at}: {a:?} {ra:?} over {b:?} {rb:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_continue_prompt_shows_only_with_its_line_and_a_failed_tables_job_redraws_the_lines() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path());
        l.recent = vec![Recent { mission: "GONE_ASL".into(), kind: "assault".into(), ..Default::default() }];
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.home_lines.as_ref().and_then(|x| x[1].clone()), None, "a mission not listed has no line");
        assert!(l.home_menu.start.is_none(), "START shown with no CONTINUE line");
        // The tables job ends without a word: the lines are made again from the list as it is
        let (tx, rx) = mpsc::channel::<Option<String>>();
        let mut l = home_launcher(dir.path()).with_tables_job(rx);
        l.recent = vec![Recent { mission: "GONE_ASL".into(), kind: "assault".into(), ..Default::default() }];
        step(&mut l, &ctx, vec![]);
        assert!(l.home_lines.as_ref().is_some_and(|x| x[1].is_some()), "while the tables are read the line shows");
        drop(tx);
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.home_lines.as_ref().and_then(|x| x[1].clone()), None, "the line of a mission not listed stayed");
    }

    #[test]
    fn the_operators_rows_ring_goes_when_the_page_is_entered_again() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        l.opsgear.as_mut().unwrap().row_focus = Some(0);
        l.go(Screen::Flow(Page::Gear));
        step(&mut l, &ctx, vec![]);
        l.go(Screen::Flow(Page::Operators));
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.opsgear.as_ref().unwrap().row_focus, None, "OPERATORS came back with the ring on its row");
    }

    #[test]
    fn a_type_changed_by_hand_after_trainings_route_is_kept() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path());
        recon(&mut l);
        l.catalog.training = vec![("Basics".into(), vec![MissionRef { id: "T1".into(), title: "Course".into(), mode: Mode::Training, picture: None, viewer: None }])];
        l.textures.insert("rr:t1".to_string(), None);
        step(&mut l, &ctx, vec![]);
        l.open_screen(Screen::Training);
        step(&mut l, &ctx, vec![]);
        // LOAD on the course: the flow on it
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.mode, Mode::Training);
        // Recon chosen by hand in the flow, then TRAINING and HOME, then CUSTOM MISSION: Recon stays
        l.choose_type(Mode::Recon);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Training);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Home);
        step(&mut l, &ctx, vec![]);
        l.home_menu.focus = 0;
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!((l.screen, l.mode), (Screen::Flow(Page::Mission), Mode::Recon), "the type chosen by hand was put back");
    }

    #[test]
    fn a_roster_filled_for_a_picture_is_the_flow_as_entered() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let l = ops_launcher(dir.path());
        let mut l = l.with_page(Some(Screen::Flow(Page::Operators)), Some(2), None, None, None);
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 2);
        assert!(!l.dirty(), "the roster the picture asked for counts as a change");
    }

    #[test]
    fn a_later_installs_list_shows_its_keys() {
        let dir = tempfile::tempdir().unwrap();
        later_tree(dir.path());
        let mut l = Launcher::new_in(dir.path().join("no-such-rr"), None, dir.path(), Some(dir.path().join("scratch")));
        assert!(l.later());
        let texts: Vec<String> = home_texts(&mut l, [1280.0, 800.0], 1.0).into_iter().map(|(t, _)| t).collect();
        for word in ["Quit", "Play", "Options"] {
            assert!(texts.iter().any(|t| t == word), "{word} not on the later list: {texts:?}");
        }
    }

    #[test]
    fn a_headless_picture_waits_for_the_tables_being_read() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut l = home_launcher(dir.path()).with_tables_job(rx).with_screenshot(Some(dir.path().join("home.png")));
        let due: Vec<bool> = (0..6).map(|_| l.shot_due()).collect();
        assert!(!due.contains(&true), "a picture was taken while the tables were read: {due:?}");
        drop(tx);
        l.tables_job = None;
        let due: Vec<bool> = (0..6).map(|_| l.shot_due()).collect();
        assert_eq!(due.iter().filter(|d| **d).count(), 1, "one picture, a few frames after the tables: {due:?}");
    }

    #[test]
    fn a_headless_pictures_own_close_goes_through() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path()).with_screenshot(Some(dir.path().join("home.png")));
        step(&mut l, &ctx, vec![]);
        let out = close_request(&mut l, &ctx);
        assert!(!cancels(&out) && l.prompt.is_none(), "the picture's close asked to quit");
    }

    // ---------------------------------------------------------------- the recheck's final pass

    /// START asks over the saved plan `plan` (valid), its squad's file gone
    fn start_asking(dir: &Path, ctx: &egui::Context) -> (Launcher, PathBuf) {
        use super::super::focus::Action;
        let mut l = home_launcher(dir);
        let plan = dir.join("chosen.pln");
        std::fs::write(&plan, PLAN_M).unwrap();
        l.recent = vec![Recent { mission: "M".into(), kind: "assault".into(), plan: Some(plan.clone()), squad_plan: Some(dir.join("gone.pln")), ..Default::default() }];
        step(&mut l, ctx, vec![]);
        step_with(&mut l, ctx, vec![], vec![Action::Start]);
        step(&mut l, ctx, vec![]);
        assert!(matches!(l.prompt, Some(Ask::StartFallback(_))));
        (l, plan)
    }

    #[test]
    fn starts_yes_checks_the_offered_plan_again_and_asks_again_when_it_changed() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // Gone while the question was up
        let (mut l, plan) = start_asking(dir.path(), &ctx);
        std::fs::remove_file(&plan).unwrap();
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.specs.is_empty(), "yes started a plan that went");
        assert!(matches!(&l.prompt, Some(Ask::StartFallback(w)) if w.contains("changed")), "not asked again: {:?}", l.prompt);
        // Replaced while the question was up
        let (mut l, plan) = start_asking(dir.path(), &ctx);
        std::fs::write(&plan, PLAN_M.replace("MoveTo 1 2 3 0", "MoveTo 4 5 6 0")).unwrap();
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert!(l.specs.is_empty(), "yes started a plan other than the one offered");
        assert!(matches!(&l.prompt, Some(Ask::StartFallback(w)) if w.contains("changed")), "{:?}", l.prompt);
        // A folder where the squad's file was is no squad
        let mut l = home_launcher(dir.path());
        std::fs::create_dir_all(dir.path().join("a folder.pln")).unwrap();
        let r = Recent { mission: "M".into(), squad_plan: Some(dir.path().join("a folder.pln")), ..Default::default() };
        assert!(l.recent_spec(&r).1.is_some(), "a folder passed as the squad's file");
        l.recent.clear();
    }

    #[test]
    fn the_dirty_close_says_it_quits_and_a_confirm_in_its_frame_does_not_answer() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        l.strings.insert("PMBW_CANCEL_PROMPT".into(), "Cancel the mission?".into());
        let text = l.ask_text(&Ask::CancelAndQuit);
        assert!(text != "Cancel the mission?" && text.to_lowercase().contains("quit"), "{text}");
        // The close and an A in one frame: asked, not answered
        step(&mut l, &ctx, vec![]);
        let mut input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() });
        let out = ctx.run_ui(input, |ui| l.frame(ui, Some(vec![Action::Confirm])));
        let cmds = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.commands.clone()).unwrap_or_default();
        assert!(!closes(&cmds) && l.prompt == Some(Ask::Quit), "the A in the close's frame answered: {:?}", l.prompt);
    }

    #[test]
    fn the_close_button_asks_while_a_launch_is_starting() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = home_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        let (_tx, rx) = mpsc::channel();
        l.running = Some(rx);
        assert!(cancels(&close_request(&mut l, &ctx)), "the window closed while the launch was starting");
        assert_eq!(l.prompt, Some(Ask::Quit));
    }

    /// Every text the window draws at 1280x800, a frame or three in
    fn texts_of(l: &mut Launcher) -> Vec<String> {
        home_texts(l, [1280.0, 800.0], 1.0).into_iter().map(|(t, _)| t).collect()
    }

    #[test]
    fn options_hides_the_recent_list_and_the_training_sets() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        l.recent = vec![Recent { mission: "M".into(), difficulty: Difficulty::Medium, ..Default::default() }];
        let recent = format!("Mission \u{b7} {}", l.difficulty_name(Difficulty::Medium));
        // The sidebar's recent list (MISSION has its own, under Find; CAMPAIGN has no sidebar): the training list's
        l.mode = Mode::Training;
        assert!(texts_of(&mut l).contains(&recent), "the recent list is not on the sidebar");
        l.open_options(flow::FIRST_GROUP);
        assert!(!texts_of(&mut l).contains(&recent), "OPTIONS shows the recent list");
        let mut l = launcher(dir.path());
        l.catalog.training = vec![("Basics".into(), vec![MissionRef { id: "T1".into(), title: "Course".into(), mode: Mode::Training, picture: None, viewer: None }])];
        l.textures.insert("rr:t1".to_string(), None);
        l.go_to("T1");
        l.open_options(flow::FIRST_GROUP);
        assert!(!texts_of(&mut l).iter().any(|t| t == "Basics"), "OPTIONS shows the training sets");
    }

    #[test]
    fn a_confirmed_type_switch_clears_trainings_restore_point() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = ops_launcher(dir.path());
        recon(&mut l);
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        l.before_training = Some((Mode::Assault, 0, Some("M".into())));
        l.mode = Mode::Training;
        l.open_options(flow::FIRST_GROUP);
        step(&mut l, &ctx, vec![]);
        l.choose_type(Mode::Recon);
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.mode, Mode::Recon);
        assert_eq!(l.before_training, None, "the confirmed type would be put back by CUSTOM MISSION");
    }

    #[test]
    fn homes_long_entry_labels_fit_their_rows() {
        let dir = tempfile::tempdir().unwrap();
        for ppp in [1.0, 2.0] {
            let mut l = home_launcher(dir.path());
            l.strings.insert("MMW_REPLAYS".into(), "REPLAYS OF EVERY GAME EVER RECORDED ON THIS MACHINE".into());
            l.strings.insert("MMW_CUSTOM_MISSION".into(), "A CUSTOM MISSION WITH A VERY LONG TRANSLATED NAME INDEED".into());
            let texts = home_texts(&mut l, [1024.0, 768.0], ppp);
            let win = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0)).expand(0.5);
            assert!(texts.iter().any(|(t, _)| t == "COMING"), "{texts:?}");
            for (t, r) in &texts {
                assert!(win.contains_rect(*r), "at {ppp}: {t:?} {r:?} leaves the window");
            }
            for (i, (a, ra)) in texts.iter().enumerate() {
                for (b, rb) in texts.iter().skip(i + 1) {
                    assert!(!ra.shrink(0.5).intersects(rb.shrink(0.5)), "at {ppp}: {a:?} over {b:?}");
                }
            }
        }
    }

    #[test]
    fn options_from_the_later_list_shows_back_not_the_lists_keys() {
        let dir = tempfile::tempdir().unwrap();
        later_tree(dir.path());
        let mut l = Launcher::new_in(dir.path().join("no-such-rr"), None, dir.path(), Some(dir.path().join("scratch")));
        l.open_options(flow::FIRST_GROUP);
        let texts = texts_of(&mut l);
        assert!(texts.iter().any(|t| t == "Back") && !texts.iter().any(|t| t == "Play" || t == "Quit"), "{texts:?}");
    }

    #[test]
    fn hosts_start_goes_only_for_the_pick_shown_when_the_frame_began() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // The stick moves the pick and Start comes in the same poll
        let mut l = mp_launcher(dir.path());
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Scroll(1.0), Action::Start]);
        assert!(l.specs.is_empty(), "Start hosted a level the stick picked in its own frame");
    }

    #[test]
    fn a_start_in_the_frame_the_join_tab_is_clicked_starts_neither() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = mp_launcher(dir.path());
        l.mp.as_mut().unwrap().address = "server:4000".into();
        step(&mut l, &ctx, vec![]);
        let join = l.mp.as_ref().unwrap().tab_rects[1].center();
        step(&mut l, &ctx, vec![egui::Event::PointerMoved(join)]);
        step(&mut l, &ctx, vec![button(join, egui::PointerButton::Primary, true)]);
        step_with(&mut l, &ctx, vec![button(join, egui::PointerButton::Primary, false)], vec![Action::Start]);
        assert!(l.specs.is_empty(), "the Start of HOST joined: {:?}", l.specs.last());
    }

    // ---------------------------------------------------------------- the MISSION page

    /// The two missions' launcher with a man on the roster
    fn with_man(dir: &Path) -> Launcher {
        let mut l = two_missions(dir);
        // A roster the player built (not a picked plan's, which a pick of another level takes off)
        let og = l.gear();
        og.plan.members = vec![man("Chavez", 0, 0)];
        og.revision += 1;
        l
    }

    #[test]
    fn the_pad_picks_and_plays_a_level_on_mission() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert!(l.custom_page(), "a custom type is drawn on the MISSION page");
        assert_eq!(l.mpage.zone, mission_page::Zone::Levels, "the focus starts on the levels");
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        assert_eq!(l.picked.as_deref(), Some("N"), "the d-pad moves the pick");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        let next = Page::Briefing;
        assert_eq!(l.screen, Screen::Flow(next), "A is NEXT");
        l.go(Screen::Flow(Page::Mission));
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert!(tried(&l) || l.queued_play.is_some(), "Start plays the pick");
        assert_eq!(l.queued_play.as_ref().map_or(l.picked.clone().unwrap(), |q| q.mission.clone()), "N");
    }

    /// A key pressed and let go on the page, a frame each
    fn tap(l: &mut Launcher, ctx: &egui::Context, k: egui::Key) {
        step(l, ctx, vec![press(k, false)]);
        step(l, ctx, vec![release(k)]);
    }

    #[test]
    fn f11_opens_ratings_only_after_a_first_mask_key() {
        use super::super::focus::Action;
        use egui::Key::*;
        let dir = tempfile::tempdir().unwrap();
        let mut l = with_man(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        l.origin = Origin::Campaign;
        tap(&mut l, &ctx, F11);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "no mask key yet");
        tap(&mut l, &ctx, F2);
        tap(&mut l, &ctx, F11);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "a second mask key does not open it");
        tap(&mut l, &ctx, F3);
        tap(&mut l, &ctx, F11);
        assert_eq!(l.screen, Screen::Ratings, "F11 after a first mask key");
        step(&mut l, &ctx, vec![]);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "B is EXIT, back to MISSION");
        assert_eq!(l.origin, Origin::Campaign, "the flow keeps where it was entered from");
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1, "and its squad");
        tap(&mut l, &ctx, F9);
        tap(&mut l, &ctx, F11);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "F9 cleared the first mask");
    }

    #[test]
    fn f12_unlocks_the_list_only_after_a_second_mask_key() {
        use egui::Key::*;
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        l.options.unlock_all_levels = false;
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert!(l.level_locked("M") && l.level_locked("N"));
        tap(&mut l, &ctx, F12);
        tap(&mut l, &ctx, F1);
        tap(&mut l, &ctx, F12);
        assert!(l.level_locked("M"), "no second mask key yet");
        tap(&mut l, &ctx, F8);
        tap(&mut l, &ctx, F12);
        assert!(!l.level_locked("M") && !l.level_locked("N"), "every level of the list opened");
        assert_eq!(l.mission_note(), None, "the pick can be played");
        assert!(!l.options.unlock_all_levels, "not the OPTIONS setting");
        // The page shown again reads the locks again
        l.go(Screen::Home);
        l.go(Screen::Flow(Page::Mission));
        step(&mut l, &ctx, vec![]);
        assert!(l.level_locked("M") && l.level_locked("N"), "shown again: locked as before");
        tap(&mut l, &ctx, F10);
        tap(&mut l, &ctx, F12);
        assert!(l.level_locked("M"), "F10 cleared the second mask");
    }

    #[test]
    fn clear_asks_then_deletes_the_file() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        let save = dir.path().join("save-ratings");
        std::fs::create_dir_all(&save).unwrap();
        l.save_dirs = vec![save.clone()];
        let first = save.join("M_asl.rat");
        std::fs::write(&first, "0;1;2;3;4;5;6;7;8\n").unwrap();
        std::fs::write(save.join("other.rat"), "").unwrap();
        let ctx = egui::Context::default();
        l.go(Screen::Ratings);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.ratings.files.as_ref().map(Vec::len), Some(2), "both files listed");
        assert_eq!(l.ratings.pick, 0, "the first row picked");
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        assert_eq!(l.prompt, Some(Ask::ClearRatings(first.clone())), "CLEAR asks first");
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.prompt, None);
        assert!(first.exists(), "NO keeps the file");
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        step(&mut l, &ctx, vec![]);
        assert!(!first.exists(), "YES deletes it");
        assert_eq!(l.ratings.files.as_ref().map(|f| f.iter().map(|f| f.path.clone()).collect::<Vec<_>>()), Some(vec![save.join("other.rat")]), "the list read again");
        assert_eq!(l.screen, Screen::Ratings);
    }

    #[test]
    fn a_locked_level_disables_next_and_play_and_keeps_the_squad() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = with_man(dir.path());
        l.options.unlock_all_levels = false;
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert!(l.level_locked("M"), "a level with no campaign save is locked");
        assert_eq!(l.mission_note().as_deref(), Some(mission_page::LOCKED_NOTE), "the note says why and how to open it");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "NEXT does nothing");
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        step(&mut l, &ctx, vec![press(egui::Key::F, false)]);
        assert!(!tried(&l) && l.queued_play.is_none(), "PLAY does nothing");
        assert_eq!(l.opsgear.as_ref().unwrap().members(), 1, "the bar keeps its squad");
        // The note stands in place of NEXT: the action row keeps only OPTIONS, the way to Unlock every level
        for k in [egui::Key::ArrowRight, egui::Key::ArrowDown, egui::Key::ArrowRight] {
            step(&mut l, &ctx, vec![press(k, false)]);
            step(&mut l, &ctx, vec![release(k)]);
        }
        assert_eq!(l.mpage.zone, mission_page::Zone::Buttons);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
        assert!(matches!(l.screen, Screen::Options(_)), "A in the action row is OPTIONS, its one item: {:?}", l.screen);
        l.go_back();
        step(&mut l, &ctx, vec![]);
        l.options.unlock_all_levels = true;
        assert!(!l.level_locked("M"), "Unlock every level opens it");
        assert_eq!(l.mission_note(), None);
    }

    /// A launcher on the terrorist hunt T, the game's most terrorists 30
    pub(super) fn hunt_launcher(dir: &Path) -> Launcher {
        let mut l = launcher(dir);
        l.catalog.custom = vec![(Mode::TerroristHunt, vec![MissionRef { id: "T_THT".into(), title: "Hunt".into(), mode: Mode::TerroristHunt, picture: None, viewer: None }])];
        l.textures.insert("rr:t_tht".to_string(), None);
        l.mode = Mode::TerroristHunt;
        l.picked = Some("T_THT".to_string());
        l.terror_global = 30;
        assert!(l.mode.takes_terrorists(&l.exe));
        l
    }

    #[test]
    fn a_launcher_just_opened_starts_with_the_newest_recent_count() {
        let opened = |counts: &[Option<u32>]| {
            let dir = tempfile::tempdir().unwrap();
            let list: Vec<Recent> = counts.iter().enumerate().map(|(k, n)| Recent { mission: format!("M{k}"), terrorists: *n, ..Recent::default() }).collect();
            std::fs::create_dir_all(dir.path().join("scratch")).unwrap();
            recent::save(&dir.path().join("scratch/recent.txt"), &list).unwrap();
            let l = hunt_launcher(dir.path());
            (l.terrorists, l.spec("T_THT").terrorists)
        };
        let start = crate::shell::TERRORISTS.2;
        assert_eq!(opened(&[Some(25), Some(9)]), (25, Some(25)), "the newest entry's count");
        assert_eq!(opened(&[None, Some(27)]), (27, Some(27)), "the newest has none: the newest that has one");
        assert_eq!(opened(&[]).0, start);
        assert_eq!(opened(&[None]).0, start);
        assert_eq!(opened(&[Some(50)]).1, Some(30), "held to the level's cap");
    }

    // As the custom mission screen's stepper: MORE HUNT TERRORISTS takes every level to 120, a level's own count too
    #[test]
    fn with_more_hunt_terrorists_on_the_stepper_goes_to_120() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("scratch")).unwrap();
        std::fs::write(dir.path().join("scratch/rr.cfg"), "hunt_uncapped 1\n").unwrap();
        let mut l = hunt_launcher(dir.path());
        l.caps.terrorists = vec![("T_THT.THT".to_string(), 12)];
        assert_eq!(l.terror_cap("T_THT"), 120);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        l.mpage.zone = mission_page::Zone::Terrorists;
        step(&mut l, &ctx, vec![egui::Event::Text("120".to_string())]);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Up)]);
        assert_eq!((l.terrorists, l.spec("T_THT").terrorists), (120, Some(120)), "the hunt is asked for with as many");
        // Turned off while rr ran: the level's count again once rr has ended
        std::fs::write(dir.path().join("scratch/rr.cfg"), "hunt_uncapped 0\n").unwrap();
        let (tx, rx) = mpsc::channel();
        l.running = Some(rx);
        tx.send(Launch::Ended(Outcome::Finished { code: 0 })).unwrap();
        step(&mut l, &ctx, vec![]);
        assert_eq!((l.terror_cap("T_THT"), l.spec("T_THT").terrorists), (12, Some(12)));
    }

    #[test]
    fn typed_terrorists_are_clamped_on_leaving_the_field() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let mut l = hunt_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        l.mpage.zone = mission_page::Zone::Terrorists;
        step(&mut l, &ctx, vec![egui::Event::Text("99".to_string())]);
        assert_eq!(l.mpage.typed.as_deref(), Some("99"), "digits type into the field");
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Up)]);
        assert_eq!(l.terrorists, 30, "99 is the cap once the field is left");
        assert_eq!(l.mpage.typed, None);
        l.mpage.zone = mission_page::Zone::Terrorists;
        step(&mut l, &ctx, vec![egui::Event::Text("5".to_string())]);
        step(&mut l, &ctx, vec![press(egui::Key::Backspace, false)]);
        assert_eq!(l.mpage.typed.as_deref(), Some(""));
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        assert_eq!(l.terrorists, 30, "nothing typed keeps the count, on Enter");
        assert_eq!(l.mpage.typed, None);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "that Enter was the field's, not NEXT");
        // The d-pad steps by one
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Left)]);
        assert_eq!(l.terrorists, 29);
        assert_eq!(l.spec("T_THT").terrorists, Some(29));
    }

    #[test]
    fn g_and_pad_back_run_auto_on_all_three_tabs() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        l.gear().ops = (0..10).map(|k| crate::shell::roster_page::Operative { name: format!("M{k}, X"), actor: format!("M{k}.act"), specialty: "ASSAULT".to_string(), ..Default::default() }).collect();
        for page in [Page::Mission, Page::Operators, Page::Gear] {
            l.screen = Screen::Flow(page);
            l.gear().plan.members.clear();
            step(&mut l, &ctx, vec![]);
            step(&mut l, &ctx, vec![press(egui::Key::G, false)]);
            step(&mut l, &ctx, vec![release(egui::Key::G)]);
            assert!(l.gear().members() > 0 && l.gear().auto_pending(), "{page:?}: G proposes");
            step_with(&mut l, &ctx, vec![], vec![Action::Back]);
            assert_eq!(l.gear().members(), 0, "{page:?}: B undoes");
            assert_eq!(l.screen, Screen::Flow(page), "{page:?}: and does not leave the page");
            step_with(&mut l, &ctx, vec![], vec![Action::Auto]);
            assert!(l.gear().members() > 0 && l.gear().auto_pending(), "{page:?}: the pad's View proposes");
            step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
            assert!(!l.gear().auto_pending() && l.gear().members() > 0, "{page:?}: A keeps");
            assert_eq!(l.screen, Screen::Flow(page), "{page:?}: A kept it and stayed");
        }
    }

    #[test]
    fn the_lists_open_in_the_order_last_picked_and_with_the_option_off_in_the_games() {
        use super::super::{gear_model::GearSort, roster_model::OpsSort};
        use mission_page::Sort;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let orders = |l: &mut Launcher| (l.gear().sort, l.gear().gsort, l.gear().uni_sort, l.mpage.sort);
        let first = (OpsSort::Order, GearSort::ListOrder, GearSort::ListOrder, Sort::Game);
        let mut l = launcher(dir.path());
        assert_eq!(orders(&mut l), first);
        l.gear().set_ops_sort(OpsSort::Rating);
        (l.gear().gsort, l.gear().uni_sort) = (GearSort::Rate, GearSort::Name);
        l.mpage.sort = Sort::Medal;
        step(&mut l, &ctx, vec![]);
        let picked = (OpsSort::Rating, GearSort::Rate, GearSort::Name, Sort::Medal);
        // The launcher closed and opened again
        let mut l = launcher(dir.path());
        assert_eq!(orders(&mut l), picked);
        // A campaign's own set of men and kits opens in them too
        let dp = l.dp.clone();
        l.campaign_gear(dp);
        assert_eq!(orders(&mut l), picked);
        // Switched off, the next start has the game's orders
        l.options.keep_sort = false;
        l.save_options();
        let mut l = launcher(dir.path());
        assert_eq!(orders(&mut l), first);
    }

    #[test]
    fn auto_squad_on_a_new_pick_runs_auto_kept_when_the_bar_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        let ctx = egui::Context::default();
        l.options.auto_squad_on_pick = true;
        l.gear().ops = (0..10).map(|k| crate::shell::roster_page::Operative { name: format!("M{k}, X"), actor: format!("M{k}.act"), specialty: "ASSAULT".to_string(), ..Default::default() }).collect();
        l.screen = Screen::Flow(Page::Mission);
        l.picked = None;
        step(&mut l, &ctx, vec![]);
        l.picked = Some("M".to_string());
        step(&mut l, &ctx, vec![]);
        assert!(l.gear().members() > 0, "the pick ran AUTO");
        assert!(!l.gear().auto_pending(), "kept, no preview");
        // Off, a pick leaves the bar as it is
        let mut l = launcher(dir.path());
        l.options.auto_squad_on_pick = false;
        l.gear().ops = (0..10).map(|k| crate::shell::roster_page::Operative { name: format!("M{k}, X"), actor: format!("M{k}.act"), specialty: "ASSAULT".to_string(), ..Default::default() }).collect();
        l.screen = Screen::Flow(Page::Mission);
        l.picked = None;
        step(&mut l, &ctx, vec![]);
        l.picked = Some("M".to_string());
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.gear().members(), 0);
    }

    #[test]
    fn men_per_team_drops_below_the_largest_team_and_names_who_leaves() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = hunt_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        l.set_men(6);
        l.gear().ops = (0..10).map(|k| crate::shell::roster_page::Operative { name: format!("M{k}, X"), actor: format!("M{k}.act"), specialty: "ASSAULT".to_string(), ..Default::default() }).collect();
        for k in 0..6 {
            let m = crate::plan::Member { name: format!("M{k}, X"), actor: format!("M{k}.act"), team: 1, slot: k, ..Default::default() };
            l.gear().plan.members.push(m);
        }
        l.set_men(5);
        assert_eq!((l.men, l.gear().team_size, l.gear().members()), (5, 5, 5), "the sixth man leaves");
        assert!(l.last.as_deref().is_some_and(|n| n.contains("M5")), "and is named: {:?}", l.last);
        l.set_men(4);
        assert_eq!((l.men, l.gear().members()), (4, 4));
        let left: Vec<String> = l.gear().plan.members.iter().map(|m| m.name.clone()).collect();
        assert_eq!(left, ["M0, X", "M1, X", "M2, X", "M3, X"], "the first four stay, in their order");
        l.last = None;
        l.set_men(5);
        assert_eq!((l.men, l.gear().members(), l.last.as_deref()), (5, 4, None), "up again nobody leaves, and nothing is said");
    }

    #[test]
    fn men_per_team_steps_4_to_6_by_pad_keys_and_mouse() {
        use super::super::focus::{Action, Dir};
        use mission_page::Zone;
        let dir = tempfile::tempdir().unwrap();
        let mut l = hunt_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.gear().team_size, 4, "the game's four");
        // The pad: down from the terrorists onto the row, right a step
        l.mpage.zone = Zone::Terrorists;
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        assert_eq!(l.mpage.zone, Zone::Men);
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Right)]);
        assert_eq!(l.gear().team_size, 5);
        // The keys: the right arrow, and no further than six
        for _ in 0..2 {
            step(&mut l, &ctx, vec![press(egui::Key::ArrowRight, false)]);
            step(&mut l, &ctx, vec![release(egui::Key::ArrowRight)]);
        }
        assert_eq!(l.gear().team_size, 6);
        assert_eq!(l.gear().roster_total(), 24);
        // The mouse: - and +
        let men = super::super::mission_layout::layout([1280.0, 800.0], 6, 1, 0.0, true).men;
        let centre = |r: super::super::ops_layout::R| egui::pos2(r.x + r.w / 2.0, r.y + r.h / 2.0);
        click_at_pos(&mut l, &ctx, centre(men.minus));
        assert_eq!(l.gear().team_size, 5, "- by the mouse");
        click_at_pos(&mut l, &ctx, centre(men.plus));
        assert_eq!(l.gear().team_size, 6, "+ by the mouse");
        // X the game's four; Y is the plan list's and leaves the size alone
        l.mpage.zone = Zone::Men;
        step_with(&mut l, &ctx, vec![], vec![Action::Y]);
        assert_eq!(l.gear().team_size, 6);
        step_with(&mut l, &ctx, vec![], vec![Action::X]);
        assert_eq!(l.gear().team_size, 4);
        step_with(&mut l, &ctx, vec![], vec![Action::Y]);
        assert_eq!(l.gear().team_size, 4, "Y is not the most");
        l.set_men(6);
        // Saved for the game, which reads it at its start
        assert_eq!(crate::config::saved_value(&l.config, "team_size").as_deref(), Some("6"));
        // A launcher made again starts at the saved size
        let mut again = launcher(dir.path());
        assert_eq!(again.gear().team_size, 6);
    }

    /// The terrorists' field's centre on the tests' window
    fn field_centre() -> egui::Pos2 {
        let f = super::super::mission_layout::layout([1280.0, 800.0], 6, 1, 0.0, true).terrorists.unwrap().field;
        egui::pos2(f.x + f.w / 2.0, f.y + f.h / 2.0)
    }

    fn click_at_pos(l: &mut Launcher, ctx: &egui::Context, at: egui::Pos2) {
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(at)], vec![click(true)], vec![click(false)]] {
            step(l, ctx, events);
        }
    }

    #[test]
    fn y_on_the_terrorists_row_leaves_the_count_alone() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = hunt_launcher(dir.path());
        l.terrorists = 12;
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        l.mpage.zone = mission_page::Zone::Terrorists;
        step_with(&mut l, &ctx, vec![], vec![Action::Y]);
        assert_eq!(l.terrorists, 12, "Y is the plan list's");
    }

    #[test]
    fn a_stray_click_in_the_terrorists_field_or_an_esc_keeps_the_count() {
        use super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let mut l = hunt_launcher(dir.path());
        l.terrorists = 12;
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        click_at_pos(&mut l, &ctx, field_centre());
        assert_eq!(l.mpage.typed.as_deref(), Some(""), "the click put the caret in the field");
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Up)]);
        assert_eq!(l.terrorists, 12, "leaving with nothing typed keeps the count");
        assert_eq!(l.mpage.typed, None);
        // Digits then Esc: the old count stays
        l.mpage.zone = mission_page::Zone::Terrorists;
        step(&mut l, &ctx, vec![egui::Event::Text("5".to_string())]);
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert_eq!(l.terrorists, 12, "Esc keeps the old count");
        assert_eq!(l.mpage.typed, None);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "that Esc was the field's");
    }

    #[test]
    fn the_headers_play_takes_the_typed_terrorists_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = hunt_launcher(dir.path());
        l.terrorists = 12;
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        l.mpage.zone = mission_page::Zone::Terrorists;
        step(&mut l, &ctx, vec![egui::Event::Text("7".to_string())]);
        assert_eq!(l.mpage.typed.as_deref(), Some("7"));
        let p = super::super::ops_layout::shared([1280.0, 800.0]).play;
        click_at_pos(&mut l, &ctx, egui::pos2(p.x + p.w / 2.0, p.y + p.h / 2.0));
        assert_eq!(l.terrorists, 7, "the typed count was taken before the start");
        let asked = l.queued_play.as_ref().map(|q| q.spec.terrorists).or_else(|| l.specs.last().map(|s| s.terrorists));
        assert_eq!(asked, Some(Some(7)), "PLAY started with the typed count");
    }

    #[test]
    fn a_typed_count_is_taken_however_the_page_is_left_with_the_mouse() {
        // Typed, then a tab of the header or NEXT clicked, then PLAY on the page it opens: the start has the typed count
        let l0 = super::super::ops_layout::shared([1280.0, 800.0]);
        let m = super::super::mission_layout::layout([1280.0, 800.0], 6, 1, 0.0, true);
        let mut at: Vec<egui::Pos2> = (0..64).map(|k| egui::pos2(k as f32 * 20.0 + 10.0, l0.header.y + l0.header.h / 2.0)).collect();
        // The action row, to its right end
        at.extend((0..40).map(|k| egui::pos2(m.plan_row.x + k as f32 * 15.0, (m.plan_row.bottom() + l0.strip.y) / 2.0)));
        let mut left = Vec::new();
        for at in at {
            let dir = tempfile::tempdir().unwrap();
            let mut l = hunt_launcher(dir.path());
            l.terrorists = 12;
            let ctx = egui::Context::default();
            step(&mut l, &ctx, vec![]);
            l.mpage.zone = mission_page::Zone::Terrorists;
            step(&mut l, &ctx, vec![egui::Event::Text("7".to_string())]);
            click_at_pos(&mut l, &ctx, at);
            if l.screen != Screen::Flow(Page::Mission) {
                assert_eq!((l.terrorists, l.spec("T_THT").terrorists), (7, Some(7)), "left for {:?} from {at:?}", l.screen);
                left.push(at.y as i32);
            }
        }
        left.dedup();
        assert_eq!(left.len(), 2, "the page was left from the header and from the action row: {left:?}");
    }

    #[test]
    fn the_count_set_is_there_when_the_launcher_opens_again_without_a_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = hunt_launcher(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert!(!dir.path().join("scratch/counts.txt").exists(), "nothing set, nothing written");
        l.mpage.zone = mission_page::Zone::Terrorists;
        step(&mut l, &ctx, vec![egui::Event::Text("27".to_string())]);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
        assert_eq!(l.terrorists, 27);
        // A game played with another number before it does not take it back
        recent::save(&dir.path().join("scratch/recent.txt"), &[Recent { mission: "M".into(), terrorists: Some(20), ..Recent::default() }]).unwrap();
        let mut again = hunt_launcher(dir.path());
        assert_eq!(again.terrorists, 27);
        // A level that takes fewer lowers it on the page, and what was set stays kept
        again.terror_global = 9;
        step(&mut again, &ctx, vec![]);
        assert_eq!(again.terrorists, 9);
        assert_eq!(hunt_launcher(dir.path()).terrorists, 27);
    }

    #[test]
    fn lt_rt_change_type_from_any_zone_and_keep_the_bar() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = with_man(dir.path());
        three_types(&mut l);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        for (zone, act, mode, first) in [(mission_page::Zone::Plan, Action::RT, Mode::LoneWolf, "W1"), (mission_page::Zone::Difficulty, Action::RT, Mode::TerroristHunt, "T1"), (mission_page::Zone::Bar, Action::LT, Mode::LoneWolf, "W1")] {
            l.mpage.zone = zone;
            step_with(&mut l, &ctx, vec![], vec![act]);
            assert_eq!(l.mode, mode, "{act:?} from {zone:?}");
            assert_eq!(l.picked.as_deref(), Some(first), "the new type's first level is picked");
            assert_eq!(l.screen, Screen::Flow(Page::Mission));
            assert_eq!(l.opsgear.as_ref().unwrap().members(), 1, "the bar keeps its squad");
        }
        step(&mut l, &ctx, vec![press(egui::Key::Z, false)]);
        assert_eq!(l.mode, Mode::Assault, "Z is LT on the keyboard");
        assert_eq!(l.picked.as_deref(), Some("M"));
    }

    /// Levels in three types: Assault M and N, Lone Wolf W1 and W2, Terrorist Hunt T1
    fn three_types(l: &mut Launcher) {
        let m = |id: &str, mode| MissionRef { id: id.into(), title: id.into(), mode, picture: None, viewer: None };
        l.catalog.custom = vec![
            (Mode::Assault, vec![m("M", Mode::Assault), m("N", Mode::Assault)]),
            (Mode::LoneWolf, vec![m("W1", Mode::LoneWolf), m("W2", Mode::LoneWolf)]),
            (Mode::TerroristHunt, vec![m("T1", Mode::TerroristHunt)]),
        ];
        for k in ["m", "n", "w1", "w2", "t1"] {
            l.textures.insert(format!("rr:{k}"), None);
        }
    }

    #[test]
    fn a_type_chosen_by_a_click_or_by_a_picks_its_first_level() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        three_types(&mut l);
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        let r = super::super::mission_layout::layout([1280.0, 800.0], 6, 2, 0.0, false).types[1];
        click_at_pos(&mut l, &ctx, egui::pos2(r.x + r.w / 2.0, r.y + r.h / 2.0));
        assert_eq!(l.mode, Mode::LoneWolf, "the click chose the type");
        assert_eq!(l.picked.as_deref(), Some("W1"), "and its first level");
        // A on the third type's row
        step(&mut l, &ctx, vec![press(egui::Key::ArrowDown, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::ArrowDown)]);
        step(&mut l, &ctx, vec![press(egui::Key::Enter, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Enter)]);
        assert_eq!(l.mode, Mode::TerroristHunt);
        assert_eq!(l.picked.as_deref(), Some("T1"));
        assert_eq!(l.mpage.zone, mission_page::Zone::Levels);
    }

    #[test]
    fn coming_back_to_mission_puts_the_ring_on_the_levels() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        l.mpage.zone = mission_page::Zone::Bar;
        l.go(Screen::Flow(Page::Operators));
        step(&mut l, &ctx, vec![]);
        l.go(Screen::Flow(Page::Mission));
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.mpage.zone, mission_page::Zone::Levels, "back from OPERATORS");
        l.mpage.zone = mission_page::Zone::Difficulty;
        l.open_options(flow::FIRST_GROUP);
        step(&mut l, &ctx, vec![]);
        l.go_back();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission));
        assert_eq!(l.mpage.zone, mission_page::Zone::Levels, "back from OPTIONS");
    }

    #[test]
    fn a_level_asked_for_in_another_case_is_picked() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        l.catalog.custom = vec![(Mode::TerroristHunt, vec![MissionRef { id: "cl02_tht".into(), title: "Mansion".into(), mode: Mode::TerroristHunt, picture: None, viewer: None }])];
        l.mode = Mode::Assault;
        l.go_to("CL02_THT");
        assert_eq!(l.picked.as_deref(), Some("cl02_tht"));
        assert_eq!(l.mode, Mode::TerroristHunt);
    }

    #[test]
    fn find_slash_focuses_the_box_and_no_match_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::Slash, false), egui::Event::Text("/".to_string())]);
        step(&mut l, &ctx, vec![]);
        assert!(ops_gear::typing(&ctx), "/ puts the keys in the Find box");
        assert_eq!(l.filter, "", "the / is not typed into it");
        step(&mut l, &ctx, vec![egui::Event::Text("zzz".to_string())]);
        assert_eq!(l.filter, "zzz");
        assert_eq!(l.mission_list_note(), Some(mission_page::NO_MATCH));
        step(&mut l, &ctx, vec![]);
        assert!(l.mission_note().is_some() && !l.opsgear.as_ref().unwrap().can_play(), "NEXT and PLAY are off while Find hides the pick");
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert_eq!(l.filter, "zzz", "the first Esc was the box's");
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        assert_eq!(l.filter, "", "Esc out of the box, then Esc clears the search");
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.mission_list_note(), None);
        assert_eq!(l.picked.as_deref(), Some("M"), "clearing Find brings back the pick it hid");
    }

    #[test]
    fn a_type_with_no_levels_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        l.mode = Mode::Recon;
        l.picked = None;
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert!(l.custom_page());
        assert_eq!(l.mission_list_note(), Some(mission_page::NO_LEVELS));
        assert!(l.mission_note().is_some() && !l.opsgear.as_ref().unwrap().can_play(), "NEXT and PLAY are off");
    }

    #[test]
    fn nothing_picked_says_pick_a_level() {
        use super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        let mut l = with_man(dir.path());
        l.picked = None;
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.mission_note().as_deref(), Some(mission_page::PICK_A_LEVEL));
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        step_with(&mut l, &ctx, vec![], vec![Action::Start]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "NEXT has nothing to go on with");
        assert!(!tried(&l) && l.queued_play.is_none(), "PLAY has nothing to play");
    }

    #[test]
    fn the_sidebars_recent_list_never_runs_under_its_switches() {
        let dir = tempfile::tempdir().unwrap();
        for size in [[1920.0, 1080.0], [1280.0, 720.0]] {
            let mut l = launcher(dir.path());
            l.recent = (0..14).map(|k| Recent { mission: format!("M{k}"), difficulty: Difficulty::Easy, kind: "Assault".into(), plan: None, squad_plan: None, observe: false, terrorists: None }).collect();
            // The training list has the sidebar (CAMPAIGN has its own page)
            l.mode = Mode::Training;
            let ctx = egui::Context::default();
            for _ in 0..3 {
                let input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]))), ..Default::default() };
                ctx.run_ui(input, |ui| l.frame(ui, Some(Vec::new())));
            }
            let (recent, foot) = l.sidebar_rects;
            assert!(foot.is_positive(), "the switches are drawn at {size:?}");
            // At 1080 the list shows; at 720 it may be scrolled under the column's top, but never shows under the switches
            assert!(recent.is_positive() || size[1] < 1000.0, "the list shows at {size:?}");
            assert!(!recent.is_positive() || recent.bottom() <= foot.top() + 0.5, "at {size:?} the RECENT list {recent:?} runs under the switches {foot:?}");
        }
    }

    #[test]
    fn the_level_list_opens_on_the_level_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        l.catalog.custom = vec![(Mode::Assault, (0..30).map(|k| MissionRef { id: format!("L{k:02}"), title: format!("Level {k:02}"), mode: Mode::Assault, picture: None, viewer: None }).collect())];
        for k in 0..30 {
            l.textures.insert(format!("rr:l{k:02}"), None);
        }
        l.picked = Some("L25".to_string());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        let lay = super::super::mission_layout::layout([1280.0, 800.0], 6, 30, l.mpage.scroll, false);
        let row = lay.rows[25];
        assert!(row.y >= lay.list.y && row.bottom() <= lay.list.bottom() + 0.5, "the chosen level's row {row:?} is in the list's window {:?}", lay.list);
    }

    #[test]
    fn clearing_find_brings_back_the_pick_it_hid() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = two_missions(dir.path());
        let ctx = egui::Context::default();
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![press(egui::Key::Slash, false), egui::Event::Text("/".to_string())]);
        step(&mut l, &ctx, vec![release(egui::Key::Slash)]);
        step(&mut l, &ctx, vec![egui::Event::Text("next".to_string())]);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.mission_note().as_deref(), Some(mission_page::PICK_A_LEVEL), "the pick M is hidden");
        assert!(!l.opsgear.as_ref().unwrap().can_play(), "PLAY is off while the pick is hidden");
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        step(&mut l, &ctx, vec![press(egui::Key::Escape, false)]);
        step(&mut l, &ctx, vec![release(egui::Key::Escape)]);
        assert_eq!(l.filter, "");
        assert_eq!(l.picked.as_deref(), Some("M"), "the pick Find hid is back");
    }
}
