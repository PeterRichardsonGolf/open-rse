//! OPTIONS > MODS and OPTIONS > LIBRARY.
//!
//! MODS: the install's mods as rr's own MODS page lists them (AVAILABLE: the ones off, ACTIVE: the ones on, in the
//! game's path order, never a campaign mod) with the same rules (`shell::mods_page::ModsPage`), kept in rr's own file
//! in the user data folder (`datapath::save_our_mods`; the game's ModsSettings.txt is only read). A switches the picked
//! mod on or off, X raises and Y lowers an active mod's priority, F1 / L3 shows its ModsContents.txt; the mouse picks
//! a row, clicks its switch, drags an active mod to a new place. The four DISABLE DEFAULT boxes are the group's rows.
//!
//! LIBRARY: the game folder (A types a new one: eframe offers no folder dialog; a folder with no install is refused
//! with the reason), the installs found beside it (`library::scan`, `library::report`), the rr program (read only).

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use super::super::draw::Ink;
use super::super::flow::Screen;
use super::super::focus::{Action, Dir};
use super::super::library;
use super::super::settings::{self, Value};
use super::super::tokens::{ACCENT, BG, BODY, DIM, LINE, PANEL, RADIUS, RAISED, SELECTED, TEXT};
use super::super::widgets::HelpOverlay;
use super::options_page::{self as op, Zone};
use crate::shell::mods_page::ModsPage;

/// MODS' own state; made again each time OPTIONS opens
#[derive(Default)]
pub struct ModsState {
    /// The install's mods, read when the group shows
    pub page: Option<ModsPage>,
    /// The list with the ring: 0 AVAILABLE, 1 ACTIVE
    pub list: usize,
    /// The picked mod's ModsContents.txt over the page
    pub help: Option<HelpOverlay>,
    /// What went wrong keeping the last change
    pub note: Option<String>,
    /// Each list's first row shown
    pub top: [usize; 2],
    /// Where the last frame drew each list's rows
    pub bodies: Vec<Rect>,
    /// When the install's mods folder last changed, as the list was read
    pub stamp: Option<std::time::SystemTime>,
    /// For each mod shown, how many menu texts it blanks that the stock game has text for (read once per mod)
    pub blanks: std::collections::HashMap<String, usize>,
}

/// LIBRARY's own state; made again each time OPTIONS opens
#[derive(Default)]
pub struct LibraryState {
    /// The row with the ring: 0 the game folder, 1 the installs found, 2 the rr program
    pub row: usize,
    /// The path being typed for the game folder (None: not typing)
    pub typed: Option<String>,
    /// The typed field has been given the keyboard
    pub focused: bool,
    /// Why the last folder typed was refused
    pub note: Option<String>,
    /// The installs found, as `library::report` writes them (read when the group shows)
    pub report: Option<String>,
    /// The report's first line shown
    pub scroll: usize,
}

/// LIBRARY's rows
pub const LIBRARY_ROWS: usize = 3;

// The lists: their header, a row, the rows shown, the gap between the two, a row's switch
const LIST_HEAD: f32 = 28.0;
const LIST_ROW: f32 = 36.0;
const LIST_ROWS: usize = 8;
const LIST_GAP: f32 = 24.0;
const SWITCH_W: f32 = 64.0;
const SWITCH_PAD: f32 = 4.0;
const LIST_TEXT: u32 = 14;
// The note under the lists
const UNDER_LISTS: f32 = 30.0;
// LIBRARY: the installs' box, a line of it
const REPORT_H: f32 = 300.0;
const REPORT_LINE: f32 = 22.0;
const REPORT_TEXT: f32 = 14.0;

/// The words of the page (the string table's where it has them: the button words over A, X and Y)
const SWITCHED_HELP: &str = "A mod lower in ACTIVE is searched first: where two mods change the same file, the lower one wins. A change applies at the next mission start.";
const CONTENTS: &str = "Mod contents";
const NO_FOLDER: &str = "No user data folder: the mods could not be kept.";
const GAME_FOLDER: &str = "Game folder";
const GAME_FOLDER_HELP: &str = "The game the launcher and the engine read. A types the folder of another install.";
const INSTALLS: &str = "Installs found";
const RR_PROGRAM: &str = "Engine program";
const RR_MISSING: &str = "not found beside the launcher";
const CHANGE: &str = "CHANGE";
const USE_FOLDER: &str = "Use this folder";
const CANCEL: &str = "Cancel";
const NOT_A_FOLDER: &str = "no folder there";
pub(super) const NO_LIST: &str = "No active mod has these items: the box stays off.";

impl super::Launcher {
    /// The install's mods, read the first time the group asks
    fn mods_list(&mut self) -> &mut ModsPage {
        if self.modsg.page.is_none() {
            self.modsg.stamp = self.mods_stamp();
            self.modsg.page = Some(ModsPage::read(&self.dp.root.clone()));
        }
        self.modsg.page.as_mut().expect("just read")
    }

    /// When the install's mods folder last changed (a mod put in or taken out)
    fn mods_stamp(&self) -> Option<std::time::SystemTime> {
        crate::util::find_path(&self.dp.root, "mods").and_then(|d| std::fs::metadata(d).ok()).and_then(|m| m.modified().ok())
    }

