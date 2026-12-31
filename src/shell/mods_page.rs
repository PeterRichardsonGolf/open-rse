//! The MODS page of the options window: the mods the install offers and the ones that are on, the
//! four buttons that switch them and set their priority, and the four DISABLE DEFAULT boxes.
//!
//! The rules are the original's. Two defects of the original are fixed: the
//! INCREASE PRIORITY button really makes a mod searched first (the original's moved it the other
//! way), and the order is kept after a restart (in the user data folder, never in
//! `ModsSettings.txt`, which is only read as the starting order). A mod switched on or off shows at once, its
//! texts and menu art included (the original reads its texts again only after a restart).

use super::{Cvar, Effect, Kind, Shell};

/// The widgets' ids on the page
pub const AVAILABLE: i64 = 96;
pub const ACTIVE: i64 = 97;
pub const ACTIVATE: i64 = 9;
pub const DEACTIVATE: i64 = 10;
pub const INCREASE: i64 = 11;
pub const DECREASE: i64 = 12;
/// The first and last of the four DISABLE DEFAULT boxes
const BOXES: std::ops::RangeInclusive<i64> = 13..=16;

/// The setting each box keeps, in the order of the boxes
pub const BOX_CVARS: [&str; 4] = ["disable_default_primary", "disable_default_secondary", "disable_default_special", "disable_default_uniforms"];

/// The kit list file each box is for: the box is on only while an active mod has the file
pub(crate) const BOX_FILES: [&str; 4] = ["kit/primary.itm", "kit/secondary.itm", "kit/special.itm", "kit/uniforms.itm"];

/// The original's own text for a locked page: its tooltip says the mods can be changed only from
/// OPTIONS on the main menu
pub const LOCKED_TIP: &str = "OMW_RESTRICT_MODS_UPDATES_TT";

/// What the page holds: every mod folder in the game's path order (the one searched last first),
/// whether it is on, and the row picked in each list by the name last picked there
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModsPage {
    path: Vec<(String, bool)>,
    picked: [Option<String>; 2],
}

impl ModsPage {
    /// The page for the install in `root`: the mods in the file first, in its order, then the
    /// others by name
    pub(crate) fn read(root: &std::path::Path) -> ModsPage {
        let mut path: Vec<(String, bool)> = crate::gamedata::listed_mods(root).into_iter().map(|(name, _)| (name, true)).collect();
        for name in crate::gamedata::mods_available(root) {
            if !path.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                path.push((name, false));
            }
        }
        ModsPage { path, picked: [None, None] }
    }

    pub(crate) fn active(&self) -> Vec<String> {
        self.path.iter().filter(|(_, on)| *on).map(|(n, _)| n.clone()).collect()
    }

    /// The rows of the AVAILABLE list (0) and the ACTIVE list (1)
    pub fn rows(&self, list: usize) -> Vec<String> {
        self.path.iter().filter(|(_, on)| *on == (list == 1)).map(|(n, _)| n.clone()).collect()
    }

    /// The row picked: the one holding the name last picked there, else the first
    pub fn pick(&self, list: usize) -> usize {
        self.picked[list].as_ref().and_then(|name| self.rows(list).iter().position(|n| n == name)).unwrap_or(0)
    }

    pub(crate) fn pick_row(&mut self, list: usize, at: usize) {
        self.picked[list] = self.rows(list).get(at).cloned();
    }

    /// The mod picked in a list, if it has rows
    pub(crate) fn picked_mod(&self, list: usize) -> Option<String> {
        self.rows(list).get(self.pick(list)).cloned()
    }

    pub(crate) fn set(&mut self, name: &str, on: bool) {
        if let Some(entry) = self.path.iter_mut().find(|(n, _)| n == name) {
            entry.1 = on;
        }
    }

    /// Moves a mod to be searched first of the one beside it among the active ones (`by` 1: later
    /// in the path order) or after it (-1)
    pub(crate) fn move_mod(&mut self, name: &str, by: i32) -> bool {
        let Some(at) = self.path.iter().position(|(n, _)| n == name) else { return false };
        let step = |from: usize| -> Option<usize> {
            let mut i = from as i32 + by;
            while i >= 0 && (i as usize) < self.path.len() {
                if self.path[i as usize].1 {
                    return Some(i as usize);
                }
                i += by;
            }
            None
        };
        let Some(to) = step(at) else { return false };
        self.path.swap(at, to);
        true
    }
}

