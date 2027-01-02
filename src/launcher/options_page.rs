//! The launcher's OPTIONS page, which HOME's OPTIONS, the O key and every page's OPTIONS prompt open: the groups on the
//! left (the seven pages of added settings, START, CROSSHAIR, CONTROLS, MODS, LIBRARY, then the game's), the chosen group's settings on the right, a row each with
//! its words and its control (OFF / ON, a choice, a number). A row whose value is not Stock says CHANGED, the foot
//! names the Stock value and Y sets it back; every change is saved at once. Up and down move in a column, Right goes
//! from the groups to the rows and Left back, LB and RB step the groups from anywhere, A changes the row (on a number
//! it takes the value: Left and Right step it, A lets go), B goes back to the page OPTIONS was opened from. The mouse
//! clicks a group, a row, a control's part, drags a number's track; the foot's prompts click too.

use super::super::hud_frames;
use super::find;
use super::hud_page;
use crate::shell::pages::{HudLook, LOOKS};
use eframe::egui::{self, Align, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};

use super::super::bitmap_text::Typeface;
use super::super::draw::{Cx, Ink};
use super::super::flow::Screen;
use super::super::focus::{Action, Dir};
use super::super::input;
use super::super::ops_gear;
use super::super::ops_layout as lay;
use super::super::prompts::{self, Glyphs};
use super::super::settings::{self, Kind, Row, Store, Value};
use super::super::tokens::{ACCENT, BG, BODY, DIM, LINE, PANEL, RADIUS, RAISED, SELECTED, TEXT};
use super::super::widgets;
use crate::mission::Difficulty;

/// The page's two columns: the groups, the chosen group's rows
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    #[default]
    Groups,
    Rows,
    /// CROSSHAIR's own column (`crosshair_page`)
    Crosshair,
    /// MODS' two lists (`mods_group`)
    Mods,
    /// LIBRARY's rows (`mods_group`)
    Library,
    /// HUD's three look pictures (`hud_page`)
    Looks,
}

/// The page's own state; made again each time OPTIONS is entered
#[derive(Debug, Default)]
pub struct State {
    pub zone: Zone,
    /// The HUD look in use, by its place
    pub look: usize,
    /// FIND, while it is open
    pub(super) find: Option<find::Find>,
    /// The row with the ring (in the Rows zone)
    pub row: usize,
    /// A number's row holds the pad and the arrows: Left and Right step its value
    pub adjusting: bool,
    /// What went wrong saving the last change
    pub note: Option<String>,
    /// Where the last frame drew the groups, the rows, each row's control parts with the value each sets, each
    /// number's track
    pub group_rects: Vec<Rect>,
    pub row_rects: Vec<Rect>,
    pub controls: Vec<Vec<(Rect, Value)>>,
    pub tracks: Vec<Option<Rect>>,
    /// The crosshair's maker is open: every action in the crosshair's zone is its own (LB RB its tabs, B closes it)
    pub hold: bool,
    /// The first row drawn: a group with more rows than the page holds scrolls to keep the ring's row in view
    pub first: usize,
    /// How far the rows are scrolled, in points, as the scroll bar keeps it
    pub slide: f32,
    /// How many groups the page has (the launcher's, then the game's pages); none set: the launcher's
    pub groups: usize,
    /// The first group listed, how far the list is scrolled as its bar keeps it, and the group it last followed: a
    /// list longer than the page scrolls to keep the chosen group in view
    pub group_first: usize,
    pub group_slide: f32,
    pub group_followed: Option<usize>,
    /// A number being typed into a row's value box: the row's setting and the text so far. By name: in FIND the
    /// rows are not the page's, and they change with what is searched
    pub typing: Option<(&'static str, String)>,
}

/// What an action asks of the launcher
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Stay,
    Back,
    Home,
    Group(usize),
    Set(usize, Value),
    Reset(usize),
    /// An action row's A: what it does (`run_setting`)
    Run(usize),
    /// A HUD look picked, and the one in use put back to its own values
    Look(usize),
    Restore,
    /// FIND opened, closed, and a found row shown on its page
    Find,
    FindClose,
    FindShow(usize),
    /// An action with the ring in CROSSHAIR's column, and what a click there asked
    Crosshair(Action),
    X(super::crosshair_page::XOut),
    /// An action with the ring in MODS' lists, in LIBRARY
    Mods(Action),
    Library(Action),
}

/// The action `a` on FIND's list of `rows` (the keyboard types there: F1 is its X, Delete its Y)
fn act_find(st: &mut State, a: Action, rows: &[Row]) -> Out {
    let last = rows.len().saturating_sub(1);
    st.row = st.row.min(last);
    match a {
        Action::Back if st.adjusting => st.adjusting = false,
        Action::Back => return Out::FindClose,
        Action::X | Action::Help if !rows.is_empty() => return Out::FindShow(st.row),
        Action::Move(Dir::Up) => {
            st.adjusting = false;
            st.row = st.row.saturating_sub(1);
        }
        Action::Move(Dir::Down) => {
            st.adjusting = false;
            st.row = (st.row + 1).min(last);
        }
        Action::Scroll(v) if !st.adjusting => st.row = if v < 0.0 { st.row.saturating_sub(1) } else { (st.row + 1).min(last) },
        Action::Move(d @ (Dir::Left | Dir::Right)) if st.adjusting => {
            if let Some(v) = rows.get(st.row).and_then(|r| r.stepped(d == Dir::Right)) {
                return Out::Set(st.row, v);
            }
        }
        Action::Confirm => match rows.get(st.row) {
            Some(r) if r.inert => st.note = Some(r.help.clone()),
            Some(r) if matches!(r.kind, Kind::Range { .. }) || r.long() => st.adjusting = !st.adjusting,
            Some(r) => {
                if let Some(v) = r.stepped(true) {
                    return Out::Set(st.row, v);
                }
            }
            None => {}
        },
        Action::Y | Action::Remove if rows.get(st.row).is_some_and(Row::changed) => return Out::Reset(st.row),
        _ => {}
    }
    Out::Stay
}

/// The action `a` on the page showing `group` with its `rows`
pub fn act(st: &mut State, group: usize, a: Action, rows: &[Row]) -> Out {
    let last_group = st.groups.max(settings::GROUPS.len()) - 1;
    st.row = st.row.min(rows.len().saturating_sub(1));
    if st.hold && st.zone == Zone::Crosshair {
        return Out::Crosshair(a);
    }
    match (st.zone, a) {
        (Zone::Groups | Zone::Rows | Zone::Looks, Action::X | Action::Find) => return Out::Find,
        (_, Action::LB) if group > 0 => return Out::Group(group - 1),
        (_, Action::RB) if group < last_group => return Out::Group(group + 1),
        (_, Action::Back) if st.adjusting => st.adjusting = false,
        (_, Action::Back) => return Out::Back,
        (Zone::Crosshair, a) => return Out::Crosshair(a),
        (Zone::Mods, a) => return Out::Mods(a),
        (Zone::Library, a) => return Out::Library(a),
        (Zone::Groups, Action::Move(Dir::Right) | Action::Confirm) if group == settings::HUD => st.zone = Zone::Looks,
        (Zone::Looks, Action::Move(Dir::Left)) if st.look == 0 => st.zone = Zone::Groups,
        (Zone::Looks, Action::Move(Dir::Left)) => return Out::Look(st.look - 1),
        (Zone::Looks, Action::Move(Dir::Right)) if st.look + 1 < LOOKS.len() => return Out::Look(st.look + 1),
        (Zone::Looks, Action::Confirm) => return Out::Look((st.look + 1) % LOOKS.len()),
        (Zone::Looks, Action::Move(Dir::Down)) if !rows.is_empty() => {
            st.zone = Zone::Rows;
            st.row = 0;
        }
        (Zone::Looks, Action::Y) => return Out::Restore,
        (Zone::Rows, Action::Move(Dir::Up)) if group == settings::HUD && st.row == 0 => st.zone = Zone::Looks,
        (Zone::Groups, Action::Move(Dir::Right) | Action::Confirm) if group == settings::CROSSHAIR => st.zone = Zone::Crosshair,
        (Zone::Groups, Action::Move(Dir::Right) | Action::Confirm) if group == settings::MODS => st.zone = Zone::Mods,
        (Zone::Groups, Action::Move(Dir::Right) | Action::Confirm) if group == settings::LIBRARY => st.zone = Zone::Library,
        // MODS: Up from its first row goes back to the mods over the rows
        (Zone::Rows, Action::Move(Dir::Up)) if group == settings::MODS && st.row == 0 => st.zone = Zone::Mods,
        (Zone::Groups, Action::Move(Dir::Up)) if group > 0 => return Out::Group(group - 1),
        (Zone::Groups, Action::Move(Dir::Down)) if group < last_group => return Out::Group(group + 1),
        (Zone::Groups, Action::Move(Dir::Right) | Action::Confirm) if !rows.is_empty() => {
            st.zone = Zone::Rows;
            st.row = 0;
        }
        (Zone::Rows, Action::Move(Dir::Up)) => {
            st.adjusting = false;
            st.row = st.row.saturating_sub(1);
        }
        (Zone::Rows, Action::Move(Dir::Down)) => {
            st.adjusting = false;
            st.row = (st.row + 1).min(rows.len().saturating_sub(1));
        }
        (Zone::Rows, Action::Move(d @ (Dir::Left | Dir::Right))) if st.adjusting => {
            if let Some(v) = rows.get(st.row).and_then(|r| r.stepped(d == Dir::Right)) {
                return Out::Set(st.row, v);
            }
        }
        (Zone::Rows, Action::Move(Dir::Left)) => st.zone = Zone::Groups,
        // The right stick and Page Up / Page Down move the ring a row at a time; the rows scroll with it
        (Zone::Rows, Action::Scroll(v)) if !st.adjusting => {
            st.row = if v < 0.0 { st.row.saturating_sub(1) } else { (st.row + 1).min(rows.len().saturating_sub(1)) };
        }
        (Zone::Rows, Action::Confirm) => match rows.get(st.row) {
            // A greyed row: the foot says why it does not change
            // A greyed row: the foot says why it does not change (its own reason)
            Some(r) if r.inert => st.note = Some(r.help.clone()),
            Some(r) if matches!(r.kind, Kind::Range { .. }) || r.long() => st.adjusting = !st.adjusting,
            Some(r) if r.kind == Kind::Action => return Out::Run(st.row),
            Some(r) => {
                if let Some(v) = r.stepped(true) {
                    return Out::Set(st.row, v);
                }
            }
            None => {}
        },
        (Zone::Rows, Action::Y) if rows.get(st.row).is_some_and(Row::changed) => return Out::Reset(st.row),
        _ => {}
    }
    Out::Stay
}

