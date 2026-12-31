//! The launcher's MISSION page, the mission flow's MISSION tab for a custom mission: the mission types, the
//! difficulty, the number of terrorists and the operatives on the left; the levels of the type (with their locks and
//! medals, the Find box, the sort and the scroll bar) in the middle; the chosen level's pictures, facts, wins, PLAN row
//! and action row (NEXT: BRIEFING) on the right; the flow's header (PLAY) and the roster strip round it. The rectangles
//! are `mission_layout`'s, the level rules `custom_levels`'.
//!
//! The pure parts first (the focus and its moves, the terrorists' count, the picture cycle, the list's order and notes),
//! then the page on the launcher.

use super::super::focus::Dir;
use crate::shell::brief_pages::{FADE, TICK};

/// The fewest terrorists the stepper goes to
pub const LEAST: u32 = crate::shell::TERRORISTS.0;

/// The game's most terrorists when the install's settings do not say (`MaximumNumberOfTerrorists`)
pub const GLOBAL_TERRORISTS: u32 = 50;

/// The game's most terrorists for the install at `root`: its settings' `MaximumNumberOfTerrorists`, else
/// `GLOBAL_TERRORISTS`
pub fn global_terrorists(root: &std::path::Path) -> u32 {
    let Some(prefix) = crate::winreg::prefix_for(root) else { return GLOBAL_TERRORISTS };
    global_from(&crate::winreg::game_settings(root, &prefix))
}

/// The game's most terrorists in its settings `settings` (`GLOBAL_TERRORISTS` when they do not say)
pub fn global_from(settings: &std::collections::HashMap<String, crate::winreg::RegValue>) -> u32 {
    settings.get(MOST_TERRORISTS_KEY).and_then(crate::winreg::RegValue::as_f32).filter(|n| *n >= 0.0).map_or(GLOBAL_TERRORISTS, |n| n as u32)
}

/// The settings' name of the game's most terrorists
const MOST_TERRORISTS_KEY: &str = "MaximumNumberOfTerrorists";

/// What the page says when the type has no level, when Find hides every level, and in the right column when no
/// level is chosen
pub const NO_LEVELS: &str = "No levels of this type in your install.";
pub const NO_MATCH: &str = "No level matches.";
pub const PICK_A_LEVEL: &str = "Pick a level";
/// The locked level's note when the string table has no CMW_LOCKED_HELP
pub const LOCKED_NOTE: &str = "Locked. Reach this mission in a campaign to play it here, or turn on Unlock every level in Options.";

/// The page's zones, in their focus order
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    Type,
    Difficulty,
    Terrorists,
    /// MEN PER TEAM (the team_size setting)
    Men,
    #[default]
    Levels,
    Plan,
    Buttons,
    Bar,
}

/// The terrorists' four stepper buttons
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stepper {
    Begin,
    Back,
    Forward,
    End,
}

/// What a move of the pad or the arrows asks for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Stay,
    To(Zone),
    Type(i32),
    Difficulty(i32),
    Terrorists(i32),
    Men(i32),
    Level(i32),
    Button(i32),
    Cell(Dir),
}

/// Where things are when a move is asked: the types and the one chosen, the difficulty chosen, whether the type takes
/// terrorists, the levels shown and the one picked, whether the PLAN row shows, the action row's items and its ring
#[derive(Clone, Copy, Debug, Default)]
pub struct Shape {
    pub types: usize,
    pub type_at: usize,
    pub difficulty_at: usize,
    pub terrorists: bool,
    pub levels: usize,
    pub level_at: Option<usize>,
    pub plan: bool,
    pub buttons: usize,
    pub button_at: usize,
}

/// The move `d` asks for in `zone`: left and right go between the columns, up and down within one; the terrorists
/// take left and right as a step of one
pub fn moved(zone: Zone, d: Dir, s: &Shape) -> Move {
    let right_column = if s.plan { Zone::Plan } else { Zone::Buttons };
    match (zone, d) {
        (Zone::Type, Dir::Up) if s.type_at == 0 => Move::Stay,
        (Zone::Type, Dir::Up) => Move::Type(-1),
        (Zone::Type, Dir::Down) if s.type_at + 1 >= s.types => Move::To(Zone::Difficulty),
        (Zone::Type, Dir::Down) => Move::Type(1),
        (Zone::Difficulty, Dir::Up) if s.difficulty_at == 0 => Move::To(Zone::Type),
        (Zone::Difficulty, Dir::Up) => Move::Difficulty(-1),
        (Zone::Difficulty, Dir::Down) if s.difficulty_at >= 2 => Move::To(if s.terrorists { Zone::Terrorists } else { Zone::Men }),
        (Zone::Difficulty, Dir::Down) => Move::Difficulty(1),
        (Zone::Type | Zone::Difficulty, Dir::Right) => Move::To(Zone::Levels),
        (Zone::Type | Zone::Difficulty, Dir::Left) => Move::Stay,
        (Zone::Terrorists, Dir::Left) => Move::Terrorists(-1),
        (Zone::Terrorists, Dir::Right) => Move::Terrorists(1),
        (Zone::Terrorists, Dir::Up) => Move::To(Zone::Difficulty),
        (Zone::Terrorists, Dir::Down) => Move::To(Zone::Men),
        (Zone::Men, Dir::Left) => Move::Men(-1),
        (Zone::Men, Dir::Right) => Move::Men(1),
        (Zone::Men, Dir::Up) => Move::To(if s.terrorists { Zone::Terrorists } else { Zone::Difficulty }),
        (Zone::Men, Dir::Down) => Move::To(Zone::Bar),
        (Zone::Levels, Dir::Left) => Move::To(Zone::Type),
        (Zone::Levels, Dir::Right) => Move::To(right_column),
        (Zone::Levels, Dir::Up) => match s.level_at {
            Some(0) => Move::Stay,
            _ if s.levels == 0 => Move::Stay,
            _ => Move::Level(-1),
        },
        (Zone::Levels, Dir::Down) => match s.level_at {
            Some(at) if at + 1 >= s.levels => Move::To(Zone::Bar),
            _ if s.levels == 0 => Move::To(Zone::Bar),
            _ => Move::Level(1),
        },
        (Zone::Plan, Dir::Down) => Move::To(Zone::Buttons),
        (Zone::Plan, Dir::Left) => Move::To(Zone::Levels),
        (Zone::Plan, _) => Move::Stay,
        (Zone::Buttons, Dir::Left) if s.button_at == 0 => Move::To(Zone::Levels),
        (Zone::Buttons, Dir::Left) => Move::Button(-1),
        (Zone::Buttons, Dir::Right) if s.button_at + 1 >= s.buttons => Move::Stay,
        (Zone::Buttons, Dir::Right) => Move::Button(1),
        (Zone::Buttons, Dir::Up) => Move::To(if s.plan { Zone::Plan } else { Zone::Levels }),
        (Zone::Buttons, Dir::Down) => Move::To(Zone::Bar),
        (Zone::Bar, d) => Move::Cell(d),
    }
}

/// MEN PER TEAM's line beside the size (the team_size setting): its range, the game's own, and the men in all
pub fn men_note(total: usize) -> String {
    use crate::plan::{MOST_TEAM_SIZE, TEAM_SIZE};
    format!("{TEAM_SIZE} to {MOST_TEAM_SIZE} (Stock: {TEAM_SIZE}) / {total} men in all")
}

/// MEN PER TEAM after a step of `by`, held to the setting's range
pub fn men_stepped(size: usize, by: i32) -> usize {
    use crate::plan::{MOST_TEAM_SIZE, TEAM_SIZE};
    (size as i64 + i64::from(by)).clamp(TEAM_SIZE as i64, MOST_TEAM_SIZE as i64) as usize
}

/// The count a stepper button makes of `count`, the range `LEAST..=cap`
pub fn stepped(count: u32, button: Stepper, cap: u32) -> u32 {
    let cap = cap.max(LEAST);
    match button {
        Stepper::Begin => LEAST,
        Stepper::Back => count.saturating_sub(1).clamp(LEAST, cap),
        Stepper::Forward => count.saturating_add(1).clamp(LEAST, cap),
        Stepper::End => cap,
    }
}

/// The count a typed field holds once it is left: its number held to `LEAST..=cap` (nothing typed is the least)
pub fn typed_count(text: &str, cap: u32) -> u32 {
    let cap = cap.max(LEAST);
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return LEAST;
    }
    digits.parse::<u64>().map_or(cap, |n| n.clamp(LEAST as u64, cap as u64) as u32)
}

/// The count at `frac` (0 to 1) along the slider
pub fn slider_count(frac: f32, cap: u32) -> u32 {
    let cap = cap.max(LEAST);
    LEAST + (frac.clamp(0.0, 1.0) * (cap - LEAST) as f32).round() as u32
}

/// What the level list says in place of its rows: nothing when it shows some
pub fn list_note(of_type: usize, shown: usize) -> Option<&'static str> {
    match (of_type, shown) {
        (0, _) => Some(NO_LEVELS),
        (_, 0) => Some(NO_MATCH),
        _ => None,
    }
}

/// The list's order: the game's, by the map's name, or the levels with the most medals first
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Game,
    Name,
    Medal,
}

/// The scroll that shows row `at` whole in a window `window` high, rows `pitch` apart and `row_h` high, moving as
/// little as it can from `scroll`
pub fn follow(scroll: f32, at: usize, pitch: f32, row_h: f32, window: f32) -> f32 {
    let top = at as f32 * pitch;
    if top < scroll {
        top
    } else if top + row_h > scroll + window {
        top + row_h - window
    } else {
        scroll
    }
}

/// The chosen level's picture cycle: its mission's pictures in turn, a new one every `TICK` seconds, each fading in
/// over `FADE` from the one before
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    pub mission: String,
    pub index: usize,
    /// When the next picture comes
    pub next_at: f64,
    /// The picture fading out and when the fade began
    pub fading: Option<(String, f64)>,
    /// The picture shown
    pub shown: Option<String>,
}

impl Preview {
    /// The level `mission` with the pictures `pics` is chosen at `now`
    /// A pick reloads the level's pictures, sets the index to the first and steps it at once, so a level with two or
    /// more shows its second first; the timer runs on (a pick does not restart it), and the picture shown fades out
    pub fn pick(&mut self, mission: &str, pics: &[String], now: f64) {
        if self.mission == mission {
            return;
        }
        let shown = self.shown.take();
        self.mission = mission.to_string();
        self.index = 0;
        self.step(pics);
        self.fading = shown.map(|name| (name, now));
        if self.next_at <= 0.0 {
            self.next_at = now + TICK as f64;
        }
    }

    /// The time is `now`: the next picture when it is due
    pub fn tick(&mut self, pics: &[String], now: f64) {
        if now < self.next_at {
            return;
        }
        let shown = pics.get(self.index).cloned();
        self.step(pics);
        self.fading = shown.map(|name| (name, now));
        // The next one a tick on; a window that slept past it waits a whole tick from now
        let next = self.next_at + TICK as f64;
        self.next_at = if next > now { next } else { now + TICK as f64 };
    }

    /// The index one on, back to the first after the last (none with no pictures)
    fn step(&mut self, pics: &[String]) {
        self.index = if pics.is_empty() { 0 } else { (self.index + 1) % pics.len() };
        self.shown = pics.get(self.index).cloned();
    }

    /// How far the picture shown has faded in (1: whole)
    pub fn alpha(&self, now: f64) -> f32 {
        match &self.fading {
            Some((_, from)) => (((now - from) / FADE as f64) as f32).clamp(0.0, 1.0),
            None => 1.0,
        }
    }
}

/// The page's two key masks: F1, F3, F5 and F7 set bits of the first, F2, F4, F6 and F8 bits of the second; F9 clears
/// the first and F10 the second. F11 opens MISSION RATINGS once the first has a bit, F12 opens every level of the list
/// once the second has one
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cheats {
    pub first: u32,
    pub second: u32,
}

/// What a key of the masks asks of the page
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cheat {
    Nothing,
    Ratings,
    Unlock,
}