impl Shell {
    /// The options window is on its MODS page
    pub(super) fn mods_open(&self) -> bool {
        self.options.as_ref().is_some_and(|o| o.page == "mods")
    }

    /// The page's list a widget of the options window is (0 AVAILABLE, 1 ACTIVE), by its place
    pub(super) fn mods_list(&self, i: usize) -> Option<usize> {
        if !self.mods_open() {
            return None;
        }
        match self.options_widgets.get(i) {
            Some(w) if w.kind == Kind::List && w.id == AVAILABLE => Some(0),
            Some(w) if w.kind == Kind::List && w.id == ACTIVE => Some(1),
            _ => None,
        }
    }

    /// The page is locked: the mods can be changed only from OPTIONS on the main menu, not from a
    /// mission's menu or another screen's. (The original's own test is not known: this uses the
    /// words of its tooltip.)
    pub fn mods_locked(&self) -> bool {
        self.game_options || self.screen != "main_menu"
    }

    /// Reads the page's mods from the install again (when the page is shown)
    pub(super) fn mods_show(&mut self) {
        self.mods = ModsPage::read(&self.assets.dp.root.clone());
        self.mods_keep_visible();
    }

    pub(super) fn mods_rows(&self, list: usize) -> Vec<String> {
        self.mods.rows(list)
    }

    pub(super) fn mods_pick(&self, list: usize) -> usize {
        self.mods.pick(list)
    }

    pub(super) fn mods_pick_row(&mut self, list: usize, at: usize) {
        self.mods.pick_row(list, at);
        self.help_mod = self.mods.picked_mod(list);
        self.mods_keep_visible();
    }

    /// Keeps each list's picked row in view
    fn mods_keep_visible(&mut self) {
        let found: Vec<(usize, usize)> = (0..self.options_widgets.len()).filter_map(|i| {
            let w = &self.options_widgets[i];
            (w.kind == Kind::List && matches!(w.id, AVAILABLE | ACTIVE)).then(|| (i, (w.id == ACTIVE) as usize))
        }).collect();
        for (i, list) in found {
            let shown = self.list_visible(&self.options_widgets[i].clone());
            let pick = self.mods.pick(list);
            let key = (self.scroll_screen(), i);
            let top = self.scroll.get(&key).copied().unwrap_or(0);
            let top = if pick < top { pick } else if pick >= top + shown { pick + 1 - shown } else { top };
            let top = top.min(self.mods.rows(list).len().saturating_sub(shown));
            self.scroll.insert(key, top);
        }
    }

    /// Whether the page's control is out of use: all of them while the page is locked, and a
    /// DISABLE DEFAULT box when no active mod has the list it is for
    pub(super) fn mods_disabled(&self, w: &super::Widget) -> bool {
        if !self.mods_open() || w.page.as_deref() != Some("mods") {
            return false;
        }
        match w.id {
            AVAILABLE | ACTIVE | ACTIVATE..=DECREASE => self.mods_locked(),
            id if BOXES.contains(&id) => self.mods_locked() || !self.mods_have_list((id - 13) as usize),
            _ => false,
        }
    }

    /// An active mod has the kit list the box is for
    fn mods_have_list(&self, which: usize) -> bool {
        let dp = &self.assets.dp;
        dp.roots.iter().take(dp.mods.len()).any(|root| crate::util::find_path(root, BOX_FILES[which]).is_some_and(|p| p.is_file()))
    }

