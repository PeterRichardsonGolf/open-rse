//! CUSTOM MISSION's locked levels, its cheat keys and the MISSION RATINGS window.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::layout::{Kind, Widget};
use super::Shell;
use crate::ratings::{self, RatFile};

pub(super) const RATINGS: &str = "mission_rewards";
const PAGE: &str = "custom_mission";
/// What CLEAR's question is for
pub(super) const CLEAR_THEN: &str = "ratings_clear";

/// The page's START, the window's CLEAR and EXIT, its list of files and list of records, the page's locked note
const START: i64 = 0;
pub(super) const CLEAR: i64 = 0;
pub(super) const EXIT: i64 = 1;
pub(super) const FILES: i64 = 2;
pub(super) const RECORDS: i64 = 3;
pub(super) const NOTE: i64 = 10;

#[derive(Default)]
pub struct Locks {
    /// Levels are held back (a player's own menus; not a test run's)
    pub on: bool,
    /// The launcher's options file, for "Unlock every level"
    pub options_file: Option<PathBuf>,
    /// "Unlock every level" is set
    unlocked: bool,
    /// The cheat key opened the listed levels
    cheat_open: bool,
    /// The two cheat marks: an odd key's opens the ratings, an even key's the levels
    ratings_key: bool,
    levels_key: bool,
    /// Where the campaign saves are looked for, and what was found of each level asked about
    save_dirs: Vec<PathBuf>,
    open: std::cell::RefCell<HashMap<String, bool>>,
}

/// The MISSION RATINGS window's lists
#[derive(Default)]
pub struct Ratings {
    files: Vec<RatFile>,
    pick: usize,
    /// The player's own save folders: only a file in one of these is deleted
    own: Vec<PathBuf>,
    /// The file CLEAR's question was asked about, as it was then
    asked: Option<Stamp>,
}

/// A file as it stands: its path, size and time of change
type Stamp = (PathBuf, u64, Option<std::time::SystemTime>);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some((path.to_path_buf(), meta.len(), meta.modified().ok()))
}

impl Shell {
    /// The page opens: the option and the saves are read, the cheat keys' marks are clear
    pub(super) fn locks_opened(&mut self) {
        let locks = &mut self.locks;
        (locks.cheat_open, locks.ratings_key, locks.levels_key) = (false, false, false);
        locks.open.borrow_mut().clear();
        locks.save_dirs.clear();
        locks.unlocked = locks.options_file.as_deref().is_some_and(|f| crate::launcher::options::load(f).unlock_all_levels);
        if locks.on && !locks.unlocked {
            let user = self.camp_user_dir().unwrap_or_default();
            self.locks.save_dirs = crate::custom_levels::save_dirs(&self.assets.dp.root, &user);
        }
    }

    /// The level picked is held back
    pub(super) fn cm_locked(&self) -> bool {
        let locks = &self.locks;
        if !locks.on || locks.unlocked || locks.cheat_open {
            return false;
        }
        let Some(e) = self.content.levels.get(self.cm_type).and_then(|l| l.get(self.cm_level)) else { return false };
        !*locks.open.borrow_mut().entry(e.mission.clone()).or_insert_with(|| crate::custom_levels::is_open(&e.mission, &locks.save_dirs))
    }

    /// The list of levels is filled again: locked as before
    pub(super) fn locks_refilled(&mut self) {
        self.locks.cheat_open = false;
    }

    pub(super) fn lock_disabled(&self, w: &Widget) -> bool {
        self.options.is_none() && self.prompt.is_none() && ((self.screen == PAGE && w.id == START && w.kind.is_button() && self.cm_locked()) || (self.screen == RATINGS && w.id == CLEAR && w.kind.is_button() && self.clearable().is_none()))
    }