/// The foot's words while the crosshair's maker is open
const MAKER_TAB: &str = "Tab";
const MAKER_SAVED: &str = "Saved crosshair";
const MAKER_USE: &str = "Use it";
const MAKER_BACK: &str = "Custom";
/// The page's word sizes (the game's font): the header's words, a group's name, the group's title, a row's title, a
/// control's words, the CHANGED tag
const TAB_TEXT: u32 = 18;
const GROUP_TEXT: u32 = 16;
const TITLE_TEXT: u32 = 22;
pub(super) const ROW_TEXT: u32 = 16;
pub(super) const CONTROL_TEXT: u32 = 14;
const TAG_TEXT: u32 = 10;
/// Body sizes (egui's font): the header's note, a row's help, the group's line, the foot
const NOTE_TEXT: f32 = 14.0;
pub(super) const HELP_TEXT: f32 = 14.0;
const LEAD_TEXT: f32 = 16.0;
/// Where things are, in units (4.4 of the launcher flow): the header's height, the groups' column (its left, width,
/// first row, row height and gap), the rows' column (its left, the title's band, the first row, row height and gap,
/// the words' inset, the help's width and lines), a control's height, a toggle's half, a segment's inset and gap, a
/// number's track and value widths and the knob, the chosen part's accent foot, the CHANGED tag's inset, the foot's
/// height, the gap under the groups to their prompts, the space between the prompts
const HEADER_H: f32 = 72.0;
const GROUPS_X: f32 = 32.0;
const GROUPS_W: f32 = 320.0;
const GROUPS_TOP: f32 = 112.0;
const GROUP_H: f32 = 48.0;
const GROUP_GAP: f32 = 4.0;
const ROWS_X: f32 = 376.0;
const TITLE_TOP: f32 = 96.0;
const TITLE_H: f32 = 32.0;
pub(super) const ROWS_TOP: f32 = 144.0;
pub(super) const ROW_H: f32 = 92.0;
pub(super) const ROW_GAP: f32 = 8.0;
pub(super) const INSET: f32 = 20.0;
pub(super) const TITLE_Y: f32 = 18.0;
pub(super) const HELP_Y: f32 = 44.0;
const HELP_W: f32 = 760.0;
const HELP_LINES: usize = 2;
pub(super) const CONTROL_H: f32 = 36.0;
pub(super) const TOGGLE_W: f32 = 88.0;
const SEGMENT_PAD: f32 = 20.0;
const SEGMENT_GAP: f32 = 4.0;
const TRACK_W: f32 = 280.0;
const VALUE_W: f32 = 88.0;
const KNOB: f32 = 6.0;
pub(super) const FOOT: f32 = 3.0;
const TAG_PAD: f32 = 4.0;
const FOOT_H: f32 = 56.0;
const UNDER_GROUPS: f32 = 16.0;
/// The space between the launcher's groups and the game's pages
const GAME_GAP: f32 = 16.0;
const PROMPT_GAP: f32 = 8.0;
/// The rows' scroll bar, in the margin at their right, and its gap from them
const BAR_GAP: f32 = 8.0;
const BAR_W: f32 = 8.0;
const ITEM_GAP: f32 = 32.0;

/// What "Game controls" starts rr on: its menus' options window, on its controller page (`joystick`, the page the
/// game's menus name OMW_JOYSTICK), until the game's REMAP KEYS has a page of its own
pub const GAME_CONTROLS: &str = "options:joystick";

/// Our words on the page (the launcher's own; the header word is the game's MMW_OPTIONS)
const HOME_WORD: &str = "HOME";
const SAVED: &str = "Saved as you change them";
const GROUP_KEYS: &str = "Previous / next group";
pub(super) const CHANGE: &str = "Change";
const SET_BACK: &str = "Back to Stock";
const SET_BACK_STOCK: &str = "Back to stock";
const GROUP: &str = "Group";
const BACK_HOME: &str = "Home";
const BACK: &str = "Back";
const CHANGED: &str = "CHANGED";
const OPEN: &str = "OPEN";
const APPLIES: &str = "A change applies at the next mission start.";
const NOT_USED_TAG: &str = "NOT USED";
const NOT_SAVED: &str = "not saved, the setting stays as it was";
const NOT_A_NUMBER: &str = "not a number, nothing changed";
/// The game's DETAIL LEVEL list, which writes its preset each time it is picked
const DETAIL_LEVEL: &str = "detail_level";
const NEXT_LOOK: &str = "Next look";
const FIND: &str = "FIND";
const FIND_PROMPT: &str = "Find";
const SHOW_ON_PAGE: &str = "Show on its page";
const LETTER: &str = "Letter";
const CLOSE: &str = "Close";
/// FIND's box, in units: its height, the caret's inset and the gap to the rows (par+: launcher_options)
const FIND_H: f32 = 48.0;
const FIND_CARET: f32 = 14.0;
const FIND_GAP: f32 = 16.0;
const BACK_TO_LOOK: &str = "Back to this look";
/// HUD's look pictures, in units: their lefts, top and size, the picture's inset in one and its size, the inset of
/// the name and the line under it and their places, and where the rows start below (par+: hud_style)
const LOOK_X: [f32; 3] = [376.0, 879.0, 1382.0];
const LOOK_Y: f32 = 144.0;
const LOOK_SIZE: [f32; 2] = [486.0, 333.0];
const LOOK_INSET: f32 = 4.0;
const LOOK_PICTURE: [f32; 2] = [478.0, 269.0];
const LOOK_TEXT_X: f32 = 16.0;
const LOOK_NAME_Y: f32 = 282.0;
const LOOK_LINE_Y: f32 = 307.0;
const LOOK_ROWS_TOP: f32 = 493.0;
/// Starting a team the plan has no start for: changes which plans are greyed or offered
const FREE_START: &str = "launcher_free_start";
const MAP_PLANS: &str = "map_plans";
/// The key table's column words
const TABLE_HEADS: [&str; 4] = ["ACTION", "PAD", "KEYBOARD", "MOUSE"];

impl super::Launcher {
    /// The rows of OPTIONS' group `group`, at the values the launcher's options and rr's config hold now
    pub(super) fn setting_rows(&self, group: usize) -> Vec<Row> {
        if group >= settings::GROUPS.len() {
            return self.game_groups().into_iter().nth(group - settings::GROUPS.len()).map(|(_, rows)| rows).unwrap_or_default();
        }
        if group == settings::HUD {
            return self.hud_rows();
        }
        if group < settings::PAGE_GROUPS {
            return self.page_rows(group);
        }
        let config = self.config.clone();
        let mut rows = settings::group_rows(group, &self.options, &|name| crate::config::saved_value(&config, name));
        // MODS' rows are the game's boxes, in its words: their keys made words, and when a change applies
        if group == settings::MODS {
            for (which, r) in rows.iter_mut().enumerate() {
                r.title_key_or_text = self.word(&r.title_key_or_text);
                let tip = self.word(&r.help);
                let stop = if tip.ends_with(['.', '!', '?']) { "" } else { "." };
                r.help = format!("{tip}{stop} {APPLIES}");
                // A box no active mod has the list for is greyed, as rr's page greys it
                if !self.mods_supplied(which) {
                    r.inert = true;
                    r.help = super::mods_group::NO_LIST.to_string();
                }
            }
        }
        rows
    }

    /// A choice's word as the page shows it: Stock, or the game's name of the difficulty
    fn choice_label(&self, word: &str) -> String {
        match word {
            super::super::options::STOCK => return "Stock".to_string(),
            "auto" => return "Auto".to_string(),
            "xbox" => return "Xbox".to_string(),
            "playstation" => return "PlayStation".to_string(),
            "keys" => return "Keyboard".to_string(),
            _ => {}
        }
        Difficulty::parse(word).map_or_else(|| word.to_string(), |d| self.difficulty_name(d))
    }

    /// A value as the foot and the controls say it
    fn value_label(&self, row: &Row, v: &Value) -> String {
        match v {
            Value::Bool(b) => if *b { "On" } else { "Off" }.to_string(),
            Value::Word(w) => match (&row.kind, row.labels.is_empty()) {
                (Kind::Choice(words), false) => words.iter().position(|x| x == w).and_then(|k| row.labels.get(k)).cloned().unwrap_or_else(|| w.clone()),
                _ => self.choice_label(w),
            },
            Value::Num(n) => settings::shown_number(row, *n),
        }
    }

    /// Sets the row's value to `v` and keeps it at once (the launcher's file, or rr's config read again first); a value
    /// the row already holds writes nothing
    pub(super) fn apply_setting(&mut self, row: &Row, v: Value) {
        let mut r = row.clone();
        // DETAIL LEVEL picked again writes its preset again, as the game's list does
        if r.set(v).is_err() || (r.value() == row.value() && row.key != DETAIL_LEVEL) {
            return;
        }
        self.opage.note = None;
        let saved = match r.store {
            Store::Launcher => {
                let before = self.options;
                if settings::apply_launcher(&mut self.options, &r) {
                    // Not kept: the row goes back to what the file holds, and the foot says so
                    let kept = self.options_file().map_or(Ok(()), |p| super::super::options::save(&p, &self.options));
                    match kept {
                        Ok(()) => true,
                        Err(e) => {
                            self.options = before;
                            self.opage.note = Some(format!("{}: {NOT_SAVED} ({e}).", r.title_key_or_text));
                            false
                        }
                    }
                } else {
                    false
                }
            }
            Store::Rr(_) => {
                let result = self.config.clone().and_then(|p| settings::write_row(&p, row, &r.value()));
                match result {
                    Err(e) => {
                        self.opage.note = Some(e);
                        false
                    }
                    Ok(_) => {
                        // A DISABLE DEFAULT box: the kit lists change with it
                        if crate::shell::mods_page::BOX_CVARS.contains(&row.key) {
                            self.mods_reread();
                        }
                        // MENU MUSIC and its volume: the launcher's own music follows at once
                        self.menu_music = super::menu_music_level(&self.config);
                        true
                    }
                }
            }
        };
        if saved && row.key == "pad_pointer" {
            self.pad_pointer = r.value() == settings::Value::Bool(true);
        }
        if saved && (r.key == FREE_START || matches!(r.store, Store::Rr(FREE_START | MAP_PLANS))) {
            self.plan_flow.mark_stale();
            self.plan_failed = None;
        }
    }

    /// Takes the number typed into a row's value box: held in the row's range, as A and the arrows hold it; text that
    /// is no number changes nothing and the foot says so
    pub(super) fn options_take_typed(&mut self) {
        let Some((key, text)) = self.opage.typing.take() else { return };
        let Screen::Options(group) = self.screen else { return };
        let rows = match self.opage.find.as_ref().map(|f| f.text.clone()) {
            Some(query) => self.found(&query).into_iter().map(|f| f.row).collect(),
            None => self.setting_rows(group),
        };
        let Some(row) = rows.into_iter().find(|r| r.key == key) else { return };
        // The box left as it was filled (a shape or a strength by name is no number)
        if matches!(row.value(), Value::Num(n) if settings::shown_number(&row, n) == text) {
            return;
        }
        match settings::typed_number(&row, &text) {
            Some(n) => self.apply_setting(&row, Value::Num(n)),
            None => self.opage.note = Some(format!("{}: {NOT_A_NUMBER}", text.trim())),
        }
    }

    /// "Game controls": rr on its own options window at its controller page, with the launcher's start options
    pub(super) fn play_game_controls(&mut self, ctx: &egui::Context) {
        let spec = super::super::run::LaunchSpec { shell_return: Some(GAME_CONTROLS.to_string()), game_dir: self.game_dir.clone(), fullscreen: self.options.fullscreen, exit_after: self.options.return_to_launcher, ..Default::default() };
        self.launch(ctx, spec, None, None);
    }

    /// What OPTIONS' proof state asks: `key` puts the ring on that row of the group shown, `key=word` also sets it (in
    /// memory only: a proof picture writes none of the player's files)
    fn options_proof(&mut self, group: usize, state: &str) {
        // `controls`: CONTROLS with the ring on its first row; `crosshair[:SET]`: CROSSHAIR with the ring in its column
        // (on SET)
        // `game[:N[:R]]`: the game's page N (from 0) with the ring on its row R (its first)
        if let Some(rest) = state.strip_prefix("game") {
            let mut at = rest.split(':').skip(1).map(|n| n.parse::<usize>().unwrap_or(0));
            self.screen = Screen::Options(settings::GROUPS.len() + at.next().unwrap_or(0));
            self.opage.zone = Zone::Rows;
            self.opage.row = at.next().unwrap_or(0);
            return;
        }
        // `find[:TEXT]`: FIND open with TEXT typed
        if let Some(rest) = state.strip_prefix("find") {
            let text = rest.strip_prefix(':').unwrap_or("").to_string();
            self.opage.find = Some(find::Find { text, back: Default::default() });
            self.opage.zone = Zone::Rows;
            return;
        }
        if state == "controls" {
            self.screen = Screen::Options(settings::CONTROLS);
            self.opage.zone = Zone::Rows;
            self.opage.row = 0;
            return;
        }
        // `mods[:help]`: MODS with the ring on ACTIVE's first mod (its contents shown); `library[:typing]`: LIBRARY with
        // the ring on the game folder (its typed field open)
        if let Some(rest) = state.strip_prefix("mods") {
            self.screen = Screen::Options(settings::MODS);
            self.opage.zone = Zone::Mods;
            self.modsg.list = 1;
            if rest == ":help" {
                self.mods_act(Action::Help);
            }
            return;
        }
        if let Some(rest) = state.strip_prefix("library") {
            self.screen = Screen::Options(settings::LIBRARY);
            self.opage.zone = Zone::Library;
            if rest == ":typing" {
                self.library_type();
            }
            return;
        }
        if let Some(rest) = state.strip_prefix("crosshair") {
            self.screen = Screen::Options(settings::CROSSHAIR);
            self.opage.zone = Zone::Crosshair;
            if let Some(set) = rest.strip_prefix(':') {
                self.focus_set = Some(set.to_string());
            }
            return;
        }
        let (key, word) = match state.split_once('=') {
            Some((k, w)) => (k, Some(w)),
            None => (state, None),
        };
        let rows = self.setting_rows(group);
        let Some(at) = rows.iter().position(|r| r.key == key) else { return };
        self.opage.zone = Zone::Rows;
        self.opage.row = at;
        if let (Some(w), Store::Launcher) = (word, rows[at].store) {
            self.options.set_word(key, w);
        }
    }