    /// A mod put in or taken out of the install while MODS shows: the lists are read again and a box whose list no
    /// active mod has any more is switched off, as rr's page does when the mods change
    pub(super) fn mods_refresh_if_changed(&mut self) {
        if self.modsg.page.is_none() || self.mods_stamp() == self.modsg.stamp {
            return;
        }
        self.modsg.page = None;
        self.modsg.blanks.clear();
        self.mods_list();
        self.mods_clear_boxes();
    }

    /// Whether an active mod has the kit list the box `which` is for, read without changing the page
    pub(super) fn mods_supplied(&self, which: usize) -> bool {
        let root = &self.dp.root;
        let file = crate::shell::mods_page::BOX_FILES[which];
        let active = match &self.modsg.page {
            Some(p) => p.active(),
            None => ModsPage::read(root).active(),
        };
        active.iter().any(|m| crate::util::find_path(root, &format!("mods/{m}/{file}")).is_some_and(|p| p.is_file()))
    }

    /// How many menu texts the mod `name` blanks that the launcher then shows as the stock text
    pub(super) fn mods_blanked(&mut self, name: &str) -> usize {
        if let Some(n) = self.modsg.blanks.get(name) {
            return *n;
        }
        let n = crate::util::find_path(&self.dp.root, &format!("mods/{name}")).filter(|d| d.is_dir())
            .map_or(0, |dir| crate::shell::tables::blanked_by(&dir, &self.strings));
        self.modsg.blanks.insert(name.to_string(), n);
        n
    }

    /// The MODS line for a mod that blanks `n` texts, or None when it blanks none; the short form for a narrow row
    pub(super) fn blanks_line(n: usize, short: bool) -> Option<String> {
        let texts = if n == 1 { "text" } else { "texts" };
        match (n, short) {
            (0, _) => None,
            (_, false) => Some(format!("Blanks {n} menu {texts}; the launcher shows the Stock text.")),
            (_, true) => Some(format!("Blanks {n} {texts}: Stock used")),
        }
    }

    /// The rows of AVAILABLE (0) and ACTIVE (1)
    pub(super) fn mods_rows(&mut self, list: usize) -> Vec<String> {
        self.mods_list().rows(list)
    }

    /// The mod with the ring
    pub(super) fn mods_picked(&mut self) -> Option<String> {
        let list = self.modsg.list;
        self.mods_list().picked_mod(list)
    }

    /// Keeps the active mods in rr's own file for the install
    fn mods_keep(&mut self) {
        let root = self.dp.root.clone();
        let active = self.mods_list().active();
        self.modsg.note = match crate::gamedata::mods_config_dir() {
            None => Some(NO_FOLDER.to_string()),
            Some(dir) => crate::datapath::save_our_mods(&dir, &root, &active).err().map(|e| format!("The mods could not be kept: {e}")),
        };
        self.mods_clear_boxes();
    }

    /// An active mod has the kit list the DISABLE DEFAULT box `which` is for (rr's page greys the box otherwise)
    pub(super) fn mods_have_list(&mut self, which: usize) -> bool {
        let root = self.dp.root.clone();
        let file = crate::shell::mods_page::BOX_FILES[which];
        self.mods_list().active().iter().any(|m| crate::util::find_path(&root, &format!("mods/{m}/{file}")).is_some_and(|p| p.is_file()))
    }

    /// A box switched on whose list no active mod has any more is switched off, as rr's page does when the mods change
    fn mods_clear_boxes(&mut self) {
        let Ok(cfg) = self.config.clone() else { return };
        for (which, cvar) in crate::shell::mods_page::BOX_CVARS.iter().enumerate() {
            let on = crate::config::saved_value(&Ok(cfg.clone()), cvar).is_some_and(|w| w.trim() == "1" || w.trim().eq_ignore_ascii_case("true"));
            if on && !self.mods_have_list(which) {
                if let Err(e) = settings::write_rr(&cfg, cvar, &Value::Bool(false)) {
                    self.modsg.note = Some(e);
                }
            }
        }
    }

    /// Switches the mod `name` on or off, and keeps it
    fn mods_switch(&mut self, name: &str) {
        let on = !self.mods_list().active().iter().any(|n| n == name);
        self.mods_list().set(name, on);
        self.mods_keep();
    }

    /// Moves an active mod `by` places in the path order (1: searched before the one after it), and keeps it
    fn mods_move(&mut self, name: &str, by: i32) {
        if self.mods_list().move_mod(name, by) {
            self.mods_keep();
        }
    }

    /// Shows the mod's ModsContents.txt, the file the game's options window shows for it
    fn mods_help(&mut self, name: &str) {
        let mut h = HelpOverlay::open(&self.dp, &format!("mods/{name}/ModsContents.txt"));
        h.title = name.to_string();
        self.modsg.help = Some(h);
    }