    /// The tip of a control of the page while it is locked: the original's text for it
    pub(super) fn mods_tip(&self, w: &super::Widget) -> Option<&'static str> {
        (self.mods_open() && w.page.as_deref() == Some("mods") && self.mods_locked() && (matches!(w.id, AVAILABLE | ACTIVE) || (ACTIVATE..=16).contains(&w.id))).then_some(LOCKED_TIP)
    }

    /// One of the page's four buttons was confirmed
    pub(super) fn mods_press(&mut self, id: i64) {
        if self.mods_locked() {
            return;
        }
        let changed = match id {
            ACTIVATE => self.mods.picked_mod(0).map(|n| self.mods.set(&n, true)).is_some(),
            DEACTIVATE => self.mods.picked_mod(1).map(|n| self.mods.set(&n, false)).is_some(),
            INCREASE => self.mods.picked_mod(1).is_some_and(|n| self.mods.move_mod(&n, 1)),
            DECREASE => self.mods.picked_mod(1).is_some_and(|n| self.mods.move_mod(&n, -1)),
            _ => false,
        };
        if changed {
            self.mods_apply();
        }
        self.mods_keep_visible();
    }

    /// The set of active mods changed: write the file, search the new set, read what the mods
    /// change again, and clear the boxes of the kit lists no active mod has any more
    fn mods_apply(&mut self) {
        let root = self.assets.dp.root.clone();
        // Kept in the user data folder: ModsSettings.txt is never written
        let kept = crate::gamedata::mods_config_dir().ok_or_else(|| std::io::Error::other("no user data folder"))
            .and_then(|dir| crate::datapath::save_our_mods(&dir, &root, &self.mods.active()));
        if let Err(e) = kept {
            self.message = Some(format!("mods: {e}"));
            return;
        }
        if crate::gamedata::in_use(&root) {
            crate::gamedata::refresh();
        }
        self.reload_data();
        for which in 0..4 {
            if !self.mods_have_list(which) && matches!(self.cvars.get(BOX_CVARS[which]), Some(Cvar::Bool(true))) {
                self.cvars.insert(BOX_CVARS[which].to_string(), Cvar::Bool(false));
                self.effects.push(Effect::Cvar(format!("{} 0", BOX_CVARS[which])));
            }
        }
        self.sync_disable_default();
    }

    /// The boxes' settings into the data path the kit page reads its lists with
    pub(super) fn sync_disable_default(&mut self) {
        let on = |name: &str| matches!(self.cvars.get(name), Some(Cvar::Bool(true)));
        let flags = [on(BOX_CVARS[0]), on(BOX_CVARS[1]), on(BOX_CVARS[2]), on(BOX_CVARS[3])];
        if self.assets.dp.disable_default != flags {
            self.assets.dp.disable_default = flags;
            self.kit_cat = std::cell::OnceCell::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datapath::DataPath;
    use crate::shell::layout::Menus;
    use crate::shell::Dir;
    use std::collections::HashMap;
    use std::path::Path;

    // The main menu with an OPTIONS button, and an options window with the MODS page's widgets
    fn menus() -> Menus {
        let mut t = String::from("[screens.main_menu]\nshell_mode = 2\n[[screens.main_menu.widgets]]\nkind = \"text_button\"\nid = 4\nx = 24\ny = 100\nw = 133\nh = 24\ntext_key = \"MMW_OPTIONS\"\nflow = \"options\"\n\n");
        t += "[screens.options]\noverlay = true\npages = [{ number = 1, name = \"mods\", title_key = \"OMW_MODS\", tab = 84 }]\n";
        t += "[[screens.options.widgets]]\nkind = \"button\"\nid = 84\nx = 24\ny = 96\nw = 133\nh = 24\ntext_key = \"OMW_MODS\"\npage = \"all\"\n\n";
        for (id, x) in [(96, 216), (97, 416)] {
            t += &format!("[[screens.options.widgets]]\nkind = \"list\"\nid = {id}\nx = {x}\ny = 86\nw = 154\nh = 204\nlist_highlight = \"hl\"\nlist_area = [126, 204]\nlist_text_inset = [14, 2]\npage = \"mods\"\n\n");
        }
        for (id, x, y) in [(9, 204, 307), (10, 204, 339), (11, 404, 307), (12, 404, 339)] {
            t += &format!("[[screens.options.widgets]]\nkind = \"button\"\nid = {id}\nx = {x}\ny = {y}\nw = 150\nh = 24\ntext_key = \"B{id}\"\ntooltip_key = \"T{id}\"\npage = \"mods\"\n\n");
        }
        for (id, y) in [(13, 386), (14, 406), (15, 426), (16, 446)] {
            t += &format!("[[screens.options.widgets]]\nkind = \"button\"\nid = {id}\nx = 181\ny = {y}\nw = 13\nh = 13\ntype = 1\ntext_key = \"B{id}\"\npage = \"mods\"\n\n");
        }
        Menus::parse(&t).unwrap()
    }

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    // An install with the four campaign mods, three mods of which Alpha and Charlie are on
    fn install() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "data/map/x", "");
        for pack in ["Rainbow Six", "Take Down", "Black Ops"] {
            write(r, &format!("mods/{pack}/kit/primary.itm"), pack);
        }
        write(r, "mods/Alpha/kit/primary.itm", "alpha");
        write(r, "mods/Alpha/text/interface/english/r6_string_table.txt", "\"K_ALPHA\" \"from alpha\" \"STRING_TABLE_END\"");
        write(r, "mods/Bravo/kit/secondary.itm", "bravo");
        write(r, "mods/Bravo/text/interface/english/r6_string_table.txt", "\"K_BRAVO\" \"from bravo\" \"STRING_TABLE_END\"");
        write(r, "mods/Bravo/bitmap/bravo_art.rsb", "x");
        write(r, "mods/Charlie/kit/special.itm", "charlie");
        write(r, "ModsSettings.txt", "// MODS SETTINGS - LIST OF MODS ACTIVE ON THIS SYSTEM\n\"\\mods\\Alpha\"\n\"\\mods\\Charlie\"\n");
        dir
    }

    fn shell(root: &Path) -> Shell {
        crate::gamedata::set_mods_config_for_test(root.join("rr-config"));
        let mut s = Shell::new(menus(), DataPath::open(root));
        s.set_cvars(HashMap::from(BOX_CVARS.map(|c| (c.to_string(), Cvar::Bool(false)))));
        s.open_options();
        s.show_page("mods");
        s
    }

    fn at(s: &Shell, id: i64) -> usize {
        s.options_widgets.iter().position(|w| w.id == id).unwrap()
    }

    fn roots(root: &Path) -> Vec<String> {
        DataPath::open(root).roots.iter().map(|r| r.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn the_two_lists_hold_the_active_mods_and_the_rest_but_never_a_campaign_mod() {
        let dir = install();
        let s = shell(dir.path());
        assert!(s.mods_open());
        assert_eq!(s.mods_rows(0), ["Bravo"], "AVAILABLE: the mods that are off");
        assert_eq!(s.mods_rows(1), ["Alpha", "Charlie"], "ACTIVE: the path order, the one searched last first");
        assert_eq!(s.list_rows(at(&s, AVAILABLE)), ["Bravo"]);
    }

    #[test]
    fn activate_puts_the_mod_on_at_once_with_its_texts_and_art() {
        let dir = install();
        let mut s = shell(dir.path());
        assert_eq!(s.tables.text("K_BRAVO"), "K_BRAVO", "a key in no table shows as the key");
        assert!(s.assets.bitmap_path("bravo_art").is_none());
        s.focus = Some(at(&s, ACTIVATE));
        s.confirm();
        assert_eq!(s.mods_rows(1), ["Alpha", "Charlie", "Bravo"]);
        assert!(s.mods_rows(0).is_empty());
        assert_eq!(s.tables.text("K_BRAVO"), "from bravo", "its texts, with no restart");
        assert!(s.assets.bitmap_path("bravo_art").is_some(), "its art, with no restart");
        assert_eq!(roots(dir.path())[0], "Bravo", "the new mod is searched first of the mods");
        let file = crate::datapath::read_our_mods(&dir.path().join("rr-config"), dir.path()).unwrap();
        assert!(file.contains("\"\\mods\\Bravo\""), "{file}");
        assert!(!std::fs::read_to_string(dir.path().join("ModsSettings.txt")).unwrap().contains("Bravo"), "the game's file is never written");
        assert!(!dir.path().join("ModsSettings.txt.before-rr").exists());
        // And off again
        s.mods_pick_row(1, 2);
        s.focus = Some(at(&s, DEACTIVATE));
        s.confirm();
        assert_eq!(s.mods_rows(0), ["Bravo"]);
        assert_eq!(s.tables.text("K_BRAVO"), "K_BRAVO");
        assert!(s.assets.bitmap_path("bravo_art").is_none());
    }

    #[test]
    fn increase_priority_makes_a_mod_searched_first_and_the_order_survives_a_restart() {
        let dir = install();
        let mut s = shell(dir.path());
        assert_eq!(&roots(dir.path())[..2], ["Charlie", "Alpha"], "the last of the path order is searched first");
        s.mods_pick_row(1, 0);
        s.focus = Some(at(&s, INCREASE));
        s.confirm();
        assert_eq!(&roots(dir.path())[..2], ["Alpha", "Charlie"], "INCREASE PRIORITY (SEARCHED FIRST): Alpha now is");
        assert_eq!(s.mods_rows(1), ["Charlie", "Alpha"]);
        assert_eq!(s.mods.picked_mod(1).as_deref(), Some("Alpha"), "the row picked follows the mod");
        // At the end: nothing more to do
        s.confirm();
        assert_eq!(&roots(dir.path())[..2], ["Alpha", "Charlie"]);
        s.focus = Some(at(&s, DECREASE));
        s.confirm();
        assert_eq!(&roots(dir.path())[..2], ["Charlie", "Alpha"]);
        s.focus = Some(at(&s, INCREASE));
        s.confirm();
        // A restart: a new shell reads the file
        let again = shell(dir.path());
        assert_eq!(again.mods_rows(1), ["Charlie", "Alpha"]);
        assert_eq!(&roots(dir.path())[..2], ["Alpha", "Charlie"]);
        // Our file holds the two mods, in the format the original reads
        let file = crate::datapath::read_our_mods(&dir.path().join("rr-config"), dir.path()).unwrap();
        let mut seen = crate::datapath::read_mods_settings(&file);
        seen.sort();
        assert_eq!(seen, ["Alpha", "Charlie"]);
    }

    #[test]
    fn a_file_without_our_order_line_gives_the_originals_order() {
        let dir = install();
        write(dir.path(), "ModsSettings.txt", "// MODS SETTINGS\n\"\\mods\\Charlie\"\n\"\\mods\\Alpha\"\n");
        assert_eq!(shell(dir.path()).mods_rows(1), ["Alpha", "Charlie"]);
    }

    #[test]
    fn the_four_boxes_are_grey_while_no_active_mod_has_the_list_and_clear_when_it_goes() {
        let dir = install();
        let mut s = shell(dir.path());
        let grey = |s: &Shell, id: i64| s.disabled(&s.options_widgets[at(s, id)].clone());
        assert!(!grey(&s, 13), "Alpha has a primary list");
        assert!(grey(&s, 14), "no active mod has a secondary list");
        assert!(!grey(&s, 15), "Charlie has a special list");
        assert!(grey(&s, 16));
        // Ticking the primary box reads that kit list from the mods only
        s.focus = Some(at(&s, 13));
        s.confirm();
        assert!(s.toggled(&s.options_widgets[at(&s, 13)].clone()));
        assert_eq!(s.assets.dp.kit_roots(0).len(), 1 + s.assets.dp.mods.len() - 1, "the active mods' roots only");
        assert_eq!(s.assets.dp.kit_roots(0).len(), 2);
        assert_eq!(s.assets.dp.kit_roots(1).len(), s.assets.dp.roots.len(), "the other lists still read every folder");
        s.take_effects();
        // Alpha goes: no active mod has a primary list, so the box clears and greys
        s.mods_pick_row(1, 0);
        s.focus = Some(at(&s, DEACTIVATE));
        s.confirm();
        assert!(grey(&s, 13));
        assert!(!s.toggled(&s.options_widgets[at(&s, 13)].clone()));
        assert!(s.take_effects().contains(&Effect::Cvar("disable_default_primary 0".to_string())));
        assert_eq!(s.assets.dp.kit_roots(0).len(), s.assets.dp.roots.len());
        // Bravo on: its secondary list lights the second box
        let bravo = s.mods_rows(0).iter().position(|n| n == "Bravo").unwrap();
        s.mods_pick_row(0, bravo);
        s.focus = Some(at(&s, ACTIVATE));
        s.confirm();
        assert!(!grey(&s, 14));
    }

    #[test]
    fn a_page_opened_from_a_mission_is_locked_with_the_originals_words() {
        let dir = install();
        let mut s = shell(dir.path());
        s.game_options = true;
        assert!(s.mods_locked());
        s.focus = Some(at(&s, ACTIVATE));
        s.mods_press(ACTIVATE);
        s.mods_press(INCREASE);
        assert_eq!(crate::datapath::read_our_mods(&dir.path().join("rr-config"), dir.path()), None, "nothing is written");
        assert!(s.disabled(&s.options_widgets[at(&s, ACTIVATE)].clone()));
        assert!(s.disabled(&s.options_widgets[at(&s, AVAILABLE)].clone()), "the lists too");
        assert!(s.disabled(&s.options_widgets[at(&s, 15)].clone()));
        let tip = s.tip_text(&s.options_widgets[at(&s, ACTIVATE)].clone());
        assert_eq!(tip.as_deref(), Some(LOCKED_TIP), "the tooltip's own key (no table here: the key shows)");
        s.game_options = false;
        assert!(!s.mods_locked());
    }

    #[test]
    fn the_keys_move_between_the_lists_and_the_buttons_and_confirm() {
        let dir = install();
        let mut s = shell(dir.path());
        s.focus = Some(at(&s, ACTIVE));
        s.nav(Dir::Down);
        assert_eq!(s.mods.pick(1), 1, "down moves the row of the list with the focus");
        s.nav(Dir::Up);
        assert_eq!(s.mods.pick(1), 0);
        s.nav(Dir::Left);
        assert_eq!(s.options_widgets[s.focus.unwrap()].id, AVAILABLE, "left goes to the other list");
        s.nav(Dir::Down);
        let id = s.options_widgets[s.focus.unwrap()].id;
        assert!(matches!(id, ACTIVATE..=DECREASE) || id == AVAILABLE, "{id}");
        // To the ACTIVATE button, then confirm
        s.focus = Some(at(&s, AVAILABLE));
        for _ in 0..8 {
            if s.options_widgets[s.focus.unwrap()].id == ACTIVATE {
                break;
            }
            s.nav(Dir::Down);
        }
        assert_eq!(s.options_widgets[s.focus.unwrap()].id, ACTIVATE, "the available list leads down to its button");
        s.confirm();
        assert_eq!(s.mods_rows(1), ["Alpha", "Charlie", "Bravo"]);
        // Back closes the window
        s.back();
        assert!(s.options.is_none());
    }

    #[test]
    fn the_pointer_picks_a_row_and_presses_a_button() {
        let dir = install();
        let mut s = shell(dir.path());
        // The ACTIVE list at (416, 86): the second row, as the lists' rows are 17 apart
        s.pointer_moved([430.0, 86.0 + 2.0 + 17.0 + 4.0]);
        s.press();
        s.release();
        assert_eq!(s.mods.pick(1), 1);
        s.pointer_moved([210.0, 310.0]);
        s.press();
        s.release();
        // The row of AVAILABLE picked by default: Bravo goes on
        assert_eq!(s.mods_rows(1), ["Alpha", "Charlie", "Bravo"]);
    }

    #[test]
    fn a_long_list_scrolls_to_keep_its_row_in_view() {
        let dir = install();
        for n in 0..20 {
            write(dir.path(), &format!("mods/Many {n:02}/x.txt"), "");
        }
        let mut s = shell(dir.path());
        let i = at(&s, AVAILABLE);
        s.mods_pick_row(0, 15);
        let top = s.scroll.get(&("options".to_string(), i)).copied().unwrap_or(0);
        assert!(top > 0 && 15 < top + s.list_visible(&s.options_widgets[i].clone()), "top {top}");
    }

    #[test]
    fn the_shell_reads_its_files_again_only_when_the_epoch_moves_and_keeps_its_place() {
        let dir = install();
        let mut s = shell(dir.path());
        s.focus = Some(1);
        s.scroll.insert(("options".to_string(), 0), 3);
        let (epoch, before) = (s.data_epoch, s.reloaded);
        s.follow_game_files_at(epoch);
        assert_eq!(s.reloaded, before, "the same epoch: nothing read");
        s.follow_game_files_at(epoch.wrapping_add(1));
        assert_eq!(s.reloaded, before + 1, "a new epoch: read again");
        assert_eq!((s.focus, s.scroll.get(&("options".to_string(), 0)).copied()), (Some(1), Some(3)), "the options page keeps its focus and scroll");
    }

    #[test]
    fn a_campaign_screen_switches_the_set_and_the_main_menu_switches_it_back() {
        let dir = install();
        let r = dir.path();
        // Each list's campaign holds one mission: a list with none is no campaign
        let (rs, td) = ("1\n1\n\"rs.mis\"\n", "1\n1\n\"td.mis\"\n");
        write(r, "mods/Rainbow Six/mission/mission.lst", rs);
        write(r, "mods/Take Down/mission/mission.lst", td);
        write(r, "mods/Black Ops/kit/secondary.itm", "bo");
        let mut s = shell(r);
        s.back();
        assert_eq!(s.campaign_names(), ["Rainbow Six", "Take Down"], "the GAME list: the folders with a mission list");
        let list = |s: &Shell| std::fs::read_to_string(s.assets.dp.find("mission/mission.lst").unwrap()).unwrap();
        assert_eq!(list(&s), td, "the first list the menus read is Take Down's, which is over Rainbow Six's");
        let folders = |s: &Shell| s.assets.dp.roots.iter().map(|d| d.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(folders(&s), ["Charlie", "Alpha", "Black Ops", "Take Down", "Rainbow Six", "data"]);
        let before = s.reloaded;
        s.enter_campaign("Rainbow Six");
        assert_eq!(list(&s), rs, "read again for the campaign picked");
        assert_eq!(folders(&s), ["Charlie", "Alpha", "Rainbow Six", "data"], "its own set, the listed mods on top");
        assert!(s.reloaded > before);
        s.goto("main_menu");
        assert_eq!(list(&s), td, "back at the main menu");
        assert_eq!(folders(&s), ["Charlie", "Alpha", "Black Ops", "Take Down", "Rainbow Six", "data"]);
    }
}
