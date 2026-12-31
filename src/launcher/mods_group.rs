//! OPTIONS > MODS and OPTIONS > LIBRARY.
//!
//! MODS: the install's mods as rr's own MODS page lists them (INACTIVE: the ones off, ACTIVE: the ones on, in the
//! game's path order, never a campaign mod) with the same rules (`shell::mods_page::ModsPage`), kept in rr's own file
//! in the user data folder (`datapath::save_our_mods`; the game's ModsSettings.txt is only read). A switches the picked
//! mod on or off, X raises and Y lowers an active mod's priority, F1 / L3 shows its ModsContents.txt; the mouse picks
//! a row, clicks its switch or the name twice, drags a mod to the other list or an active one to a new place. The four DISABLE DEFAULT boxes are the group's rows.
//!
//! LIBRARY: the game folder (A types a new one: eframe offers no folder dialog; a folder with no install is refused
//! with the reason), the installs found beside it (`library::scan`, `library::report`), the rr program (read only).

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use super::super::draw::{Cx, Ink};
use super::super::flow::Screen;
use super::super::focus::{Action, Dir};
use super::super::library;
use super::super::settings::{self, Value};
use super::super::tokens::{ACCENT, BG, BODY, DIM, LINE, PANEL, RADIUS, RAISED, SELECTED, TEXT};
use super::super::widgets::{self, HelpOverlay};
use super::options_page::{self as op, Zone};
use super::super::ops_gear::Lists;
use crate::datapath::DataPath;
use crate::shell::mods_page::ModsPage;

/// MODS' own state; made again each time OPTIONS opens
#[derive(Default)]
pub struct ModsState {
    /// The install's mods, read when the group shows
    pub page: Option<ModsPage>,
    /// The list with the ring: 0 INACTIVE, 1 ACTIVE
    pub list: usize,
    /// The picked mod's ModsContents.txt over the page
    pub help: Option<HelpOverlay>,
    /// What went wrong keeping the last change
    pub note: Option<String>,
    /// Each list's first row shown
    pub top: [usize; 2],
    /// How far each list is scrolled, in points, and the picked row it last came into view for
    pub slide: [f32; 2],
    pub followed: [Option<usize>; 2],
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

/// What the launcher shows of the game's files, read again for the mods and DISABLE DEFAULT boxes as they are now
pub(super) struct Reread {
    dp: DataPath,
    tables: crate::shell::tables::Tables,
    exe: std::sync::Arc<crate::exe_tables::ExeTables>,
    catalog: crate::launcher::catalog::Catalog,
    caps: crate::custom_levels::Caps,
    lists: Lists,
    /// The roster on the pages that is not the custom missions' (`Launcher::gear_on`), and its own lists
    lent: Option<(Option<String>, Lists)>,
}

impl Reread {
    fn read(root: &Path, boxes: [bool; 4], lent: Option<Option<String>>) -> Reread {
        // One at a time: the engine's own set is the last switch's, whichever thread is quicker
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if crate::gamedata::in_use(root) {
            crate::gamedata::refresh();
        }
        let boxed = |mut dp: DataPath| {
            dp.disable_default = boxes;
            dp
        };
        let dp = boxed(DataPath::made_for(root, crate::gamedata::Play::Menus));
        let tables = crate::shell::tables::Tables::load_filled(&dp);
        let exe = crate::exe_tables::for_root(root);
        Reread {
            catalog: crate::launcher::catalog::Catalog::load_with(&dp, &tables.strings, &exe),
            caps: crate::custom_levels::Caps::load(&dp),
            lists: Lists::read(dp.clone()),
            lent: lent.map(|pack| {
                let lists = Lists::read(pack.as_deref().map_or_else(|| dp.clone(), |p| boxed(DataPath::made_for(root, crate::gamedata::Play::Campaign(p)))));
                (pack, lists)
            }),
            dp,
            tables,
            exe,
        }
    }
}

/// The DISABLE DEFAULT boxes as rr's settings file has them
pub(super) fn saved_boxes(config: &Result<PathBuf, String>) -> [bool; 4] {
    crate::shell::mods_page::BOX_CVARS.map(|cvar| crate::config::saved_value(config, cvar).is_some_and(|w| w.trim() == "1" || w.trim().eq_ignore_ascii_case("true")))
}

/// LIBRARY's rows
pub const LIBRARY_ROWS: usize = 3;

// The lists: their header, a row, the rows shown, the gap between the two, a row's switch
const LIST_HEAD: f32 = 28.0;
const LIST_ROW: f32 = 36.0;
const LIST_ROWS: usize = 8;
const LIST_GAP: f32 = 24.0;
const SWITCH_W: f32 = 64.0;
/// A list's scroll bar, with the room at each side of it
const BAR_W: f32 = 6.0;
const BAR_PAD: f32 = 5.0;
/// The name that goes with the pointer in a drag: its height, and how far from the pointer it stands
const DRAG_H: f32 = 32.0;
const DRAG_OFF: f32 = 12.0;
/// The list of the mods that are off
const INACTIVE_MODS: &str = "INACTIVE MODS";
const SWITCH_PAD: f32 = 4.0;
const LIST_TEXT: u32 = 14;
// The note under the lists
const UNDER_LISTS: f32 = 30.0;
// LIBRARY: the installs' box, a line of it
const REPORT_H: f32 = 300.0;
const REPORT_LINE: f32 = 22.0;
const REPORT_TEXT: f32 = 14.0;

/// The words of the page (the string table's where it has them: the button words over A, X and Y)
const SWITCHED_HELP: &str = "A mod lower in ACTIVE is searched first: where two mods change the same file, the lower one wins. A change applies at the next mission start. Drag a mod across, or click its box.";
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
    /// The roster on the pages when it is not the custom missions': a campaign's (its pack) or a training course's (None)
    fn gear_on(&self) -> Option<Option<String>> {
        self.custom_gear.as_ref().map(|_| self.campaign_session.as_ref().map(|s| s.pack.clone()))
    }