impl Cheats {
    /// The key `key` pressed on the page
    pub fn press(&mut self, key: egui::Key) -> Cheat {
        if let Some(k) = FIRST_KEYS.iter().position(|f| *f == key) {
            self.first |= FIRST_BITS[k];
        } else if let Some(k) = SECOND_KEYS.iter().position(|f| *f == key) {
            self.second |= SECOND_BITS[k];
        } else {
            match key {
                egui::Key::F9 => self.first = 0,
                // The original game set the second mask to F8's bit here, so F12 kept working: a bug, fixed
                egui::Key::F10 => self.second = 0,
                egui::Key::F11 if self.first != 0 => return Cheat::Ratings,
                egui::Key::F12 if self.second != 0 => return Cheat::Unlock,
                _ => {}
            }
        }
        Cheat::Nothing
    }
}

/// The keys that set the first mask's bits, and those bits
const FIRST_KEYS: [egui::Key; 4] = [egui::Key::F1, egui::Key::F3, egui::Key::F5, egui::Key::F7];
const FIRST_BITS: [u32; 4] = [0x1, 0x100, 0x10000, 0x1000000];
/// The keys that set the second mask's bits, and those bits
const SECOND_KEYS: [egui::Key; 4] = [egui::Key::F2, egui::Key::F4, egui::Key::F6, egui::Key::F8];
const SECOND_BITS: [u32; 4] = [0x10, 0x1000, 0x100000, 0x10000000];
/// Every key of the masks
const CHEAT_KEYS: [egui::Key; 12] = [
    egui::Key::F1,
    egui::Key::F2,
    egui::Key::F3,
    egui::Key::F4,
    egui::Key::F5,
    egui::Key::F6,
    egui::Key::F7,
    egui::Key::F8,
    egui::Key::F9,
    egui::Key::F10,
    egui::Key::F11,
    egui::Key::F12,
];