    /// The colour of the page's note about locked missions: lit while the level picked is one
    pub(super) fn note_colour(&self, _w: &Widget) -> &'static str {
        if self.cm_locked() {
            "RSC_CMW_TEXT_OTHER"
        } else {
            "RSC_CMW_TEXT_OTHER_DISABLED"
        }
    }

    /// F1 to F12 on the page, with no window over it
    pub fn function_key(&mut self, n: u32) {
        if self.screen != PAGE || self.options.is_some() || self.prompt.is_some() || self.message.is_some() {
            return;
        }
        match n {
            1 | 3 | 5 | 7 => self.locks.ratings_key = true,
            2 | 4 | 6 | 8 => self.locks.levels_key = true,
            9 => self.locks.ratings_key = false,
            10 => self.locks.levels_key = false,
            11 if self.locks.ratings_key => self.open_ratings(),
            12 if self.locks.levels_key => self.locks.cheat_open = true,
            _ => {}
        }
    }

    fn open_ratings(&mut self) {
        // The window's words, which the menus file leaves to the game
        let Some(screen) = self.menus.screens.get_mut(RATINGS) else { return };
        let mut heads: Vec<&mut Widget> = screen.widgets.iter_mut().filter(|w| w.kind == Kind::Label).collect();
        heads.sort_by_key(|w| (w.y, w.x));
        for (w, key) in heads.into_iter().zip(["MRW_TITLE", "MRW_LIST_1", "MRW_LIST_2"]) {
            w.text_key = Some(key.to_string());
        }
        for w in screen.widgets.iter_mut().filter(|w| w.kind == Kind::Button) {
            let key = if w.id == CLEAR { "MRW_CLEAR" } else { "MRW_EXIT" };
            w.text_key = Some(key.to_string());
            w.tooltip_key = Some(format!("{key}_TT"));
        }
        self.ratings = self.read_ratings();
        self.screen = RATINGS.to_string();
        self.scroll.retain(|(s, _), _| s != RATINGS);
        self.pressed = None;
        self.focus = self.default_focus();
    }

    fn read_ratings(&self) -> Ratings {
        let user = self.camp_user_dir();
        let root = &self.assets.dp.root;
        let dirs = crate::custom_levels::save_dirs(root, &user.clone().unwrap_or_default());
        let own = user.map(|u| crate::gamedata::campaign_names(root).iter().map(|p| crate::campaign_save::SaveRoots::for_pack(root, p, &u).user).collect()).unwrap_or_default();
        let title_of = |stem: &str| {
            let level = self.content.levels.iter().flatten().find(|e| e.mission.eq_ignore_ascii_case(stem));
            level.map_or_else(|| stem.to_string(), |e| e.name.clone())
        };
        let mut seen = std::collections::HashSet::new();
        let files = dirs.iter().filter(|d| seen.insert((*d).clone())).flat_map(|d| ratings::list(d, title_of)).collect();
        Ratings { files, pick: 0, own, asked: None }
    }

    pub(super) fn close_ratings(&mut self) {
        self.screen = PAGE.to_string();
        self.ratings = Ratings::default();
        self.pressed = None;
        self.focus = self.default_focus();
    }

    /// The picked file, when it is in one of the player's own save folders
    fn clearable(&self) -> Option<&Path> {
        if self.hands_off {
            return None;
        }
        let file = self.ratings.files.get(self.ratings.pick)?;
        self.ratings.own.iter().any(|d| file.path.parent() == Some(d)).then_some(file.path.as_path())
    }

    pub(super) fn ratings_action(&mut self, id: i64) {
        match id {
            CLEAR if self.clearable().is_some() => {
                self.ratings.asked = self.clearable().and_then(stamp);
                self.show_prompt("prompt", "LSD_PROMPT", CLEAR_THEN, false);
            }
            EXIT => self.close_ratings(),
            _ => {}
        }
    }

    /// CLEAR answered YES: the file is deleted, if it is still the one asked about, and both lists
    /// filled again
    pub(super) fn ratings_clear(&mut self) {
        let asked = self.ratings.asked.take();
        if let Some(path) = self.clearable().filter(|p| asked.is_some() && stamp(p) == asked) {
            if let Err(e) = ratings::clear(path) {
                self.message = Some(format!("{}: {e}", path.display()));
            }
        }
        self.ratings = self.read_ratings();
        self.scroll.retain(|(s, _), _| s != RATINGS);
        self.focus = self.default_focus();
    }

    pub(super) fn ratings_rows(&self, id: i64) -> Vec<String> {
        let word = |k: &str| self.tables.text(k);
        match id {
            FILES => self.ratings.files.iter().map(|f| f.row(word)).collect(),
            RECORDS => match self.ratings.files.get(self.ratings.pick) {
                Some(f) => std::iter::once(ratings::header_row(word)).chain(f.records.iter().map(ratings::record_row)).collect(),
                None => vec![ratings::header_row(word)],
            },
            _ => Vec::new(),
        }
    }

    pub(super) fn ratings_pick(&self) -> usize {
        self.ratings.pick
    }

    pub(super) fn ratings_pick_at(&mut self, at: usize) {
        self.ratings.pick = at.min(self.ratings.files.len().saturating_sub(1));
    }

    /// The records: rows of text, none picked
    pub(super) fn draw_records(&self, out: &mut Vec<super::Draw>, w: &Widget) {
        if let Some(bg) = &w.list_background {
            self.bitmap(out, bg, 0, 1, w.x as f32, w.y as f32);
        }
        let font = w.font.as_deref().unwrap_or("OCRB10");
        let inset = [w.list_text_inset.first().copied().unwrap_or(0) as f32, w.list_text_inset.get(1).copied().unwrap_or(0) as f32];
        let colour = self.tables.colour(w.list_colours.first().map(String::as_str));
        for (n, text) in self.ratings_rows(RECORDS).iter().enumerate().take(self.list_visible(w)) {
            let said = self.fitted(font, text, w.w as f32 - inset[0]);
            self.text(out, font, None, &said, w.x as f32 + inset[0], w.y as f32 + inset[1] + super::LIST_ROW * n as f32, colour);
        }
    }
}