    /// An action with the ring in the mods' lists
    pub(super) fn mods_act(&mut self, a: Action) {
        let list = self.modsg.list;
        let rows = self.mods_rows(list);
        let at = self.mods_list().pick(list);
        // The ring holds the mod by its name, as rr's page does: it stays on a mod that moves
        self.mods_list().pick_row(list, at);
        let picked = rows.get(at).cloned();
        match a {
            Action::Move(Dir::Up) if at > 0 => self.mods_list().pick_row(list, at - 1),
            Action::Move(Dir::Down) if at + 1 < rows.len() => self.mods_list().pick_row(list, at + 1),
            Action::Move(Dir::Down) => {
                self.opage.zone = Zone::Rows;
                self.opage.row = 0;
            }
            Action::Move(Dir::Left) if list == 1 => self.modsg.list = 0,
            Action::Move(Dir::Left) => self.opage.zone = Zone::Groups,
            Action::Move(Dir::Right) if list == 0 => self.modsg.list = 1,
            Action::Confirm => {
                if let Some(n) = picked {
                    self.mods_switch(&n);
                }
            }
            Action::X | Action::Y if list == 1 => {
                if let Some(n) = picked {
                    self.mods_move(&n, if a == Action::X { 1 } else { -1 });
                }
            }
            Action::Help | Action::L3 => {
                if let Some(n) = picked {
                    self.mods_help(&n);
                }
            }
            _ => {}
        }
    }

    /// The foot's prompts with the ring in the lists: the game's button words
    pub(super) fn mods_prompts(&mut self) -> Vec<(Vec<Action>, String)> {
        let list = self.modsg.list;
        if self.mods_picked().is_none() {
            return Vec::new();
        }
        let mut items = vec![(vec![Action::Confirm], self.word(if list == 0 { "OMW_ACTIVATE_MOD" } else { "OMW_DEACTIVATE_MOD" }))];
        if list == 1 {
            items.push((vec![Action::X], self.word("OMW_INCREASE_MOD_PRIORITY")));
            items.push((vec![Action::Y], self.word("OMW_DECREASE_MOD_PRIORITY")));
        }
        let help = if self.prompt_set() == super::super::prompts::Set::Keys { Action::Help } else { Action::L3 };
        items.push((vec![help], CONTENTS.to_string()));
        items
    }