/// The keys of the masks pressed in `events` (first presses, no modifier held)
pub fn cheat_keys(events: &[egui::Event]) -> Vec<egui::Key> {
    events
        .iter()
        .filter_map(|e| match e {
            egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none() && CHEAT_KEYS.contains(key) => Some(*key),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------- the page

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind};

use super::super::bitmap_text::Typeface;
use super::super::catalog::Mode;
use super::super::draw::{Cx, Ink};
use super::super::flow::{self, Screen};
use super::super::focus::Action;
use super::super::input;
use super::super::mission_layout as ml;
use super::super::names;
use super::super::ops_gear::{self, Header, Out, Page, StripOut};
use super::super::ops_layout::{self as lay, R};
use super::super::plan_flow::Nav;
use super::super::plan_pick::Kind;
use super::super::prompts::{self, Glyphs};
use super::super::tokens::{ACCENT, BG, BODY, DIM, HOVER, LINE, MENU_EDGE, PANEL, RADIUS, RAISED, SELECTED, SPACE, TAG_RADIUS, TEXT};
use super::super::widgets::{self, MenuItem, WellPicture};
use crate::shell::rewards::{self, Rewards};

/// The page's own state, kept while the launcher runs
#[derive(Default)]
pub struct State {
    pub zone: Zone,
    /// The zone the bar's Up goes back to
    pub from: Zone,
    /// The type row with the ring (A chooses it; LT / RT choose at once)
    pub type_ring: usize,
    /// The action row's item with the ring (in the Buttons zone)
    pub row: Option<usize>,
    /// The stepper button last used by the pad or the keys (its tooltip shows in the foot)
    pub lit: Option<Stepper>,
    /// The digits typed into the terrorists' field, while it is typed in
    pub typed: Option<String>,
    /// How far the level list is scrolled, in points, and whether it follows the pick on the next draw
    pub scroll: f32,
    pub follow: bool,
    /// The plan list is open over the PLAN row, and the row its ring was on last frame (the list's generation and
    /// the row's file): a list read again under the ring moves it, and that frame's A picks nothing
    pub plan_open: bool,
    pub plan_ring: Option<(u64, Option<PathBuf>)>,
    /// The first row the plan list shows, the wheel turned over it so far (in points, less than a row), and the row the
    /// ring was on when the list last followed it
    pub plan_first: usize,
    pub plan_wheel: f32,
    pub plan_followed: Option<usize>,
    pub sort: Sort,
    /// The level a right-click menu is open over, and where
    pub menu: Option<(String, Pos2)>,
    /// The actions the right-click menu takes this frame
    pub menu_acts: Vec<Action>,
    /// The bar's place with the ring
    pub cell: usize,
    pub preview: Preview,
    /// The levels' locks and medals, read when the page is first drawn after a game or a trip away
    pub marks: Option<Marks>,
    /// The game's pictures as wells, by bitmap name (None: the game has no such picture)
    pub wells: HashMap<String, Option<Rc<WellPicture>>>,
    /// The page's key masks, and the levels F12 opened until the page is shown again
    pub cheats: Cheats,
    pub cheat_open: std::collections::HashSet<String>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").field("zone", &self.zone).field("typed", &self.typed).field("sort", &self.sort).finish()
    }
}

/// Which levels are open, and the wins of each
#[derive(Debug, Default)]
pub struct Marks {
    pub open: HashMap<String, bool>,
    pub rewards: Rewards,
}

/// A level as the list shows it
#[derive(Clone, Debug)]
pub struct Level {
    pub id: String,
    pub map: String,
    pub sub: String,
    pub wins: [u32; 3],
    pub medal: u32,
    pub locked: bool,
    pub picture: Option<String>,
}

impl Sort {
    /// The next order of the Sort control
    pub fn next(self) -> Sort {
        match self {
            Sort::Game => Sort::Name,
            Sort::Name => Sort::Medal,
            Sort::Medal => Sort::Game,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Sort::Game => "Game order",
            Sort::Name => "Name",
            Sort::Medal => "Medals",
        }
    }
}

/// The levels in the order `sort` asks: the game's order kept among equals
pub fn sorted(mut levels: Vec<Level>, sort: Sort) -> Vec<Level> {
    match sort {
        Sort::Game => {}
        Sort::Name => levels.sort_by_key(|l| l.map.to_lowercase()),
        Sort::Medal => levels.sort_by_key(|l| std::cmp::Reverse(l.wins.iter().filter(|w| **w > 0).count())),
    }
    levels
}

/// The difficulty rows' medals: the strip's rows for RECRUIT, VETERAN, ELITE
const DIFFICULTY_MEDALS: [u32; 3] = [3, 2, 1];
/// The Find box's id
const FIND_ID: &str = "mission-find";
/// The game's words sizes: a section word, a type's or a difficulty's name, its count, the terrorists' count, the
/// chosen level's title
const LABEL_TEXT: u32 = 12;
const NAME_TEXT: u32 = 16;
const COUNT_TEXT: u32 = 12;
const BIG_TEXT: u32 = 22;
/// Body text sizes: the notes, the facts, the small lines, the "Pick a level" line
const NOTE_TEXT: f32 = 15.0;
const SMALL_TEXT: f32 = 14.0;
const PICK_TEXT: f32 = 18.0;
/// Inside a row: the words' room from its left, the chosen row's accent foot, the gap after a prompt
const ROW_PAD: f32 = 16.0;
const FOOT: f32 = 4.0;
const GAP: f32 = 8.0;
/// The slider's track and thumb
const TRACK_H: f32 = GAP / 2.0;
const THUMB_R: f32 = 8.0;
/// The plan list's rows over the PLAN row, and the most shown at once
pub(super) const PLAN_LIST_ROW: f32 = 36.0;
pub(super) const PLAN_LIST_MOST: usize = 8;
/// The right-click menu's width, the tooltip's place from the pointer
const MENU_W: f32 = 220.0;
const TIP_AT: f32 = 16.0;
/// A locked level's picture, greyed: in the list and in the right column
const ROW_GREY: f32 = 0.5;
const PICTURE_GREY: f32 = 0.6;

/// The shade under the LOCKED tag and the picture's caption, and the tint of a medal with no win
const TAG_SHADE: u8 = 200;
const CAPTION_SHADE: u8 = 170;
const NONE_TINT: u8 = 70;
/// How often the page wakes to step the pictures and draw their fade, in milliseconds
pub(super) const REPAINT_MS: u64 = 100;
/// The bytes of one picture's pixel (red, green, blue, alpha)
const RGBA: usize = std::mem::size_of::<Color32>();

/// The stepper buttons' bitmaps (four frames stacked; frame 0 is drawn) and their tooltips' keys
const STEPPERS: [(Stepper, &str, &str); 4] = [
    (Stepper::Begin, "wpc_begin_btn", "CMW_TERRORISTS_MIN_TT"),
    (Stepper::Back, "wpc_back_btn", "CMW_TERRORISTS_PREV_TT"),
    (Stepper::Forward, "wpc_forward_btn", "CMW_TERRORISTS_NEXT_TT"),
    (Stepper::End, "wpc_end_btn", "CMW_TERRORISTS_MAX_TT"),
];
const STEPPER_FRAMES: usize = 4;

impl super::Launcher {
    /// Whether the MISSION page shows a custom mission type (TRAINING and a later game's list keep their own columns)
    pub(super) fn custom_page(&self) -> bool {
        self.screen == Screen::Flow(Page::Mission) && !self.later() && Mode::CUSTOM.contains(&self.mode)
    }

    fn marks(&mut self) -> &mut Marks {
        let file = self.rewards_file.clone();
        self.mpage.marks.get_or_insert_with(|| Marks { open: HashMap::new(), rewards: file.map(|f| Rewards::load(&f)).unwrap_or_default() })
    }

    /// Whether the level `id` cannot be played here: no campaign save of its mission, and Unlock every level off
    pub(super) fn level_locked(&mut self, id: &str) -> bool {
        if self.options.unlock_all_levels || self.mpage.cheat_open.contains(id) {
            return false;
        }
        let dirs = self.save_dirs.clone();
        !*self.marks().open.entry(id.to_string()).or_insert_with(|| crate::custom_levels::is_open(id, &dirs))
    }

    /// The custom type's file extension (`tht`)
    fn type_ext(&self, mode: Mode) -> String {
        Mode::CUSTOM.iter().position(|m| *m == mode).and_then(|i| self.exe.mission_types().get(i)).map(|t| t.ext.clone()).unwrap_or_default()
    }

    /// The name the game's count files and medal file give the level `id`: its file's name with the extension
    fn level_key(&self, id: &str) -> String {
        let mode = super::mode_of(&self.catalog, id).unwrap_or(self.mode);
        rewards::key(id, &self.type_ext(mode))
    }

    /// The level `id`'s own cap on the men in all: its MaxOperatives count, None when the file does not list it
    pub(super) fn op_cap(&self, id: &str) -> Option<usize> {
        self.caps.listed_operatives(&self.level_key(id)).map(|n| n.max(1))
    }

    /// The most terrorists with no level picked, and the most any level takes
    fn terror_most(&self) -> u32 {
        if self.hunt_uncapped { crate::mission::HUNT_MOST as u32 } else { self.terror_global }
    }

    /// The most terrorists the level `id` takes: with MORE HUNT TERRORISTS on as many as the engine starts, as the custom
    /// mission screen's stepper goes to, whatever the level's own count
    pub(super) fn terror_cap(&self, id: &str) -> u32 {
        if self.hunt_uncapped {
            return self.terror_most();
        }
        self.caps.terrorists(&self.level_key(id), self.terror_global).max(LEAST)
    }

    /// The picked level when the list shows it
    fn shown_pick(&self) -> Option<String> {
        self.picked.clone().filter(|p| self.missions().iter().any(|m| m.id == *p))
    }

    /// What the right column says in place of the chosen level's actions: nothing picked, or the pick locked
    /// (CMW_LOCKED_HELP when the string table has it)
    pub(super) fn mission_note(&mut self) -> Option<String> {
        let Some(id) = self.shown_pick() else { return Some(PICK_A_LEVEL.to_string()) };
        self.level_locked(&id).then(|| self.strings.get("CMW_LOCKED_HELP").cloned().unwrap_or_else(|| LOCKED_NOTE.to_string()))
    }

    /// What the level list says in place of its rows
    pub(super) fn mission_list_note(&self) -> Option<&'static str> {
        list_note(self.catalog.of(self.mode).len(), self.missions().len())
    }

    /// The levels shown, in the order asked
    fn levels(&mut self) -> Vec<Level> {
        let shown: Vec<_> = self.missions().into_iter().cloned().collect();
        let out = shown
            .into_iter()
            .map(|m| {
                let n = names::level_name(&m.id, &m.title, &self.strings, None);
                let key = self.level_key(&m.id);
                let wins = self.marks().rewards.wins(&key);
                let locked = self.level_locked(&m.id);
                Level { map: n.map.clone(), sub: names::sub_line(&n), wins, medal: crate::custom_levels::medal_frame(wins), locked, picture: m.picture.clone(), id: m.id }
            })
            .collect();
        sorted(out, self.mpage.sort)
    }

    /// The custom types the left column lists, with their names
    fn custom_types(&self) -> Vec<(Mode, String)> {
        // A split screen plays hunts only
        self.modes.iter().filter(|(m, _)| Mode::CUSTOM.contains(m) && (!self.couch || *m == Mode::TerroristHunt)).cloned().collect()
    }

    /// The type `delta` rows from the one shown (staying at the ends)
    fn step_type(&mut self, delta: i32) {
        let types = self.custom_types();
        let at = types.iter().position(|(m, _)| *m == self.mode).unwrap_or(0) as i32;
        let to = (at + delta).clamp(0, types.len() as i32 - 1) as usize;
        if let Some((m, _)) = types.get(to) {
            if *m != self.mode {
                let m = *m;
                self.change_type(m);
            }
        }
    }

    /// Shows the type `mode`; with no pick of it, its first level is picked (the list's first row, as the game's
    /// level list falls back to its first row)
    fn change_type(&mut self, mode: Mode) {
        self.show_type(mode);
        self.mpage.scroll = 0.0;
        self.mpage.follow = true;
        if self.picked.is_none() {
            self.picked = self.levels().first().map(|l| l.id.clone());
        }
    }

    /// Leaves the terrorists' field: what was typed, held to the level's range, is the count
    pub(super) fn commit_typed(&mut self) {
        // Nothing typed (a stray click into the field) keeps the count
        if let Some(t) = self.mpage.typed.take().filter(|t| t.chars().any(|c| c.is_ascii_digit())) {
            let cap = self.shown_pick().map_or(self.terror_most(), |p| self.terror_cap(&p));
            self.terrorists = typed_count(&t, cap);
        }
    }

    /// NEXT: BRIEFING, when the pick can go on (until BRIEFING has its page: OPERATORS)
    fn next_page(&mut self) -> Out {
        if self.mission_note().is_some() {
            return Out::Stay;
        }
        Out::Tab(Page::Briefing)
    }

    /// PLAY (Start, F, the header's button): the pick, when it can be played
    fn play_out(&mut self) -> Out {
        if self.mission_note().is_some() {
            return Out::Stay;
        }
        Out::Play
    }

    /// The frame's actions on the page, in order
    fn mission_act(&mut self, a: Action, levels: &[Level], shape: &Shape, cap: u32, rehomed: bool) -> Out {
        // The plan list over the PLAN row has the pad and the keys while it is open
        if self.mpage.plan_open {
            match a {
                Action::Move(Dir::Up) => {
                    self.gear();
                    let og = self.opsgear.as_mut().expect("made above");
                    self.plan_flow.apply(Nav::Move(-1), og);
                }
                Action::Move(Dir::Down) => {
                    self.gear();
                    let og = self.opsgear.as_mut().expect("made above");
                    self.plan_flow.apply(Nav::Move(1), og);
                }
                // A chooses the row the ring is on; the list stays open until B (a row read again under the ring in
                // this frame was not shown: nothing is chosen)
                Action::Confirm if !rehomed => {
                    let at = self.plan_flow.cursor;
                    self.choose_plan(at);
                }
                Action::Back | Action::Y => self.mpage.plan_open = false,
                Action::Start => return self.play_out(),
                _ => {}
            }
            return Out::Stay;
        }
        if self.mpage.menu.is_some() {
            // The right-click menu takes the frame's actions in its own draw
            self.mpage.menu_acts.push(a);
            return Out::Stay;
        }
        match a {
            Action::LT => self.step_type(-1),
            Action::RT => self.step_type(1),
            Action::LB | Action::RB => return ops_gear::tab_for(Page::Mission, &[a]).map_or(Out::Stay, Out::Tab),
            Action::Start => return self.play_out(),
            Action::Watch => return Out::Watch,
            Action::Options => return Out::Options,
            Action::Move(d) => match moved(self.mpage.zone, d, shape) {
                // Nothing above on the page: the header's Watch toggle
                Move::Stay if d == Dir::Up => self.gear().watch_ring = true,
                Move::Stay => {}
                Move::To(z) => {
                    if z == Zone::Bar {
                        self.mpage.from = self.mpage.zone;
                    }
                    if z == Zone::Type {
                        // From the difficulty rows up onto the last type; from the levels onto the type chosen
                        let types = self.custom_types();
                        self.mpage.type_ring = if self.mpage.zone == Zone::Difficulty { types.len().saturating_sub(1) } else { types.iter().position(|(m, _)| *m == self.mode).unwrap_or(0) };
                    }
                    if z == Zone::Buttons {
                        self.mpage.row = Some(shape.buttons.saturating_sub(1));
                    }
                    self.mpage.zone = z;
                    self.mpage.lit = None;
                }
                Move::Type(k) => self.mpage.type_ring = (shape.type_at as i32 + k).clamp(0, shape.types as i32 - 1) as usize,
                Move::Difficulty(k) => {
                    let at = (shape.difficulty_at as i32 + k).clamp(0, self.difficulties.len() as i32 - 1) as usize;
                    if let Some((d, _)) = self.difficulties.get(at) {
                        self.difficulty = *d;
                    }
                }
                Move::Men(k) => {
                    let to = men_stepped(self.men, k);
                    self.set_men(to);
                }
                Move::Terrorists(k) => {
                    let button = if k < 0 { Stepper::Back } else { Stepper::Forward };
                    self.terrorists = stepped(self.terrorists, button, cap);
                    self.mpage.lit = Some(button);
                }
                Move::Level(k) => {
                    let at = shape.level_at.map_or(0, |i| (i as i32 + k).clamp(0, levels.len() as i32 - 1) as usize);
                    if let Some(l) = levels.get(at) {
                        self.picked = Some(l.id.clone());
                        self.mpage.follow = true;
                    }
                }
                Move::Button(k) => self.mpage.row = Some((shape.button_at as i32 + k).clamp(0, shape.buttons as i32 - 1) as usize),
                Move::Cell(Dir::Up) => self.mpage.zone = if self.mpage.from == Zone::Bar { Zone::Levels } else { self.mpage.from },
                Move::Cell(d @ (Dir::Left | Dir::Right)) => {
                    let cell = self.mpage.cell;
                    self.mpage.cell = self.gear().strip_step(cell, d);
                }
                Move::Cell(Dir::Down) => {}
            },
            Action::Confirm => match self.mpage.zone {
                Zone::Levels => return self.next_page(),
                Zone::Type => {
                    if let Some((m, _)) = self.custom_types().get(self.mpage.type_ring) {
                        let m = *m;
                        if m != self.mode {
                            self.change_type(m);
                        }
                    }
                    self.mpage.zone = Zone::Levels;
                }
                Zone::Difficulty => self.mpage.zone = Zone::Levels,
                Zone::Plan => self.open_plans(),
                Zone::Bar => return Out::Tab(Page::Operators),
                Zone::Terrorists | Zone::Men | Zone::Buttons => {}
            },
            Action::Back => {
                if self.mpage.zone != Zone::Levels {
                    self.mpage.zone = Zone::Levels;
                    self.mpage.lit = None;
                } else if !self.filter.is_empty() {
                    self.filter.clear();
                } else {
                    return Out::Back;
                }
            }
            Action::X if self.mpage.zone == Zone::Terrorists => {
                self.terrorists = stepped(self.terrorists, Stepper::Begin, cap);
                self.mpage.lit = Some(Stepper::Begin);
            }
            Action::X if self.mpage.zone == Zone::Men => self.set_men(crate::plan::TEAM_SIZE),
            Action::X if self.mpage.zone == Zone::Levels => self.mpage.sort = self.mpage.sort.next(),
            Action::Y => self.open_plans(),
            _ => {}
        }
        Out::Stay
    }

    /// Opens the PLAN row's list (with a choice of plans), its ring on the plan chosen
    fn open_plans(&mut self) {
        if self.live_rows() > 1 {
            self.mpage.plan_open = true;
            (self.mpage.plan_followed, self.mpage.plan_wheel) = (None, 0.0);
            self.mpage.zone = Zone::Plan;
            self.plan_flow.cursor = self.plan_flow.pick;
        }
    }

    /// The MISSION page for a custom type: its keys, pad and mouse, then where they lead
    pub(super) fn mission_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: Vec<Action>) {
        // The roster's teams take MEN PER TEAM whenever they differ (another page may have set another size)
        if self.mode != Mode::Training && self.gear().team_size != self.men {
            let men = self.men;
            self.gear().set_team_size(men);
        }
        self.auto_on_pick();
        self.feed_auto();
        let typing = ops_gear::typing(ctx) || self.typed_before;
        let mut acts = pad;
        if !typing {
            acts.extend(ctx.input(|i| input::key_actions(&i.events)));
        }
        // The masks' keys (the keyboard's alone)
        if !typing {
            for k in ctx.input(|i| cheat_keys(&i.events)) {
                match self.mpage.cheats.press(k) {
                    Cheat::Nothing => {}
                    Cheat::Ratings => {
                        self.commit_typed();
                        self.go(Screen::Ratings);
                        return;
                    }
                    // Every level of the type's list is open until the page is shown again
                    Cheat::Unlock => self.mpage.cheat_open.extend(self.catalog.of(self.mode).iter().map(|m| m.id.clone())),
                }
            }
        }
        // "/" puts the keys in the Find box (its own "/" is not typed into it)
        if acts.contains(&Action::Find) {
            acts.retain(|a| *a != Action::Find);
            ctx.memory_mut(|m| m.request_focus(egui::Id::new(FIND_ID)));
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t == "/")));
        }
        // AUTO and its proposal's answers (A, X, B) come first while the page's own lists are shut
        let mut auto_out = None;
        if self.mpage.plan_open || self.mpage.menu.is_some() {
            self.gear().watch_ring = false;
        }
        let (rest, watch) = self.gear().watch_acts(ctx, acts);
        acts = rest;
        if watch != Out::Stay {
            auto_out = Some(watch);
        }
        if !self.mpage.plan_open && self.mpage.menu.is_none() {
            let (rest, o) = self.gear().auto_actions(acts);
            acts = rest;
            auto_out = o.or(auto_out);
        }
        let out = self.mission_show(root, ctx, acts, typing);
        // However the page is left or the game started, what was typed into the terrorists' field counts
        if out != Out::Stay {
            self.commit_typed();
        }
        let out = auto_out.unwrap_or(out);
        match out {
            Out::Stay => {}
            Out::Tab(p) => self.go(Screen::Flow(p)),
            Out::Play => {
                if let Some(m) = self.shown_pick() {
                    self.play(ctx, &m);
                }
            }
            Out::Home => self.leave_for(Screen::Home),
            Out::Back => self.go_back(),
            Out::Options => self.open_options(flow::FIRST_GROUP),
            Out::Watch => self.observe = !self.observe,
        }
    }

    /// The page draws its own ring: it is not on the header's Watch toggle
    pub(super) fn ring_on_page(&self) -> bool {
        self.opsgear.as_ref().is_none_or(|og| !og.watch_ring)
    }

    /// A stepper button's frame 0 (the bitmap holds its frames stacked)
    pub(super) fn stepper_texture(&mut self, ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
        let key = format!("step:{name}");
        if !self.textures.contains_key(&key) {
            let t = self.dp.find_in(&crate::shell::assets::BITMAP_DIRS, name, "rsb").and_then(|p| crate::rsb::read(&p).ok()).and_then(|rsb| {
                let (w, h) = (rsb.width as usize, rsb.height as usize / STEPPER_FRAMES);
                let px = rsb.to_rgba8_keyed_solid(self.transparent);
                (w > 0 && h > 0 && px.len() >= w * h * RGBA).then(|| ctx.load_texture(&key, egui::ColorImage::from_rgba_unmultiplied([w, h], &px[..w * h * RGBA]), egui::TextureOptions::NEAREST))
            });
            self.textures.insert(key.clone(), t);
        }
        self.textures.get(&key).cloned().flatten()
    }

    /// A game picture as a well (None: the game has no such picture)
    pub(super) fn well_of(&mut self, name: &str) -> Option<Rc<WellPicture>> {
        if !self.mpage.wells.contains_key(name) {
            let w = super::briefing::picture_rgba(&self.dp, name).map(|(w, h, px)| Rc::new(WellPicture::new(name, egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px))));
            self.mpage.wells.insert(name.to_string(), w);
        }
        self.mpage.wells.get(name).cloned().flatten()
    }

    pub(super) fn medal_tex(&mut self, ctx: &egui::Context, row: u32) -> Option<egui::TextureHandle> {
        self.gear().medal(ctx, row)
    }

    /// Draws the page and takes its input; what it asks of the launcher
    fn mission_show(&mut self, root: &mut egui::Ui, ctx: &egui::Context, acts: Vec<Action>, typing: bool) -> Out {
        let now = ctx.input(|i| i.time);
        let mut out = Out::Stay;
        // A pick the type no longer has is no pick; one Find only hides comes back when Find is cleared
        let ids: Vec<String> = self.missions().iter().map(|m| m.id.clone()).collect();
        if !ids.is_empty() && self.filter.is_empty() {
            self.picked = super::reconcile_pick(self.picked.as_deref(), &ids);
        }
        let takes = self.mode.takes_terrorists(&self.exe);
        let pick = self.shown_pick();
        if let Some(p) = &pick {
            self.ensure_plans(p);
        }
        let cap = pick.as_deref().map_or(self.terror_most(), |p| self.terror_cap(p));
        // A level that takes fewer terrorists lowers the count to its most
        if takes && pick.is_some() && self.terrorists > cap {
            self.terrorists = cap;
            // The level's doing, not the player's: what they set stays kept
            self.kept_count = cap;
        }
        if !takes && self.mpage.zone == Zone::Terrorists {
            self.mpage.zone = Zone::Levels;
        }
        // The plan list read again under its ring moved the ring: this frame's A picks nothing
        let ring_now = (self.plan_flow.generation, self.live_list().get(self.plan_flow.cursor).and_then(|e| e.path.clone()));
        let rehomed = self.mpage.plan_open && self.mpage.plan_ring.as_ref().is_some_and(|(g, p)| *g != ring_now.0 && *p != ring_now.1);
        // The list went under the ring (one plan left): it closes, and this frame's A was for it
        let list_gone = self.mpage.plan_open && self.live_rows() < 2;
        if list_gone {
            self.mpage.plan_open = false;
        }
        // The terrorists' field: digits typed while it has the ring, Backspace takes one off, Enter and Esc leave it,
        // any other action leaves it first
        let mut acts = acts;
        if list_gone {
            acts.retain(|a| *a != Action::Confirm);
        }
        if takes && self.mpage.zone == Zone::Terrorists && !typing {
            let digits: String = ctx.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Text(t) = e { Some(t.clone()) } else { None }).collect::<String>()).chars().filter(char::is_ascii_digit).collect();
            if !digits.is_empty() {
                let t = self.mpage.typed.get_or_insert_with(String::new);
                t.push_str(&digits);
                // No more digits than the level's most has
                t.truncate(cap.to_string().len());
            }
        }
        if self.mpage.typed.is_some() {
            let mut rest = Vec::new();
            for a in acts {
                match a {
                    Action::Remove => {
                        if let Some(t) = self.mpage.typed.as_mut() {
                            t.pop();
                        }
                    }
                    Action::Confirm if self.mpage.typed.is_some() => self.commit_typed(),
                    // Esc leaves the field and keeps the old count
                    Action::Back if self.mpage.typed.is_some() => self.mpage.typed = None,
                    other => {
                        self.commit_typed();
                        rest.push(other);
                    }
                }
            }
            acts = rest;
        }

        let size = ctx.content_rect().size();
        let size = [size.x, size.y];
        let types = self.custom_types();
        let mut levels = self.levels();
        let level_at = |levels: &[Level], pick: &Option<String>| pick.as_ref().and_then(|p| levels.iter().position(|l| l.id == *p));
        let shape = Shape {
            types: types.len(),
            type_at: if self.mpage.zone == Zone::Type { self.mpage.type_ring } else { types.iter().position(|(m, _)| *m == self.mode).unwrap_or(0) },
            difficulty_at: self.difficulties.iter().position(|(d, _)| *d == self.difficulty).unwrap_or(0),
            terrorists: takes,
            levels: levels.len(),
            level_at: level_at(&levels, &pick),
            plan: pick.is_some(),
            buttons: action_items(pick.is_some() && self.mission_note().is_some()),
            button_at: self.mpage.row.unwrap_or(action_items(pick.is_some() && self.mission_note().is_some()) - 1),
        };
        // The action row's ring takes the moves inside the row and A; the page takes the rest
        let mut row_acts = Vec::new();
        for a in acts {
            if self.mpage.zone == Zone::Buttons && !self.mpage.plan_open && matches!(a, Action::Move(Dir::Right) | Action::Confirm) {
                row_acts.push(a);
                continue;
            }
            if self.mpage.zone == Zone::Buttons && a == Action::Move(Dir::Left) && shape.button_at > 0 {
                row_acts.push(a);
                continue;
            }
            if let Action::Scroll(_) = a {
                row_acts.push(a);
                continue;
            }
            let o = self.mission_act(a, &levels, &shape, cap, rehomed);
            if o != Out::Stay {
                out = o;
            }
        }
        // What the actions changed: the list and the pick are read again for the draw
        let pick = self.shown_pick();
        let cap = pick.as_deref().map_or(self.terror_most(), |p| self.terror_cap(p));
        levels = self.levels();
        let mission_note = self.mission_note();
        if self.mpage.zone != Zone::Terrorists {
            self.commit_typed();
            self.mpage.lit = None;
        }

        let addons = crate::portable::addons_of(&self.rr);
        let set = self.prompt_set();
        let face = self.face.take().unwrap_or_else(|| Typeface::new(self.dp.clone()));
        let mut glyphs = self.glyphs.take().unwrap_or_else(|| Glyphs::new(&addons));
        // The foot says the tooltip of the button under the mouse or the ring (last frame's draw found it)
        let lit_tip = self.mpage.lit.and_then(|b| STEPPERS.iter().find(|(s, _, _)| *s == b)).map(|(_, _, key)| self.word(key));
        let tip = self.foot_tip.take().or(lit_tip);
        // The header says the pick: its map's name without the code, the type, the difficulty and its medal
        let header = {
            let m = pick.as_deref().and_then(|p| self.mission(p)).cloned();
            Header {
                players_tab: false,
                plan_tab: self.plannable(),
                mission: m.as_ref().map(|m| names::level_name(&m.id, &m.title, &self.strings, None).map).unwrap_or_default(),
                mode: self.mode_word(self.mode),
                difficulty: self.difficulty_name(self.difficulty),
                medal_row: Some(crate::shell::rewards::difficulty_row(self.difficulties.iter().position(|(d, _)| *d == self.difficulty).unwrap_or(0))),
                play_primary: false,
                play_ready: Some(mission_note.is_none()),
                watch: self.observe,
                last: tip.or_else(|| super::bar_line(self.steam_notice(), self.last.clone(), self.last_alert)),
                kit_type: crate::shell::roster_page::custom_kit_type(&self.type_ext(self.mode)).map(str::to_ascii_lowercase),
                campaign_kits: super::hunt_kits_for(self.hunt_kits.as_ref(), self.picked.as_deref(), self.mode),
            }
        };
        self.gear();
        {
            let og = self.opsgear.as_mut().expect("made above");
            og.set_header(header);
            og.set_device(self.device);
            og.set_prompts(&addons, set);
            og.mission_cell = (self.mpage.zone == Zone::Bar).then_some(self.mpage.cell);
        }
        let ui_out = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show_inside(root, |ui| {
                let rect = ui.max_rect();
                let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit(size), origin: rect.min.to_vec2() };
                let ink = Ink { cx: &cx, face: &face };
                self.mission_draw(ui, &ink, &mut glyphs, set, size, &mut levels, &types, &row_acts, cap, takes, &mission_note, now)
            })
            .inner;
        self.face = Some(face);
        self.glyphs = Some(glyphs);
        if out == Out::Stay {
            out = ui_out;
        }
        self.mpage.plan_ring = Some((self.plan_flow.generation, self.live_list().get(self.plan_flow.cursor).and_then(|e| e.path.clone())));
        // The pictures change on time: wake for the next one and while one fades
        ctx.request_repaint_after(std::time::Duration::from_millis(REPAINT_MS));
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn mission_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, size: [f32; 2], levels: &mut Vec<Level>, types: &[(Mode, String)], row_acts: &[Action], cap: u32, takes: bool, note: &Option<String>, now: f64) -> Out {
        let cx = ink.cx;
        let ctx = cx.ctx.clone();
        let u = cx.u;
        let mut out = Out::Stay;
        let pick = self.shown_pick();
        // The list follows the pick after a move (not after a scroll)
        let probe = ml::layout(size, types.len(), levels.len().max(2), 0.0, takes);
        let pitch = probe.rows[1].y - probe.rows[0].y;
        let row_h = probe.rows[0].h;
        if std::mem::take(&mut self.mpage.follow) {
            if let Some(at) = pick.as_ref().and_then(|p| levels.iter().position(|l| l.id == *p)) {
                self.mpage.scroll = follow(self.mpage.scroll, at, pitch, row_h, probe.list.h);
            }
        }
        let total = (levels.len() as f32 * pitch - (pitch - row_h)).max(0.0);
        let list_r = cx.rect(&probe.list);
        let track = cx.rect(&probe.scrollbar);
        let mut top = self.mpage.scroll;
        let scroll_acts: Vec<Action> = row_acts.iter().copied().filter(|a| matches!(a, Action::Scroll(_))).collect();
        widgets::scrollbar(ink, ui, egui::Id::new("mission-levels-bar"), list_r, track, probe.list.h, total, &mut top, &scroll_acts);
        self.mpage.scroll = top;
        let l = ml::layout(size, types.len(), levels.len(), self.mpage.scroll, takes);

        // ---- the header
        let parts = self.opsgear.as_ref().expect("made above").header_parts(ink, g, set, size);
        // PLAY's and the HOME crumb's tooltips (CMW_START_TT, CMW_MAIN_MENU_TT) in the foot
        if let Some(p) = ctx.input(|i| i.pointer.hover_pos()) {
            if cx.rect(&parts.lay.play).contains(p) {
                self.foot_tip = Some(self.word("CMW_START_TT"));
            } else if cx.rect(&parts.lay.crumb).contains(p) {
                self.foot_tip = Some(self.word("CMW_MAIN_MENU_TT"));
            }
        }
        let header_out = self.opsgear.as_ref().expect("made above").draw_header(ui, ink, g, set, Page::Mission);
        if header_out == Out::Play {
            out = self.play_out();
        } else if header_out != Out::Stay {
            out = header_out;
        }

        // ---- the left column: the types, the difficulty, the terrorists, the operatives
        let label_at = |r: &R| cx.rect(r);
        let [type_label, difficulty_label, terrorists_label, operatives_label] = l.labels;
        let lt = prompts::draw(ink, g, set, Pos2::new(label_at(&type_label).left(), label_at(&type_label).center().y - prompts::KEYCAP_H * u / 2.0), Action::LT, input::binding(Action::LT).label, false);
        let lx = label_at(&type_label).left() + lt + if lt > 0.0 { GAP * u } else { 0.0 };
        let list1 = self.word("CMW_LIST_1");
        ink.say_in(LABEL_TEXT, Rect::from_min_max(Pos2::new(lx, label_at(&type_label).top()), label_at(&type_label).max), Align::Min, 0.0, &list1, DIM);
        let rt_x = lx + ink.text_w(LABEL_TEXT, &list1) + GAP * u;
        prompts::draw(ink, g, set, Pos2::new(rt_x, label_at(&type_label).center().y - prompts::KEYCAP_H * u / 2.0), Action::RT, input::binding(Action::RT).label, false);
        for ((mode, name), r) in types.iter().zip(&l.types) {
            let r = cx.rect(r);
            let on = *mode == self.mode;
            let resp = ui.interact(r, egui::Id::new(("mission-type", name.as_str())), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if crate::launcher::mouse::adopts(ui.ctx(), r) {
                self.mpage.zone = Zone::Type;
                self.mpage.type_ring = types.iter().position(|(m, _)| m == mode).unwrap_or(0);
            }
            let ringed = self.ring_on_page() && self.mpage.zone == Zone::Type && types.get(self.mpage.type_ring).is_some_and(|(m, _)| m == mode);
            self.pick_row(ink, r, on, resp.hovered(), ringed);
            ink.say_in(NAME_TEXT, r, Align::Min, ROW_PAD * u, &name.to_uppercase(), if on { TEXT } else { BODY });
            ink.say_in(COUNT_TEXT, r, Align::Max, ROW_PAD * u, &self.catalog.of(*mode).len().to_string(), DIM);
            if resp.clicked() {
                self.mpage.zone = Zone::Type;
                self.mpage.type_ring = types.iter().position(|(m, _)| m == mode).unwrap_or(0);
                if !on {
                    self.change_type(*mode);
                }
            }
        }
        ink.say_in(LABEL_TEXT, cx.rect(&difficulty_label), Align::Min, 0.0, &self.word("CMW_LIST_3"), DIM);
        let difficulties = self.difficulties.clone();
        for (k, ((d, name), r)) in difficulties.iter().zip(&l.difficulties).enumerate() {
            let r = cx.rect(r);
            let on = *d == self.difficulty;
            let resp = ui.interact(r, egui::Id::new(("mission-difficulty", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            self.pick_row(ink, r, on, resp.hovered(), on && self.mpage.zone == Zone::Difficulty);
            let mut x = r.left() + ROW_PAD * u;
            if let Some(t) = self.medal_tex(&ctx, DIFFICULTY_MEDALS[k]) {
                let s = t.resolution_vec2() * 2.0 * u;
                cx.p.image(t.id(), Rect::from_min_size(Pos2::new(x, r.center().y - s.y / 2.0), s), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                x += s.x + GAP * u;
            }
            ink.say_in(NAME_TEXT, Rect::from_min_max(Pos2::new(x, r.top()), r.max), Align::Min, 0.0, &name.to_uppercase(), if on { TEXT } else { BODY });
            if resp.clicked() {
                self.difficulty = *d;
                self.mpage.zone = Zone::Difficulty;
            }
        }
        ink.say_in(LABEL_TEXT, cx.rect(&terrorists_label), Align::Min, 0.0, &self.word("CMW_TERRORISTS_LABEL"), DIM);
        match &l.terrorists {
            Some(trio) => self.draw_trio(ui, ink, trio, cap, pick.is_some()),
            None => {
                let room = cx.rect(&l.terrorists_room);
                let line = ink.body_galley(SMALL_TEXT, "Ag", DIM, f32::INFINITY).size().y.max(1.0);
                ink.body(room, SMALL_TEXT, (room.height() / line).floor() as usize, &self.word("CMW_TERRORISTS_HELP"), DIM);
            }
        }
        ink.say_in(LABEL_TEXT, cx.rect(&operatives_label), Align::Min, 0.0, MEN_WORD, DIM);
        self.draw_men(ui, ink, &l.men);

        // ---- the middle: the head, Find, Sort, the rows
        let head = cx.rect(&l.list_head);
        let list2 = self.word("CMW_LIST_2");
        ink.say_in(LABEL_TEXT, head, Align::Min, 0.0, &list2, DIM);
        let count = format!("{} / {}", levels.len(), self.catalog.of(self.mode).len());
        let cx2 = head.left() + ink.text_w(LABEL_TEXT, &list2) + ROW_PAD * u;
        ink.say_in(COUNT_TEXT, Rect::from_min_max(Pos2::new(cx2, head.top()), head.max), Align::Min, 0.0, &count, DIM);
        let key = cx.rect(&l.find_key);
        prompts::draw(ink, g, set, Pos2::new(key.left(), key.center().y - prompts::KEYCAP_H * u / 2.0), Action::Find, input::binding(Action::Find).label, false);
        let find = cx.rect(&l.find);
        let find_resp = ui.put(find, egui::TextEdit::singleline(&mut self.filter).id(egui::Id::new(FIND_ID)).hint_text(FIND_HINT).margin(egui::Vec2::new(GAP * u, GAP * u / 2.0)));
        let sort = widgets::filter_btn(ink, ui, egui::Id::new("mission-sort"), cx.rect(&l.filters[1]), &format!("{SORT_WORD}: {}", self.mpage.sort.word()), false, false);
        if sort.clicked() {
            self.mpage.sort = self.mpage.sort.next();
        }
        // The rows, clipped to the list's window
        let clip = cx.rect(&l.list);
        let clip_cx = Cx { ctx: ctx.clone(), p: cx.p.with_clip_rect(clip), u, origin: cx.origin };
        let ink_clip = Ink { cx: &clip_cx, face: ink.face };
        let wounded = self.gear().colour("RSC_PMR_HEALTH_WOUNDED");
        let mut clicked: Option<String> = None;
        let mut doubled: Option<String> = None;
        let mut menu_at: Option<(String, Pos2)> = None;
        let mut hovered: Option<(Level, Pos2)> = None;
        for (lv, r) in levels.iter().zip(&l.rows) {
            let row = cx.rect(r);
            if !row.intersects(clip) {
                continue;
            }
            let on = pick.as_deref() == Some(lv.id.as_str());
            let resp = ui.interact(row.intersect(clip), egui::Id::new(("mission-level", lv.id.as_str())), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            self.pick_row(&ink_clip, row, on, resp.hovered(), false);
            let parts = ml::row_parts(*r, u);
            let well = ink_clip.cx.rect(&parts.well);
            match lv.picture.as_deref().and_then(|p| self.well_of(p)) {
                Some(w) => widgets::well(&ink_clip, &w, well, lv.locked.then_some(ROW_GREY)),
                None => {
                    ink_clip.fill(well, Color32::BLACK);
                    let rendered = (lv.picture.is_none()).then(|| self.rendered(&ctx, &lv.id)).flatten();
                    if let Some(t) = rendered {
                        ink_clip.picture_in(&t, well, 0.0);
                    }
                }
            }
            let name_r = ink_clip.cx.rect(&parts.name);
            // On small windows the game's font keeps its own size: the name takes the smaller one, so it stays over its line
            let name_size = if lay::block_one_line(u) { COUNT_TEXT } else { NAME_TEXT };
            let shown = lay::fit(&lv.map, name_r.width(), |t| ink.text_w(name_size, t));
            ink_clip.say(name_size, name_r.left_top(), Align::Min, &shown, if lv.locked { DIM } else { TEXT });
            let sub_r = ink_clip.cx.rect(&parts.sub);
            let sub = lay::fit(&lv.sub, sub_r.width(), |t| ink.text_w(COUNT_TEXT, t));
            ink_clip.say(COUNT_TEXT, sub_r.left_top(), Align::Min, &sub, DIM);
            if let Some(t) = self.medal_tex(&ctx, lv.medal) {
                let m = ink_clip.cx.rect(&parts.medal);
                let s = t.resolution_vec2() * 2.0 * u;
                ink_clip.cx.p.image(t.id(), Rect::from_center_size(m.center(), s), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
            if lv.locked {
                let tag = ink_clip.cx.rect(&parts.locked);
                ink_clip.cx.p.rect_filled(tag, TAG_RADIUS * u, Color32::from_black_alpha(TAG_SHADE));
                ink_clip.say_in(COUNT_TEXT, tag, Align::Center, 0.0, LOCKED_WORD, wounded);
            }
            if resp.clicked() {
                clicked = Some(lv.id.clone());
            }
            if resp.double_clicked() {
                doubled = Some(lv.id.clone());
            }
            if resp.secondary_clicked() {
                menu_at = Some((lv.id.clone(), ctx.input(|i| i.pointer.interact_pos()).unwrap_or(row.center())));
            }
            if resp.hovered() {
                if let Some(p) = ctx.input(|i| i.pointer.hover_pos()) {
                    hovered = Some((lv.clone(), p));
                }
            }
            if on && self.mpage.zone == Zone::Levels && self.ring_on_page() {
                ink_clip.ring(row.shrink(GAP * u / 2.0));
            }
        }
        if let Some(n) = self.mission_list_note() {
            ink.body(Rect::from_min_size(clip.min + egui::vec2(0.0, ROW_PAD * u), egui::vec2(clip.width(), 2.0 * NOTE_TEXT * u)), NOTE_TEXT, 2, n, DIM);
        }
        if let Some(id) = clicked {
            self.picked = Some(id);
            self.mpage.zone = Zone::Levels;
        }
        if let Some(id) = doubled {
            self.picked = Some(id);
            out = self.next_page();
        }
        if let Some(m) = menu_at {
            self.mpage.menu = Some(m);
        }
        // The Find box's drop-down: the levels played lately, while it is typed in and empty
        if find_resp.has_focus() && self.filter.is_empty() && !self.recent.is_empty() {
            let items: Vec<MenuItem> = self.recent.iter().map(|r| MenuItem { label: format!("{} \u{b7} {}", self.mission(&r.mission).map(|m| names::level_name(&m.id, &m.title, &self.strings, None).map).unwrap_or_else(|| r.mission.clone()), self.difficulty_name(r.difficulty)), act: None, enabled: true }).collect();
            let mut open = true;
            if let Some(k) = widgets::menu(ink, g, set, ui, egui::Id::new("mission-recent"), find.left_bottom() + egui::vec2(0.0, GAP * u / 2.0), find.width(), &items, &[], &mut open) {
                if let Some(r) = self.recent.get(k).cloned() {
                    self.go_to(&r.mission);
                    self.difficulty = r.difficulty;
                    self.mpage.follow = true;
                }
            }
        }

        // ---- the right column: the pictures, the facts, the wins, the PLAN row, the note and the actions
        let pic = cx.rect(&l.picture);
        match &pick {
            None => {
                ink.fill(pic, PANEL);
                let gl = ink.body_galley(PICK_TEXT, PICK_A_LEVEL, DIM, f32::INFINITY);
                let sz = gl.size();
                cx.p.galley(pic.center() - sz / 2.0, gl, DIM);
            }
            Some(id) => {
                let locked = self.level_locked(id);
                let brief = self.briefing_of(id);
                let pics: Vec<String> = brief.as_ref().map(|b| b.pictures.clone()).unwrap_or_default();
                self.mpage.preview.pick(id, &pics, now);
                self.mpage.preview.tick(&pics, now);
                let grey = locked.then_some(PICTURE_GREY);
                if pics.is_empty() {
                    ink.fill(pic, Color32::BLACK);
                    match self.rendered(&ctx, id) {
                        Some(t) => ink.picture_in(&t, pic, 0.0),
                        None => {
                            let gl = ink.body_galley(NOTE_TEXT, NO_PICTURE, DIM, f32::INFINITY);
                            let sz = gl.size();
                            cx.p.galley(pic.center() - sz / 2.0, gl, DIM);
                        }
                    }
                } else {
                    let index = self.mpage.preview.index.min(pics.len() - 1);
                    let alpha = self.mpage.preview.alpha(now);
                    let under = self.mpage.preview.fading.clone().filter(|_| alpha < 1.0).and_then(|(n, _)| self.well_of(&n));
                    match under {
                        Some(w) => widgets::well(ink, &w, pic, grey),
                        None => ink.fill(pic, Color32::BLACK),
                    }
                    if let Some(w) = self.well_of(&pics[index]) {
                        widgets::well_faded(ink, &w, pic, grey, alpha);
                    }
                    // The caption on a dark strip at the picture's foot
                    let caption = format!("Picture {} of {}", index + 1, pics.len());
                    let gl = ink.body_galley(SMALL_TEXT, &caption, BODY, f32::INFINITY);
                    let strip = Rect::from_min_max(Pos2::new(pic.right() - gl.size().x - 2.0 * GAP * u, pic.bottom() - gl.size().y - GAP * u), pic.max);
                    cx.p.rect_filled(strip, 0.0, Color32::from_black_alpha(CAPTION_SHADE));
                    cx.p.galley(Pos2::new(strip.left() + GAP * u, strip.top() + GAP * u / 2.0), gl, BODY);
                    for (k, f) in l.filmstrip.iter().enumerate() {
                        let fr = cx.rect(f);
                        if pics.len() < 2 || k + 1 >= pics.len() {
                            ink.fill(fr, PANEL);
                            continue;
                        }
                        let name = &pics[(index + 1 + k) % pics.len()];
                        match self.well_of(name) {
                            Some(w) => widgets::well(ink, &w, fr, grey),
                            None => ink.fill(fr, Color32::BLACK),
                        }
                    }
                }
                let m = self.mission(id).cloned();
                let n = m.as_ref().map(|m| names::level_name(&m.id, &m.title, &self.strings, None)).unwrap_or_default();
                let tr = cx.rect(&l.title);
                ink.say_in(BIG_TEXT, tr, Align::Min, 0.0, &lay::fit(&n.map, tr.width(), |t| ink.text_w(BIG_TEXT, t)), if locked { DIM } else { TEXT });
                let facts: Vec<String> = std::iter::once(names::sub_line(&n)).chain(brief.iter().flat_map(|b| b.keys_text[1..].iter().cloned())).filter(|t| !t.is_empty()).collect();
                ink.body(cx.rect(&l.facts), NOTE_TEXT, 1, &facts.join("  \u{b7}  "), BODY);
                // Wins: the three medals, the count at each difficulty, dim at none
                let wr = cx.rect(&l.wins);
                let gl = ink.body_galley(NOTE_TEXT, WINS_WORD, DIM, f32::INFINITY);
                let mut x = wr.left();
                cx.p.galley(Pos2::new(x, wr.center().y - gl.size().y / 2.0), gl.clone(), DIM);
                x += gl.size().x + ROW_PAD * u;
                let key = self.level_key(id);
                let wins = self.marks().rewards.wins(&key);
                for (k, w) in wins.iter().enumerate() {
                    let tint = if *w > 0 { Color32::WHITE } else { Color32::from_white_alpha(NONE_TINT) };
                    if let Some(t) = self.medal_tex(&ctx, DIFFICULTY_MEDALS[k]) {
                        let s = t.resolution_vec2() * 2.0 * u;
                        cx.p.image(t.id(), Rect::from_min_size(Pos2::new(x, wr.center().y - s.y / 2.0), s), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
                        x += s.x + GAP * u / 2.0;
                    }
                    ink.say_in(NAME_TEXT, Rect::from_min_max(Pos2::new(x, wr.top()), wr.max), Align::Min, 0.0, &w.to_string(), if *w > 0 { TEXT } else { DIM });
                    x += ink.text_w(NAME_TEXT, &w.to_string()) + ROW_PAD * u;
                }
                self.draw_plan_row(ui, ink, g, set, cx.rect(&l.plan_row));
            }
        }
        if let Some(text) = note.as_ref().filter(|_| pick.is_some()) {
            ink.body(cx.rect(&l.note), NOTE_TEXT, 2, text, ACCENT);
        }
        let ready = note.is_none();
        let locked = pick.is_some() && !ready;
        let mut focus = (self.mpage.zone == Zone::Buttons).then(|| self.mpage.row.unwrap_or(action_items(locked) - 1).min(action_items(locked) - 1));
        let options_word = self.word("CMW_OPTIONS");
        let primary = (!locked).then_some((Action::Confirm, NEXT_WORD, ready));
        let used = widgets::action_row(ink, g, set, ui, egui::Id::new("mission-actions"), cx.rect(&l.action), None, &[(Action::Options, options_word.as_str())], primary, row_acts, &mut focus);
        if self.mpage.zone == Zone::Buttons {
            self.mpage.row = focus;
        }
        match used {
            Some(Action::Options) => out = Out::Options,
            Some(Action::Confirm) => out = self.next_page(),
            _ => {}
        }

        // ---- the roster strip
        let strip = self.opsgear.as_mut().expect("made above").draw_strip(ui, cx, size, Page::Mission);
        self.opsgear.as_mut().expect("made above").strip_auto(strip);
        if let Some(StripOut::Cell(t, p)) = strip {
            self.mpage.from = self.mpage.zone;
            self.mpage.zone = Zone::Bar;
            let team = self.opsgear.as_ref().expect("made above").team_size;
            self.mpage.cell = super::super::focus::cell_at(t, p, team);
        }

        // ---- over the page: the plan list, the right-click menu, the tooltip
        if self.mpage.plan_open {
            self.draw_plan_list(ui, ink, cx.rect(&l.plan_row));
        }
        if let Some((id, at)) = self.mpage.menu.clone() {
            let items = vec![
                MenuItem { label: MENU_PICK.to_string(), act: None, enabled: true },
                MenuItem { label: MENU_PLAY.to_string(), act: Some(Action::Start), enabled: !self.level_locked(&id) },
            ];
            let mut open = true;
            let menu_acts = std::mem::take(&mut self.mpage.menu_acts);
            let picked = widgets::menu(ink, g, set, ui, egui::Id::new("mission-level-menu"), at, MENU_W * u, &items, &menu_acts, &mut open);
            if !open {
                self.mpage.menu = None;
            }
            match picked {
                Some(0) => self.picked = Some(id),
                Some(1) => {
                    self.picked = Some(id);
                    out = self.play_out();
                }
                _ => {}
            }
        } else if let Some((lv, p)) = hovered {
            let lines = vec![(lv.map.clone(), String::new()), (lv.sub.clone(), String::new())];
            let mut body: Vec<String> = difficulties.iter().zip(lv.wins).map(|((_, name), w)| format!("{name}: {w}")).collect();
            body.push(if lv.locked { LOCKED_TIP.to_string() } else { OPEN_TIP.to_string() });
            widgets::tooltip(ink, p + egui::vec2(TIP_AT * u, TIP_AT * u), &lines, &body, Some(MOUSE_TIP));
        }
        out
    }

    /// A row the player picks from (a type, a difficulty, a level): SELECTED with an ACCENT foot when chosen, an
    /// outline under the mouse, the ring when it has the focus
    fn pick_row(&self, ink: &Ink, r: Rect, on: bool, hovered: bool, ring: bool) {
        let u = ink.cx.u;
        // A row to pick from sits on PANEL; the chosen one on SELECTED with its ACCENT foot (spec 4.7; custom-1-unlocked.png)
        if on {
            ink.round(r, RADIUS, SELECTED);
            ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
        } else {
            ink.round(r, RADIUS, PANEL);
            if hovered {
                ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
            }
        }
        if ring {
            ink.ring(r);
        }
    }

    /// The terrorists' trio: the four stepper buttons round the typed field, the slider and the range line
    /// MEN PER TEAM (the team_size setting): "-", the size, "+" (the mouse), the range and the men in all beside them
    fn draw_men(&mut self, ui: &egui::Ui, ink: &Ink, men: &ml::Men) {
        let cx = ink.cx;
        let u = cx.u;
        for (r, word, by) in [(&men.minus, "-", -1), (&men.plus, "+", 1)] {
            let r = cx.rect(r);
            let resp = ui.interact(r, egui::Id::new(("mission-men", word)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            ink.round(r, RADIUS, RAISED);
            if resp.hovered() {
                cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
            }
            ink.say_in(BIG_TEXT, r, Align::Center, 0.0, word, TEXT);
            if resp.clicked() {
                self.commit_typed();
                let to = men_stepped(self.men, by);
                self.set_men(to);
                self.mpage.zone = Zone::Men;
            }
        }
        let f = cx.rect(&men.value);
        ink.round(f, RADIUS, BG);
        cx.p.rect_stroke(f, RADIUS * u, Stroke::new(u.max(1.0), LINE), StrokeKind::Inside);
        ink.say_in(BIG_TEXT, f, Align::Center, 0.0, &self.men.to_string(), TEXT);
        if self.mpage.zone == Zone::Men {
            ink.ring(f);
        }
        let total = self.gear().roster_total();
        // On two lines where one is too short (the row is tall enough for two)
        ink.body(cx.rect(&men.note), SMALL_TEXT, 2, &men_note(total), DIM);
    }

    /// Sets MEN PER TEAM (the team_size setting): the roster's teams take it (men past it leave, named), and it is saved
    /// in the game's settings, which rr reads at its start
    pub(super) fn set_men(&mut self, size: usize) {
        let size = men_stepped(size, 0);
        if size == self.men {
            return;
        }
        // A course's roster is not the custom missions', which the size is for
        if self.mode == Mode::Training {
            self.last = Some("A training course takes four men a team".to_string());
            return;
        }
        self.men = size;
        let og = self.gear();
        let before = og.members();
        og.set_team_size(size);
        // Whoever has no place left is named here too: OPERATORS' own note is not on this page
        if og.members() < before {
            self.last = og.note.clone();
        }
        let Ok(path) = self.config.clone() else { return };
        // Its own line alone, as every other setting is saved: a file that cannot be read is left as it is
        if let Err(e) = crate::config::set_values(&path, &[("team_size", &size.to_string())]) {
            self.last = Some(e);
        }
    }

    fn draw_trio(&mut self, ui: &egui::Ui, ink: &Ink, trio: &ml::Trio, cap: u32, picked: bool) {
        let cx = ink.cx;
        let ctx = cx.ctx.clone();
        let u = cx.u;
        let ring_on = self.mpage.zone == Zone::Terrorists;
        for (button, name, tip) in STEPPERS {
            let r = cx.rect(match button {
                Stepper::Begin => &trio.begin,
                Stepper::Back => &trio.back,
                Stepper::Forward => &trio.forward,
                Stepper::End => &trio.end,
            });
            let resp = ui.interact(r, egui::Id::new(("mission-stepper", name)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            match self.stepper_texture(&ctx, name) {
                Some(t) => {
                    cx.p.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                None => ink.round(r, RADIUS, RAISED),
            }
            let lit = ring_on && self.mpage.lit == Some(button);
            if resp.hovered() {
                cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
            }
            if lit {
                ink.ring(r);
            }
            if resp.hovered() || lit {
                self.foot_tip = Some(self.word(tip));
            }
            if resp.clicked() {
                self.commit_typed();
                self.terrorists = stepped(self.terrorists, button, cap);
                self.mpage.zone = Zone::Terrorists;
                self.mpage.lit = Some(button);
            }
        }
        // The field: the count, or what is being typed with its caret
        let f = cx.rect(&trio.field);
        let resp = ui.interact(f, egui::Id::new("mission-terrorists-field"), Sense::click()).on_hover_cursor(CursorIcon::Text);
        ink.round(f, RADIUS, BG);
        cx.p.rect_stroke(f, RADIUS * u, Stroke::new(u.max(1.0), if self.mpage.typed.is_some() { ACCENT } else { LINE }), StrokeKind::Inside);
        let text = self.mpage.typed.clone().unwrap_or_else(|| self.terrorists.to_string());
        ink.say_in(BIG_TEXT, f, Align::Center, 0.0, &text, TEXT);
        if self.mpage.typed.is_some() {
            let x = f.center().x + ink.text_w(BIG_TEXT, &text) / 2.0 + 2.0 * u;
            ink.fill(Rect::from_min_size(Pos2::new(x, f.top() + GAP * u), egui::vec2((2.0 * u).max(1.0), f.height() - 2.0 * GAP * u)), TEXT);
        }
        if ring_on && self.mpage.lit.is_none() {
            ink.ring(f);
        }
        if resp.clicked() {
            self.mpage.zone = Zone::Terrorists;
            self.mpage.lit = None;
            self.mpage.typed = Some(String::new());
        }
        // The slider: its track and thumb; a click or a drag along it sets the count
        let s = cx.rect(&trio.slider);
        let track = Rect::from_center_size(s.center(), egui::vec2(s.width() - 2.0 * THUMB_R * u, TRACK_H * u));
        let resp = ui.interact(s, egui::Id::new("mission-terrorists-slider"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() || resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.commit_typed();
                self.terrorists = slider_count((p.x - track.left()) / track.width().max(1.0), cap);
                self.mpage.zone = Zone::Terrorists;
            }
        }
        ink.round(track, TAG_RADIUS, LINE);
        let span = cap.saturating_sub(LEAST).max(1) as f32;
        let frac = (self.terrorists.saturating_sub(LEAST) as f32 / span).clamp(0.0, 1.0);
        cx.p.circle_filled(Pos2::new(track.left() + frac * track.width(), track.center().y), THUMB_R * u, if resp.hovered() || resp.dragged() { TEXT } else { BODY });
        let range = if picked { format!("{LEAST} to {cap} for this level") } else { format!("{LEAST} to {cap}") };
        ink.body(cx.rect(&trio.range_text), SMALL_TEXT, 1, &range, DIM);
    }

    /// The PLAN row: the plan chosen, its teams and men and where it comes from, and Change with its key
    fn draw_plan_row(&mut self, ui: &egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, r: Rect) {
        let cx = ink.cx;
        let u = cx.u;
        let resp = ui.interact(r, egui::Id::new("mission-plan-row"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ink.round(r, RADIUS, RAISED);
        if resp.hovered() {
            cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
        }
        let list = self.live_list();
        let chosen = list.get(self.plan_flow.pick).cloned();
        let choice = list.len() > 1;
        let (name, sub) = match chosen {
            Some(e) => {
                let small: String = self.row_small(&e).into_iter().map(|p| p.0).collect();
                (e.name, small)
            }
            None => (READING_PLANS.to_string(), String::new()),
        };
        ink.say_in(NAME_TEXT, r, Align::Min, ROW_PAD * u, &name, TEXT);
        let nx = r.left() + ROW_PAD * u + ink.text_w(NAME_TEXT, &name) + ROW_PAD * u;
        // Change and its key at the row's right end
        let label = input::binding(Action::Y).label;
        let kw = prompts::width(ink, g, set, Action::Y, label);
        let change_w = ink.body_galley(SMALL_TEXT, CHANGE_WORD, BODY, f32::INFINITY).size().x;
        let cx_change = r.right() - ROW_PAD * u - change_w;
        if choice {
            prompts::draw(ink, g, set, Pos2::new(cx_change - GAP * u - kw, r.center().y - prompts::KEYCAP_H * u / 2.0), Action::Y, label, false);
            body_mid(ink, Rect::from_min_max(Pos2::new(cx_change, r.top()), r.max), SMALL_TEXT, CHANGE_WORD, BODY);
        }
        let room = (cx_change - GAP * u - kw - ROW_PAD * u - nx).max(0.0);
        body_mid(ink, Rect::from_min_max(Pos2::new(nx, r.top()), Pos2::new(nx + room, r.bottom())), SMALL_TEXT, &sub, DIM);
        if self.mpage.zone == Zone::Plan && self.ring_on_page() {
            ink.ring(r);
        }
        if resp.clicked() {
            self.mpage.zone = Zone::Plan;
            if self.mpage.plan_open {
                self.mpage.plan_open = false;
            } else {
                self.open_plans();
            }
        }
    }

    /// The plan list over the PLAN row: one row a plan, the chosen one SELECTED, the ring on the cursor
    fn draw_plan_list(&mut self, ui: &egui::Ui, ink: &Ink, row: Rect) {
        let u = ink.cx.u;
        let list: Vec<_> = self.live_list().to_vec();
        let small: Vec<_> = list.iter().map(|e| self.row_small(e)).collect();
        let shown = list.len().min(PLAN_LIST_MOST);
        let h = shown as f32 * PLAN_LIST_ROW * u;
        let area = Rect::from_min_size(Pos2::new(row.left(), row.top() - h - GAP * u), egui::vec2(row.width(), h));
        // The rows follow the ring when it moves; the wheel over the list moves them without it
        let cursor = self.plan_flow.cursor;
        if self.mpage.plan_followed != Some(cursor) {
            self.mpage.plan_followed = Some(cursor);
            self.mpage.plan_first = self.mpage.plan_first.clamp((cursor + 1).saturating_sub(shown), cursor);
        }
        if ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| area.contains(p)) {
            self.mpage.plan_wheel -= ui.input(|i| i.smooth_scroll_delta.y);
            let rows = (self.mpage.plan_wheel / (PLAN_LIST_ROW * u)).trunc();
            self.mpage.plan_wheel -= rows * PLAN_LIST_ROW * u;
            self.mpage.plan_first = self.mpage.plan_first.saturating_add_signed(rows as isize);
        }
        let first = self.mpage.plan_first.min(list.len().saturating_sub(shown));
        self.mpage.plan_first = first;
        crate::launcher::mouse::scrolls(ui.ctx(), area, first > 0, first + shown < list.len());
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("mission-plan-list"));
        let p = ink.cx.ctx.layer_painter(layer);
        let over = Cx { ctx: ink.cx.ctx.clone(), p, u, origin: ink.cx.origin };
        let oink = Ink { cx: &over, face: ink.face };
        over.p.rect_filled(area.expand(GAP * u / 2.0), RADIUS * u, RAISED);
        over.p.rect_stroke(area.expand(GAP * u / 2.0), RADIUS * u, Stroke::new(u.max(1.0), MENU_EDGE), StrokeKind::Inside);
        let mut chosen = None;
        for (k, e) in list.iter().enumerate().skip(first).take(shown) {
            let r = Rect::from_min_size(Pos2::new(area.left(), area.top() + (k - first) as f32 * PLAN_LIST_ROW * u), egui::vec2(area.width(), PLAN_LIST_ROW * u));
            let resp = ui.interact(r, egui::Id::new(("mission-plan-list-row", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if k == self.plan_flow.pick {
                over.p.rect_filled(r, RADIUS * u, SELECTED);
            }
            plan_list_row(&oink, r, &e.name, e.usable(), &small[k]);
            if e.usable() && crate::launcher::mouse::adopts(ui.ctx(), r) {
                self.plan_flow.cursor = k;
            }
            if k == self.plan_flow.cursor {
                oink.ring(r.shrink(GAP * u / 2.0));
            }
            if resp.clicked() && e.usable() {
                chosen = Some(k);
            }
        }
        if let Some(k) = chosen {
            self.plan_flow.cursor = k;
            self.choose_plan(k);
        }
        // A press outside the list and the PLAN row closes it
        let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| !area.expand(GAP * u / 2.0).contains(p) && !row.contains(p)));
        if outside {
            self.mpage.plan_open = false;
        }
    }
}

/// The action row's items: OPTIONS and NEXT; on a locked level OPTIONS alone (the note stands for NEXT)
fn action_items(locked: bool) -> usize {
    if locked { 1 } else { 2 }
}

/// A line of body text in `r`, centred up and down, cut at its right edge
fn body_mid(ink: &Ink, r: Rect, size: f32, text: &str, colour: Color32) {
    let h = ink.body_galley(size, text, colour, f32::INFINITY).size().y;
    ink.body(Rect::from_min_max(Pos2::new(r.left(), r.center().y - h / 2.0), r.max), size, 1, text, colour);
}

/// A plan row's small line, in parts (true: in ACCENT): its teams and men and where it comes from, or why it cannot be
/// used. `saved_as`: the saved plan the draft still is; `over`: the men the roster cannot take
pub(super) fn plan_small(e: &super::super::plan_pick::PlanEntry, saved_as: Option<&str>, over: usize) -> Vec<(String, bool)> {
    let plain = |t: String| (t, false);
    if let Err(why) = &e.plan {
        return vec![plain(format!("cannot be used: {why}"))];
    }
    let mut parts = Vec::new();
    match e.kind {
        Kind::Fresh => return vec![plain("an empty plan".to_string())],
        Kind::Draft => parts.push(plain(format!("{}  \u{b7}  ", saved_as.map_or_else(|| "not saved".to_string(), |n| format!("saved as {n}"))))),
        _ => {}
    }
    parts.push(plain(e.summary()));
    if over > 0 {
        parts.push(plain(", ".to_string()));
        parts.push((format!("{over} will not fit"), true));
    }
    if matches!(e.kind, Kind::Saved | Kind::Last) {
        if let Some(when) = e.modified.map(super::super::plan_pick::date_text) {
            parts.push(plain(format!("  \u{b7}  {when}")));
        }
    }
    parts
}

/// `name`, cut and ended with "..." when wider than `room`
pub(super) fn cut_name(name: &str, room: f32, measure: impl Fn(&str) -> f32) -> String {
    if measure(name) <= room {
        return name.to_string();
    }
    let mut start = name.to_string();
    while !start.is_empty() && measure(&format!("{start}...")) > room {
        start.pop();
    }
    format!("{}...", start.trim_end())
}

/// A plan list's row in `r`, here and in the question on the way out of BRIEFING: the name at the left, the small line
/// at the right end, the name cut before it
pub(super) fn plan_list_row(ink: &Ink, r: Rect, name: &str, usable: bool, small: &[(String, bool)]) {
    let u = ink.cx.u;
    let mut job = egui::text::LayoutJob::default();
    for (text, accent) in small {
        job.append(text, 0.0, egui::TextFormat::simple(ink.body_font(SMALL_TEXT), if *accent { ACCENT } else { DIM }));
    }
    let galley = ink.cx.p.layout_job(job);
    let room = r.width() - 2.0 * ROW_PAD * u - galley.size().x - SPACE[2] * u;
    let name = cut_name(name, room, |t| ink.text_w(NAME_TEXT, t));
    ink.say_in(NAME_TEXT, r, Align::Min, ROW_PAD * u, &name, if usable { TEXT } else { DIM });
    let at = Pos2::new(r.right() - ROW_PAD * u - galley.size().x, r.center().y - galley.size().y / 2.0);
    ink.cx.p.galley(at, galley, DIM);
}

/// The page's own words (the game's string table has none for these)
/// The operatives row's word: the team_size setting's control (an addition)
const MEN_WORD: &str = "MEN PER TEAM";
const FIND_HINT: &str = "Find a level";
const SORT_WORD: &str = "Sort";
const LOCKED_WORD: &str = "LOCKED";
pub(super) const NO_PICTURE: &str = "No picture";
const WINS_WORD: &str = "Wins";
const CHANGE_WORD: &str = "Change";
pub(super) const READING_PLANS: &str = "Reading the plans";
const NEXT_WORD: &str = "NEXT: BRIEFING";
const MENU_PICK: &str = "Pick";
const MENU_PLAY: &str = "Play now";
const LOCKED_TIP: &str = "Locked";
const OPEN_TIP: &str = "Open";
const MOUSE_TIP: &str = "Double-click: next. Right-click: menu.";

#[cfg(test)]
mod tests {
    use super::*;

    fn shape() -> Shape {
        Shape { types: 6, type_at: 2, difficulty_at: 1, terrorists: true, levels: 5, level_at: Some(2), plan: true, buttons: 2, button_at: 1 }
    }

    #[test]
    fn f9_clears_the_first_mask_and_f10_clears_the_second() {
        use egui::Key::*;
        let mut c = Cheats::default();
        for k in [F1, F3, F5, F7] {
            assert_eq!(c.press(k), Cheat::Nothing);
        }
        assert_eq!(c, Cheats { first: 0x1 | 0x100 | 0x10000 | 0x1000000, second: 0 }, "F1 F3 F5 F7 set the first mask's bits");
        for k in [F2, F4, F6, F8] {
            c.press(k);
        }
        assert_eq!(c.second, 0x10 | 0x1000 | 0x100000 | 0x10000000, "F2 F4 F6 F8 set the second mask's bits");
        c.press(F9);
        assert_eq!(c, Cheats { first: 0, second: 0x10 | 0x1000 | 0x100000 | 0x10000000 }, "F9 clears the first alone");
        c.press(F1);
        c.press(F10);
        assert_eq!(c, Cheats { first: 0x1, second: 0 }, "F10 clears the second alone");
    }

    #[test]
    fn f11_and_f12_ask_only_once_their_mask_has_a_bit() {
        use egui::Key::*;
        let mut c = Cheats::default();
        assert_eq!(c.press(F11), Cheat::Nothing);
        assert_eq!(c.press(F12), Cheat::Nothing);
        c.press(F2);
        assert_eq!(c.press(F11), Cheat::Nothing, "a second mask key does not open RATINGS");
        assert_eq!(c.press(F12), Cheat::Unlock);
        c.press(F7);
        assert_eq!(c.press(F11), Cheat::Ratings);
        c.press(F9);
        assert_eq!(c.press(F11), Cheat::Nothing);
    }

    #[test]
    fn the_mask_keys_are_first_presses_without_a_modifier() {
        let key = |key, repeat, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat, modifiers };
        let none = egui::Modifiers::NONE;
        let events = [
            key(egui::Key::F1, false, none),
            key(egui::Key::F2, true, none),
            key(egui::Key::F3, false, egui::Modifiers::CTRL),
            key(egui::Key::A, false, none),
            key(egui::Key::F12, false, none),
            egui::Event::Key { key: egui::Key::F11, physical_key: None, pressed: false, repeat: false, modifiers: none },
        ];
        assert_eq!(cheat_keys(&events), vec![egui::Key::F1, egui::Key::F12]);
    }

    #[test]
    fn left_and_right_go_between_the_columns_and_up_and_down_stay_in_one() {
        let s = shape();
        assert_eq!(moved(Zone::Levels, Dir::Left, &s), Move::To(Zone::Type));
        assert_eq!(moved(Zone::Levels, Dir::Right, &s), Move::To(Zone::Plan));
        assert_eq!(moved(Zone::Levels, Dir::Right, &Shape { plan: false, ..s }), Move::To(Zone::Buttons));
        assert_eq!(moved(Zone::Levels, Dir::Down, &s), Move::Level(1));
        assert_eq!(moved(Zone::Levels, Dir::Up, &s), Move::Level(-1));
        assert_eq!(moved(Zone::Levels, Dir::Down, &Shape { level_at: Some(4), ..s }), Move::To(Zone::Bar), "down from the last level is the bar");
        assert_eq!(moved(Zone::Type, Dir::Right, &s), Move::To(Zone::Levels));
        assert_eq!(moved(Zone::Type, Dir::Down, &s), Move::Type(1));
        assert_eq!(moved(Zone::Type, Dir::Down, &Shape { type_at: 5, ..s }), Move::To(Zone::Difficulty));
        assert_eq!(moved(Zone::Type, Dir::Up, &Shape { type_at: 0, ..s }), Move::Stay);
        assert_eq!(moved(Zone::Difficulty, Dir::Up, &Shape { difficulty_at: 0, ..s }), Move::To(Zone::Type));
        assert_eq!(moved(Zone::Difficulty, Dir::Down, &Shape { difficulty_at: 2, ..s }), Move::To(Zone::Terrorists));
        assert_eq!(moved(Zone::Difficulty, Dir::Down, &Shape { difficulty_at: 2, terrorists: false, ..s }), Move::To(Zone::Men));
        assert_eq!(moved(Zone::Difficulty, Dir::Right, &s), Move::To(Zone::Levels));
        assert_eq!(moved(Zone::Terrorists, Dir::Left, &s), Move::Terrorists(-1), "the d-pad steps the count by one");
        assert_eq!(moved(Zone::Terrorists, Dir::Right, &s), Move::Terrorists(1));
        assert_eq!(moved(Zone::Terrorists, Dir::Up, &s), Move::To(Zone::Difficulty));
        assert_eq!(moved(Zone::Terrorists, Dir::Down, &s), Move::To(Zone::Men));
        assert_eq!(moved(Zone::Plan, Dir::Down, &s), Move::To(Zone::Buttons));
        assert_eq!(moved(Zone::Plan, Dir::Left, &s), Move::To(Zone::Levels));
        assert_eq!(moved(Zone::Buttons, Dir::Left, &s), Move::Button(-1));
        assert_eq!(moved(Zone::Buttons, Dir::Left, &Shape { button_at: 0, ..s }), Move::To(Zone::Levels));
        assert_eq!(moved(Zone::Buttons, Dir::Up, &s), Move::To(Zone::Plan));
        assert_eq!(moved(Zone::Buttons, Dir::Up, &Shape { plan: false, ..s }), Move::To(Zone::Levels));
        assert_eq!(moved(Zone::Buttons, Dir::Down, &s), Move::To(Zone::Bar));
        assert_eq!(moved(Zone::Bar, Dir::Left, &s), Move::Cell(Dir::Left));
    }

    #[test]
    fn the_total_reads_8_at_4_and_24_at_6() {
        assert_eq!(men_note(8), "4 to 6 (Stock: 4) / 8 men in all");
        assert_eq!(men_note(24), "4 to 6 (Stock: 4) / 24 men in all");
        assert_eq!(men_note(crate::shell::roster_page::roster_cap(4, 8)), men_note(8));
        assert_eq!(men_note(crate::shell::roster_page::roster_cap(6, 8)), men_note(24));
        // The steps: one at a time within 4 to 6; X the game's, Y the most
        assert_eq!((men_stepped(4, -1), men_stepped(4, 1), men_stepped(6, 1)), (4, 5, 6));
        let s = shape();
        assert_eq!(moved(Zone::Terrorists, Dir::Down, &s), Move::To(Zone::Men));
        assert_eq!(moved(Zone::Difficulty, Dir::Down, &Shape { difficulty_at: 2, terrorists: false, ..s }), Move::To(Zone::Men));
        assert_eq!(moved(Zone::Men, Dir::Up, &s), Move::To(Zone::Terrorists));
        assert_eq!(moved(Zone::Men, Dir::Up, &Shape { terrorists: false, ..s }), Move::To(Zone::Difficulty));
        assert_eq!(moved(Zone::Men, Dir::Down, &s), Move::To(Zone::Bar));
        assert_eq!((moved(Zone::Men, Dir::Left, &s), moved(Zone::Men, Dir::Right, &s)), (Move::Men(-1), Move::Men(1)));
        assert_eq!(moved(Zone::Men, Dir::Right, &s), Move::Men(1));
    }

    #[test]
    fn the_games_most_terrorists_is_its_settings_else_fifty() {
        use crate::winreg::RegValue;
        let with = |v: RegValue| std::collections::HashMap::from([("MaximumNumberOfTerrorists".to_string(), v)]);
        assert_eq!(global_from(&with(RegValue::Dword(30))), 30, "the install's own most");
        assert_eq!(global_from(&with(RegValue::Str("40".to_string()))), 40);
        assert_eq!(global_from(&std::collections::HashMap::new()), GLOBAL_TERRORISTS, "none set: the game's own default");
    }

    #[test]
    fn the_steppers_go_to_the_least_one_less_one_more_and_the_cap() {
        assert_eq!(stepped(12, Stepper::Begin, 30), LEAST);
        assert_eq!(stepped(12, Stepper::Back, 30), 11);
        assert_eq!(stepped(LEAST, Stepper::Back, 30), LEAST, "never under the least");
        assert_eq!(stepped(12, Stepper::Forward, 30), 13);
        assert_eq!(stepped(30, Stepper::Forward, 30), 30, "never over the cap");
        assert_eq!(stepped(12, Stepper::End, 30), 30);
    }

    #[test]
    fn typed_terrorists_are_clamped_on_leaving_the_field() {
        assert_eq!(typed_count("99", 30), 30, "more than the cap is the cap");
        assert_eq!(typed_count("", 30), LEAST, "nothing typed is the least");
        assert_eq!(typed_count("0", 30), LEAST);
        assert_eq!(typed_count("12", 30), 12);
        assert_eq!(typed_count("99999999999999999999", 30), 30, "a number too long for any count is the cap");
    }

    #[test]
    fn the_slider_runs_from_the_least_to_the_cap() {
        assert_eq!(slider_count(0.0, 30), LEAST);
        assert_eq!(slider_count(1.0, 30), 30);
        assert_eq!(slider_count(2.0, 30), 30);
        assert_eq!(slider_count(0.5, 31), 16);
    }

    #[test]
    fn a_type_with_no_levels_says_so_and_a_find_with_no_match_says_so() {
        assert_eq!(list_note(0, 0), Some(NO_LEVELS));
        assert_eq!(list_note(5, 0), Some(NO_MATCH));
        assert_eq!(list_note(5, 2), None);
    }

    #[test]
    fn the_list_scrolls_only_as_far_as_the_picked_row_needs() {
        assert_eq!(follow(0.0, 0, 68.0, 64.0, 300.0), 0.0);
        assert_eq!(follow(0.0, 10, 68.0, 64.0, 300.0), 10.0 * 68.0 + 64.0 - 300.0, "down: the row's foot at the window's foot");
        assert_eq!(follow(500.0, 2, 68.0, 64.0, 300.0), 136.0, "up: the row's top at the window's top");
        assert_eq!(follow(100.0, 3, 68.0, 64.0, 300.0), 100.0, "a row in view moves nothing");
    }

    fn pics(n: usize) -> Vec<String> {
        (0..n).map(|k| format!("p{k}")).collect()
    }

    #[test]
    fn a_pick_shows_the_second_picture_first_and_the_cycle_steps_every_tick_with_a_fade() {
        let mut p = Preview::default();
        p.pick("A", &pics(3), 10.0);
        assert_eq!(p.index, 1, "reset, then stepped once: picture 1 first");
        p.tick(&pics(3), 10.0 + TICK as f64 - 0.01);
        assert_eq!(p.index, 1);
        p.tick(&pics(3), 10.0 + TICK as f64);
        assert_eq!(p.index, 2);
        assert_eq!(p.fading.as_ref().map(|(n, _)| n.as_str()), Some("p1"), "the picture before fades out");
        assert!((p.alpha(10.0 + TICK as f64 + FADE as f64 / 2.0) - 0.5).abs() < 1e-3);
        assert_eq!(p.alpha(10.0 + TICK as f64 + FADE as f64), 1.0);
        p.tick(&pics(3), 10.0 + 2.0 * TICK as f64);
        assert_eq!(p.index, 0, "back to the first after the last");
        let mut one = Preview::default();
        one.pick("B", &pics(1), 0.0);
        assert_eq!(one.index, 0, "one picture: that one");
        let mut none = Preview::default();
        none.pick("C", &[], 0.0);
        assert_eq!(none.index, 0);
        // Another pick keeps the timer going and fades from the picture shown
        let mut p2 = Preview::default();
        p2.pick("A", &pics(3), 0.0);
        let due = p2.next_at;
        p2.pick("B", &["q0".to_string(), "q1".to_string()], 1.0);
        assert_eq!(p2.next_at, due, "a pick does not restart the timer");
        assert_eq!(p2.fading.as_ref().map(|(n, _)| n.as_str()), Some("p1"));
        assert_eq!(p2.index, 1);
    }
}