    /// The mods or a DISABLE DEFAULT box changed: everything the pages list is read again, away from the window
    /// (`mods_reread_poll` takes it). A change while one is read starts another, and the first one's answer is dropped
    pub(super) fn mods_reread(&mut self) {
        if self.later() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (root, boxes) = (self.root.clone(), saved_boxes(&self.config));
        let lent = self.gear_on();
        #[cfg(test)]
        let kept = crate::gamedata::mods_config_dir();
        std::thread::spawn(move || {
            // A test's own mods folder is set for each thread
            #[cfg(test)]
            if let Some(dir) = kept {
                crate::gamedata::set_mods_config_for_test(dir);
            }
            let _ = tx.send(Reread::read(&root, boxes, lent));
        });
        self.mods_job = Some(rx);
    }

    /// Takes what `mods_reread` read, once it is there: the lists, the words, the pictures and the levels are the new set's,
    /// the men stay, and what a man carried that the game now lacks is taken off him and named
    pub(super) fn mods_reread_poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.mods_job else { return };
        let new = match rx.try_recv() {
            Ok(new) => new,
            Err(std::sync::mpsc::TryRecvError::Empty) => return ctx.request_repaint_after(std::time::Duration::from_millis(super::mission_page::REPAINT_MS)),
            Err(_) => {
                self.mods_job = None;
                self.last = Some("The mods could not be read: start the launcher again.".to_string());
                self.last_alert = true;
                return;
            }
        };
        self.mods_job = None;
        self.dp = new.dp;
        self.caps = new.caps;
        self.take_tables(new.tables, new.exe, new.catalog);
        // Pictures, words and pages read from the old set
        self.textures.clear();
        self.renderer = None;
        self.face = None;
        self.briefing = None;
        // The crosshair page's lists, weapons and colours, and the launcher's own crosshair, made from the old list
        self.xpage.forget_files();
        self.bpage.forget_files();
        self.mpage.wells.clear();
        self.mpage.marks = None;
        self.results.ops.clear();
        self.campaign_forget_files();
        self.plan_flow.mark_stale();
        // The rosters: the custom missions', and a campaign's or a course's on the pages, each on its own set
        let on = self.gear_on();
        match (new.lent, &on) {
            (Some((of, lists)), Some(now)) if of == *now => {
                if let Some(og) = &mut self.opsgear {
                    og.take_lists(lists);
                }
                if let Some(og) = self.custom_gear.as_mut().and_then(Option::as_mut) {
                    og.take_lists(new.lists);
                }
            }
            (None, None) => {
                if let Some(og) = &mut self.opsgear {
                    og.take_lists(new.lists);
                }
            }
            // Another roster came to the pages while the lists were read: once more, for that one
            _ => self.mods_reread(),
        }
        if self.campaign_session.is_some() {
            self.campaign_base = self.campaign_base_plan();
        }
    }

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
        self.mods_reread();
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
            .map_or(0, |dir| crate::shell::tables::blanked_by(&self.dp.root, &dir, &self.strings));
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

    /// The rows of INACTIVE (0) and ACTIVE (1)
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
        self.mods_reread();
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

    /// Puts the mod `name` on ACTIVE's row `to` (past its end: last), switching it on if it was off, and keeps it
    fn mods_place(&mut self, name: &str, to: usize) {
        let page = self.mods_list();
        page.set(name, true);
        let rows = page.rows(1);
        let Some(from) = rows.iter().position(|n| n == name) else { return };
        let to = to.min(rows.len() - 1);
        for _ in 0..from.abs_diff(to) {
            page.move_mod(name, if to > from { 1 } else { -1 });
        }
        page.pick_row(1, to);
        self.modsg.list = 1;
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
        let pitch = LIST_ROW * u;
        // The mod being dragged, and the one let go: its list, name and row
        let mut held: Option<(usize, String)> = None;
        let mut dropped: Option<(usize, String, usize)> = None;
        self.modsg.bodies.clear();
        for list in 0..2 {
            let left = x0 + list as f32 * (w + LIST_GAP * u);
            let head = Rect::from_min_size(Pos2::new(left, top), Vec2::new(w, LIST_HEAD * u));
            let word = if list == 0 { INACTIVE_MODS.to_string() } else { self.word("OMW_ACTIVE_MODS").to_uppercase() };
            ink.say_in(op::ROW_TEXT, head, Align::Min, 0.0, &word, TEXT);
            let body = Rect::from_min_size(Pos2::new(left, head.bottom()), Vec2::new(w, LIST_ROWS as f32 * LIST_ROW * u));
            ink.round(body, RADIUS, PANEL);
            self.modsg.bodies.push(body);
            let rows = self.mods_rows(list);
            let pick = self.mods_list().pick(list);
            // A row picked anew comes into view; the wheel and the bar go where they like
            let most = rows.len().saturating_sub(LIST_ROWS);
            let mut first = self.modsg.top[list].min(most);
            if self.modsg.followed[list] != Some(pick) {
                self.modsg.followed[list] = Some(pick);
                first = first.clamp((pick + 1).saturating_sub(LIST_ROWS), pick);
            }
            let mut slide = self.modsg.slide[list];
            if (slide / pitch).round() as usize != first {
                slide = first as f32 * pitch;
            }
            let track = Rect::from_min_max(Pos2::new(body.right() - (BAR_W + BAR_PAD) * u, body.top() + BAR_PAD * u), Pos2::new(body.right() - BAR_PAD * u, body.bottom() - BAR_PAD * u));
            let bar = widgets::scrollbar(ink, ui, egui::Id::new(("mods-bar", list)), body, track, body.height(), rows.len() as f32 * pitch, &mut slide, &[]);
            let first = ((slide / pitch).round() as usize).min(most);
            (self.modsg.slide[list], self.modsg.top[list]) = (slide, first);
            let row_w = w - if bar { (BAR_W + 2.0 * BAR_PAD) * u } else { 0.0 };
            for (k, name) in rows.iter().enumerate().skip(first).take(LIST_ROWS) {
                let r = Rect::from_min_size(Pos2::new(left, body.top() + (k - first) as f32 * pitch), Vec2::new(row_w, pitch));
                let switch = Rect::from_min_max(Pos2::new(r.right() - SWITCH_W * u, r.top() + SWITCH_PAD * u), Pos2::new(r.right() - SWITCH_PAD * u, r.bottom() - SWITCH_PAD * u));
                let id = egui::Id::new(("mods-row", list, name.as_str()));
                let resp = ui.interact(r, id, Sense::click_and_drag());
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
                ink.say_in(LIST_TEXT, switch, Align::Center, 0.0, if list == 1 { "ON" } else { "OFF" }, if list == 1 || sw.hovered() { TEXT } else { BODY });
                if on && focused && self.modsg.list == list {
                    ink.ring(r);
                }
                // The box, or the name twice
                if sw.clicked() || resp.double_clicked() {
                    self.opage.zone = Zone::Mods;
                    self.modsg.list = list;
                    self.mods_list().pick_row(list, k);
                    self.mods_switch(name);
                } else if resp.clicked() || resp.drag_started() {
                    self.opage.zone = Zone::Mods;
                    self.modsg.list = list;
                    self.mods_list().pick_row(list, k);
                }
                if resp.dragged() {
                    held = Some((list, name.clone()));
                }
                if resp.drag_stopped() {
                    dropped = Some((list, name.clone(), k));
                }
            }
            ink.cx.p.rect_stroke(body, RADIUS * u, Stroke::new(1.0, LINE), StrokeKind::Inside);
        }
        let pointer = ui.ctx().pointer_interact_pos().or_else(|| ui.ctx().pointer_latest_pos());
        let over = |p: Pos2| self.modsg.bodies.iter().position(|b| b.contains(p));
        if let (Some((from, name)), Some(p)) = (held, pointer) {
            // The list that would take it is outlined, and the name goes with the pointer
            if let Some(to) = over(p).filter(|to| *to != from) {
                ink.cx.p.rect_stroke(self.modsg.bodies[to], RADIUS * u, Stroke::new(2.0 * u, ACCENT), StrokeKind::Inside);
            }
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("mods-drag"));
            let cx = Cx { ctx: ink.cx.ctx.clone(), p: ink.cx.ctx.layer_painter(layer), u, origin: ink.cx.origin };
            let ink = Ink { cx: &cx, face: ink.face };
            let chip = Rect::from_min_size(p + Vec2::splat(DRAG_OFF * u), Vec2::new(ink.text_w(LIST_TEXT, &name) + 2.0 * op::INSET * u, DRAG_H * u));
            ink.round(chip, RADIUS, SELECTED);
            ink.say_in(LIST_TEXT, chip, Align::Center, 0.0, &name, TEXT);
        }
        // Let go inside a list only: anywhere else nothing moves
        if let (Some((from, name, row)), Some(p)) = (dropped, pointer) {
            match over(p) {
                Some(0) if from == 1 => self.mods_switch(&name),
                Some(1) => {
                    let to = self.modsg.top[1] + ((p.y - self.modsg.bodies[1].top()) / pitch) as usize;
                    if from == 0 || to != row {
                        self.mods_place(&name, to);
                    }
                }
                _ => {}
            }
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
            // A squad built from this game's lists goes with them: asked first
            None if self.squad_built() => {
                // The field closes: the question has the keys
                self.libg.typed = None;
                self.apply(super::super::flow::Back::Ask(super::super::flow::Ask::ChangeFolder(dir)));
            }
            None => self.library_use(&dir),
        }
    }

    /// Whether a roster holds men: the one on the pages, or the custom missions' set aside
    fn squad_built(&self) -> bool {
        let aside = self.custom_gear.as_ref().and_then(Option::as_ref);
        self.opsgear.iter().chain(aside).any(|og| !og.plan.members.is_empty())
    }

    /// Makes `dir` the game folder: kept as rr's game_dir line, and the launcher read again over it, still on LIBRARY. A
    /// game whose program's tables were never read has them read now, as at the launcher's start
    pub(super) fn library_use(&mut self, dir: &Path) {
        // Kept whole: a folder typed relative to where the launcher started means nothing at the next start
        let whole = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        let dir = whole.as_path();
        if let Err(e) = self.config.clone().and_then(|cfg| settings::write_rr(&cfg, "game_dir", &Value::Word(dir.to_string_lossy().into_owned()))) {
            self.libg.note = Some(e);
            return;
        }
        let mut next = super::Launcher::new_in(self.rr.clone(), Some(dir.to_path_buf()), dir, self.scratch.clone()).with_tables_job_if(crate::menus_make::start_tables_job(dir)).with_menus_job_if(crate::menus_make::start_job(dir));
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
                    crate::launcher::mouse::scrolls(ui.ctx(), line, self.libg.scroll > 0, self.libg.scroll + shown < lines.len());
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
    fn choosing_a_folder_with_no_menus_starts_making_them() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other");
        install(&other);
        write(&other, "game.exe", "not a program");
        let mut l = Launcher::new_in(dir.path().join("no-such-rr"), None, dir.path(), Some(dir.path().join("scratch")));
        l.library_use(&other);
        assert!(l.menus_job.is_some());
    }

    #[test]
    fn mods_on_off_and_order_are_kept_in_our_file_not_modssettings() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        assert_eq!(l.mods_rows(0), ["Bravo"], "INACTIVE: the mods that are off, never a campaign mod");
        assert_eq!(l.mods_rows(1), ["Alpha", "Charlie"], "ACTIVE: as rr's page lists them");
        assert_eq!(l.modsg.list, 0, "the ring starts on INACTIVE");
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

    // A primary list with one weapon, and a man who carries `weapon`
    fn primary(token: &str, file: &str) -> String {
        format!("1\n\"{token}\" \"d.txt\" \"p.rsb\" 1 \"{file}\" 5 0 0\n")
    }

    fn armed(name: &str, weapon: &str) -> crate::plan::Member {
        crate::plan::Member { name: name.into(), actor: format!("{name}.act"), weapons: vec![weapon.into(), "none.wpn".into()], magazines: vec![5, 0], ammo: vec![String::new(); 2], equipment: vec![(String::new(), 1), ("none.eq".into(), 1), ("none.eq".into(), 1)], ..Default::default() }
    }

    /// The primary weapons GEAR lists
    fn listed(l: &mut Launcher) -> Vec<String> {
        l.gear().cat.primary.iter().map(|i| i.file.clone()).collect()
    }

    /// Frames until GEAR's primary weapons are `want` (the lists are read away from the window), for at most five seconds
    fn until_listed(l: &mut Launcher, ctx: &egui::Context, want: &[&str]) {
        for _ in 0..500 {
            if listed(l) == want {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            step(l, ctx, vec![], vec![]);
        }
        assert_eq!(listed(l), want);
    }

    #[test]
    fn a_mod_switched_changes_what_the_pages_list_and_keeps_the_men() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        write(dir.path(), "data/kit/primary.itm", &primary("STOCK_GUN", "pw_stock.wpn"));
        write(dir.path(), "mods/Alpha/kit/primary.itm", &primary("ALPHA_GUN", "pw_alpha.wpn"));
        write(dir.path(), "mods/Bravo/kit/primary.itm", &primary("BRAVO_GUN", "pw_bravo.wpn"));
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        assert_eq!(listed(&mut l), ["pw_stock.wpn", "pw_alpha.wpn"]);
        l.gear().load_roster(vec![armed("Chavez", "pw_alpha.wpn"), armed("Price", "pw_stock.wpn")]);
        on_mods(&mut l, &ctx);
        // Bravo on: its weapon is there without a restart
        pad(&mut l, &ctx, Action::Confirm);
        until_listed(&mut l, &ctx, &["pw_stock.wpn", "pw_alpha.wpn", "pw_bravo.wpn"]);
        assert!(l.dp.roots.iter().any(|r| r.ends_with("Bravo")), "the pages read the mod's files");
        // Alpha off: its weapon leaves the lists and the man who had it, and the bar says so; the men stay
        l.mods_switch("Alpha");
        until_listed(&mut l, &ctx, &["pw_stock.wpn", "pw_bravo.wpn"]);
        let men: Vec<(String, String)> = l.gear().plan.members.iter().map(|m| (m.name.clone(), m.weapons[0].clone())).collect();
        assert_eq!(men, [("Chavez".into(), "none.wpn".into()), ("Price".into(), "pw_stock.wpn".into())]);
        let note = l.gear().note.clone().expect("what was taken off is said");
        assert!(note.contains("CHAVEZ") && note.contains("ALPHA_GUN") && !note.contains("PRICE"), "{note}");
    }

    #[test]
    fn a_disable_default_box_takes_the_stock_items_off_the_lists() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        write(dir.path(), "data/kit/primary.itm", &primary("STOCK_GUN", "pw_stock.wpn"));
        write(dir.path(), "mods/Alpha/kit/primary.itm", &primary("ALPHA_GUN", "pw_alpha.wpn"));
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        assert_eq!(listed(&mut l), ["pw_stock.wpn", "pw_alpha.wpn"]);
        on_mods(&mut l, &ctx);
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Confirm);
        until_listed(&mut l, &ctx, &["pw_alpha.wpn"]);
        // A launcher opened with the box on lists the same
        let mut again = launcher(dir.path());
        assert_eq!(listed(&mut again), ["pw_alpha.wpn"]);
    }

    #[test]
    fn a_custom_squad_set_aside_takes_a_mod_switch_too() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        write(dir.path(), "data/kit/primary.itm", &primary("STOCK_GUN", "pw_stock.wpn"));
        write(dir.path(), "mods/Alpha/kit/primary.itm", &primary("ALPHA_GUN", "pw_alpha.wpn"));
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.gear().load_roster(vec![armed("Chavez", "pw_alpha.wpn")]);
        l.mode = crate::launcher::catalog::Mode::Training;
        l.roster_for_mode();
        assert!(l.gear().plan.members.is_empty(), "the course's own roster");
        on_mods(&mut l, &ctx);
        l.mods_switch("Alpha");
        until_listed(&mut l, &ctx, &["pw_stock.wpn"]);
        l.mode = crate::launcher::catalog::Mode::Assault;
        l.roster_for_mode();
        assert_eq!(listed(&mut l), ["pw_stock.wpn"]);
        assert_eq!(l.gear().plan.members[0].weapons[0], "none.wpn");
    }

    #[test]
    fn another_game_folder_asks_before_a_squad_is_dropped_and_reads_its_programs_tables() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let other = dir.path().join("other");
        install(&other);
        // The other game's program, whose tables nobody has read yet
        write(&other, "game.exe", "not a program");
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.gear().load_roster(vec![armed("Chavez", "none.wpn")]);
        l.open_options(settings::LIBRARY);
        step(&mut l, &ctx, vec![], vec![]);
        l.libg.typed = Some(other.to_string_lossy().into_owned());
        l.library_take_typed();
        assert!(l.prompt.is_some(), "the squad is not dropped unasked");
        assert_eq!((l.game_dir.clone(), l.gear().plan.members.len()), (None, 1));
        // B: nothing changes
        step(&mut l, &ctx, vec![], vec![]);
        pad(&mut l, &ctx, Action::Back);
        assert!(l.prompt.is_none());
        assert_eq!((l.game_dir.clone(), l.gear().plan.members.len()), (None, 1));
        l.libg.typed = Some(other.to_string_lossy().into_owned());
        l.library_take_typed();
        let ask = l.prompt.clone().expect("asked again");
        assert!(l.ask_text(&ask).contains("squad"), "{}", l.ask_text(&ask));
        // A: the folder is taken
        step(&mut l, &ctx, vec![], vec![]);
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(l.game_dir, Some(other.clone()));
        assert!(l.tables_job.is_some(), "the new game's tables are read as at the start");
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
    fn the_box_or_a_double_click_on_the_name_switches_a_mod_and_one_click_only_picks_it() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        fn click(l: &mut Launcher, ctx: &egui::Context, at: egui::Pos2) {
            let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            step(l, ctx, vec![egui::Event::PointerMoved(at)], vec![]);
            step(l, ctx, vec![b(true)], vec![]);
            step(l, ctx, vec![b(false)], vec![]);
        }
        let (off, on) = (l.modsg.bodies[0], l.modsg.bodies[1]);
        // Bravo's name in INACTIVE
        let name = egui::pos2(off.left() + 60.0, off.top() + 18.0);
        click(&mut l, &ctx, name);
        assert_eq!(l.mods_rows(1), ["Alpha", "Charlie"], "one click picks");
        click(&mut l, &ctx, name);
        assert_eq!(l.mods_rows(1), ["Alpha", "Charlie", "Bravo"], "the second switches it on");
        // Alpha's box in ACTIVE
        click(&mut l, &ctx, egui::pos2(on.right() - 30.0, on.top() + 18.0));
        assert_eq!((l.mods_rows(0), kept(dir.path())), (vec!["Alpha".to_string()], vec!["Charlie".to_string(), "Bravo".to_string()]));
    }

    fn drag(l: &mut Launcher, ctx: &egui::Context, from: egui::Pos2, to: egui::Pos2) {
        let b = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        step(l, ctx, vec![egui::Event::PointerMoved(from)], vec![]);
        step(l, ctx, vec![b(from, true)], vec![]);
        for k in 1..=6 {
            step(l, ctx, vec![egui::Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))], vec![]);
        }
        step(l, ctx, vec![b(to, false)], vec![]);
        step(l, ctx, vec![], vec![]);
    }

    #[test]
    fn a_mod_dragged_to_the_other_list_is_switched_and_lands_where_it_is_let_go() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        let (off, on) = (l.modsg.bodies[0], l.modsg.bodies[1]);
        let at = |body: egui::Rect, row: f32| egui::pos2(body.center().x, body.top() + 36.0 * (row + 0.5));
        // Bravo onto ACTIVE's second row: between Alpha and Charlie
        drag(&mut l, &ctx, at(off, 0.0), at(on, 1.0));
        assert_eq!(kept(dir.path()), ["Alpha", "Bravo", "Charlie"]);
        // Alpha back to the other list, then again to the end of ACTIVE, let go under its rows
        drag(&mut l, &ctx, at(on, 0.0), at(off, 3.0));
        assert_eq!((l.mods_rows(0), kept(dir.path())), (vec!["Alpha".to_string()], vec!["Bravo".to_string(), "Charlie".to_string()]));
        drag(&mut l, &ctx, at(off, 0.0), at(on, 6.0));
        assert_eq!(kept(dir.path()), ["Bravo", "Charlie", "Alpha"]);
        // Let go outside both: nothing changes
        drag(&mut l, &ctx, at(on, 0.0), egui::pos2(on.center().x, on.bottom() + 200.0));
        assert_eq!(kept(dir.path()), ["Bravo", "Charlie", "Alpha"]);
    }

    #[test]
    fn a_long_list_scrolls_away_from_the_picked_mod_and_back_when_the_ring_moves() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        for k in 0..14 {
            write(dir.path(), &format!("mods/Mod {k:02}/kit/special.itm"), "x");
        }
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        on_mods(&mut l, &ctx);
        let body = l.modsg.bodies[0];
        step(&mut l, &ctx, vec![egui::Event::PointerMoved(body.center())], vec![]);
        for _ in 0..40 {
            let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -20.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel };
            step(&mut l, &ctx, vec![wheel], vec![]);
        }
        assert_eq!((l.modsg.top[0], l.mods_picked()), (l.mods_rows(0).len() - super::LIST_ROWS, Some("Bravo".to_string())), "the wheel goes to the end, the ring stays on its mod");
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        assert_eq!(l.modsg.top[0], 1, "the ring's next row comes into view");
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