    /// Draws the two lists from `top` across `x0..right`; the rows' top under them
    pub(super) fn mods_draw(&mut self, ui: &egui::Ui, ink: &Ink, x0: f32, right: f32, top: f32) -> f32 {
        let u = ink.cx.u;
        let focused = self.opage.zone == Zone::Mods;
        let w = (right - x0 - LIST_GAP * u) / 2.0;
        let mut drag: Option<(String, usize)> = None;
        self.modsg.bodies.clear();
        for list in 0..2 {
            let left = x0 + list as f32 * (w + LIST_GAP * u);
            let head = Rect::from_min_size(Pos2::new(left, top), Vec2::new(w, LIST_HEAD * u));
            let word = self.word(if list == 0 { "OMW_AVAILABLE_MODS" } else { "OMW_ACTIVE_MODS" }).to_uppercase();
            ink.say_in(op::ROW_TEXT, head, Align::Min, 0.0, &word, TEXT);
            let body = Rect::from_min_size(Pos2::new(left, head.bottom()), Vec2::new(w, LIST_ROWS as f32 * LIST_ROW * u));
            ink.round(body, RADIUS, PANEL);
            self.modsg.bodies.push(body);
            let rows = self.mods_rows(list);
            let pick = self.mods_list().pick(list);
            // The picked row kept in view
            let mut first = self.modsg.top[list].min(rows.len().saturating_sub(LIST_ROWS));
            if pick < first {
                first = pick;
            } else if pick >= first + LIST_ROWS {
                first = pick + 1 - LIST_ROWS;
            }
            if ui.rect_contains_pointer(body) {
                let wheel = ui.input(|i| i.smooth_scroll_delta.y);
                if wheel.abs() >= LIST_ROW * u {
                    first = if wheel > 0.0 { first.saturating_sub(1) } else { (first + 1).min(rows.len().saturating_sub(LIST_ROWS)) };
                }
            }
            self.modsg.top[list] = first;
            for (k, name) in rows.iter().enumerate().skip(first).take(LIST_ROWS) {
                let r = Rect::from_min_size(Pos2::new(left, body.top() + (k - first) as f32 * LIST_ROW * u), Vec2::new(w, LIST_ROW * u));
                let switch = Rect::from_min_max(Pos2::new(r.right() - SWITCH_W * u, r.top() + SWITCH_PAD * u), Pos2::new(r.right() - SWITCH_PAD * u, r.bottom() - SWITCH_PAD * u));
                let id = egui::Id::new(("mods-row", list, name.as_str()));
                let resp = ui.interact(r, id, if list == 1 { Sense::click_and_drag() } else { Sense::click() });
                let sw = ui.interact(switch, id.with("switch"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                let on = k == pick;
                if on {
                    ink.round(r, RADIUS, SELECTED);
                    ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.top()), Pos2::new(r.left() + op::FOOT * u, r.bottom())), ACCENT);
                }
                ink.say_in(LIST_TEXT, Rect::from_min_max(r.min, Pos2::new(switch.left(), r.bottom())), Align::Min, op::INSET * u / 2.0, name, if on || resp.hovered() { TEXT } else { BODY });
                // A mod that blanks stock texts says so, beside its name, when the row has the room
                let blanked = self.mods_blanked(name);
                let room = switch.left() - r.left() - op::INSET * u - ink.text_w(LIST_TEXT, name) - op::INSET * u;
                let line = [false, true].into_iter().filter_map(|short| Self::blanks_line(blanked, short)).find(|l| ink.text_w(LIST_TEXT, l) <= room);
                if let Some(line) = line {
                    ink.say_in(LIST_TEXT, Rect::from_min_max(r.min, Pos2::new(switch.left(), r.bottom())), Align::Max, op::INSET * u / 2.0, &line, DIM);
                }
                ink.round(switch, RADIUS, if list == 1 { SELECTED } else { RAISED });
                ink.say_in(LIST_TEXT, switch, Align::Center, 0.0, if list == 1 { "ON" } else { "OFF" }, if list == 1 || sw.hovered() { TEXT } else { DIM });
                if on && focused && self.modsg.list == list {
                    ink.ring(r);
                }
                if sw.clicked() {
                    self.opage.zone = Zone::Mods;
                    self.modsg.list = list;
                    self.mods_list().pick_row(list, k);
                    self.mods_switch(name);
                } else if resp.clicked() || resp.drag_started() {
                    self.opage.zone = Zone::Mods;
                    self.modsg.list = list;
                    self.mods_list().pick_row(list, k);
                }
                if resp.drag_stopped() {
                    drag = Some((name.clone(), k));
                }
            }
            // A drag in ACTIVE: the mod goes to the row let go over
            if list == 1 {
                if let Some((name, from)) = drag.take() {
                    let at = ui.ctx().pointer_interact_pos().or_else(|| ui.ctx().pointer_latest_pos());
                    // Let go inside the list only: over its header or below it, nothing moves
                    if let Some(p) = at.filter(|p| body.contains(*p)) {
                        let to = (first as f32 + ((p.y - body.top()) / (LIST_ROW * u)).floor()).clamp(0.0, rows.len().saturating_sub(1) as f32) as usize;
                        let mut moved = false;
                        for _ in 0..from.abs_diff(to) {
                            moved |= self.mods_list().move_mod(&name, if to > from { 1 } else { -1 });
                        }
                        if moved {
                            self.mods_keep();
                        }
                    }
                }
            }
            ink.cx.p.rect_stroke(body, RADIUS * u, Stroke::new(1.0, LINE), StrokeKind::Inside);
        }
        let under = top + (LIST_HEAD + LIST_ROWS as f32 * LIST_ROW) * u;
        ink.body(Rect::from_min_size(Pos2::new(x0, under + op::ROW_GAP * u), Vec2::new(right - x0, UNDER_LISTS * u)), op::HELP_TEXT, 1, SWITCHED_HELP, DIM);
        under + (UNDER_LISTS + op::ROW_GAP) * u
    }

    /// Whether a MODS row may be set to `v`: a box is switched on only while an active mod has its list (else the
    /// page says why)
    pub(super) fn mods_box_takes(&mut self, row: usize, v: &Value) -> bool {
        if *v != Value::Bool(true) || row >= crate::shell::mods_page::BOX_CVARS.len() || self.mods_have_list(row) {
            return true;
        }
        self.modsg.note = Some(NO_LIST.to_string());
        false
    }

    /// The rr program the launcher starts
    pub(super) fn library_rr(&self) -> PathBuf {
        self.rr.clone()
    }

    /// The folder of the game in use
    fn library_folder(&self) -> PathBuf {
        self.game_dir.clone().unwrap_or_else(|| self.dp.root.clone())
    }

    /// The installs found in the folder holding the game in use, the game itself first when that folder does not
    /// hold it, as `library::report` writes them
    fn library_scan(&mut self) -> String {
        let here = self.library_folder();
        let mut found = here.parent().map(library::scan).unwrap_or_default();
        if !found.iter().any(|i| i.root == here) {
            found.splice(0..0, library::scan(&here));
        }
        library::report(&found)
    }

    /// An action with the ring in LIBRARY
    pub(super) fn library_act(&mut self, a: Action) {
        let st = &mut self.libg;
        match a {
            Action::Move(Dir::Up) => st.row = st.row.saturating_sub(1),
            Action::Move(Dir::Down) => st.row = (st.row + 1).min(LIBRARY_ROWS - 1),
            Action::Move(Dir::Left) => self.opage.zone = Zone::Groups,
            // Page Down and the stick down show the lines below, Page Up those above
            Action::Scroll(v) => st.scroll = if v > 0.0 { st.scroll + 1 } else { st.scroll.saturating_sub(1) },
            Action::Confirm if st.row == 0 => self.library_type(),
            _ => {}
        }
    }

    /// Opens the typed field on the folder in use
    pub(super) fn library_type(&mut self) {
        self.libg.typed = Some(self.library_folder().to_string_lossy().into_owned());
        self.libg.focused = false;
        self.libg.note = None;
    }

    /// Takes the typed folder: an install is kept for rr and read at once, anything else is refused with the reason
    /// (the folder in use stays)
    pub(super) fn library_take_typed(&mut self) {
        let Some(text) = self.libg.typed.clone() else { return };
        let dir = PathBuf::from(text.trim());
        let why = if !dir.is_dir() {
            Some(NOT_A_FOLDER.to_string())
        } else {
            crate::gamedata::not_an_install(&dir).map(|why| {
                let held = library::scan(&dir);
                if held.is_empty() {
                    why
                } else {
                    format!("it holds {} games, not one: type one of their folders ({})", held.len(), held.iter().map(|i| i.root.display().to_string()).collect::<Vec<_>>().join(", "))
                }
            })
        };
        match why {
            Some(why) => self.libg.note = Some(format!("{}: {why}", dir.display())),
            None => self.library_use(&dir),
        }
    }

    /// Makes `dir` the game folder: kept as rr's game_dir line, and the launcher read again over it, still on LIBRARY
    fn library_use(&mut self, dir: &Path) {
        // Kept whole: a folder typed relative to where the launcher started means nothing at the next start
        let whole = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        let dir = whole.as_path();
        if let Err(e) = self.config.clone().and_then(|cfg| settings::write_rr(&cfg, "game_dir", &Value::Word(dir.to_string_lossy().into_owned()))) {
            self.libg.note = Some(e);
            return;
        }
        let mut next = super::Launcher::new_in(self.rr.clone(), Some(dir.to_path_buf()), dir, self.scratch.clone());
        next.pad = std::mem::take(&mut self.pad);
        next.options_from = self.options_from;
        next.screen = Screen::Options(settings::LIBRARY);
        next.opage.zone = Zone::Library;
        *self = next;
    }

    /// The foot's prompts with the ring in LIBRARY
    pub(super) fn library_prompts(&self) -> Vec<(Vec<Action>, String)> {
        if self.libg.typed.is_some() {
            return vec![(vec![Action::Confirm], USE_FOLDER.to_string()), (vec![Action::Back], CANCEL.to_string())];
        }
        if self.libg.row == 0 {
            return vec![(vec![Action::Confirm], op::CHANGE.to_string())];
        }
        Vec::new()
    }

    /// Draws LIBRARY's three rows from `top` across `x0..right`
    pub(super) fn library_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, x0: f32, right: f32, top: f32) {
        let u = ink.cx.u;
        if self.libg.report.is_none() {
            self.libg.report = Some(self.library_scan());
        }
        let focused = self.opage.zone == Zone::Library;
        let heights = [op::ROW_H, REPORT_H, op::ROW_H];
        let mut y = top;
        for (k, h) in heights.iter().enumerate() {
            let r = Rect::from_min_max(Pos2::new(x0, y), Pos2::new(right, y + h * u));
            y = r.bottom() + op::ROW_GAP * u;
            let resp = ui.interact(r, egui::Id::new(("library-row", k)), Sense::click());
            if resp.clicked() {
                self.opage.zone = Zone::Library;
                self.libg.row = k;
            }
            ink.round(r, RADIUS, PANEL);
            if focused && self.libg.row == k {
                ink.ring(r);
            }
            let tx = r.left() + op::INSET * u;
            let title = [GAME_FOLDER, INSTALLS, RR_PROGRAM][k].to_uppercase();
            ink.say(op::ROW_TEXT, Pos2::new(tx, r.top() + op::TITLE_Y * u), Align::Min, &title, TEXT);
            let line = Rect::from_min_max(Pos2::new(tx, r.top() + op::HELP_Y * u - 4.0 * u), Pos2::new(r.right() - op::INSET * u, r.bottom() - 8.0 * u));
            match k {
                0 => {
                    let change = Rect::from_min_size(Pos2::new(r.right() - op::INSET * u - op::TOGGLE_W * u, r.top() + op::HELP_Y * u - op::CONTROL_H * u / 2.0 + 2.0 * u), Vec2::new(op::TOGGLE_W * u, op::CONTROL_H * u));
                    let text_r = Rect::from_min_max(line.min, Pos2::new(change.left() - op::INSET * u, line.bottom()));
                    if let Some(mut typed) = self.libg.typed.take() {
                        let field = egui::TextEdit::singleline(&mut typed).font(egui::FontId::proportional(op::HELP_TEXT * u)).text_color(TEXT).background_color(BG);
                        let fr = ui.put(Rect::from_min_size(text_r.min, Vec2::new(text_r.width(), op::CONTROL_H * u)), field);
                        if !self.libg.focused {
                            fr.request_focus();
                            self.libg.focused = true;
                        }
                        let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                        self.libg.typed = Some(typed);
                        if fr.lost_focus() && enter {
                            self.library_take_typed();
                        } else if esc {
                            self.libg.typed = None;
                        }
                    } else {
                        let path = self.library_folder().display().to_string();
                        ink.body(text_r, op::HELP_TEXT, 1, &path, BODY);
                        ink.body(Rect::from_min_size(Pos2::new(text_r.left(), text_r.top() + op::HELP_TEXT * 1.5 * u), text_r.size()), op::HELP_TEXT, 1, GAME_FOLDER_HELP, DIM);
                    }
                    let cr = ui.interact(change, egui::Id::new("library-change"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    ink.round(change, RADIUS, RAISED);
                    ink.say_in(op::CONTROL_TEXT, change, Align::Center, 0.0, CHANGE, if cr.hovered() { TEXT } else { DIM });
                    if cr.clicked() {
                        self.opage.zone = Zone::Library;
                        self.libg.row = 0;
                        self.library_type();
                    }
                }
                1 => {
                    let report = self.libg.report.clone().unwrap_or_default();
                    let lines: Vec<&str> = report.lines().collect();
                    let shown = ((line.height() / (REPORT_LINE * u)).floor() as usize).max(1);
                    if ui.rect_contains_pointer(line) {
                        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
                        if wheel.abs() >= REPORT_LINE * u {
                            self.libg.scroll = if wheel > 0.0 { self.libg.scroll.saturating_sub(1) } else { self.libg.scroll + 1 };
                        }
                    }
                    self.libg.scroll = self.libg.scroll.min(lines.len().saturating_sub(shown));
                    let here = self.library_folder().display().to_string();
                    for (i, l) in lines.iter().skip(self.libg.scroll).take(shown).enumerate() {
                        let colour = if l.ends_with(&here) { TEXT } else if l.starts_with(' ') { DIM } else { BODY };
                        let lr = Rect::from_min_size(Pos2::new(line.left(), line.top() + i as f32 * REPORT_LINE * u), Vec2::new(line.width(), REPORT_LINE * u));
                        ink.body(lr, REPORT_TEXT, 1, l, colour);
                    }
                }
                _ => {
                    let rr = self.library_rr();
                    let text = if rr.exists() { rr.display().to_string() } else { format!("{} ({RR_MISSING})", rr.display()) };
                    ink.body(line, op::HELP_TEXT, 1, &text, BODY);
                }
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::super::Launcher;
    use super::super::options_page::Zone;
    use crate::launcher::flow::Screen;
    use crate::launcher::focus::{Action, Dir};
    use crate::launcher::settings;
    use eframe::egui;
    use std::path::Path;

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    // An install with the four campaign mods and three mods, Alpha and Charlie on in ModsSettings.txt
    fn install(r: &Path) {
        write(r, "data/map/a.rsb", "");
        write(r, "data/texture/a.rsb", "");
        write(r, "data/mission/mission.lst", "");
        for pack in ["Rainbow Six", "Take Down", "Black Ops"] {
            write(r, &format!("mods/{pack}/kit/primary.itm"), pack);
        }
        write(r, "mods/Alpha/kit/primary.itm", "alpha");
        write(r, "mods/Bravo/kit/secondary.itm", "bravo");
        write(r, "mods/Charlie/kit/special.itm", "charlie");
        write(r, "ModsSettings.txt", MODS_SETTINGS);
    }

    const MODS_SETTINGS: &str = "// MODS SETTINGS - LIST OF MODS ACTIVE ON THIS SYSTEM\n\"\\mods\\Alpha\"\n\"\\mods\\Charlie\"\n";

    fn ours(dir: &Path) -> std::path::PathBuf {
        dir.join("scratch/user")
    }

    fn launcher(dir: &Path) -> Launcher {
        crate::gamedata::set_mods_config_for_test(ours(dir));
        Launcher::new_in(dir.join("no-such-rr"), None, dir, Some(dir.join("scratch")))
    }

    fn step(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>, pad: Vec<Action>) {
        let input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0))), ..Default::default() };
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

    /// The mods our file keeps for the install, in its order
    fn kept(dir: &Path) -> Vec<String> {
        let text = crate::datapath::read_our_mods(&ours(dir), dir).expect("our file");
        crate::datapath::read_mods_settings(&text)
    }

    fn on_mods(l: &mut Launcher, ctx: &egui::Context) {
        l.open_options(settings::MODS);
        step(l, ctx, vec![], vec![]);
        pad(l, ctx, Action::Move(Dir::Right));
        assert_eq!(l.opage.zone, Zone::Mods, "Right from the groups goes into the mods");
    }

    #[test]
    fn mods_on_off_and_order_are_kept_in_our_file_not_modssettings() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        assert_eq!(l.mods_rows(0), ["Bravo"], "AVAILABLE: the mods that are off, never a campaign mod");
        assert_eq!(l.mods_rows(1), ["Alpha", "Charlie"], "ACTIVE: as rr's page lists them");
        assert_eq!(l.modsg.list, 0, "the ring starts on AVAILABLE");
        // A switches Bravo on
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(l.mods_rows(1), ["Alpha", "Charlie", "Bravo"]);
        assert_eq!(kept(dir.path()), ["Alpha", "Charlie", "Bravo"]);
        // On ACTIVE, Alpha: X raises its priority (searched before Charlie), Y lowers it again
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(l.modsg.list, 1);
        assert_eq!(l.mods_picked(), Some("Alpha".to_string()));
        pad(&mut l, &ctx, Action::X);
        assert_eq!(kept(dir.path()), ["Charlie", "Alpha", "Bravo"]);
        assert_eq!(l.mods_picked(), Some("Alpha".to_string()), "the ring stays on the mod it moved");
        pad(&mut l, &ctx, Action::Y);
        assert_eq!(kept(dir.path()), ["Alpha", "Charlie", "Bravo"]);
        // The keys: R raises, Enter switches off
        key(&mut l, &ctx, egui::Key::R);
        assert_eq!(kept(dir.path()), ["Charlie", "Alpha", "Bravo"]);
        key(&mut l, &ctx, egui::Key::Enter);
        assert_eq!(kept(dir.path()), ["Charlie", "Bravo"]);
        assert_eq!(l.mods_rows(0), ["Alpha"]);
        // ModsSettings.txt is only ever read
        assert_eq!(std::fs::read_to_string(dir.path().join("ModsSettings.txt")).unwrap(), MODS_SETTINGS);
        // LB / RB stay the groups
        pad(&mut l, &ctx, Action::RB);
        assert_eq!(l.screen, Screen::Options(settings::LIBRARY));
    }

    #[test]
    fn a_removed_mod_drops_out_and_the_rest_keep_their_order() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        crate::datapath::save_our_mods(&ours(dir.path()), dir.path(), &["Charlie".into(), "Gone".into(), "Alpha".into()]).unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        assert_eq!(l.mods_rows(1), ["Charlie", "Alpha"], "a mod whose folder is gone is not listed");
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(kept(dir.path()), ["Charlie", "Alpha", "Bravo"]);
    }

    #[test]
    fn f1_on_a_mod_opens_its_contents_file() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        write(dir.path(), "mods/Alpha/ModsContents.txt", "// Mods Contents\nNAME\t\t\"Alpha\"\nVERSION\t\t\"1.00\"\n");
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(l.mods_picked(), Some("Alpha".to_string()));
        key(&mut l, &ctx, egui::Key::F1);
        let help = l.modsg.help.as_ref().expect("F1 opens the help");
        assert_eq!(help.lines, ["// Mods Contents", "NAME\t\t\"Alpha\"", "VERSION\t\t\"1.00\""]);
        assert_eq!(help.title, "Alpha");
        // B closes it and stays on MODS; the pad's L3 opens it too
        pad(&mut l, &ctx, Action::Back);
        assert!(l.modsg.help.is_none());
        assert_eq!(l.screen, Screen::Options(settings::MODS));
        // While it shows, the page takes no action
        pad(&mut l, &ctx, Action::L3);
        assert!(l.modsg.help.is_some());
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(l.mods_rows(1), ["Alpha", "Charlie"]);
        pad(&mut l, &ctx, Action::Back);
        // A mod with no contents file says the game's no-help line
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::L3);
        assert_eq!(l.modsg.help.as_ref().unwrap().lines, ["HELP_NO_HELP_AVAILABLE"]);
    }

    #[test]
    fn the_disable_default_boxes_are_rows_under_the_mods_and_write_rrs_settings() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        let keys: Vec<&str> = l.setting_rows(settings::MODS).iter().map(|r| r.key).collect();
        assert_eq!(keys, crate::shell::mods_page::BOX_CVARS);
        // Down from the lists' last row goes to the boxes, Up from the first box back to the lists
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        assert_eq!(l.opage.zone, Zone::Rows);
        assert_eq!(l.opage.row, 0);
        pad(&mut l, &ctx, Action::Confirm);
        let cfg = Ok(dir.path().join("scratch/rr.cfg"));
        assert_eq!(crate::config::saved_value(&cfg, "disable_default_primary").as_deref(), Some("1"), "rr reads 1 / 0");
        assert_eq!(l.setting_rows(settings::MODS)[0].value(), settings::Value::Bool(true));
        pad(&mut l, &ctx, Action::Move(Dir::Up));
        assert_eq!(l.opage.zone, Zone::Mods);
    }

    #[test]
    fn a_box_no_active_mod_has_the_list_for_stays_off_and_is_cleared_when_its_mod_goes() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        let cfg = Ok(dir.path().join("scratch/rr.cfg"));
        let secondary = || crate::config::saved_value(&cfg, "disable_default_secondary");
        // Only Bravo (off) has secondary items: the box is refused, with the reason
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        assert_eq!((l.opage.zone, l.opage.row), (Zone::Rows, 1));
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(secondary(), None);
        assert!(l.opage.note.as_deref().is_some_and(|n| n.contains("No active mod")), "{:?}", l.opage.note);
        // Bravo on: the box takes it
        pad(&mut l, &ctx, Action::Move(Dir::Up));
        pad(&mut l, &ctx, Action::Move(Dir::Up));
        assert_eq!(l.opage.zone, Zone::Mods);
        assert_eq!(l.mods_picked(), Some("Bravo".to_string()));
        pad(&mut l, &ctx, Action::Confirm);
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(secondary().as_deref(), Some("1"));
        // Bravo off again: the box is cleared, as rr's page clears it
        pad(&mut l, &ctx, Action::Move(Dir::Up));
        pad(&mut l, &ctx, Action::Move(Dir::Up));
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        for _ in 0..2 {
            pad(&mut l, &ctx, Action::Move(Dir::Down));
        }
        assert_eq!(l.mods_picked(), Some("Bravo".to_string()));
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(secondary().as_deref(), Some("0"));
    }

    #[test]
    fn a_folder_without_an_install_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let empty = dir.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.open_options(settings::LIBRARY);
        step(&mut l, &ctx, vec![], vec![]);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(l.opage.zone, Zone::Library);
        // A on GAME FOLDER: the typed path field (eframe has no folder dialog)
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(l.libg.typed.as_deref(), Some(dir.path().to_string_lossy().as_ref()), "it opens on the folder in use");
        l.libg.typed = Some(empty.to_string_lossy().into_owned());
        l.library_take_typed();
        let note = l.libg.note.clone().expect("the reason");
        assert!(note.contains("no game data there"), "{note}");
        assert_eq!(l.game_dir, None, "the old folder stays");
        assert_eq!(crate::config::saved_game_dir(&dir.path().join("scratch/rr.cfg")), None);
        // A folder that is an install is taken: kept for rr and read at once
        let other = dir.path().join("other");
        install(&other);
        write(&other, "mods/Delta/kit/primary.itm", "delta");
        l.libg.typed = Some(other.to_string_lossy().into_owned());
        l.library_take_typed();
        assert_eq!(l.game_dir, Some(other.clone()));
        assert_eq!(crate::config::saved_game_dir(&dir.path().join("scratch/rr.cfg")), Some(other.clone()));
        assert_eq!(l.screen, Screen::Options(settings::LIBRARY), "still on LIBRARY");
        l.open_options(settings::MODS);
        step(&mut l, &ctx, vec![], vec![]);
        assert!(l.mods_rows(0).contains(&"Delta".to_string()), "the new install's mods");
    }

    #[test]
    fn library_lists_the_installs_found_and_the_rr_program() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.open_options(settings::LIBRARY);
        step(&mut l, &ctx, vec![], vec![]);
        let found = l.libg.report.clone().expect("the scan");
        assert!(found.contains(&dir.path().display().to_string()), "{found}");
        assert!(found.contains("Mod: Alpha"), "{found}");
        assert_eq!(l.library_rr(), dir.path().join("no-such-rr"));
    }

    #[test]
    fn a_mod_removed_while_shown_drops_out_and_its_box_is_cleared_and_greyed() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        std::fs::create_dir_all(dir.path().join("scratch")).unwrap();
        std::fs::write(dir.path().join("scratch/rr.cfg"), "disable_default_primary 1\n").unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        assert_eq!(l.mods_rows(1), ["Alpha", "Charlie"]);
        assert!(!l.setting_rows(settings::MODS)[0].inert, "Alpha has primary items");
        // Alpha, the only mod with primary items, is taken out of the install while the page shows
        std::fs::remove_dir_all(dir.path().join("mods/Alpha")).unwrap();
        step(&mut l, &ctx, vec![], vec![]);
        assert_eq!(l.mods_rows(1), ["Charlie"]);
        let cfg = Ok(dir.path().join("scratch/rr.cfg"));
        assert_eq!(crate::config::saved_value(&cfg, "disable_default_primary").as_deref(), Some("0"), "the box is cleared, as rr's page clears it");
        assert!(l.setting_rows(settings::MODS)[0].inert, "and greyed: no active mod has primary items");
        assert!(l.setting_rows(settings::MODS)[1].inert, "secondary: only Bravo has it, and Bravo is off");
    }

    #[test]
    fn page_down_scrolls_the_installs_down() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        for k in 0..30 {
            write(dir.path(), &format!("mods/M{k:02}/kit/primary.itm"), "x");
        }
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.open_options(settings::LIBRARY);
        step(&mut l, &ctx, vec![], vec![]);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Scroll(1.0));
        assert_eq!(l.libg.scroll, 1, "Page Down / the stick down shows the lines below");
        pad(&mut l, &ctx, Action::Scroll(-1.0));
        assert_eq!(l.libg.scroll, 0);
    }

    #[test]
    fn a_drop_outside_the_list_moves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        let body = l.modsg.bodies[1];
        assert!(body.is_positive());
        // Charlie, ACTIVE's second row, dragged up onto the list's header and let go there
        let from = egui::pos2(body.center().x, body.top() + 36.0 * 1.5);
        let to = egui::pos2(body.center().x, body.top() - 10.0);
        let b = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        step(&mut l, &ctx, vec![egui::Event::PointerMoved(from)], vec![]);
        step(&mut l, &ctx, vec![b(from, true)], vec![]);
        for k in 1..=6 {
            step(&mut l, &ctx, vec![egui::Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))], vec![]);
        }
        step(&mut l, &ctx, vec![b(to, false)], vec![]);
        step(&mut l, &ctx, vec![], vec![]);
        assert_eq!(l.mods_rows(1), ["Alpha", "Charlie"], "let go outside the list: nothing moves");
    }

    #[test]
    fn the_launcher_shows_stock_text_for_a_blanked_one_and_the_mods_page_says_which_mod_blanks() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        write(dir.path(), "data/text/interface/english/r6_string_table.txt", "MMW_SINGLE_PLAYER \"CAMPAIGN MODE\"\nMMW_CUSTOM_MISSION \"CUSTOM MISSION\"\n");
        write(dir.path(), "mods/Alpha/text/interface/english/r6_string_table.txt", "MMW_SINGLE_PLAYER \"\"\nMMW_CUSTOM_MISSION \" \"\n");
        let mut l = launcher(dir.path());
        assert_eq!(l.word("MMW_SINGLE_PLAYER"), "CAMPAIGN MODE");
        assert_eq!(l.word("MMW_CUSTOM_MISSION"), "CUSTOM MISSION");
        assert_eq!(l.mods_blanked("Alpha"), 2);
        assert_eq!(l.mods_blanked("Charlie"), 0);
        assert_eq!(Launcher::blanks_line(2, false).as_deref(), Some("Blanks 2 menu texts; the launcher shows the Stock text."));
        assert_eq!(Launcher::blanks_line(0, false), None, "a mod that blanks nothing gets no line");
    }
}