    /// The OPTIONS page: its keys, pad and mouse, then its draw
    pub(super) fn options_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: Vec<Action>) {
        self.game_menus_load();
        let groups = self.group_names().len();
        self.opage.groups = groups;
        let mut group = match self.screen {
            Screen::Options(g) => g.min(groups - 1),
            _ => return,
        };
        // A page of added settings and a game group ask rr for its settings, and do not wait for them
        if group < settings::PAGE_GROUPS || group >= settings::GROUPS.len() {
            self.game_probe(ctx);
        }
        if group == settings::MODS {
            self.mods_refresh_if_changed();
        }
        // The crosshair page's backgrounds turned off anywhere: what is being taken stops
        if !self.options.crosshair_frames {
            self.crosshair_frames_off();
        }
        if let Some(s) = self.state_proof.take() {
            self.options_proof(group, &s);
            if let Screen::Options(g) = self.screen {
                group = g;
            }
        }
        let mut acts = pad;
        // The maker's on-screen keys take the keyboard's typing themselves
        let keys_open = self.xpage.maker.as_ref().is_some_and(|m| m.keys.is_some());
        if let Some(find) = self.opage.find.as_mut().filter(|_| self.opage.typing.is_none()) {
            // FIND's box takes the letters, but not while a number is typed into a row; only the keys that type none keep their jobs
            let events = ctx.input(|i| i.events.clone());
            let before = find.text.len();
            for e in &events {
                match e {
                    egui::Event::Text(t) => find.text.push_str(t),
                    egui::Event::Key { key: egui::Key::Backspace, pressed: true, .. } => {
                        find.text.pop();
                    }
                    _ => {}
                }
            }
            if find.text.len() != before {
                (self.opage.row, self.opage.first, self.opage.adjusting) = (0, 0, false);
            }
            use egui::Key as K;
            let named: Vec<egui::Event> = events.into_iter().filter(|e| matches!(e, egui::Event::Key { key: K::Escape | K::Enter | K::ArrowUp | K::ArrowDown | K::ArrowLeft | K::ArrowRight | K::PageUp | K::PageDown | K::F1 | K::Delete, .. })).collect();
            acts.extend(input::key_actions(&named));
        } else if !ops_gear::typing(ctx) && !self.typed_before && !keys_open {
            acts.extend(ctx.input(|i| input::key_actions(&i.events)));
        }
        let mut outs = Vec::new();
        // The mod contents shown over the page take the frame's actions; so does the typed game folder (A takes it, B
        // closes it)
        let mut help_acts = Vec::new();
        for a in acts {
            if self.modsg.help.is_some() {
                help_acts.push(a);
                continue;
            }
            if self.opage.typing.is_some() {
                match a {
                    Action::Back => self.opage.typing = None,
                    Action::Confirm => self.options_take_typed(),
                    _ => {}
                }
                continue;
            }
            if self.libg.typed.is_some() {
                match a {
                    Action::Back => self.libg.typed = None,
                    Action::Confirm => self.library_take_typed(),
                    _ => {}
                }
                continue;
            }
            self.opage.hold = self.xpage.maker.is_some();
            if group == settings::HUD {
                self.opage.look = LOOKS.iter().position(|l| *l == self.hud_look()).unwrap_or(0);
            }
            let o = match self.opage.find.as_ref().map(|f| f.text.clone()) {
                Some(text) => {
                    let found = self.found(&text);
                    match a {
                        Action::LB | Action::RB => {
                            self.opage.adjusting = false;
                            self.opage.row = find::next_letter(&found, self.opage.row, a == Action::RB);
                            Out::Stay
                        }
                        _ => act_find(&mut self.opage, a, &found.into_iter().map(|f| f.row).collect::<Vec<_>>()),
                    }
                }
                None => {
                    let rows = self.setting_rows(group);
                    act(&mut self.opage, group, a, &rows)
                }
            };
            if let Out::Group(g) = o {
                group = g;
            }
            let opens_find = o == Out::Find;
            outs.push(o);
            if !self.options_out(ctx, outs.last().cloned().unwrap_or(Out::Stay)) {
                return;
            }
            self.disarm_page_back(group);
            // What else was pressed in this frame was typed at FIND's box, not at the row its ring came to
            if opens_find {
                break;
            }
        }
        if group == settings::HUD {
            self.read_game_window(ctx);
            self.hud_frames(ctx);
        }
        let addons = crate::portable::addons_of(&self.rr);
        let set = self.prompt_set();
        let face = self.face.take().unwrap_or_else(|| Typeface::new(self.dp.clone()));
        let mut glyphs = self.glyphs.take().unwrap_or_else(|| Glyphs::new(&addons));
        let size = ctx.content_rect().size();
        let (rows, tags) = match self.opage.find.as_ref().map(|f| f.text.clone()) {
            Some(text) => self.found(&text).into_iter().map(|f| (f.row, f.page)).unzip(),
            None => (self.setting_rows(group), Vec::new()),
        };
        let clicked = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show_inside(root, |ui| {
                let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit([size.x, size.y]), origin: ui.max_rect().min.to_vec2() };
                let ink = Ink { cx: &cx, face: &face };
                let outs = self.options_draw(ui, &ink, &mut glyphs, set, group, (&rows, &tags));
                if let Some(mut h) = self.modsg.help.take() {
                    if h.show(&ink, &mut glyphs, set, ui, &help_acts) {
                        self.modsg.help = Some(h);
                    }
                }
                outs
            })
            .inner;
        self.face = Some(face);
        self.glyphs = Some(glyphs);
        for o in clicked {
            if !self.options_out(ctx, o) {
                return;
            }
            self.disarm_page_back(group);
        }
    }

    /// Leaving SET THIS PAGE BACK takes its question away
    fn disarm_page_back(&mut self, group: usize) {
        let on_it = self.opage.zone == Zone::Rows && group == settings::HUD && self.setting_rows(group).get(self.opage.row).is_some_and(|r| r.key == hud_page::PAGE_BACK);
        if !on_it {
            self.hudg.armed = false;
        }
    }

    /// Does what an action on the page asked; false when the page was left
    fn options_out(&mut self, ctx: &egui::Context, o: Out) -> bool {
        let Screen::Options(group) = self.screen else { return false };
        match o {
            Out::Stay => {}
            Out::Back => {
                self.go_back();
                return false;
            }
            Out::Home => {
                self.leave_for(Screen::Home);
                return !matches!(self.screen, Screen::Home) && self.prompt.is_none();
            }
            Out::Crosshair(a) => {
                let x = self.crosshair_act(a);
                return self.crosshair_apply(x);
            }
            Out::X(x) => return self.crosshair_apply(x),
            Out::Mods(a) => self.mods_act(a),
            Out::Library(a) => self.library_act(a),
            Out::Look(k) => {
                self.opage.zone = Zone::Looks;
                self.take_look(k);
            }
            Out::Find => {
                self.opage.find = Some(find::Find { text: String::new(), back: (self.opage.zone, self.opage.row, self.opage.first) });
                self.opage.zone = Zone::Rows;
                (self.opage.row, self.opage.first, self.opage.adjusting) = (0, 0, false);
                self.opage.typing = None;
                self.opage.note = None;
                self.game_probe(ctx);
            }
            Out::FindClose => {
                if let Some(f) = self.opage.find.take() {
                    (self.opage.zone, self.opage.row, self.opage.first) = f.back;
                }
                self.opage.note = None;
            }
            Out::FindShow(k) => {
                let Some(f) = self.opage.find.take() else { return true };
                if let Some(found) = self.found(&f.text).into_iter().nth(k) {
                    self.opage.zone = Zone::Groups;
                    self.options_out(ctx, Out::Group(found.group));
                    self.opage.zone = Zone::Rows;
                    self.opage.row = found.at;
                }
            }
            Out::Restore => {
                if self.hud_changed() {
                    self.restore_look();
                }
            }
            Out::Group(g) => {
                self.opage.find = None;
                if g != settings::CROSSHAIR {
                    self.use_made();
                }
                self.screen = Screen::Options(g);
                self.opage.row = 0;
                self.opage.first = 0;
                self.opage.typing = None;
                self.opage.note = None;
                self.opage.adjusting = false;
                self.libg.typed = None;
                if self.setting_rows(g).is_empty() || matches!(self.opage.zone, Zone::Crosshair | Zone::Mods | Zone::Library | Zone::Looks) {
                    self.opage.zone = Zone::Groups;
                }
            }
            Out::Set(i, v) if self.opage.find.is_some() => self.set_found(i, v),
            Out::Reset(i) if self.opage.find.is_some() => {
                let text = self.opage.find.as_ref().map(|f| f.text.clone()).unwrap_or_default();
                if let Some(f) = self.found(&text).into_iter().nth(i) {
                    let stock = f.row.origin.stock().clone();
                    self.set_found(i, stock);
                }
            }
            Out::Set(i, v) => {
                if group == settings::MODS && !self.mods_box_takes(i, &v) {
                    return true;
                }
                self.modsg.note = None;
                if let Some(r) = self.setting_rows(group).get(i) {
                    self.apply_setting(r, v);
                }
            }
            Out::Run(i) => {
                if self.setting_rows(group).get(i).is_some_and(|r| r.key == hud_page::PAGE_BACK) {
                    self.press_page_back();
                } else if self.setting_rows(group).get(i).is_some_and(|r| r.key == "game_controls") {
                    self.play_game_controls(ctx);
                }
            }
            Out::Reset(i) => {
                if let Some(r) = self.setting_rows(group).get(i).filter(|r| r.changed()) {
                    let stock = r.origin.stock().clone();
                    self.apply_setting(r, stock);
                }
            }
        }
        true
    }

    /// Draws the page; what its clicks asked, in order
    fn options_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, group: usize, (rows, tags): (&[Row], &[String])) -> Vec<Out> {
        let cx = ink.cx;
        let u = cx.u;
        let ctx = cx.ctx.clone();
        let whole = ui.max_rect();
        let size = [whole.width(), whole.height()];
        let mut out = Vec::new();
        let word_y = |r: Rect, listed: u32| r.center().y - ink.face.height(&ctx, listed, u) / 2.0;

        // ---- the header: HOME, OPTIONS, and "Saved as you change them" at the right margin
        let band = Rect::from_min_size(whole.min, Vec2::new(whole.width(), HEADER_H * u));
        ink.fill(band, PANEL);
        cx.p.hline(band.x_range(), band.bottom(), Stroke::new(1.0, LINE));
        let word = self.word("MMW_OPTIONS").to_uppercase();
        let hl = lay::header(size, &[ink.text_w(TAB_TEXT, &word)], ink.text_w(TAB_TEXT, HOME_WORD), [0.0, 0.0]);
        let crumb = cx.rect(&hl.crumb);
        let resp = ui.interact(crumb, egui::Id::new("options-crumb"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ink.say(TAB_TEXT, Pos2::new(crumb.left(), word_y(crumb, TAB_TEXT)), Align::Min, HOME_WORD, if resp.hovered() { TEXT } else { DIM });
        if resp.clicked() {
            out.push(Out::Home);
        }
        ink.fill(cx.rect(&hl.divider), LINE);
        if let Some(t) = hl.tabs.first().map(|r| cx.rect(r)) {
            ink.say(TAB_TEXT, Pos2::new(t.left(), word_y(t, TAB_TEXT)), Align::Min, &word, TEXT);
            ink.fill(Rect::from_min_max(Pos2::new(t.left(), t.bottom() - FOOT * u), t.right_bottom()), ACCENT);
        }
        let saved = ink.body_galley(NOTE_TEXT, SAVED, DIM, f32::INFINITY);
        cx.p.galley(Pos2::new(whole.right() - lay::MARGIN * u - saved.size().x, crumb.center().y - saved.size().y / 2.0), saved, DIM);

        // ---- the body, in the 16:9 box of a wider window
        let bx = lay::wide_box(size);
        let left = whole.left() + bx.x;
        let right = left + bx.w - lay::MARGIN * u;
        let foot_top = whole.bottom() - FOOT_H * u;

        // The groups, a row each; a click shows one
        self.opage.group_rects.clear();
        let names = self.group_names();
        // As many groups as fit above the step keys and the foot; the wheel and the bar scroll them
        let group_pitch = (GROUP_H + GROUP_GAP) * u;
        let list_top = whole.top() + GROUPS_TOP * u;
        let list_bottom = foot_top - (2.0 * UNDER_GROUPS + prompts::KEYCAP_H) * u;
        let fit = (((list_bottom - list_top - (2.0 * GAME_GAP - GROUP_GAP) * u) / group_pitch).floor() as usize).max(1);
        let most = names.len().saturating_sub(fit);
        if self.opage.group_followed != Some(group) {
            self.opage.group_followed = Some(group);
            self.opage.group_first = self.opage.group_first.clamp(group.saturating_sub(fit - 1), group);
            self.opage.group_slide = self.opage.group_first as f32 * group_pitch;
        }
        if most > 0 {
            let area = Rect::from_min_max(Pos2::new(left + GROUPS_X * u, list_top), Pos2::new(left + (GROUPS_X + GROUPS_W) * u, list_bottom));
            let shown = fit as f32 * group_pitch;
            let bar = Rect::from_min_size(Pos2::new(area.right() + BAR_GAP * u, list_top), Vec2::new(BAR_W * u, shown - GROUP_GAP * u));
            let mut slide = self.opage.group_slide;
            widgets::scrollbar(ink, ui, egui::Id::new("options-group-bar"), area, bar, shown, names.len() as f32 * group_pitch, &mut slide, &[]);
            self.opage.group_slide = slide;
            self.opage.group_first = (slide / group_pitch).round() as usize;
        }
        self.opage.group_first = self.opage.group_first.min(most);
        let mut keys_under = list_top;
        for (k, name) in names.iter().enumerate() {
            if k < self.opage.group_first || k >= self.opage.group_first + fit {
                self.opage.group_rects.push(Rect::NOTHING);
                continue;
            }
            // The launcher's own groups stand apart from the pages over them, the game's pages under them
            let apart = GAME_GAP * [settings::START, settings::GROUPS.len()].iter().filter(|first| k >= **first).count() as f32;
            let at = (k - self.opage.group_first) as f32;
            let r = Rect::from_min_size(Pos2::new(left + GROUPS_X * u, list_top + at * group_pitch + apart * u), Vec2::new(GROUPS_W * u, GROUP_H * u));
            keys_under = r.bottom();
            self.opage.group_rects.push(r);
            let resp = ui.interact(r, egui::Id::new(("options-group", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                self.opage.zone = Zone::Groups;
                out.push(Out::Group(k));
            }
            let on = k == group && self.opage.find.is_none();
            ink.round(r, RADIUS, if on { SELECTED } else { PANEL });
            if on {
                ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
            }
            ink.say_in(GROUP_TEXT, r, Align::Min, 16.0 * u, name, if on || resp.hovered() { TEXT } else { BODY });
            if on && self.opage.zone == Zone::Groups {
                ink.ring(r);
            }
        }
        // FIND has no groups to step
        if self.opage.find.is_none() {
            // LB RB "Previous / next group" under them; each picture clicks
            let keys_top = keys_under + UNDER_GROUPS * u;
            let mut x = left + GROUPS_X * u;
            for (act, step) in [(Action::LB, -1i32), (Action::RB, 1)] {
                let w = prompts::draw(ink, g, set, Pos2::new(x, keys_top), act, input::binding(act).label, false);
                let hit = Rect::from_min_size(Pos2::new(x, keys_top), Vec2::new(w, prompts::KEYCAP_H * u));
                if ui.interact(hit, egui::Id::new(("options-group-key", step)), Sense::click()).clicked() {
                    let to = group as i32 + step;
                    if (0..names.len() as i32).contains(&to) {
                        out.push(Out::Group(to as usize));
                    }
                }
                x += w + PROMPT_GAP * u;
            }
            let keys = ink.body_galley(NOTE_TEXT, GROUP_KEYS, DIM, f32::INFINITY);
            cx.p.galley(Pos2::new(x, keys_top + prompts::KEYCAP_H * u / 2.0 - keys.size().y / 2.0), keys, DIM);
        }

        let finding = self.opage.find.as_ref().map(|f| f.text.clone());
        // The group's title and its line
        let x0 = left + ROWS_X * u;
        let title_r = Rect::from_min_size(Pos2::new(x0, whole.top() + TITLE_TOP * u), Vec2::new(right - x0, TITLE_H * u));
        let name = if finding.is_some() { FIND.to_string() } else { names.get(group).cloned().unwrap_or_default() };
        let name = name.as_str();
        ink.say_in(TITLE_TEXT, title_r, Align::Min, 0.0, name, TEXT);
        let lead = if finding.is_some() { find::NOTE } else { settings::GROUP_NOTES.get(group).copied().unwrap_or("") };
        if !lead.is_empty() {
            let gl = ink.body_galley(LEAD_TEXT, lead, DIM, f32::INFINITY);
            let lx = title_r.left() + ink.text_w(TITLE_TEXT, name) + 2.0 * lay::MARGIN * u;
            cx.p.galley(Pos2::new(lx, title_r.center().y - gl.size().y / 2.0), gl, DIM);
        }

        // CROSSHAIR: the crosshair page in the rows' place (its own controls, saved as they were)
        if group == settings::CROSSHAIR && finding.is_none() {
            let focused = self.opage.zone == Zone::Crosshair;
            let xs = self.crosshair_draw(ui, ink, g, set, whole, focused);
            out.extend(xs.into_iter().map(Out::X));
        }

        // MODS: the mods' two lists over the rows; LIBRARY: its own rows
        let mut rows_top = whole.top() + ROWS_TOP * u;
        if group == settings::HUD && finding.is_none() {
            out.extend(self.hud_draw(ui, ink, whole));
            rows_top = look_cards(whole, u)[0].card.bottom() + (LOOK_ROWS_TOP - LOOK_Y - LOOK_SIZE[1]) * u;
        }
        if group == settings::MODS && finding.is_none() {
            rows_top = self.mods_draw(ui, ink, x0, right, rows_top);
        }
        if group == settings::LIBRARY && finding.is_none() {
            self.library_draw(ui, ink, x0, right, rows_top);
        }

        // FIND's box over its rows: the words typed and how many settings hold them
        if let Some(text) = &finding {
            let r = Rect::from_min_max(Pos2::new(x0, rows_top), Pos2::new(right, rows_top + FIND_H * u));
            ink.round(r, RADIUS, RAISED);
            let typed = ink.body_galley(LEAD_TEXT, text, TEXT, f32::INFINITY);
            let at = Pos2::new(r.left() + INSET * u, r.center().y - typed.size().y / 2.0);
            let caret = at.x + typed.size().x + 1.0 * u;
            cx.p.galley(at, typed, TEXT);
            cx.p.vline(caret, egui::Rangef::new(r.top() + FIND_CARET * u, r.bottom() - FIND_CARET * u), Stroke::new(1.0, TEXT));
            let word = if rows.len() == 1 { "setting" } else { "settings" };
            let count = ink.body_galley(NOTE_TEXT, &format!("{} {word}", rows.len()), DIM, f32::INFINITY);
            cx.p.galley(Pos2::new(r.right() - INSET * u - count.size().x, r.center().y - count.size().y / 2.0), count, DIM);
            rows_top = r.bottom() + FIND_GAP * u;
            if rows.is_empty() {
                let gl = ink.body_galley(LEAD_TEXT, find::NOTHING, DIM, f32::INFINITY);
                cx.p.galley(Pos2::new(x0, rows_top), gl, DIM);
            }
        }

        // The rows
        self.opage.row_rects.clear();
        self.opage.controls.clear();
        self.opage.tracks.clear();
        // As many rows as fit above the foot, from the first; the ring's row is kept in view, the wheel scrolls them
        let pitch = (ROW_H + ROW_GAP) * u;
        let fit = (((foot_top - rows_top + ROW_GAP * u) / pitch).floor() as usize).max(1);
        let most = rows.len().saturating_sub(fit);
        let rows_area = Rect::from_min_max(Pos2::new(x0, rows_top), Pos2::new(right, foot_top));
        let mut slide = self.opage.slide;
        if (slide / pitch).round() as usize != self.opage.first {
            slide = self.opage.first as f32 * pitch;
        }
        let shown = fit as f32 * pitch;
        let track = Rect::from_min_size(Pos2::new(right + BAR_GAP * u, rows_top), Vec2::new(BAR_W * u, shown - ROW_GAP * u));
        widgets::scrollbar(ink, ui, egui::Id::new(("options-bar", group)), rows_area, track, shown, rows.len() as f32 * pitch, &mut slide, &[]);
        self.opage.slide = slide;
        let to = ((slide / pitch).round() as usize).min(most);
        if to != self.opage.first {
            self.opage.first = to;
            // The wheel and the bar move the rows; the ring stays on a row in view
            self.opage.row = self.opage.row.clamp(self.opage.first, (self.opage.first + fit - 1).min(rows.len().saturating_sub(1)));
        } else if self.opage.zone == Zone::Rows && self.opage.row < self.opage.first {
            self.opage.first = self.opage.row;
        } else if self.opage.zone == Zone::Rows && self.opage.row >= self.opage.first + fit {
            self.opage.first = self.opage.row + 1 - fit;
        }
        self.opage.first = self.opage.first.min(most);
        for (k, row) in rows.iter().enumerate() {
            if k < self.opage.first || k >= self.opage.first + fit {
                self.opage.row_rects.push(Rect::NOTHING);
                self.opage.controls.push(Vec::new());
                self.opage.tracks.push(None);
                continue;
            }
            let at = (k - self.opage.first) as f32;
            let r = Rect::from_min_max(Pos2::new(x0, rows_top + at * pitch), Pos2::new(right, rows_top + at * pitch + ROW_H * u));
            self.opage.row_rects.push(r);
            if crate::launcher::mouse::adopts(ui.ctx(), r) {
                self.opage.zone = Zone::Rows;
                self.opage.row = k;
            }
            let focused = self.opage.zone == Zone::Rows && self.opage.row == k;
            let resp = ui.interact(r, egui::Id::new(("options-row", group, k)), Sense::click());
            if resp.clicked() {
                self.opage.zone = Zone::Rows;
                self.opage.row = k;
            }
            ink.round(r, RADIUS, PANEL);
            // The control, right-aligned
            let ctl_right = r.right() - INSET * u;
            let ctl_top = r.top() + HELP_Y * u - CONTROL_H * u / 2.0 + 2.0 * u;
            let (parts, ctl, track) = if row.inert {
                // A greyed row: no control, a tag that says so
                let w = ink.text_w(TAG_TEXT, NOT_USED_TAG) + 2.0 * SEGMENT_PAD * u;
                let tag = Rect::from_min_size(Pos2::new(ctl_right - w, ctl_top), Vec2::new(w, CONTROL_H * u));
                ink.say_in(TAG_TEXT, tag, Align::Center, 0.0, NOT_USED_TAG, DIM);
                (Vec::new(), tag, None)
            } else {
                self.options_control(ui, ink, row, group, k, ctl_right, ctl_top, focused, &mut out)
            };
            self.opage.controls.push(parts);
            self.opage.tracks.push(track);
            if focused {
                ink.ring(ctl);
            }
            // Title, the CHANGED tag, the help
            let tx = r.left() + INSET * u;
            let title = row.title_key_or_text.to_uppercase();
            let ty = r.top() + TITLE_Y * u;
            ink.say(ROW_TEXT, Pos2::new(tx, ty), Align::Min, &title, if row.inert { DIM } else { TEXT });
            // FIND: the page the setting is on
            let mut after = tx + ink.text_w(ROW_TEXT, &title) + 12.0 * u;
            if let Some(page) = tags.get(k) {
                let tw = ink.text_w(TAG_TEXT, page);
                let th = ink.face.height(&ctx, TAG_TEXT, u);
                let rh = ink.face.height(&ctx, ROW_TEXT, u);
                let tag = Rect::from_min_size(Pos2::new(after, ty + rh / 2.0 - th / 2.0 - TAG_PAD * u), Vec2::new(tw + 2.0 * TAG_PAD * u, th + 2.0 * TAG_PAD * u));
                ink.round(tag, 2.0, BG);
                ink.say_in(TAG_TEXT, tag, Align::Center, 0.0, page, DIM);
                if ui.interact(tag, egui::Id::new(("options-tag", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    out.push(Out::FindShow(k));
                }
                after = tag.right() + 12.0 * u;
            }
            if row.changed() {
                let tw = ink.text_w(TAG_TEXT, CHANGED);
                let th = ink.face.height(&ctx, TAG_TEXT, u);
                let rh = ink.face.height(&ctx, ROW_TEXT, u);
                let tag = Rect::from_min_size(Pos2::new(after, ty + rh / 2.0 - th / 2.0 - TAG_PAD * u), Vec2::new(tw + 2.0 * TAG_PAD * u, th + 2.0 * TAG_PAD * u));
                ink.round(tag, 2.0, BG);
                ink.say_in(TAG_TEXT, tag, Align::Center, 0.0, CHANGED, ACCENT);
            }
            let help_w = (HELP_W * u).min(ctl.left() - tx - 2.0 * lay::MARGIN * u).max(0.0);
            ink.body(Rect::from_min_size(Pos2::new(tx, r.top() + HELP_Y * u - 4.0 * u), Vec2::new(help_w, 2.0 * HELP_TEXT * 1.5 * u)), HELP_TEXT, HELP_LINES, &row.help, DIM);
        }

        // CONTROLS: the key table under the rows, in two halves
        if group == settings::CONTROLS && finding.is_none() {
            let top = self.opage.row_rects.last().map_or(whole.top() + ROWS_TOP * u, |r| r.bottom()) + ROW_GAP * u * 2.0;
            self.key_table(ink, g, set, Rect::from_min_max(Pos2::new(x0, top), Pos2::new(right, foot_top - lay::MARGIN * u)));
        }

        // ---- the foot: the note (the focused changed row's Stock value, or what went wrong), the prompts on the right
        let foot = Rect::from_min_max(Pos2::new(whole.left(), foot_top), whole.max);
        ink.fill(foot, PANEL);
        cx.p.hline(foot.x_range(), foot.top(), Stroke::new(1.0, LINE));
        let focused_row = rows.get(self.opage.row).filter(|_| self.opage.zone == Zone::Rows);
        let crosshair = group == settings::CROSSHAIR && finding.is_none();
        let (x_note, a_word) = if crosshair { self.crosshair_foot() } else { (None, CHANGE) };
        let side_note = match group {
            settings::MODS => self.modsg.note.clone(),
            settings::LIBRARY => self.libg.note.clone(),
            g if g >= settings::GROUPS.len() && self.opage.note.is_none() => self.game_note(),
            _ => None,
        };
        let note = match (&self.opage.note, focused_row) {
            _ if crosshair => x_note.clone(),
            _ if side_note.is_some() => side_note.map(|n| (n, true)),
            (Some(n), _) => Some((n.clone(), true)),
            (None, Some(r)) if r.changed() => Some((format!("{}: Stock is {}.", r.title_key_or_text, self.value_label(r, r.origin.stock())), false)),
            _ => None,
        };
        if let Some((n, alert)) = note {
            let colour = if alert { ACCENT } else { DIM };
            let gl = ink.body_galley(NOTE_TEXT, &n, colour, f32::INFINITY);
            cx.p.galley(Pos2::new(whole.left() + lay::MARGIN * u, foot.center().y - gl.size().y / 2.0), gl, colour);
        }
        let back = if self.options_from.is_none_or(|s| s == Screen::Home) { BACK_HOME } else { BACK };
        let mut items: Vec<(Vec<Action>, &str)> = Vec::new();
        let making = crosshair && self.xpage.maker.is_some();
        // MODS' lists and LIBRARY name their own actions
        let own = match self.opage.zone {
            Zone::Mods => self.mods_prompts(),
            Zone::Library => self.library_prompts(),
            _ => Vec::new(),
        };
        let typing = self.libg.typed.is_some();
        // The mod contents shown over the page has its own EXIT
        let reading = self.modsg.help.is_some();
        // The prompt that opens FIND, and FIND's own
        if finding.is_none() && matches!(self.opage.zone, Zone::Groups | Zone::Rows | Zone::Looks) {
            items.push((vec![Action::X], FIND_PROMPT));
        }
        if finding.is_some() && !rows.is_empty() {
            items.push((vec![if set == prompts::Set::Keys { Action::Help } else { Action::X }], SHOW_ON_PAGE));
        }
        if self.opage.zone == Zone::Looks {
            items.push((vec![Action::Confirm], NEXT_LOOK));
            if self.hud_changed() {
                items.push((vec![Action::Y], BACK_TO_LOOK));
            }
        }
        if matches!(self.opage.zone, Zone::Mods | Zone::Library) {
            if !reading {
                items.extend(own.iter().map(|(a, w)| (a.clone(), w.as_str())));
            }
        } else if making {
            items.extend([(vec![Action::Confirm], a_word), (vec![Action::LB, Action::RB], MAKER_TAB), (vec![Action::Y], MAKER_SAVED), (vec![Action::Start], MAKER_USE), (vec![Action::Back], MAKER_BACK)]);
        } else if matches!(self.opage.zone, Zone::Rows | Zone::Crosshair) {
            items.push((vec![Action::Confirm], a_word));
        }
        if !making && (focused_row.is_some_and(Row::changed) || (crosshair && self.crosshair_changed())) {
            items.push((vec![Action::Y], if crosshair { SET_BACK_STOCK } else { SET_BACK }));
        }
        if !making && !typing && !reading {
            match finding {
                // The keyboard types there: it needs no letter jumps
                Some(_) => {
                    if set != prompts::Set::Keys {
                        items.push((vec![Action::LB, Action::RB], LETTER));
                    }
                    items.push((vec![Action::Back], CLOSE));
                }
                None => {
                    items.push((vec![Action::LB, Action::RB], GROUP));
                    items.push((vec![Action::Back], back));
                }
            }
        }
        // Laid out from the right
        let widths: Vec<f32> = items
            .iter()
            .map(|(acts, label)| acts.iter().map(|a| prompts::width(ink, g, set, *a, input::binding(*a).label) + PROMPT_GAP * u).sum::<f32>() + ink.body_galley(NOTE_TEXT, label, TEXT, f32::INFINITY).size().x)
            .collect();
        let mut x = whole.right() - lay::MARGIN * u - widths.iter().sum::<f32>() - ITEM_GAP * u * (items.len() as f32 - 1.0);
        let top = foot.center().y - prompts::KEYCAP_H * u / 2.0;
        for ((acts, label), w) in items.iter().zip(&widths) {
            let hit = Rect::from_min_size(Pos2::new(x, top), Vec2::new(*w, prompts::KEYCAP_H * u));
            let resp = ui.interact(hit, egui::Id::new(("options-foot", *label)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let mut px = x;
            for a in acts {
                px += prompts::draw(ink, g, set, Pos2::new(px, top), *a, input::binding(*a).label, false) + PROMPT_GAP * u;
            }
            let gl = ink.body_galley(NOTE_TEXT, label, TEXT, f32::INFINITY);
            cx.p.galley(Pos2::new(px, foot.center().y - gl.size().y / 2.0), gl, TEXT);
            if resp.clicked() {
                let a = match acts.as_slice() {
                    [Action::LB, Action::RB] => Action::RB,
                    [a, ..] => *a,
                    [] => continue,
                };
                out.push(match self.opage.zone {
                    _ if finding.is_some() => match a {
                        Action::Back => Out::FindClose,
                        Action::X | Action::Help => Out::FindShow(self.opage.row),
                        _ => act_find(&mut self.opage, a, rows),
                    },
                    Zone::Library if typing => match a {
                        Action::Back => {
                            self.libg.typed = None;
                            Out::Stay
                        }
                        _ => {
                            self.library_take_typed();
                            Out::Stay
                        }
                    },
                    Zone::Mods if !matches!(a, Action::LB | Action::RB | Action::Back) => Out::Mods(a),
                    Zone::Library if !matches!(a, Action::LB | Action::RB | Action::Back) => Out::Library(a),
                    _ if making || (crosshair && matches!(a, Action::Confirm | Action::Y)) => Out::Crosshair(a),
                    _ => act(&mut self.opage, group, a, rows),
                });
            }
            x += w + ITEM_GAP * u;
        }
        out
    }

    /// Draws the row's control with its right edge at `right`: its parts with the value each sets, its whole rectangle,
    /// a number's track. A click on a part sets it (`out`); a number's track takes a click or a drag
    #[allow(clippy::too_many_arguments)]
    fn options_control(&mut self, ui: &mut egui::Ui, ink: &Ink, row: &Row, group: usize, k: usize, right: f32, top: f32, focused: bool, out: &mut Vec<Out>) -> (Vec<(Rect, Value)>, Rect, Option<Rect>) {
        let u = ink.cx.u;
        let h = CONTROL_H * u;
        let value = row.value();
        let segments: Vec<(String, Value, f32)> = match &row.kind {
            Kind::Toggle => [false, true].into_iter().map(|b| (if b { "ON" } else { "OFF" }.to_string(), Value::Bool(b), TOGGLE_W * u)).collect(),
            Kind::Choice(_) if row.long() => return self.long_choice(ui, ink, row, (group, k), Pos2::new(right, top), focused, out),
            Kind::Choice(words) => words
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    let label = row.labels.get(i).cloned().unwrap_or_else(|| self.choice_label(w)).to_uppercase();
                    let width = ink.text_w(CONTROL_TEXT, &label) + 2.0 * SEGMENT_PAD * u;
                    (label, Value::Word(w.clone()), width)
                })
                .collect(),
            Kind::Range { min, max, step } => {
                // The track and the value beside it
                let whole = Rect::from_min_max(Pos2::new(right - (TRACK_W + VALUE_W) * u, top), Pos2::new(right, top + h));
                let track = Rect::from_min_max(Pos2::new(whole.left(), top), Pos2::new(whole.left() + TRACK_W * u, top + h));
                let resp = ui.interact(track, egui::Id::new(("options-track", group, k)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() || resp.dragged() {
                    if let Some(p) = resp.interact_pointer_pos() {
                        let t = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
                        let raw = min + t * (max - min);
                        let snapped = (min + ((raw - min) / step).round() * step).clamp(*min, *max);
                        self.opage.zone = Zone::Rows;
                        self.opage.row = k;
                        out.push(Out::Set(k, Value::Num(snapped)));
                    }
                }
                let n = if let Value::Num(n) = value { n } else { *min };
                let t = if max > min { (n - min) / (max - min) } else { 0.0 };
                let line = Rect::from_center_size(Pos2::new(track.center().x, track.center().y), Vec2::new(track.width() - 2.0 * KNOB * u, 4.0 * u));
                ink.round(line, 2.0, RAISED);
                let kx = line.left() + t.clamp(0.0, 1.0) * line.width();
                ink.round(Rect::from_min_max(line.min, Pos2::new(kx, line.bottom())), 2.0, ACCENT);
                let adjusting = focused && self.opage.adjusting;
                ink.cx.p.circle_filled(Pos2::new(kx, line.center().y), KNOB * u * if adjusting { 1.5 } else { 1.0 }, if adjusting { ACCENT } else { TEXT });
                // The number: a click types one, taken when the field is left (Enter, or a click away), Esc closes it
                let vr = Rect::from_min_max(Pos2::new(track.right(), top), whole.max);
                ink.round(vr, RADIUS, RAISED);
                let typing = self.opage.typing.as_ref().is_some_and(|(key, _)| *key == row.key);
                if typing {
                    let mut text = self.opage.typing.as_ref().map(|(_, t)| t.clone()).unwrap_or_default();
                    let field = egui::TextEdit::singleline(&mut text).font(egui::FontId::proportional(HELP_TEXT * u)).horizontal_align(Align::Center);
                    let fr = ui.put(vr.shrink(2.0 * u), field);
                    if !fr.has_focus() && !fr.lost_focus() {
                        fr.request_focus();
                    }
                    self.opage.typing = Some((row.key, text));
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.opage.typing = None;
                    } else if fr.lost_focus() {
                        self.options_take_typed();
                    }
                } else {
                    ink.say_in(CONTROL_TEXT, vr, Align::Center, 0.0, &settings::shown_number(row, n), TEXT);
                    if ui.interact(vr, egui::Id::new(("options-value", group, k)), Sense::click()).on_hover_cursor(CursorIcon::Text).clicked() {
                        self.opage.zone = Zone::Rows;
                        self.opage.row = k;
                        self.opage.typing = Some((row.key, settings::shown_number(row, n)));
                    }
                }
                return (Vec::new(), whole, Some(track));
            }
            Kind::Action => {
                // A row that names its button (SET THIS PAGE BACK); the rest open something
                let label = row.labels.first().map_or(OPEN, String::as_str);
                vec![(label.to_string(), Value::Word(String::new()), (ink.text_w(CONTROL_TEXT, label) + 2.0 * SEGMENT_PAD * u).max(TOGGLE_W * u))]
            }
            Kind::Text => Vec::new(),
        };
        let total: f32 = segments.iter().map(|(_, _, w)| w).sum::<f32>() + SEGMENT_GAP * u * (segments.len().max(1) as f32 - 1.0);
        let mut x = right - total;
        let mut parts = Vec::new();
        for (label, v, w) in segments {
            let r = Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, h));
            let resp = ui.interact(r, egui::Id::new(("options-part", group, k, label.clone())), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                self.opage.zone = Zone::Rows;
                self.opage.row = k;
                out.push(if row.kind == Kind::Action { Out::Run(k) } else { Out::Set(k, v.clone()) });
            }
            let on = v == value && row.kind != Kind::Action;
            ink.round(r, RADIUS, if on { SELECTED } else { RAISED });
            if on {
                ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
            }
            ink.say_in(CONTROL_TEXT, r, Align::Center, 0.0, &label, if on || resp.hovered() { TEXT } else { DIM });
            parts.push((r, v));
            x += w + SEGMENT_GAP * u;
        }
        let whole = Rect::from_min_max(Pos2::new(right - total, top), Pos2::new(right, top + h));
        (parts, whole, None)
    }

    /// A choice of many words (`Row::long`), its right top corner at `corner`: the word now in a box as wide as the widest,
    /// an arrow at each side that steps to the word before or after. A click on the word steps on, as A and Right do
    #[allow(clippy::too_many_arguments)]
    fn long_choice(&mut self, ui: &mut egui::Ui, ink: &Ink, row: &Row, (group, k): (usize, usize), corner: Pos2, focused: bool, out: &mut Vec<Out>) -> (Vec<(Rect, Value)>, Rect, Option<Rect>) {
        let u = ink.cx.u;
        let (h, gap) = (CONTROL_H * u, SEGMENT_GAP * u);
        let Kind::Choice(words) = &row.kind else { return (Vec::new(), Rect::from_min_size(corner, Vec2::ZERO), None) };
        let label = |w: &String| self.value_label(row, &Value::Word(w.clone())).to_uppercase();
        let widest = words.iter().map(|w| ink.text_w(CONTROL_TEXT, &label(w))).fold(0.0, f32::max) + 2.0 * SEGMENT_PAD * u;
        let whole = Rect::from_min_max(Pos2::new(corner.x - widest - 2.0 * (h + gap), corner.y), Pos2::new(corner.x, corner.y + h));
        let word = Rect::from_min_size(Pos2::new(whole.left() + h + gap, whole.top()), Vec2::new(widest, h));
        let shown = self.value_label(row, &row.value()).to_uppercase();
        let adjusting = focused && self.opage.adjusting;
        ink.round(word, RADIUS, SELECTED);
        ink.fill(Rect::from_min_max(Pos2::new(word.left(), word.bottom() - FOOT * u), word.max), ACCENT);
        ink.say_in(CONTROL_TEXT, word, Align::Center, 0.0, &shown, if adjusting { ACCENT } else { TEXT });
        let mut parts = Vec::new();
        let ends = [(Rect::from_min_size(whole.min, Vec2::splat(h)), false), (Rect::from_min_size(Pos2::new(whole.right() - h, whole.top()), Vec2::splat(h)), true)];
        for (r, up) in ends {
            let Some(v) = row.stepped(up) else { continue };
            let resp = ui.interact(r, egui::Id::new(("options-step", group, k, up)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            ink.round(r, RADIUS, RAISED);
            // The arrow, pointing away from the word
            let (c, s) = (r.center(), KNOB * u * if up { 1.0 } else { -1.0 });
            let tip = vec![Pos2::new(c.x + s, c.y), Pos2::new(c.x - s / 2.0, c.y - s), Pos2::new(c.x - s / 2.0, c.y + s)];
            ink.cx.p.add(egui::Shape::convex_polygon(tip, if resp.hovered() { TEXT } else { BODY }, Stroke::NONE));
            let on_word = up && ui.interact(word, egui::Id::new(("options-word", group, k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked();
            if resp.clicked() || on_word {
                self.opage.zone = Zone::Rows;
                self.opage.row = k;
                out.push(Out::Set(k, v.clone()));
            }
            parts.push((r, v));
        }
        (parts, whole, None)
    }
}

/// A look's card on the page: the card and its picture
struct LookCard {
    card: Rect,
    picture: Rect,
}

/// The cards and their pictures in the window `whole`: in the page's columns, right of the groups, made narrower
/// where the window is too narrow for their design width
fn look_cards(whole: Rect, u: f32) -> [LookCard; 3] {
    let bx = lay::wide_box([whole.width(), whole.height()]);
    let left = whole.left() + bx.x;
    let span = (LOOK_X[2] + LOOK_SIZE[0] - LOOK_X[0]) * u;
    let fit = ((bx.w - (lay::MARGIN + LOOK_X[0]) * u) / span).min(1.0);
    std::array::from_fn(|k| {
        let at = Pos2::new(left + (LOOK_X[0] + (LOOK_X[k] - LOOK_X[0]) * fit) * u, whole.top() + LOOK_Y * u);
        let picture = Rect::from_min_size(at + Vec2::splat(LOOK_INSET * u), Vec2::new(LOOK_PICTURE[0] * u * fit, LOOK_PICTURE[1] * u * fit));
        // A narrower picture is lower too, and what stands under it moves up with it
        let height = LOOK_SIZE[1] * u - LOOK_PICTURE[1] * u * (1.0 - fit);
        LookCard { card: Rect::from_min_size(at, Vec2::new(LOOK_SIZE[0] * u * fit, height)), picture }
    })
}

impl super::Launcher {
    /// HUD's three look pictures: the one in use is marked, CHANGED when its values differ from the look's, and a
    /// click picks one
    fn hud_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, whole: Rect) -> Vec<Out> {
        let u = ink.cx.u;
        let now = self.hud_look();
        let mut out = Vec::new();
        for (k, (look, LookCard { card: r, picture })) in LOOKS.iter().zip(look_cards(whole, u)).enumerate() {
            let resp = ui.interact(r, egui::Id::new(("options-look", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                out.push(Out::Look(k));
            }
            let chosen = *look == now;
            ink.round(r, RADIUS, if chosen { SELECTED } else { PANEL });
            if chosen {
                ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
            }
            self.look_picture(ink, k, picture);
            let lower = picture.bottom() - (r.top() + (LOOK_INSET + LOOK_PICTURE[1]) * u);
            let name_at = Pos2::new(r.left() + LOOK_TEXT_X * u, r.top() + LOOK_NAME_Y * u + lower);
            ink.say(ROW_TEXT, name_at, Align::Min, super::Launcher::look_name(k), TEXT);
            let line = ink.body_galley(HELP_TEXT, hud_page::LOOK_LINES[k], DIM, f32::INFINITY);
            ink.cx.p.galley(Pos2::new(name_at.x, r.top() + LOOK_LINE_Y * u + lower), line, DIM);
            if chosen && self.hud_changed() {
                let tw = ink.text_w(TAG_TEXT, CHANGED);
                let th = ink.face.height(&ink.cx.ctx, TAG_TEXT, u);
                let tag = Rect::from_min_size(picture.min + Vec2::splat(TAG_PAD * u), Vec2::new(tw + 2.0 * TAG_PAD * u, th + 2.0 * TAG_PAD * u));
                ink.round(tag, 2.0, BG);
                ink.say_in(TAG_TEXT, tag, Align::Center, 0.0, CHANGED, ACCENT);
            }
            if chosen && self.opage.zone == Zone::Looks {
                ink.ring(r);
            }
        }
        out
    }

    /// A look's picture in `area`, whole and in its own shape: the modern frame, or the frame without a HUD with the
    /// strip put on at the look's size and opacity, as the game draws it. Until they are made: nothing
    fn look_picture(&mut self, ink: &Ink, k: usize, area: Rect) {
        let ctx = ink.cx.ctx.clone();
        let modern = LOOKS[k] == HudLook::Modern;
        let Some(frame) = self.hud_texture(&ctx, if modern { hud_frames::MODERN } else { hud_frames::BARE }) else { return };
        let size = frame.size_vec2();
        let fit = (area.width() / size.x).min(area.height() / size.y);
        let at = Rect::from_center_size(area.center(), size * fit);
        let all = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ink.cx.p.image(frame.id(), at, all, egui::Color32::WHITE);
        if modern {
            return;
        }
        let Some(strip) = self.hud_texture(&ctx, hud_frames::STRIP) else { return };
        let (layout, scale, opacity) = self.strip_of(k);
        let part = |r: [f32; 4]| Rect::from_min_size(Pos2::new(r[0], r[1]), Vec2::new(r[2], r[3]));
        for (from, to) in hud_page::strip_parts(self.hud_screen(), self.hud_mode(), &layout, scale) {
            let to = part(to);
            let to = Rect::from_min_size(at.min + to.min.to_vec2() * at.size(), to.size() * at.size());
            ink.cx.p.image(strip.id(), to, part(from), egui::Color32::from_white_alpha((opacity.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }

    /// OPTIONS > CONTROLS' key table in `area`: every line of `input::key_table`, its pad pictures (the pad's set; a
    /// pad's when the prompts show keys), its keys and the mouse's way, in two halves side by side
    fn key_table(&self, ink: &Ink, g: &mut Glyphs, set: prompts::Set, area: Rect) {
        use super::super::pad::Device;
        let u = ink.cx.u;
        let pad_set = if set == prompts::Set::Keys { prompts::set_for_model(prompts::Choice::Auto, Device::Pad, self.pad.gamepad_type(), self.pad.ps_model()) } else { set };
        let table = input::key_table();
        let half = table.len().div_ceil(2);
        let col_w = (area.width() - TABLE_GAP * u) / 2.0;
        // The columns' starts in a half, as shares of its width
        let cols = TABLE_COLS.map(|f| f * col_w);
        for (h, rows) in table.chunks(half.max(1)).enumerate() {
            let left = area.left() + h as f32 * (col_w + TABLE_GAP * u);
            let head = Rect::from_min_size(Pos2::new(left, area.top()), Vec2::new(col_w, TABLE_HEAD * u));
            for (c, word) in TABLE_HEADS.iter().enumerate() {
                ink.say_in(TAG_TEXT, Rect::from_min_max(Pos2::new(left + cols[c] + TABLE_PAD * u, head.top()), head.max), Align::Min, 0.0, word, DIM);
            }
            for (k, r) in rows.iter().enumerate() {
                let band = Rect::from_min_size(Pos2::new(left, head.bottom() + k as f32 * TABLE_ROW * u), Vec2::new(col_w, TABLE_ROW * u));
                if k % 2 == 0 {
                    ink.round(band, RADIUS, PANEL);
                }
                let cell = |c: usize| Rect::from_min_max(Pos2::new(left + cols[c] + TABLE_PAD * u, band.top()), Pos2::new(left + cols.get(c + 1).copied().unwrap_or(col_w), band.bottom()));
                // A row the pad reaches by holding a button says so ("Give to every team (hold)")
                let said = match r.acts.as_slice() {
                    [a] => prompts::held_words(pad_set, *a, r.words),
                    _ => r.words.to_string(),
                };
                let words = super::super::widgets::body_fit(ink, HELP_TEXT, &said, cell(0).width() - TABLE_PAD * u);
                let gl = ink.body_galley(HELP_TEXT, &words, TEXT, f32::INFINITY);
                ink.cx.p.galley(Pos2::new(cell(0).left(), band.center().y - gl.size().y / 2.0), gl, TEXT);
                for (c, s) in [(1, pad_set), (2, prompts::Set::Keys)] {
                    let mut x = cell(c).left();
                    let mut last = None;
                    for a in &r.acts {
                        let file = prompts::file(s, *a);
                        // The same picture twice (the four moves on one d-pad) is drawn once
                        if file.is_some() && file == last {
                            continue;
                        }
                        last = file;
                        if s != prompts::Set::Keys && input::binding(*a).pad.is_none() && !matches!(a, Action::Menu | Action::GiveAll) {
                            continue;
                        }
                        x += prompts::draw(ink, g, s, Pos2::new(x, band.center().y - prompts::KEYCAP_H * u / 2.0), *a, input::binding(*a).label, false) + PROMPT_GAP * u / 2.0;
                    }
                }
                if !r.mouse.is_empty() {
                    let gl = ink.body_galley(HELP_TEXT, r.mouse, BODY, f32::INFINITY);
                    ink.cx.p.galley(Pos2::new(cell(3).left(), band.center().y - gl.size().y / 2.0), gl, BODY);
                }
            }
        }
    }
}

/// The key table's sizes, in units: the gap between its halves, its heading's and its lines' heights, the words'
/// inset; and where its four columns start in a half, as shares of the half's width
const TABLE_GAP: f32 = 24.0;
const TABLE_HEAD: f32 = 28.0;
const TABLE_ROW: f32 = 36.0;
const TABLE_PAD: f32 = 12.0;
const TABLE_COLS: [f32; 4] = [0.0, 0.46, 0.6, 0.75];

#[cfg(test)]
mod tests {
    use super::super::super::catalog::{MissionRef, Mode};
    use super::super::super::flow::{self, Screen};
    use super::super::super::focus::{Action, Dir};
    use super::super::super::ops_gear::Page;
    use super::super::super::options;
    use super::super::super::settings::{self, Value};
    use super::super::Launcher;
    use super::*;
    use crate::mission::Difficulty;
    use eframe::egui;
    use std::path::Path;

    /// A launcher over an empty install, its files under `dir`, on HOME
    fn opts(dir: &Path) -> Launcher {
        let mut l = Launcher::new_in(dir.join("no-such-rr"), None, dir, Some(dir.join("scratch")));
        l.catalog.custom = vec![(Mode::Assault, vec![MissionRef { id: "M".into(), title: "Mission".into(), mode: Mode::Assault, picture: None, viewer: None }, MissionRef { id: "N".into(), title: "Next".into(), mode: Mode::Assault, picture: None, viewer: None }])];
        l.textures.insert("rr:m".to_string(), None);
        l.textures.insert("rr:n".to_string(), None);
        l
    }

    fn step(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>, pad: Vec<Action>) {
        let input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let _ = ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
    }

    fn pad(l: &mut Launcher, ctx: &egui::Context, a: Action) {
        step(l, ctx, vec![], vec![a]);
    }

    fn key(l: &mut Launcher, ctx: &egui::Context, k: egui::Key) {
        let e = |pressed| egui::Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        step(l, ctx, vec![e(true)], vec![]);
        step(l, ctx, vec![e(false)], vec![]);
    }

    fn click(l: &mut Launcher, ctx: &egui::Context, at: egui::Pos2) {
        let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        step(l, ctx, vec![egui::Event::PointerMoved(at)], vec![]);
        step(l, ctx, vec![b(true)], vec![]);
        step(l, ctx, vec![b(false)], vec![]);
    }

    fn saved(dir: &Path) -> options::Options {
        options::load(&dir.join("scratch/options.txt"))
    }

    /// The place of the row `key` in the group shown
    fn row_of(l: &Launcher, key: &str) -> usize {
        let Screen::Options(g) = l.screen else { panic!("not on OPTIONS: {:?}", l.screen) };
        l.setting_rows(g).iter().position(|r| r.key == key).unwrap_or_else(|| panic!("no row {key}"))
    }

    /// The ring put on the row `key` of the group shown, by the pad
    fn ring_on(l: &mut Launcher, ctx: &egui::Context, key: &str) {
        let at = row_of(l, key);
        pad(l, ctx, Action::Move(Dir::Right));
        // HUD's look pictures stand over its rows
        if l.opage.zone == Zone::Looks {
            pad(l, ctx, Action::Move(Dir::Down));
        }
        assert_eq!(l.opage.zone, Zone::Rows, "Right from the groups goes to the rows");
        for _ in 0..at {
            pad(l, ctx, Action::Move(Dir::Down));
        }
        assert_eq!(l.opage.row, at);
    }

    #[test]
    fn choosing_playstation_prompts_switches_the_set() {
        use super::super::super::pad::Device;
        use super::super::super::prompts::Set;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        l.device = Device::Keys;
        assert_eq!(l.prompt_set(), Set::Keys, "Auto follows the keyboard");
        l.open_options(settings::CONTROLS);
        step(&mut l, &ctx, vec![], vec![]);
        ring_on(&mut l, &ctx, "prompts");
        let row = row_of(&l, "prompts");
        let ps = l.opage.controls[row].iter().find(|(_, v)| *v == Value::Word("playstation".into())).expect("a PLAYSTATION segment").0.center();
        click(&mut l, &ctx, ps);
        assert_eq!(l.options.prompts, "playstation");
        assert_eq!(saved(dir.path()).prompts, "playstation", "the choice was not saved");
        assert_eq!(l.prompt_set(), Set::PlayStation, "the prompts did not switch with the keyboard in use");
        // A steps it on: KEYBOARD
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(l.prompt_set(), Set::Keys);
    }

    #[test]
    fn game_controls_starts_rr_on_its_own_options_screen() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        l.open_options(settings::CONTROLS);
        step(&mut l, &ctx, vec![], vec![]);
        ring_on(&mut l, &ctx, "game_controls");
        pad(&mut l, &ctx, Action::Confirm);
        let spec = l.specs.last().expect("rr was started");
        assert_eq!(spec.shell_return.as_deref(), Some(GAME_CONTROLS));
        assert!(!dir.path().join("scratch/options.txt").exists(), "the action wrote the options");
    }

    #[test]
    fn the_crosshair_group_is_the_flows_crosshair_group() {
        assert_eq!(flow::CROSSHAIR_GROUP, settings::CROSSHAIR);
        assert_eq!(flow::FIRST_GROUP, settings::HUD);
    }

    #[test]
    fn the_groups_are_the_seven_pages_then_start_and_the_launchers_own() {
        let names = ["HUD", "VIEW", "AIM AND MOVE", "TEAM", "TERRORISTS", "MISSION", "EFFECTS", "START", "CROSSHAIR", "CONTROLS", "MODS", "LIBRARY"];
        assert_eq!(settings::GROUPS.to_vec(), names.to_vec());
        assert_eq!(names[..7], crate::shell::pages::PAGES.map(|p| p.1));
        assert_eq!(settings::GROUPS[flow::FIRST_GROUP], "HUD");
        assert_eq!(settings::GROUPS[flow::CROSSHAIR_GROUP], "CROSSHAIR");
        let o = options::Options::default();
        let start: Vec<&str> = settings::group_rows(7, &o, &|_| None).iter().map(|r| r.key).collect();
        assert_eq!(start.first(), Some(&"difficulty_default"));
        assert_eq!(start[start.len() - 3..], ["return_to_launcher", "fullscreen", "crosshair_frames"]);
        // A setting has one row in the whole of OPTIONS
        let mut keys: Vec<&str> = (0..settings::GROUPS.len()).flat_map(|g| settings::group_rows(g, &o, &|_| None)).map(|r| r.key).collect();
        keys.extend(crate::shell::pages::PAGES.iter().flat_map(|p| p.2.iter().map(|r| r.0)));
        keys.retain(|k| *k != "pad_pointer");
        let n = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), n, "a setting is in two groups");
    }

    #[test]
    fn lb_rb_step_groups_and_b_goes_back_where_options_was_opened() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        l.picked = Some("M".into());
        l.go(Screen::Flow(Page::Mission));
        step(&mut l, &ctx, vec![], vec![]);
        l.open_options(flow::FIRST_GROUP);
        step(&mut l, &ctx, vec![], vec![]);
        pad(&mut l, &ctx, Action::RB);
        assert_eq!(l.screen, Screen::Options(settings::VIEW), "RB is the next group");
        key(&mut l, &ctx, egui::Key::E);
        assert_eq!(l.screen, Screen::Options(2), "E is RB");
        key(&mut l, &ctx, egui::Key::Q);
        pad(&mut l, &ctx, Action::LB);
        assert_eq!(l.screen, Screen::Options(settings::HUD));
        pad(&mut l, &ctx, Action::LB);
        assert_eq!(l.screen, Screen::Options(settings::HUD), "no group before the first");
        // Down in the groups shows the next group too
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        assert_eq!(l.screen, Screen::Options(settings::VIEW));
        // B: the page OPTIONS was opened from
        pad(&mut l, &ctx, Action::Back);
        assert_eq!((l.screen, l.picked.as_deref()), (Screen::Flow(Page::Mission), Some("M")));
        // Opened from HOME: B goes HOME; Esc is B
        l.go(Screen::Home);
        l.open_options(flow::FIRST_GROUP);
        step(&mut l, &ctx, vec![], vec![]);
        key(&mut l, &ctx, egui::Key::Escape);
        assert_eq!(l.screen, Screen::Home);
        // In the rows B goes back too
        l.open_options(flow::FIRST_GROUP);
        step(&mut l, &ctx, vec![], vec![]);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        pad(&mut l, &ctx, Action::Move(Dir::Left));
        assert_eq!(l.opage.zone, Zone::Groups, "Left from the rows goes back to the groups");
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        pad(&mut l, &ctx, Action::Back);
        assert_eq!(l.screen, Screen::Home);
    }

    #[test]
    fn auto_kit_is_a_play_row_the_pad_turns_off_and_on() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        l.open_options(settings::START);
        step(&mut l, &ctx, vec![], vec![]);
        assert!(l.options.auto_kit, "on by default, a launcher feature");
        ring_on(&mut l, &ctx, "auto_kit");
        pad(&mut l, &ctx, Action::Confirm);
        assert!(!l.options.auto_kit, "A on the row turns AUTO KIT off");
        assert!(!saved(dir.path()).auto_kit, "and it is saved at once");
        pad(&mut l, &ctx, Action::Confirm);
        assert!(l.options.auto_kit && saved(dir.path()).auto_kit, "and on again");
    }

    #[test]
    fn pad_mouse_and_keys_flip_a_toggle() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        l.open_options(settings::START);
        step(&mut l, &ctx, vec![], vec![]);
        ring_on(&mut l, &ctx, "unlock_all_levels");
        // The pad's A
        pad(&mut l, &ctx, Action::Confirm);
        assert!(l.options.unlock_all_levels, "A did not turn it on");
        assert!(saved(dir.path()).unlock_all_levels, "the change was not saved at once");
        assert!(l.setting_rows(settings::START)[l.opage.row].changed(), "the row is not changed");
        // The keys' Enter (a frame apart: an Enter right after A is that press's own late half)
        step(&mut l, &ctx, vec![], vec![]);
        key(&mut l, &ctx, egui::Key::Enter);
        assert!(!l.options.unlock_all_levels, "Enter did not turn it off");
        assert!(!saved(dir.path()).unlock_all_levels);
        // The mouse: a click on ON
        step(&mut l, &ctx, vec![], vec![]);
        let row = row_of(&l, "unlock_all_levels");
        let on = l.opage.controls[row].iter().find(|(_, v)| *v == Value::Bool(true)).expect("an ON segment").0.center();
        click(&mut l, &ctx, on);
        assert!(l.options.unlock_all_levels, "a click on ON did not turn it on");
        assert!(saved(dir.path()).unlock_all_levels);
        assert!(l.running.is_none(), "a key on OPTIONS started the game");
        // A click on a group shows it
        let mods = l.opage.group_rects[settings::MODS].center();
        click(&mut l, &ctx, mods);
        assert_eq!(l.screen, Screen::Options(settings::MODS));
    }

    #[test]
    fn y_on_an_unchanged_row_does_nothing_and_on_a_changed_one_sets_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        l.open_options(settings::START);
        step(&mut l, &ctx, vec![], vec![]);
        ring_on(&mut l, &ctx, "watch_default");
        pad(&mut l, &ctx, Action::Y);
        assert!(!dir.path().join("scratch/options.txt").exists(), "Y on an unchanged row wrote the options");
        assert!(!l.options.watch_default);
        pad(&mut l, &ctx, Action::Confirm);
        assert!(saved(dir.path()).watch_default);
        // T is Y on the keyboard
        key(&mut l, &ctx, egui::Key::T);
        assert!(!l.options.watch_default && !saved(dir.path()).watch_default, "Y did not set it back");
        assert!(!l.setting_rows(settings::START)[l.opage.row].changed());
    }

    #[test]
    fn return_to_the_launcher_starts_on_changed_from_stock_off_and_y_turns_it_off() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        l.open_options(settings::START);
        step(&mut l, &ctx, vec![], vec![]);
        ring_on(&mut l, &ctx, "return_to_launcher");
        assert!(l.options.return_to_launcher);
        assert!(l.setting_rows(settings::START)[l.opage.row].changed(), "on out of the box, Stock is off");
        pad(&mut l, &ctx, Action::Y);
        assert!(!l.options.return_to_launcher && !saved(dir.path()).return_to_launcher);
    }

    #[test]
    fn start_on_options_turns_no_switch() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        l.open_options(settings::START);
        step(&mut l, &ctx, vec![], vec![]);
        ring_on(&mut l, &ctx, "watch_default");
        pad(&mut l, &ctx, Action::Start);
        key(&mut l, &ctx, egui::Key::F);
        assert!(!l.options.watch_default, "Start or F turned Watch mode");
        assert!(l.running.is_none());
    }

    #[test]
    fn the_sound_pages_menu_music_and_its_volume_are_the_launchers_too() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = opts(dir.path());
        let file = dir.path().join("config.cfg");
        l.config = Ok(file);
        l.reread_men();
        assert_eq!(l.menu_music, Some(1.0), "the game's own start: on, at full");
        let row = |key, kind, origin| Row::new(key, key, "", kind, settings::Origin::Original(origin), Store::Rr(key));
        let volume = row("menu_music_volume", settings::Kind::Range { min: 0.0, max: 1.0, step: 0.05 }, Value::Num(1.0));
        l.apply_setting(&volume, Value::Num(0.25));
        assert_eq!(l.menu_music, Some(0.25), "the volume is heard at once");
        let on = row("menu_music", settings::Kind::Toggle, Value::Bool(true));
        l.apply_setting(&on, Value::Bool(false));
        assert_eq!(l.menu_music, None, "off is off here too");
        assert!(settings::group_rows(settings::START, &l.options, &|_| None).iter().all(|r| !r.key.contains("music")), "one switch, not two");
    }

    #[test]
    fn a_range_row_steps_with_the_pad_and_the_keys_and_writes_rr_config() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        l.open_options(settings::HUD);
        step(&mut l, &ctx, vec![], vec![]);
        ring_on(&mut l, &ctx, "hud_max_aspect");
        // A takes the value; Right and Left step it
        pad(&mut l, &ctx, Action::Confirm);
        assert!(l.opage.adjusting);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        key(&mut l, &ctx, egui::Key::ArrowRight);
        let cfg = dir.path().join("scratch/rr.cfg");
        assert_eq!(crate::config::saved_value(&Ok(cfg.clone()), "hud_max_aspect").as_deref(), Some("1.9"));
        // A again lets go: Left is the groups again
        pad(&mut l, &ctx, Action::Confirm);
        assert!(!l.opage.adjusting);
        // Y sets it back to stock
        pad(&mut l, &ctx, Action::Y);
        let row = &l.setting_rows(settings::HUD)[l.opage.row];
        assert!(!row.changed(), "Y left {:?}", row.value());
        pad(&mut l, &ctx, Action::Move(Dir::Left));
        assert_eq!(l.opage.zone, Zone::Groups);
    }

    #[test]
    fn the_watch_default_opens_the_launcher_in_watch_mode() {
        let dir = tempfile::tempdir().unwrap();
        options::save(&dir.path().join("scratch/options.txt"), &options::Options { watch_default: true, ..Default::default() }).unwrap();
        assert!(opts(dir.path()).observe);
        let dir = tempfile::tempdir().unwrap();
        assert!(!opts(dir.path()).observe);
    }

    #[test]
    fn a_level_not_played_is_picked_at_the_default_difficulty() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        l.recent = vec![super::super::super::recent::Recent { mission: "N".into(), difficulty: Difficulty::Easy, ..Default::default() }];
        l.picked = Some("M".into());
        l.difficulty = Difficulty::Medium;
        step(&mut l, &ctx, vec![], vec![]);
        // Stock: the last pick stays
        l.picked = Some("N".into());
        step(&mut l, &ctx, vec![], vec![]);
        assert_eq!(l.difficulty, Difficulty::Medium);
        l.options.difficulty_default = Some(Difficulty::Hard);
        // A level not played takes the default; one played keeps the pick
        l.picked = Some("M".into());
        step(&mut l, &ctx, vec![], vec![]);
        assert_eq!(l.difficulty, Difficulty::Hard, "a level not played took no default");
        l.difficulty = Difficulty::Easy;
        l.picked = Some("N".into());
        step(&mut l, &ctx, vec![], vec![]);
        assert_eq!(l.difficulty, Difficulty::Easy, "a level played took the default");
    }

    #[test]
    fn the_proof_state_puts_the_ring_on_a_row_and_changes_it_unsaved() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path()).with_page(Some(Screen::Options(settings::START)), None, None, None, Some("unlock_all_levels=on".into()));
        step(&mut l, &ctx, vec![], vec![]);
        assert_eq!((l.opage.zone, l.opage.row), (Zone::Rows, row_of(&l, "unlock_all_levels")));
        assert!(l.options.unlock_all_levels);
        assert!(!dir.path().join("scratch/options.txt").exists(), "the proof wrote the player's options");
    }

    #[test]
    fn a_failed_options_write_is_shown_and_the_row_keeps_what_is_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = opts(dir.path());
        // The options file cannot be written: a folder stands in its place
        std::fs::create_dir_all(dir.path().join("scratch/options.txt")).unwrap();
        l.open_options(settings::START);
        step(&mut l, &ctx, vec![], vec![]);
        ring_on(&mut l, &ctx, "return_to_launcher");
        assert!(l.options.return_to_launcher);
        pad(&mut l, &ctx, Action::Confirm);
        assert!(l.options.return_to_launcher, "the row still says what the next start will use");
        assert!(l.opage.note.as_deref().is_some_and(|n| n.contains("not saved")), "{:?}", l.opage.note);
    }

    #[test]
    fn switching_map_plans_marks_the_plan_list_stale() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = opts(dir.path());
        let key = l.plan_key("M");
        l.plan_flow.refresh(&key, Vec::new, None);
        // MISSION's page
        let rows = l.page_rows(5);
        let row = rows.iter().find(|r| r.key == "map_plans").expect("a map_plans row");
        l.apply_setting(row, Value::Bool(false));
        assert!(!l.plan_flow.current(&key), "switching map_plans must mark the plan list stale");
    }

    #[test]
    fn switching_free_start_marks_the_plan_list_stale() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = opts(dir.path());
        let key = l.plan_key("M");
        l.plan_flow.refresh(&key, Vec::new, None);
        assert!(l.plan_flow.current(&key));
        let before = l.plan_flow.generation;

        // Another setting leaves the plan list current
        let other = settings::Row::new("unlock_all_levels", "Unlock every level", "", settings::Kind::Toggle, settings::Origin::Original(Value::Bool(false)), settings::Store::Launcher);
        l.apply_setting(&other, Value::Bool(true));
        assert!(l.plan_flow.current(&key), "an unrelated setting should keep the plan list");
        assert_eq!(l.plan_flow.generation, before);

        // Switching launcher_free_start marks the plan list stale and clears any cached read failure
        let row = settings::Row::new("launcher_free_start", "Start a team the plan has no start for", "", settings::Kind::Toggle, settings::Origin::Original(Value::Bool(false)), settings::Store::Rr("launcher_free_start"));
        l.plan_failed = Some(key.clone());
        l.apply_setting(&row, Value::Bool(true));
        assert!(!l.plan_flow.current(&key), "switching launcher_free_start must mark the plan list stale");
        assert!(l.plan_flow.generation > before);
        assert_eq!(l.plan_failed, None);

        // Switching it back off marks it stale again
        l.plan_flow.refresh(&key, Vec::new, None);
        assert!(l.plan_flow.current(&key));
        let mut on_row = row.clone();
        on_row.set(Value::Bool(true)).unwrap();
        l.apply_setting(&on_row, Value::Bool(false));
        assert!(!l.plan_flow.current(&key), "switching launcher_free_start off must mark the plan list stale");

        // A failed write leaves the plan list alone
        l.plan_flow.refresh(&key, Vec::new, None);
        std::fs::remove_file(dir.path().join("scratch/rr.cfg")).unwrap();
        std::fs::create_dir_all(dir.path().join("scratch/rr.cfg")).unwrap();
        l.apply_setting(&row, Value::Bool(true));
        assert!(l.plan_flow.current(&key), "a failed write must not mark the plan list stale");
    }

    #[test]
    fn the_look_cards_stay_beside_the_groups_and_inside_the_window_at_every_shape() {
        for size in [[1920.0, 1080.0], [2560.0, 1080.0], [1280.0, 800.0], [3840.0, 2160.0]] {
            let u = lay::unit(size);
            let bx = lay::wide_box(size);
            let cards = look_cards(Rect::from_min_size(Pos2::ZERO, Vec2::new(size[0], size[1])), u);
            let groups_end = bx.x + (GROUPS_X + GROUPS_W) * u;
            let end = bx.x + bx.w - lay::MARGIN * u + 0.5;
            assert!(cards[0].card.left() > groups_end, "{size:?}: {:?}", cards[0].card);
            assert!(cards[2].card.right() <= end, "{size:?}: {:?} past {end}", cards[2].card);
            assert!(cards[0].card.right() < cards[1].card.left() && cards[1].card.right() < cards[2].card.left(), "{size:?}");
            let p = cards[0].picture;
            assert!((p.width() / p.height() - LOOK_PICTURE[0] / LOOK_PICTURE[1]).abs() < 0.01 && cards[0].card.contains_rect(p), "{size:?}: {p:?}");
        }
    }
}
