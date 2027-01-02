//! The GEAR screen: the loadout of the man being kitted, the picker of what a slot can hold (class
//! tabs, sort, tiles), the compare of what he has against what is picked, the give-to-team menu and
//! the ten saved kits, with the mission roster bar below (drawn by `ops_gear`).

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense};

use super::focus::{self, Action, GearShape, GearZone, TILE_COLS};
use super::gear_model::{self, GearSort, Side};
use super::ops_gear::{Cx, GearList, GiveMenu, KitMenu, Out, OpsGear, Page, StripOut, TileMenu, ACCENT, BG, BODY, BODY_LINE, DIM, FOCUS, LINE, ON_ACCENT, PANEL, RAISED, SELECTED, TEXT};
use super::ops_layout::{self as lay};
use super::roster_model;
use super::uniform;
use super::dnd;
use super::widgets;
use crate::shell::kit_page::{self, Choice, Part, Slot};
use crate::shell::roster_page as rp;

const SLOT_WORDS: [&str; 5] = ["PRIMARY", "SECONDARY", "ITEM 1", "ITEM 2", "UNIFORM"];
/// The UNIFORM slot's place among the five
const UNIFORM: usize = 4;
const SLOTS: [Slot; 5] = [Slot::Primary, Slot::Secondary, Slot::Item1, Slot::Item2, Slot::Uniform];
/// The height of the primary's picture, and the width of the secondary's, in units
const PRIMARY_WELL_H: f32 = 98.0;
const SECONDARY_WELL_W: f32 = 115.0;
/// Between the secondary's name, calibre line and segments, in units
const AMMO_GAP: f32 = 6.0;
/// How far a notch of scroll moves the tiles, in points
const SCROLL_STEP: f32 = 30.0;

/// One tile of the picker
#[derive(Clone, Debug, Default)]
struct Tile {
    label: String,
    picture: Option<String>,
    l1: String,
    l2: String,
    modes: Option<[bool; 3]>,
    sd: bool,
    file: String,
    desc: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Give {
    SlotTeam,
    SlotRoster,
    KitTeam,
    KitRoster,
    SaveKit,
    /// The ammunition lit, to the man's team and to every team
    AmmoTeam,
    AmmoRoster,
}

/// The ammunition segments of a weapon slot, on the screen; with too many to fit, a stepper's left arrow, word and
/// right arrow
pub(super) struct AmmoRow {
    pub size: u32,
    pub boxes: Vec<Rect>,
    pub stepper: bool,
}

/// The segments' height, and what a segment has at least and at its sides, in units
const AMMO_H: f32 = 28.0;
const AMMO_LEAST: f32 = 56.0;
const AMMO_SIDE: f32 = 12.0;
const AMMO_SIDE_SMALL: f32 = 6.0;

/// The segments from `at` in `room`: the words `wide` (their widths at 12), else smaller and closer as `narrow`, else
/// the stepper
pub(super) fn ammo_row(at: Pos2, room: f32, u: f32, wide: &[f32], narrow: &[f32]) -> AmmoRow {
    let h = AMMO_H * u;
    for (size, words, side, least) in [(12, wide, AMMO_SIDE, AMMO_LEAST), (10, narrow, AMMO_SIDE_SMALL, 0.0)] {
        let widths: Vec<f32> = words.iter().map(|w| (w + 2.0 * side * u).max(least * u)).collect();
        if widths.iter().sum::<f32>() <= room {
            let mut x = at.x;
            let boxes = widths.iter().map(|&w| {
                let r = Rect::from_min_size(Pos2::new(x, at.y), egui::vec2(w, h));
                x += w;
                r
            }).collect();
            return AmmoRow { size, boxes, stepper: false };
        }
    }
    let part = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x, at.y), egui::vec2(w, h));
    AmmoRow { size: 10, boxes: vec![part(at.x, h), part(at.x + h, room - 2.0 * h), part(at.x + room - h, h)], stepper: true }
}

impl OpsGear {
    fn slot_now(&self) -> usize {
        self.gf.slot.min(4)
    }

    /// The tiles of a slot's picker, in the order they show
    fn tiles(&self, slot: usize) -> Vec<Tile> {
        self.tiles_of(slot, true)
    }

    /// The tiles of a slot: those of the class tab lit (`filtered`), or the whole list
    fn tiles_of(&self, slot: usize, filtered: bool) -> Vec<Tile> {
        match slot {
            0 | 1 => {
                let entries = &self.entries[slot];
                let tabs = gear_model::class_tabs(entries);
                let icon = self.class_tab.checked_sub(1).filter(|_| filtered).and_then(|t| tabs.get(t)).map(|t| t.icon.as_str());
                let starred = |f: &str| self.favs.kits.contains(&tile_key(slot, f));
                let favourite: Option<&dyn Fn(&str) -> bool> = (filtered && self.gear_favs).then_some(&starred);
                let calibre = self.calibre.as_deref().filter(|_| filtered);
                gear_model::visible(entries, icon, self.gsort, calibre, filtered && self.sd_only, favourite).into_iter().map(|k| {
                    let e = &entries[k];
                    let w = e.weapon.as_ref();
                    Tile {
                        label: e.name.clone(),
                        picture: (!e.item.picture.is_empty()).then(|| e.item.picture.clone()),
                        l1: w.map(gear_model::rounds_text).unwrap_or_default(),
                        l2: w.map(gear_model::rate_text).unwrap_or_default(),
                        modes: w.map(|w| [w.modes.single, w.modes.burst, w.modes.auto]),
                        sd: w.is_some_and(|w| w.suppressed),
                        file: e.item.file.clone(),
                        desc: e.item.desc.clone(),
                    }
                }).collect()
            }
            2 | 3 => self.cat.special.iter()
                .filter(|i| !(filtered && self.gear_favs) || self.favs.kits.contains(&tile_key(slot, &i.file)))
                .map(|i| Tile { label: self.tables.text(&i.token), picture: Some(i.picture.clone()), l1: format!("x {}", i.count), file: i.file.clone(), desc: i.desc.clone(), ..Tile::default() })
                .collect(),
            _ => {
                let names = self.uniform_names();
                let tab = self.uniform_tabs().get(self.class_tab).filter(|_| filtered && self.class_tab > 0).map(|t| t.0.clone());
                let pattern = self.uni_pattern.clone().filter(|_| filtered);
                let starred = |n: &str| self.uniform_starred(n);
                let favourite: Option<&dyn Fn(&str) -> bool> = (filtered && self.uni_favs).then_some(&starred);
                gear_model::uniform_visible(&self.cat.uniforms, &names, tab.as_deref(), pattern.as_deref(), favourite, self.uni_sort).into_iter().map(|k| {
                    let i = &self.cat.uniforms[k];
                    Tile { label: names[k].clone(), picture: (!i.picture.is_empty()).then(|| i.picture.clone()), file: i.file.clone(), desc: i.desc.clone(), ..Tile::default() }
                }).collect()
            }
        }
    }

    /// What the picker has now, which decides where the focus can go
    pub(super) fn gear_shape(&self, tile_count: usize) -> GearShape {
        let kinds = [self.kinds_of(0), self.kinds_of(1)];
        let kind_now = std::array::from_fn(|s| self.plan.members.get(self.member).and_then(|m| gear_model::kind_of(m, s, &kinds[s])).unwrap_or(0));
        let kinds = [kinds[0].len(), kinds[1].len()];
        match self.slot_now() {
            slot @ (0 | 1) => GearShape { tabs: true, tab_count: 1 + gear_model::class_tabs(&self.entries[slot]).len(), tile_count, cols: TILE_COLS, chips: 4, buttons: self.cmp_row_acts().len(), auto_kit: self.auto_kit, kinds, kind_now },
            UNIFORM => GearShape { tabs: true, tab_count: self.uniform_tabs().len(), tile_count, cols: lay::UNI_COLS, chips: 3, buttons: self.cmp_row_acts().len(), auto_kit: self.auto_kit, kinds, kind_now },
            _ => GearShape { tabs: false, tab_count: 0, tile_count, cols: TILE_COLS, chips: 1, buttons: self.cmp_row_acts().len(), auto_kit: self.auto_kit, kinds, kind_now },
        }
    }

    /// The kinds of ammunition the man's weapon in `slot` takes; none for an item's slot
    pub(super) fn kinds_of(&self, slot: usize) -> Vec<gear_model::Kind> {
        self.plan.members.get(self.member).map(|m| gear_model::kinds(m, slot, &self.cat, &self.tables)).unwrap_or_default()
    }

    /// Chooses kind `k` of his weapon in `slot`
    pub(super) fn choose_kind(&mut self, slot: usize, k: usize) {
        let kinds = self.kinds_of(slot);
        let Some(kind) = kinds.get(k) else { return };
        let m = self.member;
        if gear_model::set_kind(&mut self.plan.members[m], slot, k, &self.cat, &self.tables) {
            let weapon = self.slot_item_name(slot, &gear_model::file_of(&self.plan.members[m], slot));
            self.note = Some(format!("{} in the {weapon}", kind.word));
        }
    }

    /// The kind after (`by` 1) or before (-1) the one he carries, round at the ends
    fn turn_kind(&mut self, slot: usize, by: i32) {
        let kinds = self.kinds_of(slot);
        let n = kinds.len() as i32;
        if n < 2 {
            return;
        }
        let k = match gear_model::kind_of(&self.plan.members[self.member], slot, &kinds) {
            Some(k) => (k as i32 + by).rem_euclid(n),
            None if by > 0 => 0,
            None => n - 1,
        };
        self.choose_kind(slot, k as usize);
    }

    /// Each man's kind of ammunition in `slot`, by its word, as it is before a change of weapon
    fn kind_words(&self, slot: usize) -> Vec<Option<String>> {
        self.plan.members.iter().map(|m| gear_model::word_of(m, slot, &self.cat, &self.tables)).collect()
    }

    /// With the option on, the men `men` names take again the kind they had (`words`) where the weapon has it
    fn keep_kinds(&mut self, men: &[usize], slot: usize, words: &[Option<String>]) {
        if !self.keep_ammo {
            return;
        }
        for &k in men {
            if let (Some(m), Some(Some(w))) = (self.plan.members.get_mut(k), words.get(k)) {
                gear_model::set_kind_word(m, slot, w, &self.cat, &self.tables);
            }
        }
    }

    /// The uniforms' names as shown, in the list's order
    fn uniform_names(&self) -> Vec<String> {
        self.cat.uniforms.iter().map(|i| self.tables.text(&i.token)).collect()
    }

    /// The UNIFORM slot's tabs: ALL, then one per weight word of the armour files
    fn uniform_tabs(&self) -> Vec<(String, usize)> {
        uniform::tabs(&self.cat.uniforms.iter().map(|i| i.file.clone()).collect::<Vec<_>>())
    }

    /// Whether the uniform of name `name` is a favourite
    pub(super) fn uniform_starred(&self, name: &str) -> bool {
        self.favs.kits.contains(&uniform_key(name))
    }

    /// Stars or unstars the uniform of name `name`, kept at once
    fn toggle_star(&mut self, key: &str, name: &str) {
        let on = self.favs.toggle_kit(key);
        self.note = Some(match self.save_favourites() {
            Err(e) => format!("Favourites not saved: {e}"),
            Ok(()) if on => format!("{name} added to favorites"),
            Ok(()) => format!("{name} removed from favorites"),
        });
        self.mend_tile_focus();
    }

    /// The tile ring kept on a tile that shows: past the end it steps back, and with no tile left (the last favorite
    /// unstarred) it goes to the tabs, or the slots when the picker has none
    fn mend_tile_focus(&mut self) {
        let n = self.tiles(self.slot_now()).len();
        self.gf.tile = self.gf.tile.min(n.saturating_sub(1));
        if n == 0 && matches!(self.gf.zone, GearZone::Tiles | GearZone::Compare) {
            self.gf.zone = if self.gear_shape(0).tabs { GearZone::Tabs } else { GearZone::Slots };
        }
    }

    /// The patterns of the uniforms' names, in the order the list first has them (the PATTERN list)
    pub(super) fn uniform_patterns(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in self.uniform_names().iter().filter_map(|n| uniform::pattern(n)) {
            if !out.iter().any(|q| q.eq_ignore_ascii_case(&p)) {
                out.push(p);
            }
        }
        out
    }

    /// PATTERN: the uniforms of one pattern, or all; the uniform lit stays lit while it is still shown
    pub(super) fn set_uniform_pattern(&mut self, p: Option<String>) {
        self.refilter(|og| og.uni_pattern = p);
    }

    /// FAVORITES on the UNIFORM slot: the starred uniforms alone, or all
    fn set_uniform_favs(&mut self, on: bool) {
        self.refilter(|og| og.uni_favs = on);
    }

    /// Changes what the picker shows; the tile lit stays lit by its file when it is still shown, else the first
    fn refilter(&mut self, change: impl FnOnce(&mut OpsGear)) {
        let slot = self.slot_now();
        let lit = self.tiles(slot).get(self.gf.tile).map(|t| t.file.clone());
        change(self);
        self.gf.tile = lit.and_then(|f| self.tiles(slot).iter().position(|t| t.file == f)).unwrap_or(0);
        self.tile_scroll = 0.0;
        self.tile_follow = true;    self.mend_tile_focus();
    }

    /// The sorts the picker of the slot open can have: a uniform has no magazine or rate
    pub(super) fn gear_sorts(&self) -> Vec<GearSort> {
        if self.slot_now() == UNIFORM { vec![GearSort::ListOrder, GearSort::Name] } else { GearSort::ALL.to_vec() }
    }

    /// The sort of the slot open
    pub(super) fn sort_now(&self) -> GearSort {
        if self.slot_now() == UNIFORM { self.uni_sort } else { self.gsort }
    }

    /// An armour file's rows (`uniform::armour_rows`), read once
    fn armour_of(&mut self, file: &str) -> Vec<(String, String)> {
        if file.is_empty() {
            return Vec::new();
        }
        let key = file.to_ascii_lowercase();
        if let Some(r) = self.armour.get(&key) {
            return r.clone();
        }
        let rows = self.dp.find(&format!("kit/{file}")).and_then(|p| std::fs::read(p).ok()).map(|b| uniform::armour_rows(&String::from_utf8_lossy(&b))).unwrap_or_default();
        self.armour.insert(key, rows.clone());
        rows
    }

    /// The uniform file on the showcase's left: the pinned one, else the one he wears
    fn showcase_left(&self) -> String {
        self.pin.clone().unwrap_or_else(|| self.equipped(UNIFORM))
    }

    /// The showcase's armour rows: the equipped (or pinned) uniform's against the selected one's
    fn showcase_rows(&mut self, tiles: &[Tile]) -> Vec<uniform::Row> {
        let left = self.showcase_left();
        let right = tiles.get(self.gf.tile).map(|t| t.file.clone()).unwrap_or_default();
        let (a, b) = (self.armour_of(&left), self.armour_of(&right));
        uniform::compare(&a, &b)
    }

    /// A on the filter row's control lit: PATTERN's list, FAVORITES on or off, or the sort's list
    fn filter_confirm(&mut self) {
        match (self.slot_now(), self.gf.chip) {
            (UNIFORM, 0) => self.open_gear_list(GearList::Pattern),
            (UNIFORM, 1) => self.set_uniform_favs(!self.uni_favs),
            (0 | 1, 0) => self.open_gear_list(GearList::Calibre),
            (0 | 1, 1) => self.open_gear_list(GearList::Suppressed),
            (0 | 1, 2) | (2 | 3, _) => self.set_gear_favs(!self.gear_favs),
            _ => self.open_sort(),
        }
    }

    /// FAVORITES on the weapon and item slots: the starred alone, or all
    fn set_gear_favs(&mut self, on: bool) {
        self.refilter(|og| og.gear_favs = on);
    }

    /// The open list's rows (the sort's, PATTERN's, Calibre's, Suppressed's) and the one shown now
    pub(super) fn gear_list_rows(&self) -> (Vec<String>, usize) {
        match self.gear_list {
            GearList::Pattern => {
                let patterns = self.uniform_patterns();
                let now = self.uni_pattern.as_ref().and_then(|p| patterns.iter().position(|q| q.eq_ignore_ascii_case(p))).map_or(0, |k| k + 1);
                (std::iter::once("All".to_string()).chain(patterns).collect(), now)
            }
            GearList::Calibre => {
                let all = self.slot_calibres();
                let now = self.calibre.as_ref().and_then(|c| all.iter().position(|q| q == c)).map_or(0, |k| k + 1);
                (std::iter::once("All".to_string()).chain(all).collect(), now)
            }
            GearList::Suppressed => (vec!["Any".to_string(), "Suppressed".to_string()], usize::from(self.sd_only)),
            GearList::Sort => {
                let sorts = self.gear_sorts();
                (sorts.iter().map(|s| s.label().to_string()).collect(), sorts.iter().position(|s| *s == self.sort_now()).unwrap_or(0))
            }
        }
    }

    /// Row `n` of the open list picked
    pub(super) fn gear_list_pick(&mut self, n: usize) {
        match self.gear_list {
            GearList::Pattern => {
                let p = n.checked_sub(1).and_then(|k| self.uniform_patterns().get(k).cloned());
                self.set_uniform_pattern(p);
            }
            GearList::Calibre => {
                let c = n.checked_sub(1).and_then(|k| self.slot_calibres().get(k).cloned());
                self.refilter(|og| og.calibre = c);
            }
            GearList::Suppressed => self.refilter(|og| og.sd_only = n == 1),
            GearList::Sort => {
                if let Some(s) = self.gear_sorts().get(n).copied() {
                    self.set_gear_sort(s);
                }
            }
        }
    }

    /// The control the open list hangs from
    pub(super) fn gear_list_rect(&self, size: [f32; 2]) -> lay::R {
        let l = lay::gear(size);
        let slot = self.slot_now();
        match self.gear_list {
            GearList::Pattern => l.uniform_chips()[0],
            GearList::Calibre => l.weapon_chips()[0],
            GearList::Suppressed => l.weapon_chips()[1],
            GearList::Sort if slot == UNIFORM => l.uniform_chips()[2],
            GearList::Sort => l.weapon_chips()[3],
        }
    }

    /// The calibres of the weapon slot open (none on the other slots)
    fn slot_calibres(&self) -> Vec<String> {
        self.entries.get(self.slot_now()).map(|e| gear_model::calibres(e)).unwrap_or_default()
    }

    /// The compare row's items in their order: OPTIONS, Help, Give to team, All teams (X held), EQUIP
    pub(super) fn cmp_acts(&self) -> Vec<(Action, &'static str)> {
        vec![(Action::Options, "Options"), (Action::Help, "Help"), (Action::X, "Give to team"), (Action::GiveAll, "All teams"), (Action::Confirm, "EQUIP")]
    }

    /// A double-click on tile `n`: it is equipped
    pub(super) fn tile_double_clicked(&mut self, n: usize) {
        if let Some(t) = self.tiles(self.slot_now()).get(n).cloned() {
            self.gf.tile = n;
            self.equip(&t);
        }
    }

    /// Opens tile `n`'s menu at `at` (a point that is not a number: at the tile, for the pad)
    pub(super) fn open_tile_menu(&mut self, n: usize, at: Pos2) {
        if n < self.tiles(self.slot_now()).len() {
            self.gf.tile = n;
            self.gf.zone = GearZone::Tiles;
            self.tile_menu = Some(TileMenu { tile: n, at });
        }
    }

    /// The lines of tile `n`'s menu: Equip, Give to team, Give to all teams, Give to one man, Pin to compare, and the star
    pub(super) fn tile_menu_items(&self, n: usize) -> Vec<widgets::MenuItem> {
        let slot = self.slot_now();
        let starred = self.tiles(slot).get(n).is_some_and(|t| self.favs.kits.contains(&self.star_key(slot, t)));
        let item = |label: &str, act: Option<Action>| widgets::MenuItem { label: label.to_string(), act, enabled: true };
        vec![
            item("Equip", Some(Action::Confirm)),
            item("Give to team", Some(Action::X)),
            item("Give to all teams", Some(Action::GiveAll)),
            item("Give to one man", None),
            item("Pin to compare", Some(Action::Y)),
            item(if starred { "Remove from favorites" } else { "Add to favorites" }, None),
        ]
    }

    /// Line `k` of the open tile menu picked
    pub(super) fn tile_menu_pick(&mut self, k: usize) {
        let Some(m) = self.tile_menu.take() else { return };
        let slot = self.slot_now();
        let Some(t) = self.tiles(slot).get(m.tile).cloned() else { return };
        match k {
            0 => self.equip(&t),
            1 => self.give_tile(&t, false),
            2 => self.give_tile(&t, true),
            // The strip takes the pick: A on a face gives it to that man, B leaves it
            3 => {
                self.give_pick = Some(dnd::Payload::Item { slot, file: t.file.clone() });
                self.drag_men = self.roster_ids();
                self.gf.zone = GearZone::Bar;
                self.note = Some(format!("Give {} to one man: pick him on the strip", t.label));
            }
            4 => self.pin = Some(t.file.clone()),
            _ => {
                let key = self.star_key(slot, &t);
                self.toggle_star(&key, &t.label);
            }
        }
    }

    /// A tile's key in the favourites: "weapon:<file>", "item:<file>", "uniform:<name>"
    fn star_key(&self, slot: usize, t: &Tile) -> String {
        if slot == UNIFORM { uniform_key(&t.label) } else { tile_key(slot, &t.file) }
    }

    /// Gives what tile `t` holds to the man's team (`all`: every team), slot for slot. A tile he has not in that slot
    /// is his too; one he has goes to the others only, as he carries it
    fn give_tile(&mut self, t: &Tile, all: bool) {
        let slot = self.slot_now();
        let me = self.member;
        let Some(mine) = self.plan.members.get(me).map(|m| m.team) else { return };
        let team = (!all).then_some(mine);
        let g = if gear_model::file_of(&self.plan.members[me], slot).eq_ignore_ascii_case(&t.file) {
            gear_model::give_checked(&mut self.plan.members, me, team, Part::SLOTS[slot], &self.cat)
        } else {
            let to: Vec<usize> = (0..self.plan.members.len()).filter(|k| team.is_none_or(|t| self.plan.members[*k].team == t)).collect();
            let words = self.kind_words(slot);
            let g = gear_model::give_file(&mut self.plan.members, &to, slot, &t.file, &self.cat);
            self.keep_kinds(&g.to, slot, &words);
            g
        };
        if let Some(n) = self.given_note(&t.label, &g) {
            self.note = Some(n);
        }
    }

    /// What one of GEAR's payloads dropped on `t` would do (`dnd::gear_rule` over this game's lists and kit slots)
    pub(super) fn gear_answer(&self, p: &dnd::Payload, t: &dnd::Target) -> dnd::Drop {
        let takes = |slot: usize, file: &str| gear_model::slot_takes(&self.cat, slot, file);
        let root = self.kit_root();
        let used = |n: usize| root.as_ref().is_some_and(|r| super::kit_io::is_used(r, n));
        let names: [String; lay::TEAMS] = std::array::from_fn(|t| self.team_word(t));
        // Why man `m`'s weapon in `slot` cannot take the ammunition `word`
        let refusal = |m: usize, slot: usize, word: &str| {
            let man = self.plan.members.get(m)?;
            let kinds = gear_model::kinds(man, slot, &self.cat, &self.tables);
            let name = Self::surname(&man.name);
            if kinds.is_empty() {
                return Some(format!("{name} has no {} weapon", SLOT_WORDS[slot].to_ascii_lowercase()));
            }
            let takes = kinds.iter().any(|k| k.word.eq_ignore_ascii_case(word));
            (!takes).then(|| format!("{name}'s {} does not take {word}", self.slot_item_name(slot, &gear_model::file_of(man, slot))))
        };
        dnd::gear_rule(p, t, &self.plan, &takes, &used, &SLOT_WORDS, &names, &refusal)
    }

    /// A drop of one of GEAR's payloads on `t`: done, or why not in the note
    pub(super) fn gear_drop(&mut self, p: &dnd::Payload, t: &dnd::Target) {
        if self.plan.members.is_empty() {
            return;
        }
        match self.gear_answer(p, t) {
            dnd::Drop::Does(e, _) => self.do_gear_drop(e),
            dnd::Drop::No(why) if !why.is_empty() => self.note = Some(why),
            dnd::Drop::No(_) => {}
        }
    }

    /// Does what a GEAR drop decided
    pub(super) fn do_gear_drop(&mut self, e: dnd::Effect) {
        let len = self.plan.members.len();
        match e {
            // A man the roster no longer holds is no one to give to: nothing happens
            dnd::Effect::Equip { .. } if self.member >= len => {}
            dnd::Effect::CopyKit { from, to } if from >= len || to >= len => {}
            dnd::Effect::Equip { slot, file } => {
                let rows = [Choice { file: file.clone(), ..Choice::default() }];
                let m = self.member;
                let words = self.kind_words(slot);
                kit_page::assign(&mut self.plan.members[m], &self.cat, SLOTS[slot], 0, &rows);
                self.keep_kinds(&[m], slot, &words);
                self.note = Some(format!("{} equipped", self.slot_item_name(slot, &file)));
                self.synced = None;
            }
            dnd::Effect::Give { men, slot, file } => {
                // What the man kitted has himself goes as he carries it, with his magazines and ammunition
                let me = self.member;
                let g = if me < len && gear_model::file_of(&self.plan.members[me], slot).eq_ignore_ascii_case(&file) {
                    gear_model::give_part(&mut self.plan.members, me, &men, Part::SLOTS[slot], &self.cat)
                } else {
                    let words = self.kind_words(slot);
                    let g = gear_model::give_file(&mut self.plan.members, &men, slot, &file, &self.cat);
                    self.keep_kinds(&g.to, slot, &words);
                    g
                };
                let what = self.slot_item_name(slot, &file);
                if let Some(n) = self.given_note(&what, &g) {
                    self.note = Some(n);
                }
            }
            dnd::Effect::Kind { men, of, team, slot, word } => {
                let got = gear_model::give_kind(&mut self.plan.members, &men, slot, &word, &self.cat, &self.tables);
                let whom = match team {
                    Some(t) => format!("{} of {of} in {}", got.len(), self.team_word(t)),
                    None => got.first().map(|&k| Self::surname(&self.plan.members[k].name)).unwrap_or_default(),
                };
                self.note = Some(format!("{word} to {whom}"));
            }
            dnd::Effect::LoadKit { kit, men } => {
                let word = super::ops_gear::kit_slot_label(kit);
                let Some(text) = self.kit_root().and_then(|r| std::fs::read(r.join(kit_page::user_kit_file(kit))).ok()) else {
                    self.note = Some(format!("Kit {word} is empty"));
                    return;
                };
                let text = String::from_utf8_lossy(&text).into_owned();
                let (mut n, mut why) = (0, None);
                for k in men.into_iter().filter(|k| *k < len) {
                    match gear_model::load_kit_checked(&self.plan.members[k], &text, &self.cat) {
                        Ok(m) => {
                            self.plan.members[k] = m;
                            n += 1;
                        }
                        Err(e) => why = Some(e),
                    }
                }
                self.synced = None;
                self.note = Some(match why {
                    Some(e) => format!("kit {word} not loaded: {e}"),
                    None => format!("kit {word} loaded onto {}", if n == 1 { "1 man".to_string() } else { format!("{n} men") }),
                });
            }
            dnd::Effect::CopyKit { from, to } => {
                let src = self.plan.members[from].clone();
                let name = Self::surname(&self.plan.members[to].name);
                match gear_model::copy_kit_checked(&self.plan.members[to], &src, &self.cat) {
                    Ok(m) => {
                        self.plan.members[to] = m;
                        self.synced = None;
                        self.note = Some(format!("{}'s kit copied onto {name}", Self::surname(&src.name)));
                    }
                    Err(e) => self.note = Some(format!("kit not copied, {name}'s kit is as it was: {e}")),
                }
            }
            _ => {}
        }
    }

    /// A GEAR drag's look (gear-weapons-drag mock): the slots and faces that take it, the target under the pointer lit,
    /// the ghost of what is carried, and a box saying what the drop does
    pub(super) fn draw_gear_drag(&self, fg: &Cx, size: [f32; 2], p: &dnd::Payload, target: Option<dnd::Target>, answer: Option<&dnd::Drop>, pos: Option<Pos2>) {
        let u = fg.u;
        // The loadout slots that take it: a thin outline; the one under the pointer: the slot being dropped on
        for (i, r) in lay::gear(size).slots.iter().enumerate() {
            let t = dnd::Target::Slot(i);
            let carried = matches!(p, dnd::Payload::Slot { slot, .. } | dnd::Payload::Kind { slot, .. } if *slot == i);
            if target == Some(t) || carried {
                fg.p.rect_stroke(fg.rect(r), DRAG_RADIUS * u, egui::Stroke::new(DRAG_FROM_W * u, super::tokens::FOCUS), egui::StrokeKind::Inside);
            }
        }
        // The face or team under the pointer, lit when the drop takes
        let s = self.strip_layout(size);
        let lit = match target {
            Some(dnd::Target::Cell { team, place }) => s.slots.get(team).and_then(|v| v.get(place)).copied(),
            Some(dnd::Target::Team(team)) => s.cols.get(team).copied(),
            _ => None,
        };
        let live = matches!(answer, Some(dnd::Drop::Does(..)));
        if let (Some(r), true) = (lit, live) {
            let r = fg.rect(&r).expand(DRAG_LIT_W * u);
            fg.p.rect_stroke(r, DRAG_RADIUS * u, egui::Stroke::new(DRAG_LIT_W * u, ACCENT), egui::StrokeKind::Inside);
        }
        // A man or team the ammunition cannot go to
        if let (Some(r), Some(dnd::Drop::No(why)), dnd::Payload::Kind { .. }) = (lit, answer, p) {
            if !why.is_empty() {
                fg.p.rect_stroke(fg.rect(&r).expand(DRAG_LIT_W * u), DRAG_RADIUS * u, egui::Stroke::new(DRAG_LIT_W * u, LINE), egui::StrokeKind::Inside);
                fg.ctx.set_cursor_icon(CursorIcon::NotAllowed);
            }
        }
        // The ghost: the item's picture in a dark well, its corner under the pointer
        if let Some(at) = pos {
            let pic = match p {
                dnd::Payload::Item { slot, file } | dnd::Payload::Slot { slot, file } => {
                    let list = match slot {
                        0 => &self.cat.primary,
                        1 => &self.cat.secondary,
                        2 | 3 => &self.cat.special,
                        _ => &self.cat.uniforms,
                    };
                    kit_page::Catalogue::find(list, file).map(|i| i.picture.clone())
                }
                dnd::Payload::Kind { slot, word } => {
                    let kind = self.kinds_of(*slot).into_iter().find(|k| k.word.eq_ignore_ascii_case(word));
                    kind.and_then(|k| self.kind_picture(*slot, &k.name))
                }
                _ => None,
            };
            let well = Rect::from_min_size(at - egui::vec2(GHOST_AT * u, GHOST_AT * u), egui::vec2(GHOST_WELL[0] * u, GHOST_WELL[1] * u));
            let [r, g, b, a] = GHOST_FILL;
            fg.p.rect_filled(well, 0.0, Color32::from_rgba_unmultiplied(r, g, b, a));
            match pic.and_then(|n| self.tex_cached_clear(&n).or_else(|| self.tex_cached(&n))) {
                Some(t) => self.picture_in(fg, &t, well.shrink2(egui::vec2(GHOST_PAD[0] * u, GHOST_PAD[1] * u)), 0.0),
                None => {
                    let word = self.drag_word(p);
                    let word = lay::fit(&word, well.width() - 2.0 * GHOST_PAD[0] * u, |t| self.text_w(fg, 12, t));
                    self.say_in(fg, 12, well, Align::Center, 0.0, &word, TEXT);
                }
            }
        }
        // What the drop does, beside the target
        let (Some(r), Some(dnd::Drop::Does(e, _))) = (lit, answer) else { return };
        let (head, sub) = self.drop_words(p, e, target);
        let r = fg.rect(&r);
        let mut bx = Rect::from_min_size(Pos2::new(r.right() + DROP_BOX_DX * u, r.top() + DROP_BOX_DY * u), egui::vec2(DROP_BOX[0] * u, DROP_BOX[1] * u));
        let screen = fg.ctx.content_rect();
        if bx.right() > screen.right() {
            bx = bx.translate(egui::vec2(r.left() - bx.right() - DROP_BOX_DX * u, 0.0));
        }
        fg.p.rect_filled(bx, DRAG_RADIUS * u, DROP_BOX_FILL);
        fg.p.rect_stroke(bx, DRAG_RADIUS * u, egui::Stroke::new(u.max(1.0), ACCENT), egui::StrokeKind::Inside);
        let room = bx.width() - 2.0 * DROP_BOX_PAD * u;
        self.body(fg, Rect::from_min_size(Pos2::new(bx.left() + DROP_BOX_PAD * u, bx.top() + DROP_HEAD_Y * u), egui::vec2(room, BODY_LINE * u)), DROP_HEAD, 1, &head, TEXT);
        if !sub.is_empty() {
            self.body(fg, Rect::from_min_size(Pos2::new(bx.left() + DROP_BOX_PAD * u, bx.top() + DROP_SUB_Y * u), egui::vec2(room, BODY_LINE * u)), DROP_SUB, 1, &sub, DIM);
        }
    }

    /// What is carried, in words (for the ghost when it has no picture, and the drop box)
    fn drag_word(&self, p: &dnd::Payload) -> String {
        match p {
            dnd::Payload::Item { slot, file } | dnd::Payload::Slot { slot, file } => self.slot_item_name(*slot, file),
            dnd::Payload::Kit(n) => format!("Kit {}", super::ops_gear::kit_slot_label(*n)),
            dnd::Payload::Loadout(m) => self.plan.members.get(*m).map(|x| format!("{}'s kit", Self::surname(&x.name))).unwrap_or_default(),
            dnd::Payload::Kind { word, .. } => word.clone(),
            _ => String::new(),
        }
    }

    /// The picture of the round of kind `name` of his weapon in `slot`
    fn kind_picture(&self, slot: usize, name: &str) -> Option<String> {
        let list = if slot == 0 { &self.cat.primary } else { &self.cat.secondary };
        let file = self.plan.members.get(self.member).map(|m| gear_model::file_of(m, slot))?;
        self.cat.ammo(kit_page::Catalogue::find(list, &file), name).map(|a| a.picture)
    }

    /// The drop box's two lines: what goes to whom, and what the other kind of target would do
    fn drop_words(&self, p: &dnd::Payload, e: &dnd::Effect, target: Option<dnd::Target>) -> (String, String) {
        let what = self.drag_word(p);
        let name = |m: usize| self.plan.members.get(m).map(|x| Self::surname(&x.name)).unwrap_or_default();
        match (e, target) {
            (dnd::Effect::Equip { .. }, _) => (format!("Drop: equip {what}"), String::new()),
            (dnd::Effect::CopyKit { to, .. }, _) => (format!("Drop: {what} to {}", name(*to)), String::new()),
            (dnd::Effect::Kind { team: Some(t), .. }, _) => (format!("Drop: {what} to {}", self.team_word(*t)), "Every man who takes it".to_string()),
            (dnd::Effect::Kind { men, .. }, Some(dnd::Target::Cell { team, .. })) => (format!("Drop: {what} to {}", men.first().map(|m| name(*m)).unwrap_or_default()), format!("On {}: the whole team", self.team_word(team))),
            (dnd::Effect::Give { .. } | dnd::Effect::LoadKit { .. }, Some(dnd::Target::Team(t))) => (format!("Drop: {what} to {}", self.team_word(t)), "Every man of the team".to_string()),
            (dnd::Effect::Give { men, .. } | dnd::Effect::LoadKit { men, .. }, Some(dnd::Target::Cell { team, .. })) => {
                (format!("Drop: {what} to {}", men.first().map(|m| name(*m)).unwrap_or_default()), format!("On {}: the whole team", self.team_word(team)))
            }
            _ => (String::new(), String::new()),
        }
    }

    /// The face's kit popover (gear-weapons-kit mock): over the page dimmed, above his face with an arrow to it, his
    /// face, name, specialty and team, his five slots with pictures and ammunition, and COPY KIT, PASTE KIT and EDIT
    fn draw_kit_pop(&mut self, ui: &mut egui::Ui, cx: &Cx, size: [f32; 2]) {
        let Some(m) = self.kit_pop else { return };
        let Some(man) = self.plan.members.get(m).cloned() else {
            self.kit_pop = None;
            return;
        };
        let u = cx.u;
        let screen = ui.max_rect();
        cx.p.rect_filled(screen, 0.0, POP_DIM);
        // His face on the strip
        let s = self.strip_layout(size);
        let bar = roster_model::bar(&self.plan);
        let face = (0..lay::TEAMS).find_map(|t| bar[t].iter().position(|k| *k == m).and_then(|p| s.slots[t].get(p))).map(|r| cx.rect(r));
        let face = face.unwrap_or_else(|| Rect::from_center_size(screen.center(), egui::Vec2::ZERO));
        cx.p.rect_stroke(face.expand(POP_FACE_OUT * u), DRAG_RADIUS * u, egui::Stroke::new(2.0 * u, super::tokens::FOCUS), egui::StrokeKind::Inside);
        // The rows' parts by the fonts' own heights: at a small window the game's font is taller than the unit, and a
        // row grows to keep its label over its picture and its name over its sub-line
        let fh = |listed: u32| self.face.height(&cx.ctx, listed, u);
        let body_h = self.ink(cx).body_galley(POP_ROW_SUB, "Ag", BODY, f32::INFINITY).size().y;
        let pic_y = (POP_PIC_Y * u).max(POP_LABEL_Y * u + fh(10));
        let sub_y = (POP_ROW_SUB_Y * u).max(POP_ROW_NAME_Y * u + fh(16));
        let step = (POP_ROW_STEP * u).max(pic_y + POP_PIC[1] * u).max(sub_y + body_h);
        let rows_y = (POP_ROWS_Y * u).max(POP_PAD * u + POP_FACE * u + POP_TEAM_BAR * u + POP_LABEL_Y * u);
        let high = rows_y + SLOT_WORDS.len() as f32 * step + POP_ROW_GAP * u + POP_ACT_H * u + POP_PAD * u;
        let size_p = egui::vec2(POP_SIZE[0] * u, (POP_SIZE[1] * u).max(high));
        let x = (face.left() - POP_LEFT * u).clamp(screen.left() + POP_EDGE * u, screen.right() - POP_EDGE * u - size_p.x);
        let bottom = face.top() - POP_ABOVE * u;
        let panel = Rect::from_min_size(Pos2::new(x, (bottom - size_p.y).max(screen.top())), size_p);
        cx.p.rect_filled(panel, DRAG_RADIUS * u, PANEL);
        cx.p.rect_stroke(panel, DRAG_RADIUS * u, egui::Stroke::new(u.max(1.0), super::tokens::MENU_EDGE), egui::StrokeKind::Inside);
        let ax = face.left() + POP_ARROW_X * u;
        cx.p.add(egui::Shape::convex_polygon(vec![Pos2::new(ax - POP_ARROW_W * u, panel.bottom()), Pos2::new(ax + POP_ARROW_W * u, panel.bottom()), Pos2::new(ax, panel.bottom() + POP_ARROW_H * u)], PANEL, egui::Stroke::NONE));
        let pad = POP_PAD * u;
        // Who
        let op = rp::operative_of(&self.ops, &man).and_then(|k| self.ops.get(k)).cloned();
        let head = Rect::from_min_size(panel.min + egui::vec2(pad, pad), egui::vec2(POP_FACE * u, POP_FACE * u));
        cx.p.rect_filled(head, 0.0, Color32::BLACK);
        if let Some(t) = op.as_ref().and_then(|o| self.tex(&cx.ctx, &o.headshot.clone(), false)) {
            cx.p.image(t.id(), head, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, (t.resolution_vec2().x / t.resolution_vec2().y).min(1.0))), Color32::WHITE);
        }
        let team = usize::try_from(man.team).ok().filter(|t| *t < lay::TEAMS);
        cx.p.rect_filled(Rect::from_min_size(Pos2::new(head.left(), head.bottom()), egui::vec2(head.width(), POP_TEAM_BAR * u)), 0.0, team.map_or(DIM, |t| self.team_colour(t)));
        let tx = head.right() + POP_TEXT_DX * u;
        self.say(cx, 18, Pos2::new(tx, panel.top() + POP_NAME_Y * u), Align::Min, &Self::surname(&man.name).to_ascii_uppercase(), TEXT);
        let sub = format!("{}   {}", op.as_ref().map(|o| o.specialty.to_ascii_uppercase()).unwrap_or_default(), team.map(|t| self.team_word(t)).unwrap_or_default());
        self.say(cx, 12, Pos2::new(tx, panel.top() + POP_SUB_Y * u), Align::Min, sub.trim(), DIM);
        // His five slots
        let slots = kit_page::slots(&man, &self.cat, &self.tables);
        let mut y = panel.top() + rows_y;
        for (i, word) in SLOT_WORDS.iter().enumerate() {
            let (name, pic, line) = match i {
                0 | 1 => {
                    let w = if i == 0 { &slots.primary } else { &slots.secondary };
                    (w.name.clone(), w.picture.clone(), format!("{}   {}", w.ammo, w.magazines.replace('x', " x ")).trim().to_string())
                }
                2 | 3 => {
                    let it = &slots.items[i - 2];
                    (it.name.clone(), it.picture.clone(), if it.count.is_empty() { String::new() } else { format!("x {}", it.count) })
                }
                _ => (slots.uniform.name.clone(), None, String::new()),
            };
            cx.p.rect_filled(Rect::from_min_size(Pos2::new(panel.left() + pad, y), egui::vec2(panel.width() - 2.0 * pad, u.max(1.0))), 0.0, LINE);
            self.say(cx, 10, Pos2::new(panel.left() + pad, y + POP_LABEL_Y * u), Align::Min, word, DIM);
            if let Some(t) = pic.and_then(|p| self.tex_clear(&cx.ctx, &p)) {
                let well = Rect::from_min_size(Pos2::new(panel.left() + pad, y + pic_y), egui::vec2(POP_PIC[0] * u, POP_PIC[1] * u));
                self.picture_in(cx, &t, well, 0.0);
            }
            let nx = panel.left() + POP_NAME_X * u;
            let room = panel.right() - pad - nx;
            let name = lay::fit(&name.to_ascii_uppercase(), room, |t| self.text_w(cx, 16, t));
            self.say(cx, 16, Pos2::new(nx, y + POP_ROW_NAME_Y * u), Align::Min, &name, TEXT);
            if !line.is_empty() {
                self.body(cx, Rect::from_min_size(Pos2::new(nx, y + sub_y), egui::vec2(room, BODY_LINE * u)), POP_ROW_SUB, 1, &line, DIM);
            }
            y += step;
        }
        // The action row
        let row = Rect::from_min_size(Pos2::new(panel.left() + pad, y + POP_ROW_GAP * u), egui::vec2(panel.width() - 2.0 * pad, POP_ACT_H * u));
        let used = {
            let ink = self.ink(cx);
            let mut g = self.glyphs.borrow_mut();
            let mut focus = None;
            widgets::action_row(&ink, &mut g, self.prompt_set, ui, egui::Id::new("kit-pop-row"), row, None, &[(Action::X, "Copy kit"), (Action::Y, "Paste kit")], Some((Action::Confirm, "EDIT", true)), &[], &mut focus)
        };
        if let Some(a) = used {
            self.kit_pop_action(m, a);
            return;
        }
        // A click away from the popover (not on his face, which opened it) closes it
        let away = self.open_before.kit_pop && cx.ctx.input(|i| i.pointer.primary_clicked() && i.pointer.interact_pos().is_some_and(|p| !panel.contains(p) && !face.contains(p)));
        if away {
            self.kit_pop = None;
        }
    }

    /// For a headless picture: a man with nothing in a slot gets a weapon or item from the game's lists (the n-th man
    /// the list's n-th), so the pictures have something to show
    pub(super) fn proof_kits(&mut self) {
        for k in 0..self.plan.members.len() {
            for (i, slot) in SLOTS.iter().enumerate().take(UNIFORM) {
                let list = match i {
                    0 => &self.cat.primary,
                    1 => &self.cat.secondary,
                    _ => &self.cat.special,
                };
                let real: Vec<&kit_page::Item> = list.iter().filter(|it| !it.file.to_ascii_lowercase().starts_with("none.")).collect();
                let now = gear_model::file_of(&self.plan.members[k], i);
                if real.is_empty() || !now.to_ascii_lowercase().starts_with("none.") {
                    continue;
                }
                let rows = [Choice { file: real[(k + i) % real.len()].file.clone(), ..Choice::default() }];
                kit_page::assign(&mut self.plan.members[k], &self.cat, *slot, 0, &rows);
            }
        }
    }

    /// AUTO KIT's three rows, each with its note after a tab (par+: auto_kit)
    pub(super) fn auto_kit_items(&self) -> Vec<widgets::MenuItem> {
        // His surname as the roster writes it, not in capitals (gear-weapons-auto.png: "Copy Chavez to all")
        let me = self.plan.members.get(self.member).map(|m| m.name.split(',').next().unwrap_or(&m.name).trim().to_string()).unwrap_or_default();
        let row = |label: String, enabled: bool| widgets::MenuItem { label, act: None, enabled };
        vec![
            row("From the mission's plan\tevery man as the plan has him".to_string(), !self.auto_men.is_empty()),
            row("By specialty\tthe mission's default kit for his specialty".to_string(), self.kit_source().is_some()),
            row(format!("Copy {me} to all\tthe kit above, every man"), self.plan.members.len() > 1),
        ]
    }

    /// Where the game's default kits come from for this mission: a campaign mission's mission.lst record, else the
    /// custom mission's type; none when neither is known (By specialty cannot be picked)
    fn kit_source(&self) -> Option<rp::KitSource> {
        if let Some(kits) = &self.header.campaign_kits {
            return <[String; 5]>::try_from(kits.clone()).ok().map(rp::KitSource::Campaign);
        }
        self.header.kit_type.clone().map(rp::KitSource::Custom)
    }

    /// AUTO KIT's menu under its button, while open
    fn draw_auto_kit_menu(&mut self, ui: &mut egui::Ui, cx: &Cx, l: &lay::Gear, acts: &[Action]) {
        if !self.auto_kit_menu {
            return;
        }
        let u = l.shared.u;
        let b = auto_kit_rect(l);
        let at = cx.rect(&lay::R::new(b.x + b.w - AUTO_KIT_MENU_LEFT * u, b.y + AUTO_KIT_MENU_DY * u, 0.0, 0.0)).min;
        let items = self.auto_kit_items();
        let mut open = true;
        let picked = {
            let ink = self.ink(cx);
            let mut g = self.glyphs.borrow_mut();
            widgets::menu(&ink, &mut g, self.prompt_set, ui, egui::Id::new("auto-kit-menu"), at, AUTO_KIT_MENU_W * u, &items, acts, &mut open)
        };
        if let Some(n) = picked {
            self.auto_kit_pick(n);
        }
        if !open {
            self.auto_kit_menu = false;
        }
    }

    /// Runs AUTO KIT's row `n`
    pub(super) fn auto_kit_pick(&mut self, n: usize) {
        self.auto_kit_menu = false;
        if !self.auto_kit_items().get(n).is_some_and(|i| i.enabled) {
            return;
        }
        let mode = [gear_model::AutoKit::FromPlan, gear_model::AutoKit::BySpecialty, gear_model::AutoKit::CopyToAll][n];
        let source = self.kit_source().unwrap_or(rp::KitSource::Custom(String::new()));
        let ops = self.ops.clone();
        let specialty_of = |m: &crate::plan::Member| rp::operative_of(&ops, m).and_then(|k| ops.get(k)).map(|o| o.specialty.clone()).unwrap_or_default();
        let dp = self.dp.clone();
        let read = |file: &str| dp.find(&format!("kit/{file}")).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
        let plan_men = self.auto_men.clone();
        let gear_model::AutoKitDone { changed: n, missing, refused } = gear_model::auto_kit(mode, &plan_men, &mut self.plan, &source, specialty_of, Some(self.member), &self.cat, &read);
        self.synced = None;
        let men = if n == 1 { "1 man".to_string() } else { format!("{n} men") };
        let what = match mode {
            gear_model::AutoKit::FromPlan => "The plan's kits".to_string(),
            gear_model::AutoKit::BySpecialty => "Default kits".to_string(),
            gear_model::AutoKit::CopyToAll => format!("{}'s kit", self.plan.members.get(self.member).map(|m| Self::surname(&m.name)).unwrap_or_default()),
        };
        let mut note = format!("{what} given to {men}");
        if !missing.is_empty() {
            note += &format!("; missing: {}", missing.join(", "));
        }
        let names: Vec<String> = refused.iter().filter_map(|k| self.plan.members.get(*k)).map(|m| Self::surname(&m.name)).collect();
        if !names.is_empty() {
            note += &format!("; {} could not take it", names.join(", "));
        }
        self.note = Some(note);
    }

    /// A right click on loadout slot `i`: its give menu
    pub(super) fn right_click_slot(&mut self, i: usize) {
        if self.overlay_open() || i >= SLOTS.len() {
            return;
        }
        self.gf.slot = i;
        self.gf.zone = GearZone::Slots;
        self.sync_tab();
        self.give = Some(GiveMenu { sel: 0 });
    }

    /// The turnaround shots, each frame (par+: launcher_uniform): from the UNIFORM slot's first open every uniform waits
    /// for its shots, the one focused first; one rrlab runs at a time; a uniform whose shots are kept is not made again
    fn pump_shots(&mut self, tiles: &[Tile]) {
        if self.shot_tool.is_none() {
            return;
        }
        if self.slot_now() == UNIFORM {
            if !self.shots_asked {
                self.shots_asked = true;
                let all: Vec<String> = self.cat.uniforms.iter().map(|u| uniform::shot_name(&u.file)).collect();
                self.shot_queue.add(&all);
            }
            let focused = tiles.get(self.gf.tile).map(|t| uniform::shot_name(&t.file)).unwrap_or_default();
            if !focused.is_empty() && focused != self.shot_focused {
                self.shot_focused = focused.clone();
                let done = self.shots_ready(&focused);
                if !done && self.shot_job.as_ref().is_none_or(|j| j.0 != focused) {
                    self.shot_queue.focus(&focused);
                }
            }
        }
        if let Some((_, child, began)) = &mut self.shot_job {
            // Still at work within its limit: wait; past it (an angle hung): stopped, and the next one goes
            if matches!(child.try_wait(), Ok(None)) && began.elapsed() < self.shot_limit {
                return;
            }
            self.stop_shot_job();
        }
        let Some(tool) = self.shot_tool.clone() else { return };
        while let Some(name) = self.shot_queue.next() {
            if self.shots_ready(&name) {
                continue;
            }
            let mut cmd = std::process::Command::new(&tool.rrlab);
            cmd.args(["--uniform-shots", &name, "--out"]).arg(&tool.dir).arg("--game-dir").arg(&tool.game_dir);
            // GEAR's own data view (a campaign's pack, the mods on): rrlab draws the model GEAR's lists name
            for r in &self.dp.roots {
                cmd.arg("--root").arg(r);
            }
            cmd.arg("--stamp").arg(self.shot_stamp(&name));
            cmd.env("RR_SOUND_NULL", "1").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            // Its own process group, so stopping it stops the rr it runs too
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
            match crate::own_console::quiet(&mut cmd).spawn() {
                Ok(child) => self.shot_job = Some((name, child, std::time::Instant::now())),
                // No rrlab to run: no shots, the cropped pictures stay
                Err(_) => self.shot_tool = None,
            }
            return;
        }
    }

    /// What a uniform's shots must have been drawn from: the stamp of the model GEAR's own lists give it
    fn shot_stamp(&mut self, name: &str) -> String {
        if let Some(s) = self.shot_stamps.get(name) {
            return s.clone();
        }
        let bytes = uniform::uniform_model(&self.cat, name).and_then(|m| self.dp.find(&m)).and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        let s = uniform::stamp(&bytes);
        self.shot_stamps.insert(name.to_string(), s.clone());
        s
    }

    /// Whether a uniform's eight shots are kept, whole and of its model as it is now
    fn shots_ready(&mut self, name: &str) -> bool {
        let stamp = self.shot_stamp(name);
        self.shot_tool.as_ref().is_some_and(|t| uniform::shots_current(&t.dir, name, &stamp))
    }

    /// The uniform's shot at the showcase's turn in `well`, when its set is whole; false when not (the cropped picture
    /// shows). A picture that cannot be read now is tried again later, not kept as missing
    fn draw_shot(&mut self, cx: &Cx, eq_file: &str, well: Rect) -> bool {
        let name = uniform::shot_name(eq_file);
        if self.shot_tool.is_none() || !self.shots_ready(&name) {
            return false;
        }
        let Some(tool) = &self.shot_tool else { return false };
        let path = tool.dir.join(format!("{name}_{}.png", uniform::angle_of(self.uni_angle)));
        let key = std::path::PathBuf::from(format!("{}#{}", path.display(), self.shot_stamp(&name)));
        let tex = match self.shot_tex.get(&key) {
            Some(t) => t.clone(),
            None => {
                let t = crate::testrun_frames::read_png(&path).ok().map(|img| {
                    let image = egui::ColorImage::from_rgb([img.w as usize, img.h as usize], &img.rgb);
                    cx.ctx.load_texture(format!("shot:{}", key.display()), image, egui::TextureOptions::LINEAR)
                });
                if t.is_some() {
                    self.shot_tex.insert(key, t.clone());
                }
                t
            }
        };
        let Some(t) = tex else { return false };
        let [w, h] = t.size();
        let r = uniform::fit_in([0, 0, w as u32, h as u32], [well.left(), well.top(), well.width(), well.height()], f32::MAX);
        cx.p.image(t.id(), Rect::from_min_size(Pos2::new(r[0], r[1]), egui::vec2(r[2], r[3])), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        true
    }

    /// A drag of GEAR's begins on `resp` carrying `p` (not while a menu is open or a cancelled drag's button is still down)
    fn gear_drag_start(&mut self, resp: &egui::Response, p: dnd::Payload) {
        if resp.drag_started() && !self.overlay_open() && !self.drag_spent && self.drag.is_none() {
            self.start_gear_drag(p);
        }
    }

    /// A GEAR drag begins carrying `p`
    pub(super) fn start_gear_drag(&mut self, p: dnd::Payload) {
        self.drag = Some(p);
        self.drag_men = self.roster_ids();
    }

    /// The roster's men as a GEAR drag, the kit popover and the one-man give hold them: actor and name, in order
    pub(super) fn roster_ids(&self) -> Vec<(String, String)> {
        self.plan.members.iter().map(|m| (m.actor.clone(), m.name.clone())).collect()
    }

    /// Another roster than the one a GEAR drag, the popover or the one-man give began on (a plan list's refresh): they
    /// end, as their men's places no longer name the same men
    pub(super) fn end_gear_holds_on_a_new_roster(&mut self) {
        let held = self.drag.as_ref().is_some_and(super::ops_gear::is_gear_payload) || self.kit_pop.is_some() || self.give_pick.is_some();
        if held && self.roster_ids() != self.drag_men {
            if self.drag.as_ref().is_some_and(super::ops_gear::is_gear_payload) {
                self.drag = None;
            }
            self.kit_pop = None;
            self.give_pick = None;
        }
    }

    /// Opens member `m`'s kit popover (a click on his face in GEAR's strip)
    pub(super) fn open_kit_pop(&mut self, m: usize) {
        if m < self.plan.members.len() {
            self.kit_pop = Some(m);
            self.drag_men = self.roster_ids();
        }
    }

    /// The popover's keys: A EDIT (he becomes the man kitted), X COPY KIT, Y PASTE KIT, B closes
    fn kit_pop_action(&mut self, m: usize, a: Action) {
        if m >= self.plan.members.len() {
            self.kit_pop = None;
            return;
        }
        let name = self.plan.members.get(m).map(|x| Self::surname(&x.name)).unwrap_or_default();
        match a {
            Action::Confirm => {
                self.kit_pop = None;
                self.switch_member(m);
            }
            Action::X => {
                // His kit as it is, quantities and models with it (a whole-kit copy, as the header drag gives)
                self.kit_clip = self.plan.members.get(m).cloned();
                self.note = Some(format!("{name}'s kit copied"));
            }
            Action::Y => match self.kit_clip.clone() {
                None => self.note = Some("Copy a kit first".to_string()),
                Some(from) => match gear_model::copy_kit_checked(&self.plan.members[m], &from, &self.cat) {
                    Ok(new) => {
                        self.plan.members[m] = new;
                        self.synced = None;
                        self.note = Some(format!("kit pasted onto {name}"));
                    }
                    Err(e) => self.note = Some(format!("kit not pasted, {name}'s kit is as it was: {e}")),
                },
            },
            Action::Back => self.kit_pop = None,
            _ => {}
        }
    }

    /// What saved kit `n` holds, slot by slot (none for an empty slot)
    pub(super) fn kit_lines(&self, n: usize) -> Option<Vec<(String, String)>> {
        let text = std::fs::read(self.kit_root()?.join(kit_page::user_kit_file(n))).ok()?;
        let w = kit_page::words(&String::from_utf8_lossy(&text));
        let [uniform, primary, ammo, secondary, ammo2, item1, item2] = w.get(..7)?.to_vec().try_into().ok()?;
        let name = |list: &[kit_page::Item], file: &str| kit_page::Catalogue::find(list, file).map_or_else(|| file.to_string(), |i| self.tables.text(&i.token));
        Some(vec![
            ("PRIMARY".to_string(), self.with_kind(0, name(&self.cat.primary, &primary), &primary, &ammo)),
            ("SECONDARY".to_string(), self.with_kind(1, name(&self.cat.secondary, &secondary), &secondary, &ammo2)),
            ("ITEM 1".to_string(), name(&self.cat.special, &item1)),
            ("ITEM 2".to_string(), name(&self.cat.special, &item2)),
            ("UNIFORM".to_string(), name(&self.cat.uniforms, &uniform)),
        ])
    }

    /// A weapon's name with the kind of ammunition after it
    fn with_kind(&self, slot: usize, name: String, file: &str, ammo: &str) -> String {
        let mut man = crate::plan::Member { weapons: vec![String::new(); 2], ammo: vec![String::new(); 2], ..Default::default() };
        (man.weapons[slot], man.ammo[slot]) = (file.to_string(), ammo.to_string());
        match gear_model::word_of(&man, slot, &self.cat, &self.tables) {
            Some(word) => format!("{name}  {word}"),
            None => name,
        }
    }

    /// Stars or unstars saved kit `n`
    pub(super) fn toggle_kit_star(&mut self, n: usize) {
        let word = format!("kit {}", super::ops_gear::kit_slot_label(n));
        self.toggle_star(&format!("saved:{n}"), &word);
    }

    /// The file of what the man being kitted has in a slot
    fn equipped(&self, slot: usize) -> String {
        let m = &self.plan.members[self.member];
        match slot {
            0 | 1 => m.weapons.get(slot).cloned().unwrap_or_default(),
            2 | 3 => m.equipment.get(slot - 1).map(|e| e.0.clone()).unwrap_or_default(),
            _ => m.equipment.first().map(|e| e.0.clone()).unwrap_or_default(),
        }
    }

    /// The class tab the man's weapon in a slot is under (ALL for the items)
    fn sync_tab(&mut self) {
        if self.plan.members.is_empty() {
            return;
        }
        let slot = self.slot_now();
        self.class_tab = 0;
        if slot < 2 {
            let file = self.equipped(slot);
            let tabs = gear_model::class_tabs(&self.entries[slot]);
            if let Some(e) = self.entries[slot].iter().find(|e| e.item.file.eq_ignore_ascii_case(&file)).filter(|e| !e.class.is_empty()) {
                self.class_tab = tabs.iter().position(|t| t.icon == e.class).map_or(0, |t| t + 1);
            }
        } else if slot == UNIFORM {
            // The weight tab of the uniform he wears
            if let Some(w) = uniform::weight_word(&self.equipped(slot)) {
                self.class_tab = self.uniform_tabs().iter().position(|t| t.0.eq_ignore_ascii_case(&w)).unwrap_or(0);
            }
        }
        self.gf.tab = self.class_tab;
        // The tile lit starts on what he carries
        let file = self.equipped(slot);
        self.tile_follow = true;
        self.gf.tile = self.tiles(slot).iter().position(|t| t.file.eq_ignore_ascii_case(&file)).unwrap_or(0);
        self.tile_scroll = 0.0;
        self.synced = Some((self.member, slot));
    }

    /// For a headless picture: the UNIFORM slot, on the tab of the uniform he wears, the tile after it lit and both
    /// starred (not kept)
    pub(super) fn proof_uniform(&mut self) {
        if self.plan.members.is_empty() {
            return;
        }
        self.gf.slot = UNIFORM;
        self.sync_tab();
        let tiles = self.tiles(UNIFORM);
        self.gf.zone = GearZone::Tiles;
        self.gf.tile = (self.gf.tile + 1).min(tiles.len().saturating_sub(1));
        for t in [tiles.get(self.gf.tile), tiles.iter().find(|t| t.file.eq_ignore_ascii_case(&self.equipped(UNIFORM)))].into_iter().flatten() {
            self.favs.kits.insert(uniform_key(&t.label));
        }
    }

    /// For a headless picture: the man kitted takes, when his primary has fewer than `kinds` kinds of ammunition, the
    /// first of the list that has them; with three the ring goes to the third
    pub(super) fn proof_ammo(&mut self, kinds: usize) {
        if self.plan.members.is_empty() {
            return;
        }
        // The secondary too, with a choice, so both slots show theirs
        for (slot, kinds) in [(1, 2), (0, kinds)] {
            self.gf.slot = slot;
            if self.kinds_of(slot).len() < kinds {
                if let Some(t) = self.entries[slot].iter().find(|e| e.ammo.len() >= kinds).and_then(|e| self.tile_for_file(slot, &e.item.file)) {
                    self.equip(&t);
                    self.note = None;
                }
            }
        }
        self.sync_tab();
        if kinds > 2 {
            self.gf.zone = GearZone::Ammo;
            self.gf.ammo = 2;
        }
    }

    /// For a headless picture: the primary picker on ALL, the tile after his weapon lit, it and his weapon starred (not
    /// kept); `hover` a tile two on under a still pointer, else that tile's menu open
    pub(super) fn proof_gear_tiles(&mut self, hover: bool) {
        if self.plan.members.is_empty() {
            return;
        }
        self.gf.slot = 0;
        self.sync_tab();
        self.class_tab = 0;
        let tiles = self.tiles(0);
        let worn = tiles.iter().position(|t| t.file.eq_ignore_ascii_case(&self.equipped(0))).unwrap_or(0);
        let last = tiles.len().saturating_sub(1);
        self.gf.zone = GearZone::Tiles;
        self.gf.tile = (worn + 1).min(last);
        for t in [tiles.get(worn), tiles.get(self.gf.tile)].into_iter().flatten() {
            self.favs.kits.insert(tile_key(0, &t.file));
        }
        let other = (self.gf.tile + 2).min(last);
        if hover {
            self.hover_proof = Some(other);
        } else {
            self.tile_menu = Some(TileMenu { tile: other, at: Pos2::new(f32::NAN, f32::NAN) });
        }
    }

    /// For a headless picture: the picker's tile `n` lit, the focus on the tiles
    pub fn proof_tile(&mut self, n: usize) {
        self.sync_tab();
        self.gf.zone = GearZone::Tiles;
        self.gf.tile = n;
    }

    /// The tile of a slot's list for a file, from the whole list whatever class tab is lit
    fn tile_for_file(&self, slot: usize, file: &str) -> Option<Tile> {
        self.tiles_of(slot, false).into_iter().find(|t| t.file.eq_ignore_ascii_case(file))
    }

    fn equip(&mut self, tile: &Tile) {
        let slot = self.slot_now();
        let rows = [Choice { file: tile.file.clone(), ..Choice::default() }];
        let m = self.member;
        let words = self.kind_words(slot);
        kit_page::assign(&mut self.plan.members[m], &self.cat, SLOTS[slot], 0, &rows);
        self.keep_kinds(&[m], slot, &words);
        self.note = Some(format!("{} equipped", tile.label));
    }

    fn order(&self) -> Vec<usize> {
        roster_model::bar(&self.plan).into_iter().flatten().collect()
    }

    fn switch_member(&mut self, m: usize) {
        if m < self.plan.members.len() && m != self.member {
            self.member = m;
            self.pin = None;
            self.sync_tab();
        }
    }

    fn give_entries(&self) -> Vec<(String, Give)> {
        let slot = self.slot_now();
        let m = &self.plan.members[self.member];
        let team = (0..4).contains(&m.team).then_some(m.team as usize);
        let slots = kit_page::slots(m, &self.cat, &self.tables);
        let name = match slot {
            0 => slots.primary.name.clone(),
            1 => slots.secondary.name.clone(),
            2 | 3 => slots.items[slot - 2].name.clone(),
            _ => slots.uniform.name.clone(),
        };
        let team_n = gear_model::others_on_team(&self.plan.members, self.member, m.team);
        let all_n = gear_model::others_on_roster(&self.plan.members, self.member);
        let tw = team.map(|t| self.team_word(t)).unwrap_or_default();
        let mut v = Vec::new();
        // With the ring on the ammunition, the kind lit can be given alone
        if self.gf.zone == GearZone::Ammo {
            if team.is_some() {
                v.push(("This ammunition to the team".to_string(), Give::AmmoTeam));
            }
            v.push(("This ammunition to all teams".to_string(), Give::AmmoRoster));
        }
        if team.is_some() {
            v.push((format!("{} {}: to {tw} team ({team_n} others)", SLOT_WORDS[slot], name.to_ascii_uppercase()), Give::SlotTeam));
        }
        v.push((format!("{} {}: to all teams ({all_n} others)", SLOT_WORDS[slot], name.to_ascii_uppercase()), Give::SlotRoster));
        if team.is_some() {
            v.push((format!("WHOLE KIT: to {tw} team ({team_n} others)"), Give::KitTeam));
        }
        v.push((format!("WHOLE KIT: to all teams ({all_n} others)"), Give::KitRoster));
        v.push(("Save as kit".to_string(), Give::SaveKit));
        v
    }

    fn apply_give(&mut self, what: Give) {
        let (slot, m) = (self.slot_now(), self.member);
        let Some(team) = self.plan.members.get(m).map(|x| x.team) else { return };
        let part = Part::SLOTS[slot];
        let item = self.slot_item_name(slot, &gear_model::file_of(&self.plan.members[m], slot));
        let (given, what) = match what {
            Give::SlotTeam => (gear_model::give_checked(&mut self.plan.members, m, Some(team), part, &self.cat), item),
            Give::SlotRoster => (gear_model::give_checked(&mut self.plan.members, m, None, part, &self.cat), item),
            Give::KitTeam => (gear_model::give_checked(&mut self.plan.members, m, Some(team), Part::All, &self.cat), "whole kit".to_string()),
            Give::KitRoster => (gear_model::give_checked(&mut self.plan.members, m, None, Part::All, &self.cat), "whole kit".to_string()),
            Give::AmmoTeam | Give::AmmoRoster => {
                self.give = None;
                let Some(kind) = self.kinds_of(slot).into_iter().nth(self.gf.ammo) else { return };
                let all = what == Give::AmmoRoster;
                let men: Vec<usize> = (0..self.plan.members.len()).filter(|&k| all || self.plan.members[k].team == team).collect();
                let got = gear_model::give_kind(&mut self.plan.members, &men, slot, &kind.word, &self.cat, &self.tables);
                let whom = match (all, usize::try_from(team)) {
                    (false, Ok(t)) => format!("in {}", self.team_word(t)),
                    _ => "in all teams".to_string(),
                };
                self.note = Some(format!("{} to {} of {} {whom}", kind.word, got.len(), men.len()));
                return;
            }
            Give::SaveKit => {
                self.give = None;
                self.kits = Some(KitMenu { save: true, sel: self.kit_cursor, confirm: None });
                return;
            }
        };
        if let Some(n) = self.given_note(&what, &given) {
            self.note = Some(n);
        }
        self.give = None;
    }

    /// The name of `file` in `slot`'s list as the string table gives it (the file when the lists lack it)
    fn slot_item_name(&self, slot: usize, file: &str) -> String {
        let list = match slot {
            0 => &self.cat.primary,
            1 => &self.cat.secondary,
            2 | 3 => &self.cat.special,
            _ => &self.cat.uniforms,
        };
        kit_page::Catalogue::find(list, file).map_or_else(|| file.to_string(), |i| self.tables.text(&i.token))
    }

    /// The note after a give: how many men took `what`, and who could not; nothing when it was meant for nobody
    fn given_note(&self, what: &str, g: &gear_model::Given) -> Option<String> {
        if g.to.is_empty() && g.skipped.is_empty() {
            return None;
        }
        let men = |n: usize| if n == 1 { "1 man".to_string() } else { format!("{n} men") };
        let names: Vec<String> = g.skipped.iter().filter_map(|k| self.plan.members.get(*k)).map(|m| Self::surname(&m.name)).collect();
        Some(match (g.to.len(), names.is_empty()) {
            (n, true) => format!("{what} given to {}", men(n)),
            (0, false) => format!("{what} given to nobody: {} could not take it", names.join(", ")),
            (n, false) => format!("{what} given to {}; {} could not take it", men(n), names.join(", ")),
        })
    }

    fn kit_root(&self) -> Option<std::path::PathBuf> {
        self.kit_dir.clone()
    }

    fn apply_kit(&mut self, save: bool, n: usize) {
        let Some(root) = self.kit_root() else {
            self.note = Some("kit: no folder to keep kits in".to_string());
            return;
        };
        let m = self.member;
        self.kit_cursor = n;
        let word = super::ops_gear::kit_slot_label(n);
        self.note = Some(if save {
            match super::kit_io::save(&root, n, &kit_page::user_kit_text(&self.plan.members[m])) {
                Ok(()) => format!("kit {word} saved"),
                Err(e) => format!("kit {word} not saved: {e}"),
            }
        } else {
            match std::fs::read(root.join(kit_page::user_kit_file(n))) {
                Err(_) => format!("kit {word} is empty"),
                Ok(bytes) => match gear_model::load_kit_checked(&self.plan.members[m], &String::from_utf8_lossy(&bytes), &self.cat) {
                    Ok(member) => {
                        self.plan.members[m] = member;
                        self.synced = None;
                        format!("kit {word} loaded")
                    }
                    Err(e) => format!("kit {word} not loaded, your kit is as it was: {e}"),
                },
            }
        });
        self.kits = None;
    }

    /// Confirms the kit slot `k.sel` of the open menu, from a key or a click: a slot that holds a kit asks
    /// before it is replaced, whichever device asked
    fn kit_confirm(&mut self, k: KitMenu) {
        let used = self.kit_root().is_some_and(|r| super::kit_io::is_used(&r, k.sel));
        if k.save && used && k.confirm != Some(k.sel) {
            self.kits = Some(KitMenu { confirm: Some(k.sel), ..k });
            self.kit_armed_at = Some(self.pass);
            let (a, b) = (self.cap("A"), self.cap("B"));
            self.note = Some(format!("Replace kit {}? {a} again to replace, {b} to cancel", super::ops_gear::kit_slot_label(k.sel)));
        } else if k.save && used && self.kit_armed_at == Some(self.pass) {
            // The key and the click of one pass are one ask: the replace needs a pass of its own after the question
        } else {
            self.apply_kit(k.save, k.sel);
        }
    }

    /// Sorts the weapon list; the weapon lit stays lit by its file when it is still in the list
    pub(super) fn set_gear_sort(&mut self, s: GearSort) {
        if self.slot_now() == UNIFORM {
            self.refilter(|og| og.uni_sort = s);
        } else {
            self.refilter(|og| og.gsort = s);
        }
    }

    /// The gear screen's view of the roster as it is now: whether there is a man, his tiles and the shape of the picker.
    /// The man is kept inside the roster and his lists in step with him
    fn gear_view(&mut self) -> (bool, Vec<Tile>, GearShape) {
        self.member = self.member.min(self.plan.members.len().saturating_sub(1));
        let have = !self.plan.members.is_empty();
        if have && self.synced != Some((self.member, self.slot_now())) {
            self.sync_tab();
        }
        let slot = self.slot_now();
        self.follow_ammo();
        let tiles = if have { self.tiles(slot) } else { Vec::new() };
        let shape = self.gear_shape(tiles.len());
        // A slot with fewer compare buttons keeps the ring on one it has
        self.gf.button = self.gf.button.min(shape.buttons.max(1) - 1);
        (have, tiles, shape)
    }

    /// The ring on a weapon's ammunition stays on the same man, slot and weapon; under another it goes to his kind, or
    /// to the slot when there is no choice
    fn follow_ammo(&mut self) {
        if self.gf.zone != GearZone::Ammo {
            self.ammo_at = None;
            return;
        }
        let slot = self.slot_now();
        let kinds = self.kinds_of(slot);
        let Some(man) = self.plan.members.get(self.member) else { return };
        let at = (self.member, slot, gear_model::file_of(man, slot));
        if kinds.len() < 2 {
            self.gf.zone = GearZone::Slots;
        } else if self.ammo_at.as_ref().is_some_and(|a| *a != at) {
            self.gf.ammo = gear_model::kind_of(man, slot, &kinds).unwrap_or(0);
        }
        self.ammo_at = Some(at);
    }

    fn gear_action(&mut self, a: Action, shape: GearShape, tiles: &[Tile]) -> Out {
        if let Some(g) = self.give {
            let entries = self.give_entries();
            match a {
                Action::Move(focus::Dir::Up) => self.give = Some(GiveMenu { sel: g.sel.saturating_sub(1) }),
                Action::Move(focus::Dir::Down) => self.give = Some(GiveMenu { sel: (g.sel + 1).min(entries.len() - 1) }),
                Action::Confirm => {
                    if let Some((_, what)) = entries.get(g.sel) {
                        self.apply_give(*what);
                    }
                }
                Action::Back | Action::X => self.give = None,
                _ => {}
            }
            return Out::Stay;
        }
        if let Some(m) = self.kit_pop {
            self.kit_pop_action(m, a);
            return Out::Stay;
        }
        if let Some(k) = self.kits {
            match a {
                Action::Move(focus::Dir::Left) => self.kits = Some(KitMenu { sel: k.sel.saturating_sub(1), confirm: None, ..k }),
                Action::Move(focus::Dir::Right) => self.kits = Some(KitMenu { sel: (k.sel + 1).min(kit_page::USER_KITS - 1), confirm: None, ..k }),
                Action::Move(focus::Dir::Up) => self.kits = Some(KitMenu { sel: k.sel.saturating_sub(5), confirm: None, ..k }),
                Action::Move(focus::Dir::Down) => self.kits = Some(KitMenu { sel: (k.sel + 5).min(kit_page::USER_KITS - 1), confirm: None, ..k }),
                Action::Confirm => self.kit_confirm(k),
                Action::Back => self.kits = None,
                // Y stars the kit lit (or no more)
                Action::Y => self.toggle_kit_star(k.sel),
                _ => {}
            }
            return Out::Stay;
        }
        let have = !self.plan.members.is_empty();
        // The one-man give waits on the strip: A on a face gives, B leaves it; the strip's moves work as ever
        if let Some(p) = self.give_pick.clone() {
            match a {
                Action::Confirm if self.gf.zone == GearZone::Bar => {
                    let (t, place) = focus::cell_of(self.gf.cell, self.team_size);
                    self.give_pick = None;
                    self.gear_drop(&p, &dnd::Target::Cell { team: t, place });
                    self.gf.zone = GearZone::Tiles;
                    return Out::Stay;
                }
                Action::Back => {
                    self.give_pick = None;
                    self.note = None;
                    self.gf.zone = GearZone::Tiles;
                    return Out::Stay;
                }
                Action::Move(_) => {}
                _ => return Out::Stay,
            }
        }
        // On the picker (its tiles or the compare row), X and X held give the tile lit, as its menu does
        let lit = matches!(self.gf.zone, GearZone::Tiles | GearZone::Compare).then(|| tiles.get(self.gf.tile).cloned()).flatten();
        match a {
            Action::X if have && lit.is_some() => self.give_tile(lit.as_ref().unwrap(), false),
            Action::GiveAll if have && lit.is_some() => self.give_tile(lit.as_ref().unwrap(), true),
            Action::Move(d @ (focus::Dir::Left | focus::Dir::Right)) if self.gf.zone == GearZone::Bar => self.gf.cell = self.strip_step(self.gf.cell, d),
            Action::Menu if self.gf.zone == GearZone::Bar => self.open_item_menu(self.gf.cell),
            Action::Move(d) => {
                let before = (self.gf.zone, self.gf.slot);
                self.gf.step(d, shape);
                if matches!(self.gf.zone, GearZone::Slots | GearZone::Ammo) && self.gf.slot != before.1 {
                    self.sync_tab();
                }
                self.follow_ammo();
                if self.gf.slot != before.1 {
                    self.pin = None;
                }
                self.tile_follow = true;
            }
            Action::Confirm if have => match self.gf.zone {
                GearZone::AutoKit => self.auto_kit_menu = true,
                GearZone::Slots => {
                    if shape.tabs && shape.tab_count > 0 {
                        self.gf.zone = GearZone::Tabs;
                    } else if shape.tile_count > 0 {
                        self.gf.zone = GearZone::Tiles;
                    } else {
                        self.note = Some("Nothing to choose from here".to_string());
                    }
                }
                GearZone::Tabs => {
                    self.class_tab = self.gf.tab;
                    self.gf.tile = 0;
                    self.tile_scroll = 0.0;
                    self.tile_follow = true;
                }
                GearZone::Tiles => {
                    if let Some(t) = tiles.get(self.gf.tile).cloned() {
                        self.equip(&t);
                    }
                }
                GearZone::Compare => {
                    if let Some(a) = self.cmp_row_acts().get(self.gf.button).copied() {
                        let o = self.do_cmp_act(a, tiles);
                        if o != Out::Stay {
                            return o;
                        }
                    }
                }
                // A on a face: his kit's popover (EDIT there makes him the man kitted)
                GearZone::Bar => {
                    let (t, p) = focus::cell_of(self.gf.cell, self.team_size);
                    if let Some(m) = roster_model::bar(&self.plan)[t].get(p).copied() {
                        self.open_kit_pop(m);
                    }
                }
                GearZone::Sort => self.filter_confirm(),
                GearZone::Ammo => self.choose_kind(self.slot_now(), self.gf.ammo),
            },
            Action::Back => {
                if self.gf.zone == GearZone::Slots {
                    return Out::Back;
                }
                self.gf.back();
            }
            // A tap of X: the slot to his team; A held on a slot: the give menu (the whole kit, all teams, save)
            Action::X if have => self.apply_give(Give::SlotTeam),
            Action::Menu if have && matches!(self.gf.zone, GearZone::Slots | GearZone::Ammo) => self.give = Some(GiveMenu { sel: 0 }),
            // Hold X: what he has in the slot to every man of every team
            // The right stick across, A and D: the UNIFORM showcase turns a step
            Action::Turn(by) if self.slot_now() == UNIFORM => self.uni_angle = uniform::turn(self.uni_angle, by),
            // On a weapon slot they step through its ammunition
            Action::Turn(by) if have && self.slot_now() < 2 => self.turn_kind(self.slot_now(), by),
            Action::GiveAll if have => self.apply_give(Give::SlotRoster),
            // Hold A on a tile: its menu, at the tile
            Action::Menu if have && self.gf.zone == GearZone::Tiles && self.gf.tile < tiles.len() => self.open_tile_menu(self.gf.tile, Pos2::new(f32::NAN, f32::NAN)),
            // F1: the kit page's help (L3 stays Load kit)
            Action::Help => self.help = Some(widgets::HelpOverlay::open(&self.dp, KIT_HELP)),
            Action::Y if have => {
                let file = tiles.get(self.gf.tile).map(|t| t.file.clone());
                self.pin = if self.pin == file { None } else { file };
            }
            Action::LT if have => {
                let to = focus::step_member(&self.order(), self.member, -1);
                self.switch_member(to);
            }
            Action::RT if have => {
                let to = focus::step_member(&self.order(), self.member, 1);
                self.switch_member(to);
            }
            Action::LB => return Out::Tab(Page::Gear.step_live(-1)),
            Action::RB => return Out::Tab(Page::Gear.step_live(1)),
            Action::Watch => return Out::Watch,
            Action::Options => return Out::Options,
            Action::R3 if have => self.kits = Some(KitMenu { save: true, sel: self.kit_cursor, confirm: None }),
            Action::L3 if have => self.kits = Some(KitMenu { save: false, sel: self.kit_cursor, confirm: None }),
            Action::Remove if have => {
                if let Some(m) = self.focused_member(Page::Gear) {
                    self.leave(m);
                }
            }
            Action::Start if self.can_play() => return Out::Play,
            Action::Start => self.note = Some(self.why_not_play()),
            // With the ring on the compare, the description scrolls
            Action::Scroll(v) if self.gf.zone == GearZone::Compare => self.desc_at.1 += v * SCROLL_STEP,
            Action::Scroll(v) => {
                self.tile_scroll += v * SCROLL_STEP;
                self.tile_follow = false;
            }
            _ => {}
        }
        Out::Stay
    }

    pub(super) fn show_gear(&mut self, ui: &mut egui::Ui, cx: &Cx, size: [f32; 2]) -> Out {
        // OPERATORS' card menu does not outlive its page
        self.card_menu = None;
        let l = lay::gear(size);
        let u = l.shared.u;
        let mut out = Out::Stay;
        self.gf.team_size = self.team_size;
        self.open_before = super::ops_gear::OpenBefore { kits: self.kits.is_some(), give: self.give.is_some(), kit_pop: self.kit_pop.is_some() };
        // AUTO KIT turned off: its focus and menu go
        if !self.auto_kit {
            self.auto_kit_menu = false;
            if self.gf.zone == GearZone::AutoKit {
                self.gf.zone = GearZone::Slots;
            }
        }
        let (mut have, mut tiles, mut shape) = self.gear_view();
        // A man taken off since the last frame leaves the ring on a man still there
        self.fix_bar_cell(Page::Gear);
        // A right-click that opens the item menu is resolved first: the menu owns the frame, and the frame's keys and
        // buttons are spent (they reach neither the page nor the menu)
        let opened = self.right_click_menu(cx, size, Page::Gear);
        // A click that opens one of the filter row's lists (Sort, PATTERN, Calibre, Suppressed) owns its frame the same way
        let lists = have && !opened && !self.overlay_open();
        let list = if lists { self.list_chip_at(cx, &l) } else { None };
        if let Some((chip, kind)) = list {
            self.gf.zone = GearZone::Sort;
            self.gf.chip = chip;
            self.open_gear_list(kind);
        }
        let sort_opened = list.is_some();
        let mut acts = self.actions(&cx.ctx);
        // A drag has the keys while it lasts: Esc ends it (`drag_frame`), nothing else acts
        if opened || sort_opened || self.drag.is_some() {
            acts.clear();
        }
        let (rest, o) = self.watch_acts(&cx.ctx, acts);
        acts = rest;
        if o != Out::Stay {
            out = o;
        }
        // AUTO and its proposal's answers (A, X, B) come first while no menu holds the keys
        if !self.overlay_open() {
            let (rest, o) = self.auto_actions(std::mem::take(&mut acts));
            acts = rest;
            if let Some(o) = o {
                out = o;
            }
            // The men may have come or gone: the page shows the roster as it is now
            (have, tiles, shape) = self.gear_view();
        }
        // While the item menu or the sort list is open the frame's actions are its own
        let mut menu_acts = Vec::new();
        for a in acts {
            if self.item_menu.is_some() || self.sort_open || self.tile_menu.is_some() || self.help.is_some() || self.auto_kit_menu {
                menu_acts.push(a);
                continue;
            }
            // Up with nothing above it on the page goes to the header's Watch toggle
            let top = (a == Action::Move(focus::Dir::Up) && self.give_pick.is_none() && !self.overlay_open()).then_some(self.gf);
            let o = self.gear_action(a, shape, &tiles);
            self.watch_ring |= top == Some(self.gf);
            if o != Out::Stay {
                out = o;
            }
            // The roster may have changed under the action (the last man gone): the view is made again before anything reads it
            (have, tiles, shape) = self.gear_view();
            self.gf.tile = self.gf.tile.min(tiles.len().saturating_sub(1));
            self.fix_bar_cell(Page::Gear);
        }
        self.pump_shots(&tiles);
        let header = self.draw_header(ui, &self.ink(cx), &mut self.glyphs.borrow_mut(), self.prompt_set, Page::Gear);
        if header != Out::Stay {
            out = header;
        }
        // The page under an open item menu or sort list takes no clicks, from the frame it opens in
        let menu_open = self.item_menu.is_some() || self.sort_open || self.help.is_some() || self.kit_pop.is_some() || self.auto_kit_menu;
        let mut cmp_out = Out::Stay;
        let clicked = ui
            .add_enabled_ui(!menu_open, |ui| {
                if have {
                    self.draw_loadout(ui, cx, &l);
                    self.draw_picker(ui, cx, &l, &tiles);
                    let o = self.draw_compare(ui, cx, &l, &tiles);
                    if o != Out::Stay {
                        cmp_out = o;
                    }
                } else {
                    let col = cx.rect(&l.column);
                    self.body(cx, Rect::from_min_size(col.min, egui::vec2(col.width() + 400.0 * u, 60.0 * u)), 15.0, 3, "Add operators on the OPERATORS screen to choose their gear.", DIM);
                }
                self.draw_strip(ui, cx, size, Page::Gear)
            })
            .inner;
        if cmp_out != Out::Stay {
            out = cmp_out;
        }
        // The release that ends a cancelled drag clicks nothing
        let spent = self.drag_spent;
        let clicked = clicked.filter(|_| !spent);
        self.strip_auto(clicked);
        self.drag_frame(cx, size, Page::Gear);
        if let Some(StripOut::Cell(t, p)) = clicked {
            self.gf.zone = GearZone::Bar;
            self.gf.cell = focus::cell_at(t, p, self.team_size);
            // A click on a face: his kit's popover
            if let Some(m) = roster_model::bar(&self.plan)[t].get(p).copied() {
                self.open_kit_pop(m);
            }
        }
        if have {
            if self.give.is_some() {
                self.draw_give(ui, cx, &l);
            }
            if self.kits.is_some() {
                self.draw_kit_menu(ui, cx, &l);
            }
        }
        self.draw_item_menu(ui, cx, size, &menu_acts);
        self.draw_sort_menu(ui, cx, size, Page::Gear, &menu_acts);
        if have {
            self.draw_tile_menu(ui, cx, &l, &tiles, &menu_acts);
            self.draw_kit_pop(ui, cx, size);
            self.draw_auto_kit_menu(ui, cx, &l, &menu_acts);
        }
        if let Some(mut help) = self.help.take() {
            let open = {
                let ink = self.ink(cx);
                let mut g = self.glyphs.borrow_mut();
                help.show(&ink, &mut g, self.prompt_set, ui, &menu_acts)
            };
            if open {
                self.help = Some(help);
            }
        }
        out
    }

    /// The filter-row control under a click let go this frame that opens a list: its place in the row and its list
    fn list_chip_at(&self, cx: &Cx, l: &lay::Gear) -> Option<(usize, GearList)> {
        let chips: Vec<(lay::R, GearList)> = match self.slot_now() {
            0 | 1 => {
                let c = l.weapon_chips();
                vec![(c[0], GearList::Calibre), (c[1], GearList::Suppressed), (c[3], GearList::Sort)]
            }
            UNIFORM => {
                let c = l.uniform_chips();
                vec![(c[0], GearList::Pattern), (c[2], GearList::Sort)]
            }
            _ => Vec::new(),
        };
        let place = |kind: GearList| match (self.slot_now(), kind) {
            (_, GearList::Calibre | GearList::Pattern) => 0,
            (_, GearList::Suppressed) => 1,
            (UNIFORM, GearList::Sort) => 2,
            (_, GearList::Sort) => 3,
        };
        chips.into_iter().find(|(r, _)| self.clicked_in(cx, cx.rect(r))).map(|(_, k)| (place(k), k))
    }

    fn draw_loadout(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Gear) {
        let u = l.shared.u;
        let m = self.plan.members[self.member].clone();
        let op = rp::operative_of(&self.ops, &m).and_then(|k| self.ops.get(k)).cloned();
        // The man: his face, his surname, his specialty and team
        let face = cx.rect(&l.face);
        // His face dragged onto another's copies his whole kit
        let resp = ui.interact(face, egui::Id::new("gear-face"), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
        self.gear_drag_start(&resp, dnd::Payload::Loadout(self.member));
        cx.p.rect_filled(face, 0.0, Color32::BLACK);
        if let Some(t) = op.as_ref().and_then(|o| self.tex(&cx.ctx, &o.headshot.clone(), false)) {
            cx.p.image(t.id(), face, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, (t.resolution_vec2().x / t.resolution_vec2().y).min(1.0))), Color32::WHITE);
        }
        let team = (0..4).contains(&m.team).then_some(m.team as usize);
        let tc = team.map_or(DIM, |t| self.team_colour(t));
        cx.p.rect_filled(Rect::from_min_max(Pos2::new(face.left(), face.bottom() - 4.0 * u), face.max), 0.0, tc);
        let who = cx.rect(&l.who);
        let surname = m.name.split(',').next().unwrap_or("").trim().to_ascii_uppercase();
        // With AUTO KIT beside it, the name fits the room left of the button
        let surname = if self.auto_kit { lay::fit(&surname, cx.rect(&auto_kit_rect(l)).left() - who.left() - BESIDE_AUTO_KIT * u, |t| self.text_w(cx, 18, t)) } else { surname };
        self.say(cx, 18, who.left_top(), Align::Min, &surname, TEXT);
        let sub = format!("{}   {}", op.as_ref().map(|o| o.specialty.to_ascii_uppercase()).unwrap_or_default(), team.map(|t| self.team_word(t)).unwrap_or_default());
        self.say(cx, 12, Pos2::new(who.left(), who.top() + 28.0 * u), Align::Min, sub.trim(), DIM);
        // AUTO KIT (par+: auto_kit) beside his name, when the option is on
        if self.auto_kit {
            let r = cx.rect(&auto_kit_rect(l));
            if widgets::filter_btn(&self.ink(cx), ui, egui::Id::new("auto-kit"), r, AUTO_KIT_WORD, false, true).clicked() && !self.overlay_open() {
                self.gf.zone = GearZone::AutoKit;
                self.auto_kit_menu = true;
            }
            if self.gf.zone == GearZone::AutoKit && !self.overlay_open() {
                self.ring(cx, r);
            }
        }
        // The five slots
        let slots = kit_page::slots(&m, &self.cat, &self.tables);
        for i in 0..5 {
            let r = cx.rect(&l.slots[i]);
            let open = self.gf.slot == i;
            self.fill(cx, r, if open { SELECTED } else { PANEL });
            if open {
                cx.p.rect_stroke(r, 0.0, egui::Stroke::new(2.0 * u, ACCENT), egui::StrokeKind::Inside);
            }
            self.say(cx, 10, Pos2::new(r.left() + 10.0 * u, r.top() + 8.0 * u), Align::Min, SLOT_WORDS[i], DIM);
            let kinds = self.kinds_of(i);
            let lit = gear_model::kind_of(&m, i, &kinds);
            let (name, picture) = slots.face(i);
            let (l1, l2) = match i {
                0 | 1 => {
                    let w = if i == 0 { &slots.primary } else { &slots.secondary };
                    let mags = w.magazines.split_once('x').map(|(n, r)| format!("{n} MAGS x {r}")).unwrap_or_default();
                    // With a choice below, the line holds the calibre alone; a kind the weapon does not take shows whole
                    let line = match lit.filter(|_| kinds.len() > 1) {
                        Some(k) => kinds[k].calibre.clone(),
                        None => w.ammo.clone(),
                    };
                    (line, mags)
                }
                2 | 3 => {
                    let it = &slots.items[i - 2];
                    (if it.count.is_empty() { String::new() } else { format!("x {}", it.count) }, String::new())
                }
                _ => (String::new(), String::new()),
            };
            let well_w = match i { 0 => 239.0, 1 => SECONDARY_WELL_W, _ => 112.0 } * u;
            // The primary's picture keeps its height; the segments have the slot's foot
            let well_h = if i == 0 { PRIMARY_WELL_H * u } else { r.height() - 30.0 * u };
            let well = Rect::from_min_size(Pos2::new(r.left() + 10.0 * u, r.top() + 22.0 * u), egui::vec2(well_w, well_h));
            // The weapons' and items' pictures sit on the panel, their black made clear; the uniform keeps its black well
            let tex = if i < UNIFORM {
                picture.and_then(|p| self.tex_clear(&cx.ctx, &p))
            } else {
                cx.p.rect_filled(well, 0.0, Color32::BLACK);
                picture.and_then(|p| self.tex(&cx.ctx, &p, false))
            };
            if let Some(t) = tex {
                self.picture_in(cx, &t, well, 0.0_f32.max(if i < 2 { u } else { 0.0 }));
            }
            let row = (kinds.len() > 1).then(|| self.ammo_boxes(cx, l, i, &kinds));
            if i == 0 {
                // PRIMARY: the name on the label's line, at the slot's right, with all the room right of the label
                let tx = r.right() - 12.0 * u;
                let name = lay::fit(&name, tx - r.left() - 22.0 * u - self.text_w(cx, 10, SLOT_WORDS[i]), |t| self.text_w(cx, 16, t));
                let ny = r.top() + 6.0 * u;
                self.say(cx, 16, Pos2::new(tx, ny), Align::Max, &name, TEXT);
                let room = tx - well.right() - 12.0 * u;
                let mut y = ny + 26.0 * u;
                for line in [l1, l2].into_iter().filter(|t| !t.is_empty()) {
                    let line = lay::fit(&line, room, |t| self.text_w(cx, 10, t));
                    self.say(cx, 10, Pos2::new(tx, y), Align::Max, &line, DIM);
                    y += 16.0 * u;
                }
            } else {
                // The other slots: the name beside the picture, its ammunition and magazines (or count) on one line under
                // it, the two centred in the slot (gear-weapons-kit.png [M])
                let tx = well.right() + 12.0 * u;
                let room = r.right() - 12.0 * u - tx;
                let name = lay::fit(&name, room, |t| self.text_w(cx, 16, t));
                let sub = [l1, l2].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("   ");
                let (nh, sh) = (self.face.height(&cx.ctx, 16, u), self.face.height(&cx.ctx, 10, u));
                let gap = if row.is_some() { AMMO_GAP * u } else { 8.0 * u };
                let mut block = if sub.is_empty() { nh } else { nh + gap + sh };
                if row.is_some() {
                    block += gap + AMMO_H * u;
                }
                let ny = r.center().y - block / 2.0;
                self.say(cx, 16, Pos2::new(tx, ny), Align::Min, &name, TEXT);
                if !sub.is_empty() {
                    let sub = lay::fit(&sub, room, |t| self.text_w(cx, 10, t));
                    self.say(cx, 10, Pos2::new(tx, ny + nh + gap), Align::Min, &sub, DIM);
                }
            }
            let resp = ui.interact(r, egui::Id::new(("slot", i)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
            // A slot dragged onto a face or a team name gives what it holds
            self.gear_drag_start(&resp, dnd::Payload::Slot { slot: i, file: gear_model::file_of(&m, i) });
            // The segments lie over the slot: a click or a drag on one is its own
            if let Some(row) = &row {
                self.draw_ammo(ui, cx, i, &kinds, lit, row);
            }
            if resp.secondary_clicked() {
                self.right_click_slot(i);
            }
            if resp.clicked() {
                self.gf.slot = i;
                self.gf.zone = GearZone::Slots;
                self.sync_tab();
            }
            if crate::launcher::mouse::adopts(ui.ctx(), r) && !self.overlay_open() {
                self.gf.slot = i;
                self.gf.zone = GearZone::Slots;
                self.sync_tab();
            }
            if self.gf.zone == GearZone::Slots && self.gf.slot == i && !self.overlay_open() {
                self.ring(cx, r);
            }
        }
        // The ten saved kits
        self.say(cx, 10, cx.rect(&l.kits_label).left_top(), Align::Min, "SAVED KITS", DIM);
        let saved = self.kit_root().map_or([false; kit_page::USER_KITS], |r| kit_page::saved_user_kits(&r));
        for (n, k) in l.kit_keys.iter().enumerate() {
            let r = cx.rect(k);
            self.round(cx, r, 3.0, if saved[n] { RAISED } else { PANEL });
            self.outline(cx, r, 1.0, LINE);
            self.say_in(cx, 12, r, Align::Center, 0.0, &super::ops_gear::kit_slot_label(n), if saved[n] { TEXT } else { DIM });
            // A starred kit: its star on the key's top right corner
            if self.favs.kits.contains(&format!("saved:{n}")) {
                widgets::star(&self.ink(cx), Pos2::new(r.right() - KIT_STAR_IN * u, r.top()), KIT_STAR_R, true);
            }
            let resp = ui.interact(r, egui::Id::new(("kit", n)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
            if saved[n] {
                self.gear_drag_start(&resp, dnd::Payload::Kit(n));
            }
            if resp.clicked() {
                self.apply_kit(!saved[n], n);
            }
            if resp.secondary_clicked() && saved[n] && !self.overlay_open() {
                self.toggle_kit_star(n);
            }
            // Under the mouse: what the kit holds
            if resp.hovered() && !self.overlay_open() {
                if let (Some(lines), Some(at)) = (self.kit_lines(n), cx.ctx.input(|i| i.pointer.hover_pos())) {
                    widgets::tooltip(&self.ink(cx), at + egui::vec2(UNI_TIP_DX * u, UNI_TIP_DY * u), &lines, &[], Some("Click loads. Drag to an operator. Right-click: favorite."));
                }
            }
        }
        for (i, (key, word)) in [("R3", "Save kit"), ("L3", "Load kit")].into_iter().enumerate() {
            let r = cx.rect(&l.kit_hints[i]);
            let w = self.keycap(cx, r.left_top(), key);
            self.body(cx, Rect::from_min_size(Pos2::new(r.left() + w + 8.0 * u, r.top() + 1.0 * u), egui::vec2(100.0 * u, 20.0 * u)), 14.0, 1, word, BODY);
            if ui.interact(r, egui::Id::new(("kithint", i)), Sense::click()).clicked() {
                self.kits = Some(KitMenu { save: i == 0, sel: self.kit_cursor, confirm: None });
            }
        }
    }

    fn draw_picker(&mut self, ui: &mut egui::Ui, cx: &Cx, l: &lay::Gear, tiles: &[Tile]) {
        let u = l.shared.u;
        let slot = self.slot_now();
        if slot == UNIFORM {
            self.draw_uniform_picker(ui, cx, l, tiles);
            return;
        }
        // The class tabs: words and counts, the lit one underlined
        if slot < 2 {
            let rows = gear_model::tab_rows(&self.entries[slot]);
            let rects = lay::tab_rects(l, rows.len());
            for (i, (word, n)) in rows.iter().enumerate() {
                let r = cx.rect(&rects[i]);
                let clicked = widgets::tab(&self.ink(cx), ui, egui::Id::new(("ctab", i)), r, word, Some(*n), self.class_tab == i).clicked();
                if self.gf.zone == GearZone::Tabs && self.gf.tab == i && !self.overlay_open() {
                    self.ring(cx, r);
                }
                if clicked {
                    self.class_tab = i;
                    self.gf.tab = i;
                    self.gf.zone = GearZone::Tabs;
                    self.gf.tile = 0;
                    self.tile_scroll = 0.0;
                }
            }
        }
        let noun = if slot < 2 { "weapons" } else { "items" };
        self.body(cx, cx.rect(&l.count), 14.0, 1, &format!("{} {noun}", tiles.len()), DIM);
        // The filter row: Calibre, Suppressed, FAVORITES and Sort on a weapon slot, FAVORITES on an item slot
        let starred = |og: &OpsGear| match slot {
            0 | 1 => og.entries[slot].iter().filter(|e| og.favs.kits.contains(&tile_key(slot, &e.item.file))).count(),
            _ => og.cat.special.iter().filter(|i| og.favs.kits.contains(&tile_key(slot, &i.file))).count(),
        };
        let favs = format!("FAVORITES  {}", starred(self));
        let chips: Vec<(Rect, String, bool)> = if slot < 2 {
            let c = l.weapon_chips().map(|r| cx.rect(&r));
            vec![
                (c[0], format!("Calibre: {}", self.calibre.clone().unwrap_or_else(|| "All".to_string())), false),
                (c[1], format!("Suppressed: {}", if self.sd_only { "Yes" } else { "Any" }), false),
                (c[2], favs, true),
                (c[3], format!("Sort: {}", self.gsort.label()), false),
            ]
        } else {
            vec![(cx.rect(&l.item_chips()[0]), favs, true)]
        };
        for (k, (r, label, star)) in chips.iter().enumerate() {
            let clicked = widgets::filter_btn(&self.ink(cx), ui, egui::Id::new(("wchip", k)), *r, label, *star, !*star).clicked();
            if *star && self.gear_favs {
                cx.p.rect_filled(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - CHIP_FOOT * u), r.max), 0.0, ACCENT);
            }
            if self.gf.zone == GearZone::Sort && self.gf.chip == k && !self.overlay_open() {
                self.ring(cx, *r);
            }
            // The lists open from the frame's first pass (`list_chip_at`); FAVORITES turns here
            if clicked && *star && !self.overlay_open() {
                self.gf.zone = GearZone::Sort;
                self.gf.chip = k;
                self.set_gear_favs(!self.gear_favs);
            }
        }
        // The tiles, cut at the body's foot, with their scroll bar
        let area = cx.rect(&l.tiles_area);
        let inner = l.tiles_height(tiles.len());
        if self.tile_follow && !tiles.is_empty() && matches!(self.gf.zone, GearZone::Tiles | GearZone::Compare) {
            self.tile_follow = false;
            let t = l.tile_rect(self.gf.tile.min(tiles.len() - 1), 0.0);
            if t.bottom() - self.tile_scroll > l.tiles_area.bottom() {
                self.tile_scroll = t.bottom() - l.tiles_area.bottom();
            } else if t.y - self.tile_scroll < l.tiles_area.y {
                self.tile_scroll = t.y - l.tiles_area.y;
            }
        }
        self.scroll_tiles(ui, cx, l, inner);
        let gcx = Cx { ctx: cx.ctx.clone(), p: cx.p.with_clip_rect(area), u: cx.u, origin: cx.origin };
        let equipped = self.equipped(slot);
        let pointer = cx.ctx.input(|i| i.pointer.hover_pos());
        let mut tip: Option<(Tile, Pos2)> = None;
        for (n, t) in tiles.iter().enumerate() {
            let tr = l.tile_rect(n, self.tile_scroll);
            if tr.bottom() < l.tiles_area.y || tr.y > l.tiles_area.bottom() {
                continue;
            }
            let r = gcx.rect(&tr);
            let on = t.file.eq_ignore_ascii_case(&equipped);
            let pinned = self.pin.as_deref() == Some(t.file.as_str());
            let lit = self.gf.tile == n;
            let fav = self.favs.kits.contains(&tile_key(slot, &t.file));
            // The tile shown in the compare: SELECTED with an ACCENT foot
            self.round(&gcx, r, 4.0, if lit { SELECTED } else { PANEL });
            if lit {
                gcx.p.rect_filled(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - TILE_FOOT * u), r.max), 0.0, ACCENT);
            }
            if let Some(p) = &t.picture {
                let well = Rect::from_min_size(Pos2::new(r.left() + TILE_PIC_SIDE * u, r.top() + TILE_PIC_TOP * u), egui::vec2(r.width() - 2.0 * TILE_PIC_SIDE * u, TILE_PIC_H * u));
                self.draw_clear(&gcx, p, well, TILE_PIC_MOST * u);
            }
            let name = lay::fit(&t.label.to_ascii_uppercase(), r.width() - 2.0 * TILE_TEXT_X * u - if t.sd { 30.0 * u } else { 0.0 }, |x| self.text_w(&gcx, 16, x));
            self.say(&gcx, 16, Pos2::new(r.left() + TILE_TEXT_X * u, r.top() + TILE_NAME_Y * u), Align::Min, &name, TEXT);
            let line = if t.l2.is_empty() { t.l1.clone() } else { format!("{}  {}", t.l1, t.l2) };
            self.body(&gcx, Rect::from_min_size(Pos2::new(r.left() + TILE_TEXT_X * u, r.top() + TILE_LINE_Y * u), egui::vec2(r.width() - (TILE_TEXT_X + TILE_MODES_X) * u, 20.0 * u)), 14.0, 1, &line, DIM);
            if let Some(modes) = t.modes {
                for (k, (word, has)) in ["S", "B", "A"].iter().zip(modes).enumerate() {
                    let kr = Rect::from_min_size(Pos2::new(r.right() - TILE_MODES_X * u + k as f32 * TILE_MODE_STEP * u, r.top() + TILE_MODES_Y * u), egui::vec2(20.0 * u, 18.0 * u));
                    self.round(&gcx, kr, 2.0, if has { SELECTED } else { BG });
                    self.say_in(&gcx, 10, kr, Align::Center, 0.0, word, if has { TEXT } else { LINE });
                }
            }
            if t.sd {
                self.say(&gcx, 12, Pos2::new(r.right() - TILE_TEXT_X * u, r.top() + TILE_SD_Y * u), Align::Max, "SD", BODY);
            }
            for (flag, word, fill, at) in [(on, "EQUIPPED", ACCENT, 10.0), (pinned, "PINNED", FOCUS, if on { 92.0 } else { 10.0 })] {
                if flag {
                    let w = self.text_w(&gcx, 10, word) + 12.0 * u;
                    let tag = Rect::from_min_size(Pos2::new(r.left() + at * u, r.top() + 10.0 * u), egui::vec2(w, 18.0 * u));
                    self.round(&gcx, tag, 2.0, fill);
                    self.say_in(&gcx, 10, tag, Align::Center, 0.0, word, ON_ACCENT);
                }
            }
            if on {
                gcx.p.rect_stroke(r, 4.0 * u, egui::Stroke::new(u.max(1.0), ACCENT), egui::StrokeKind::Inside);
            }
            let hit = r.intersect(area);
            if !hit.is_positive() {
                continue;
            }
            let resp = ui.interact(hit, egui::Id::new(("tile", n)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
            self.gear_drag_start(&resp, dnd::Payload::Item { slot, file: t.file.clone() });
            let proof = self.hover_proof == Some(n);
            let hovered = (resp.hovered() || proof) && !self.overlay_open();
            let pointer = if proof { Some(Pos2::new(r.right() - TILE_PIC_SIDE * u * 2.0, r.top() + r.height() / 2.0)) } else { pointer };
            if hovered {
                gcx.p.rect_stroke(r, 4.0 * u, egui::Stroke::new(u.max(1.0), super::tokens::HOVER), egui::StrokeKind::Inside);
            }
            let star = Pos2::new(r.right() - TILE_STAR_INSET * u, r.top() + TILE_STAR_INSET * u);
            if fav || hovered {
                widgets::star(&self.ink(&gcx), star, UNI_STAR_R, fav);
            }
            let on_star = pointer.is_some_and(|p| Rect::from_center_size(star, egui::vec2(UNI_STAR_HIT * u, UNI_STAR_HIT * u)).contains(p));
            if crate::launcher::mouse::adopts(ui.ctx(), hit) && !self.overlay_open() {
                self.gf.tile = n;
                self.gf.zone = GearZone::Tiles;
            }
            if resp.clicked() {
                self.gf.tile = n;
                self.gf.zone = GearZone::Tiles;
                if on_star {
                    let key = tile_key(slot, &t.file);
                    self.toggle_star(&key, &t.label);
                }
            }
            if resp.double_clicked() && !on_star {
                self.tile_double_clicked(n);
            }
            if resp.secondary_clicked() && !self.overlay_open() {
                self.open_tile_menu(n, pointer.unwrap_or(r.center()) - cx.origin);
            }
            let focus = self.gf.zone == GearZone::Tiles && lit && !self.overlay_open();
            if focus {
                self.ring(&gcx, r);
            }
            if hovered || focus {
                let pressed = {
                    let ink = self.ink(&gcx);
                    let mut g = self.glyphs.borrow_mut();
                    widgets::hover_button(&ink, &mut g, self.prompt_set, ui, egui::Id::new(("tequip", n)), r, "EQUIP", Action::Confirm).clicked()
                };
                if pressed {
                    self.equip(t);
                }
            }
            if hovered && !on_star {
                tip = pointer.map(|p| (t.clone(), p));
            }
        }
        if let Some((t, at)) = tip {
            let head = if t.l1.is_empty() { t.label.clone() } else { format!("{}  \u{b7}  {}", t.label, t.l1) };
            let body = if slot < 2 { self.entries[slot].iter().find(|e| e.item.file == t.file).map(|e| e.ammo.clone()).unwrap_or_default() } else { Vec::new() };
            widgets::tooltip(&self.ink(cx), at + egui::vec2(UNI_TIP_DX * u, UNI_TIP_DY * u), &[(head, String::new())], &body, Some("Double-click equips. Drag to an operator. Right-click for more."));
        }
    }

    /// The picker's scroll bar right of the tiles (`inner` the tiles' whole height): the wheel, a drag of its thumb
    fn scroll_tiles(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Gear, inner: f32) {
        let before = self.tile_scroll;
        let mut top = self.tile_scroll;
        widgets::scrollbar(&self.ink(cx), ui, egui::Id::new("gear-scroll"), cx.rect(&l.tiles_area), cx.rect(&l.uniform_track()), l.tiles_area.h, inner, &mut top, &[]);
        // A menu or dialog over the page has the wheel
        if self.overlay_open() {
            top = before.clamp(0.0, (inner - l.tiles_area.h).max(0.0));
        }
        if top != before {
            self.tile_follow = false;
        }
        self.tile_scroll = top;
    }

    /// A picture of the game's on the panel, its black ground made clear, cut to what is not that ground, centred in
    /// `area` and no larger than `most` points a pixel
    fn draw_clear(&mut self, cx: &Cx, picture: &str, area: Rect, most: f32) {
        self.cut_picture(cx, picture, false, area, most, Color32::WHITE);
    }

    /// The same in `tint`, at the area's left edge when `left`
    pub(super) fn cut_picture(&mut self, cx: &Cx, picture: &str, left: bool, area: Rect, most: f32, tint: Color32) {
        let Some(tex) = self.tex_clear(&cx.ctx, picture) else { return };
        let Some(&(b, w, h)) = self.figures.get(&picture.to_ascii_lowercase()) else { return };
        let r = uniform::fit_in(b, [area.left(), area.top(), area.width(), area.height()], most);
        let x = if left { area.left() } else { r[0] };
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        let uv = Rect::from_min_max(Pos2::new(b[0] as f32 / w, b[1] as f32 / h), Pos2::new(b[2] as f32 / w, b[3] as f32 / h));
        cx.p.image(tex.id(), Rect::from_min_size(Pos2::new(x, r[1]), egui::vec2(r[2], r[3])), uv, tint);
    }

    /// The open tile menu: drawn at its place (at the tile for the pad), `acts` the frame's, its own while it is open
    fn draw_tile_menu(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Gear, tiles: &[Tile], acts: &[Action]) {
        let Some(m) = self.tile_menu else { return };
        if m.tile >= tiles.len() {
            self.tile_menu = None;
            return;
        }
        let u = l.shared.u;
        let items = self.tile_menu_items(m.tile);
        let at = if m.at.x.is_finite() {
            m.at
        } else {
            let t = if self.slot_now() == UNIFORM { l.uniform_tile_rect(m.tile, self.tile_scroll) } else { l.tile_rect(m.tile, self.tile_scroll) };
            Pos2::new(t.x + t.w / 2.0, t.y + t.h / 2.0)
        };
        let mut open = true;
        let picked = {
            let ink = self.ink(cx);
            let mut g = self.glyphs.borrow_mut();
            widgets::menu(&ink, &mut g, self.prompt_set, ui, egui::Id::new("tile-menu"), at + cx.origin, TILE_MENU_W * u, &items, acts, &mut open)
        };
        match picked {
            Some(k) => self.tile_menu_pick(k),
            None if !open => self.tile_menu = None,
            None => {}
        }
    }

    /// Where the ammunition of the weapon in `slot` (0, 1) is chosen
    pub(super) fn ammo_boxes(&self, cx: &Cx, l: &lay::Gear, slot: usize, kinds: &[gear_model::Kind]) -> AmmoRow {
        let u = l.shared.u;
        let r = cx.rect(&l.slots[slot]);
        let (at, room) = if slot == 0 {
            (Pos2::new(r.left() + 10.0 * u, r.bottom() - (8.0 + AMMO_H) * u), r.width() - 20.0 * u)
        } else {
            // Beside the picture, under the name and the calibre's line, the three centred in the slot
            let tx = r.left() + (10.0 + SECONDARY_WELL_W + 12.0) * u;
            let (nh, sh) = (self.face.height(&cx.ctx, 16, u), self.face.height(&cx.ctx, 10, u));
            let block = nh + sh + (2.0 * AMMO_GAP + AMMO_H) * u;
            (Pos2::new(tx, r.center().y + block / 2.0 - AMMO_H * u), r.right() - 12.0 * u - tx)
        };
        let widths = |size| kinds.iter().map(|k| self.text_w(cx, size, &k.word)).collect::<Vec<_>>();
        ammo_row(at, room, u, &widths(12), &widths(10))
    }

    /// The segments, or the stepper, of a weapon slot: `lit` the kind he carries
    fn draw_ammo(&mut self, ui: &egui::Ui, cx: &Cx, slot: usize, kinds: &[gear_model::Kind], lit: Option<usize>, row: &AmmoRow) {
        let u = cx.u;
        let Some(track) = row.boxes.iter().copied().reduce(Rect::union) else { return };
        cx.p.rect_filled(track, super::tokens::RADIUS * u, BG);
        cx.p.rect_stroke(track, super::tokens::RADIUS * u, egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
        let ringed = (self.gf.zone == GearZone::Ammo && self.gf.slot == slot && !self.overlay_open()).then_some(self.gf.ammo);
        // The round's picture is loaded for the drag to carry
        for k in kinds {
            if let Some(p) = self.kind_picture(slot, &k.name) {
                self.tex_clear(&cx.ctx, &p);
            }
        }
        for (b, &r) in row.boxes.iter().enumerate() {
            // The stepper's middle is the kind he carries; its arrows step
            let kind = if row.stepper { lit.filter(|_| b == 1) } else { Some(b) };
            let step = row.stepper && b != 1;
            let resp = ui.interact(r, egui::Id::new(("ammo", slot, b)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
            if !row.stepper && lit == Some(b) {
                cx.p.rect_filled(r, super::tokens::RADIUS * u, RAISED);
                cx.p.rect_filled(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - 3.0 * u), r.max), 0.0, ACCENT);
            }
            if resp.hovered() {
                cx.p.rect_stroke(r, super::tokens::RADIUS * u, egui::Stroke::new(1.0, super::tokens::HOVER), egui::StrokeKind::Inside);
            }
            let (word, colour) = if step {
                (if b == 0 { "<" } else { ">" }.to_string(), TEXT)
            } else if row.stepper {
                let at = format!("  {} / {}", lit.map_or("-".to_string(), |k| (k + 1).to_string()), kinds.len());
                let name = lit.map_or("-", |k| kinds[k].word.as_str());
                let name = lay::fit(name, r.width() - self.text_w(cx, row.size, &at), |t| self.text_w(cx, row.size, t));
                (name + &at, TEXT)
            } else {
                (kinds[b].word.clone(), if lit == Some(b) { TEXT } else { DIM })
            };
            self.say_in(cx, row.size, r, Align::Center, 0.0, &word, colour);
            if let Some(k) = kind {
                self.gear_drag_start(&resp, dnd::Payload::Kind { slot, word: kinds[k].word.clone() });
            }
            if resp.secondary_clicked() {
                self.right_click_slot(slot);
            }
            if resp.clicked() && !self.overlay_open() {
                if self.gf.slot != slot {
                    self.gf.slot = slot;
                    self.sync_tab();
                }
                match kind {
                    Some(k) if !row.stepper => self.choose_kind(slot, k),
                    _ if step => self.turn_kind(slot, if b == 0 { -1 } else { 1 }),
                    _ => {}
                }
            }
            let ring_here = if row.stepper { ringed.is_some() && b == 1 } else { ringed == Some(b) };
            if ring_here {
                self.ring(cx, r);
            }
        }
    }

    /// The damage chart of the data folders and mods read now
    fn gun_chart(&mut self) -> Option<std::rc::Rc<crate::gfcm::Gunfire>> {
        if self.chart.as_ref().is_none_or(|c| c.0 != self.dp.roots) {
            self.chart = Some((self.dp.roots.clone(), gear_model::read_chart(&self.dp.roots).map(std::rc::Rc::new)));
        }
        self.chart.as_ref().and_then(|c| c.1.clone())
    }

    /// The compare's panel as the weapon's kinds of ammunition side by side; how many rows of its table it used
    fn draw_kinds(&mut self, cx: &Cx, l: &lay::Gear, slot: usize, kinds: &[gear_model::Kind]) -> usize {
        let u = l.shared.u;
        let c = &l.cmp;
        let file = self.equipped(slot);
        let entry = self.entries[slot].iter().find(|e| e.item.file.eq_ignore_ascii_case(&file)).cloned();
        let his = gear_model::kind_of(&self.plan.members[self.member], slot, kinds);
        let ringed = (self.gf.zone == GearZone::Ammo).then_some(self.gf.ammo);
        let shown = gear_model::kind_columns(kinds.len(), his, ringed);
        let chart = self.gun_chart();
        let weapon = entry.as_ref().and_then(|e| e.weapon.as_ref());
        let names: Vec<String> = shown.iter().map(|&k| kinds[k].name.clone()).collect();
        let table = gear_model::kind_table(&names, weapon.is_some_and(|w| w.suppressed), self.modern_handling, weapon.and_then(|w| w.shells.as_deref()), chart.as_deref());
        let labels = table.iter().map(|r| self.text_w(cx, 12, r.0)).fold(0.0, f32::max) + 16.0 * u;
        let (left, head) = (cx.rect(&c.rows[0]).left(), cx.rect(&c.labels[0]));
        let cell = table.iter().flat_map(|r| &r.1).map(|v| self.text_w(cx, 16, v)).fold(0.0, f32::max) + 8.0 * u;
        // Where the labels leave the values no room, each label goes over its own values
        let stacked = gear_model::kinds_stacked(cx.rect(&c.rows[0]).width(), labels, cell, shown.len());
        let labels = if stacked { 0.0 } else { labels };
        let width = (cx.rect(&c.rows[0]).width() - labels) / shown.len().max(1) as f32;
        let at = cx.rect(&c.names[0]).left_top();
        if !stacked {
            self.say(cx, 10, head.left_top(), Align::Min, "AMMUNITION", DIM);
        }
        if let Some(e) = entry.as_ref().filter(|_| !stacked) {
            let name = lay::fit(&e.name.to_ascii_uppercase(), labels - 8.0 * u, |t| self.text_w(cx, 16, t));
            self.say(cx, 16, at, Align::Min, &name, TEXT);
        }
        if let Some(k) = shown.first().filter(|_| !stacked) {
            self.say(cx, 12, Pos2::new(at.x, at.y + 20.0 * u), Align::Min, &kinds[*k].calibre, DIM);
        }
        let size = if stacked { 10 } else if shown.iter().all(|&k| self.text_w(cx, 16, &kinds[k].word) <= width - 8.0 * u) { 16 } else { 12 };
        let well = cx.rect(&c.wells[0]);
        for (n, &k) in shown.iter().enumerate() {
            let x = left + labels + n as f32 * width;
            if his == Some(k) {
                self.say(cx, 10, Pos2::new(x, head.top()), Align::Min, "EQUIPPED", ACCENT);
            } else if ringed == Some(k) {
                self.say(cx, 10, Pos2::new(x, head.top()), Align::Min, "SELECTED", FOCUS);
            }
            if let Some(t) = self.kind_picture(slot, &kinds[k].name).and_then(|p| self.tex_clear(&cx.ctx, &p)) {
                let px = t.size_vec2();
                // Whole times its size where that fits, else as small as its column
                let fits = ((width - 8.0 * u) / px.x).min(well.height() / px.y);
                let scale = if fits >= 1.0 { fits.floor() } else { fits };
                let r = Rect::from_min_size(Pos2::new(x, (well.center().y - px.y * scale / 2.0).round()), px * scale);
                cx.p.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
            let word = lay::fit(&kinds[k].word, width - 8.0 * u, |t| self.text_w(cx, size, t));
            self.say(cx, size, Pos2::new(x, at.y), Align::Min, &word, TEXT);
        }
        for ((label, cells), r) in table.iter().zip(&c.rows) {
            let rr = cx.rect(r);
            cx.p.hline(rr.x_range(), rr.bottom() - 1.0, egui::Stroke::new(1.0, LINE));
            let (label_at, value_at, value_size) = if stacked { (rr.top() + u, rr.top() + 14.0 * u, 12) } else { (rr.top() + 10.0 * u, rr.top() + 8.0 * u, 16) };
            self.say(cx, if stacked { 10 } else { 12 }, Pos2::new(rr.left(), label_at), Align::Min, label, DIM);
            for (n, cell) in cells.iter().enumerate() {
                self.say(cx, value_size, Pos2::new(rr.left() + labels + n as f32 * width, value_at), Align::Min, cell, TEXT);
            }
        }
        table.len()
    }

    fn draw_compare(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Gear, tiles: &[Tile]) -> Out {
        let u = l.shared.u;
        let slot = self.slot_now();
        if slot == UNIFORM {
            return self.draw_showcase(ui, cx, l, tiles);
        }
        let c = &l.cmp;
        self.fill(cx, cx.rect(&l.compare), PANEL);
        let equipped_file = self.equipped(slot);
        let selected = tiles.get(self.gf.tile.min(tiles.len().saturating_sub(1))).cloned();
        // With the ring on the ammunition, or the weapon he has lit and nothing pinned (it would be beside itself), the
        // weapon's kinds take the panel
        let kinds = if slot < 2 { self.kinds_of(slot) } else { Vec::new() };
        let own = self.pin.is_none() && selected.as_ref().is_some_and(|t| t.file.eq_ignore_ascii_case(&equipped_file));
        if !kinds.is_empty() && (self.gf.zone == GearZone::Ammo || own) {
            let used = self.draw_kinds(cx, l, slot, &kinds);
            if let Some(t) = &selected.filter(|_| own).or_else(|| self.tile_for_file(slot, &equipped_file)) {
                let up = c.rows.len().saturating_sub(used) as f32 * c.rows[0].h;
                self.draw_desc(ui, cx, l, c.desc.y - up, &t.desc);
            }
            return self.draw_cmp_row(ui, cx, cx.rect(&c.row), tiles, true);
        }
        let left_file = self.pin.clone().unwrap_or_else(|| equipped_file.clone());
        let left_word = if self.pin.is_some() { "PINNED" } else { "EQUIPPED" };
        let left = self.tile_for_file(slot, &left_file);
        let sides: [Option<&Tile>; 2] = [left.as_ref(), selected.as_ref()];
        for (i, side) in sides.iter().enumerate() {
            let well = cx.rect(&c.wells[i]);
            if let Some(t) = side {
                if let Some(tex) = t.picture.as_ref().and_then(|p| self.tex_clear(&cx.ctx, p)) {
                    self.picture_in(cx, &tex, well.shrink(4.0 * u), 0.0);
                }
                let name = lay::fit(&t.label.to_ascii_uppercase(), cx.rect(&c.names[i]).width(), |s| self.text_w(cx, 16, s));
                self.say(cx, 16, cx.rect(&c.names[i]).left_top(), Align::Min, &name, TEXT);
            }
            let (word, colour) = if i == 0 { (left_word, ACCENT) } else { ("SELECTED", FOCUS) };
            self.say(cx, 10, cx.rect(&c.labels[i]).left_top(), Align::Min, word, colour);
        }
        if slot < 2 {
            let member_spare = self.plan.members[self.member].magazines.get(slot).copied();
            let entry = |file: &str| self.entries[slot].iter().find(|e| e.item.file.eq_ignore_ascii_case(file)).cloned();
            let a = entry(&left_file).map(|e| Side::of(&e, if self.pin.is_none() { member_spare } else { None })).unwrap_or_default();
            let b = selected.as_ref().and_then(|t| entry(&t.file)).map(|e| Side::of(&e, None)).unwrap_or_default();
            let rows_data = gear_model::compare_rows(&a, &b);
            // The columns start where the real font's labels and values end (the font's pixels do not shrink with the window)
            let label_w = rows_data.iter().map(|r| self.text_w(cx, 12, r.label)).fold(0.0, f32::max) + 14.0 * u;
            let wide = |pick: fn(&gear_model::Row) -> &String| rows_data.iter().map(|r| self.text_w(cx, 16, pick(r))).fold(80.0 * u, f32::max);
            let ax = c.value_x[0].max(label_w);
            let bx = c.value_x[1].max(ax + wide(|r| &r.a) + 14.0 * u);
            let xs = [ax, bx];
            for (row, r) in rows_data.iter().zip(&c.rows) {
                let rr = cx.rect(r);
                cx.p.hline(rr.x_range(), rr.bottom() - 1.0, egui::Stroke::new(1.0, LINE));
                let y = rr.top() + 10.0 * u;
                self.say(cx, 12, Pos2::new(rr.left(), y), Align::Min, row.label, DIM);
                for (side, vx) in [(&row.a, xs[0]), (&row.b, xs[1])] {
                    if !side.is_empty() {
                        let size = if row.label == "AMMUNITION" || row.label == "CALIBRE" || row.label == "SUPPRESSED" { 12 } else { 16 };
                        let room = rr.right() - (rr.left() + vx) - 4.0 * u;
                        let shown = lay::fit(side, room, |t| self.text_w(cx, size, t));
                        self.say(cx, size, Pos2::new(rr.left() + vx, y - if size == 16 { 2.0 * u } else { 0.0 }), Align::Min, &shown, TEXT);
                    }
                }
                if let Some((ma, mb)) = row.modes {
                    for (modes, vx) in [(ma, xs[0]), (mb, xs[1])] {
                        for (k, word) in ["S", "B", "A"].iter().enumerate() {
                            let kr = Rect::from_min_size(Pos2::new(rr.left() + vx + k as f32 * 24.0 * u, rr.top() + 8.0 * u), egui::vec2(20.0 * u, 20.0 * u));
                            self.round(cx, kr, 3.0, if modes[k] { SELECTED } else { BG });
                            self.say_in(cx, 10, kr, Align::Center, 0.0, word, if modes[k] { TEXT } else { LINE });
                        }
                    }
                }
                if let Some(d) = row.diff {
                    let word = if d > 0 { format!("+{d}") } else if d < 0 { format!("-{}", -d) } else { "0".to_string() };
                    // The difference is shown only where it has room beside the second value
                    if rr.left() + xs[1] + wide(|r| &r.b) + self.text_w(cx, 12, &word) + 12.0 * u <= rr.right() {
                        self.say(cx, 12, Pos2::new(rr.right(), y), Align::Max, &word, DIM);
                    }
                }
            }
        }
        if let Some(t) = &selected {
            self.draw_desc(ui, cx, l, c.desc.y, &t.desc);
        }
        self.draw_cmp_row(ui, cx, cx.rect(&c.row), tiles, true)
    }

    /// The description of the file `desc` from `y` down to the action rows, scrolled when longer
    fn draw_desc(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Gear, y: f32, desc: &str) {
        let c = &l.cmp;
        if self.desc_at.0 != desc {
            self.desc_at = (desc.to_string(), 0.0);
        }
        // OPTIONS and Help have a row of their own over the others
        let foot = c.row.y - c.row.h - (ROW_STACK + 8.0) * l.shared.u;
        let area = cx.rect(&lay::R::new(c.desc.x, y, c.desc.w, foot - y));
        let text = self.cat.description(desc);
        let mut top = self.desc_at.1;
        self.text_scroll(ui, cx, "gear-desc", area, 14.0, &text, BODY, &mut top);
        self.desc_at.1 = top;
    }

    /// The compare panel's action row (every slot): OPTIONS at its left end, Help, Give to team and All teams beside
    /// EQUIP at its right end; the items that do not fit are left out, OPTIONS and EQUIP last. What a click asked for
    fn draw_cmp_row(&mut self, ui: &egui::Ui, cx: &Cx, row: Rect, tiles: &[Tile], upper: bool) -> Out {
        let u = cx.u;
        let all = self.cmp_acts();
        let ring = (self.gf.zone == GearZone::Compare && !self.overlay_open()).then_some(self.gf.button);
        // With room above (the weapon and item slots), OPTIONS and Help get a row of their own over the others
        let (top, rest): (Vec<(Action, &str)>, Vec<(Action, &str)>) = if upper {
            all.iter().copied().partition(|(a, _)| matches!(a, Action::Options | Action::Help))
        } else {
            (Vec::new(), all.clone())
        };
        let top_row = Rect::from_min_size(Pos2::new(row.left(), row.top() - row.height() - ROW_STACK * u), egui::vec2(row.width() / 2.0, row.height()));
        let (used, shown) = {
            let ink = self.ink(cx);
            let mut g = self.glyphs.borrow_mut();
            let parts = |keep: &[(Action, &'static str)]| {
                let tertiary = keep.first().copied().filter(|(a, _)| *a == Action::Options);
                let primary = keep.last().copied().filter(|(a, _)| *a == Action::Confirm).map(|(a, w)| (a, w, true));
                let mids: Vec<(Action, &'static str)> = keep.iter().copied().filter(|(a, _)| *a != Action::Options && *a != Action::Confirm).collect();
                (tertiary, mids, primary)
            };
            // Leave out the middle items, Help first, until a row holds the rest inside its room
            let mut fit = |mut keep: Vec<(Action, &'static str)>, r: Rect| loop {
                let (tertiary, mids, primary) = parts(&keep);
                let items = widgets::row_items(&ink, &mut g, self.prompt_set, r, tertiary, &mids, primary);
                let fits = items.windows(2).all(|w| w[0].rect.right() <= w[1].rect.left()) && items.first().is_none_or(|i| i.rect.left() >= r.left());
                if fits || mids.is_empty() {
                    return keep;
                }
                let gone = mids[mids.iter().position(|(a, _)| *a == Action::Help).unwrap_or(0)].0;
                keep.retain(|(a, _)| *a != gone);
            };
            let top = fit(top, top_row);
            let rest = fit(rest, row);
            let mut used = None;
            for (k, (keep, r)) in [(&top, top_row), (&rest, row)].into_iter().enumerate() {
                if keep.is_empty() {
                    continue;
                }
                let (tertiary, mids, primary) = parts(keep);
                let base = if k == 0 { 0 } else { top.len() };
                let mut focus = ring.and_then(|b| b.checked_sub(base)).filter(|b| *b < keep.len());
                // On the ammunition, A chooses a kind: EQUIP shows no key
                let keyed = self.gf.zone != GearZone::Ammo;
                if let Some(a) = widgets::action_row_keyed(&ink, &mut g, self.prompt_set, ui, egui::Id::new(("gear-row", k)), r, tertiary, &mids, primary, &[], &mut focus, keyed) {
                    used = Some(a);
                }
            }
            (used, top.iter().chain(rest.iter()).map(|(a, _)| *a).collect::<Vec<_>>())
        };
        self.cmp_shown = shown;
        match used {
            Some(a) if !self.overlay_open() => self.do_cmp_act(a, tiles),
            _ => Out::Stay,
        }
    }

    /// What the compare row's item `a` does
    fn do_cmp_act(&mut self, a: Action, tiles: &[Tile]) -> Out {
        match a {
            Action::Options => return Out::Options,
            Action::Help => self.help = Some(widgets::HelpOverlay::open(&self.dp, KIT_HELP)),
            // The compare row gives the tile lit, as X on it does
            Action::X | Action::GiveAll => match tiles.get(self.gf.tile).cloned() {
                Some(t) => self.give_tile(&t, a == Action::GiveAll),
                None => self.apply_give(if a == Action::X { Give::SlotTeam } else { Give::SlotRoster }),
            },
            Action::Confirm => {
                if let Some(t) = tiles.get(self.gf.tile.min(tiles.len().saturating_sub(1))).cloned() {
                    self.equip(&t);
                }
            }
            _ => {}
        }
        Out::Stay
    }

    /// The compare row's items the pad steps over: those drawn last, all of them before the first draw
    fn cmp_row_acts(&self) -> Vec<Action> {
        if self.cmp_shown.is_empty() { self.cmp_acts().into_iter().map(|(a, _)| a).collect() } else { self.cmp_shown.clone() }
    }

    /// A uniform's figure (its picture cropped to what is not the black ground) standing in `well`
    fn draw_figure(&mut self, cx: &Cx, picture: &str, well: Rect) {
        let Some(smooth) = self.tex(&cx.ctx, picture, false) else { return };
        let Some(&(b, w, h)) = self.figures.get(&picture.to_ascii_lowercase()) else { return };
        let (r, nearest) = uniform::figure_fit(b, [well.left(), well.top(), well.width(), well.height()], cx.ctx.pixels_per_point());
        let tex = if nearest { self.tex(&cx.ctx, picture, true).unwrap_or(smooth) } else { smooth };
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        let uv = Rect::from_min_max(Pos2::new(b[0] as f32 / w, b[1] as f32 / h), Pos2::new(b[2] as f32 / w, b[3] as f32 / h));
        cx.p.image(tex.id(), Rect::from_min_size(Pos2::new(r[0], r[1]), egui::vec2(r[2], r[3])), uv, Color32::WHITE);
    }

    /// The UNIFORM slot's picker: the weight tabs, the filter row (PATTERN, FAVORITES, Sort), the tall tiles four across
    /// with their scroll bar, the hover's EQUIP and tooltip
    fn draw_uniform_picker(&mut self, ui: &mut egui::Ui, cx: &Cx, l: &lay::Gear, tiles: &[Tile]) {
        let u = l.shared.u;
        let tabs = self.uniform_tabs();
        let rects = lay::tab_rects(l, tabs.len());
        for (i, (word, n)) in tabs.iter().enumerate() {
            let r = cx.rect(&rects[i]);
            let clicked = widgets::tab(&self.ink(cx), ui, egui::Id::new(("utab", i)), r, word, Some(*n), self.class_tab == i).clicked();
            if self.gf.zone == GearZone::Tabs && self.gf.tab == i && !self.overlay_open() {
                self.ring(cx, r);
            }
            if clicked {
                self.class_tab = i;
                self.gf.tab = i;
                self.gf.zone = GearZone::Tabs;
                self.gf.tile = 0;
                self.tile_scroll = 0.0;
            }
        }
        self.body(cx, cx.rect(&l.count), 14.0, 1, &format!("{} uniforms", tiles.len()), DIM);
        // The filter row
        let chips = l.uniform_chips().map(|r| cx.rect(&r));
        let starred = self.uniform_names().iter().filter(|n| self.uniform_starred(n)).count();
        let labels = [format!("Pattern: {}", self.uni_pattern.clone().unwrap_or_else(|| "All".to_string())), format!("FAVORITES  {starred}"), format!("Sort: {}", self.uni_sort.label())];
        let clicked: Vec<bool> = (0..3).map(|k| widgets::filter_btn(&self.ink(cx), ui, egui::Id::new(("uchip", k)), chips[k], &labels[k], k == 1, k != 1).clicked()).collect();
        // On: the FAVORITES chip's ACCENT foot, as OPERATORS' has it
        if self.uni_favs {
            cx.p.rect_filled(Rect::from_min_max(Pos2::new(chips[1].left(), chips[1].bottom() - CHIP_FOOT * u), chips[1].max), 0.0, ACCENT);
        }
        for (k, r) in chips.iter().enumerate() {
            if self.gf.zone == GearZone::Sort && self.gf.chip == k && !self.overlay_open() {
                self.ring(cx, *r);
            }
        }
        if !self.overlay_open() {
            if clicked[1] {
                self.gf.zone = GearZone::Sort;
                self.gf.chip = 1;
                self.set_uniform_favs(!self.uni_favs);
            }
        }
        // The tiles, cut at the body's foot, with their scroll bar
        let area = cx.rect(&l.tiles_area);
        let inner = l.uniform_tiles_height(tiles.len());
        if self.tile_follow && !tiles.is_empty() && matches!(self.gf.zone, GearZone::Tiles | GearZone::Compare) {
            self.tile_follow = false;
            let t = l.uniform_tile_rect(self.gf.tile.min(tiles.len() - 1), 0.0);
            if t.bottom() - self.tile_scroll > l.tiles_area.bottom() {
                self.tile_scroll = t.bottom() - l.tiles_area.bottom();
            } else if t.y - self.tile_scroll < l.tiles_area.y {
                self.tile_scroll = t.y - l.tiles_area.y;
            }
        }
        let before = self.tile_scroll;
        let mut top = self.tile_scroll;
        widgets::scrollbar(&self.ink(cx), ui, egui::Id::new("uniform-scroll"), area, cx.rect(&l.uniform_track()), l.tiles_area.h, inner, &mut top, &[]);
        // A menu or dialog over the page has the wheel
        if self.overlay_open() {
            top = before.clamp(0.0, (inner - l.tiles_area.h).max(0.0));
        }
        if top != before {
            self.tile_follow = false;
        }
        self.tile_scroll = top;
        let gcx = Cx { ctx: cx.ctx.clone(), p: cx.p.with_clip_rect(area), u: cx.u, origin: cx.origin };
        let equipped = self.equipped(UNIFORM);
        let pointer = cx.ctx.input(|i| i.pointer.hover_pos());
        let mut tip: Option<(Tile, Pos2)> = None;
        for (n, t) in tiles.iter().enumerate() {
            let tr = l.uniform_tile_rect(n, self.tile_scroll);
            if tr.bottom() < l.tiles_area.y || tr.y > l.tiles_area.bottom() {
                continue;
            }
            let r = gcx.rect(&tr);
            let on = t.file.eq_ignore_ascii_case(&equipped);
            let pinned = self.pin.as_deref() == Some(t.file.as_str());
            let fav = self.uniform_starred(&t.label);
            self.round(&gcx, r, 4.0, PANEL);
            let well = gcx.rect(&l.uniform_well(tr));
            gcx.p.rect_filled(well, 0.0, Color32::BLACK);
            if let Some(p) = &t.picture {
                self.draw_figure(&gcx, p, well);
            }
            let name = lay::fit(&t.label.to_ascii_uppercase(), r.width() - 24.0 * u, |s| self.text_w(&gcx, 12, s));
            self.say(&gcx, 12, Pos2::new(r.left() + 12.0 * u, r.bottom() - UNI_NAME_FOOT * u), Align::Min, &name, TEXT);
            for (flag, word, fill, at) in [(on, "EQUIPPED", ACCENT, 8.0), (pinned, "PINNED", FOCUS, if on { 94.0 } else { 8.0 })] {
                if flag {
                    let w = self.text_w(&gcx, 10, word) + 12.0 * u;
                    let tag = Rect::from_min_size(Pos2::new(r.left() + at * u, r.top() + 6.0 * u), egui::vec2(w, 16.0 * u));
                    self.fill(&gcx, tag, fill);
                    self.say_in(&gcx, 10, tag, Align::Center, 0.0, word, ON_ACCENT);
                }
            }
            if on {
                gcx.p.rect_stroke(r, 0.0, egui::Stroke::new(2.0 * u, ACCENT), egui::StrokeKind::Inside);
            }
            let hit = r.intersect(area);
            if !hit.is_positive() {
                continue;
            }
            let resp = ui.interact(hit, egui::Id::new(("utile", n)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
            self.gear_drag_start(&resp, dnd::Payload::Item { slot: UNIFORM, file: t.file.clone() });
            let hovered = resp.hovered() && !self.overlay_open();
            // The star at the top right: a favourite's always, an outline under the mouse to star it
            let star = Pos2::new(r.right() - UNI_STAR_INSET * u, r.top() + UNI_STAR_INSET * u);
            if fav || hovered {
                widgets::star(&self.ink(&gcx), star, UNI_STAR_R, fav);
            }
            let on_star = pointer.is_some_and(|p| Rect::from_center_size(star, egui::vec2(UNI_STAR_HIT * u, UNI_STAR_HIT * u)).contains(p));
            if crate::launcher::mouse::adopts(ui.ctx(), hit) && !self.overlay_open() {
                self.gf.tile = n;
                self.gf.zone = GearZone::Tiles;
            }
            if resp.clicked() {
                self.gf.tile = n;
                self.gf.zone = GearZone::Tiles;
                if on_star {
                    self.toggle_star(&uniform_key(&t.label), &t.label);
                }
            }
            if resp.double_clicked() && !on_star {
                self.equip(t);
            }
            if resp.secondary_clicked() && !self.overlay_open() {
                self.open_tile_menu(n, pointer.unwrap_or(r.center()) - cx.origin);
            }
            let lit = self.gf.zone == GearZone::Tiles && self.gf.tile == n && !self.overlay_open();
            if lit {
                self.ring(&gcx, r);
            }
            // EQUIP at the tile's foot, under the mouse or the focus
            if hovered || lit {
                let pressed = {
                    let ink = self.ink(&gcx);
                    let mut g = self.glyphs.borrow_mut();
                    widgets::hover_button(&ink, &mut g, self.prompt_set, ui, egui::Id::new(("uequip", n)), r, "EQUIP", Action::Confirm).clicked()
                };
                if pressed {
                    self.equip(t);
                }
            }
            if hovered && !on_star {
                tip = pointer.map(|p| (t.clone(), p));
            }
        }
        if let Some((t, at)) = tip {
            let rows = self.armour_of(&t.file);
            let weight = uniform::weight_word(&t.file).map(|w| w.to_uppercase()).unwrap_or_default();
            let mut body: Vec<String> = rows.first().map(|(_, v)| vec![format!("Encumbrance {v}")]).unwrap_or_default();
            let armour: Vec<String> = rows.iter().skip(1).map(|(l, v)| format!("{} {v}", l.to_lowercase())).collect();
            if !armour.is_empty() {
                let line = armour.join(", ");
                let mut c = line.chars();
                body.push(c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default());
            }
            widgets::tooltip(&self.ink(cx), at + egui::vec2(UNI_TIP_DX * u, UNI_TIP_DY * u), &[(t.label.clone(), weight)], &body, Some("Double-click equips. Drag to an operator. Right-click for more."));
        }
    }

    /// The UNIFORM slot's showcase: EQUIPPED (or PINNED) and SELECTED side by side at the panel's size, their names,
    /// the armour rows with the selected side's differing values marked, the description and the three buttons
    fn draw_showcase(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Gear, tiles: &[Tile]) -> Out {
        let u = l.shared.u;
        let s = l.showcase();
        self.fill(cx, cx.rect(&l.compare), PANEL);
        let selected = tiles.get(self.gf.tile.min(tiles.len().saturating_sub(1))).cloned();
        let left = self.tile_for_file(UNIFORM, &self.showcase_left());
        let left_word = if self.pin.is_some() { "PINNED" } else { "EQUIPPED" };
        for (i, side) in [left, selected.clone()].into_iter().enumerate() {
            let (word, colour) = if i == 0 { (left_word, ACCENT) } else { ("SELECTED", FOCUS) };
            self.say(cx, 12, cx.rect(&s.labels[i]).left_top(), Align::Min, word, colour);
            let well = cx.rect(&s.wells[i]);
            cx.p.rect_filled(well, 0.0, Color32::BLACK);
            if let Some(t) = side {
                // The turnaround's shot at the showcase's turn once made, else the cropped picture
                if !self.draw_shot(cx, &t.file, well) {
                    if let Some(p) = &t.picture {
                        self.draw_figure(cx, p, well);
                    }
                }
                let nr = cx.rect(&s.names[i]);
                let name = lay::fit(&t.label.to_ascii_uppercase(), nr.width(), |x| self.text_w(cx, 16, x));
                self.say(cx, 16, nr.left_top(), Align::Min, &name, TEXT);
            }
        }
        // A mouse drag across the wells turns both a step each SHOT_DRAG_STEP
        let wells = cx.rect(&s.wells[0]).union(cx.rect(&s.wells[1]));
        let resp = ui.interact(wells, egui::Id::new("uni-turn"), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
        if resp.dragged() && !self.overlay_open() {
            self.shot_drag += resp.drag_delta().x;
            let step = SHOT_DRAG_STEP * u;
            while self.shot_drag.abs() >= step {
                let by = if self.shot_drag > 0.0 { 1 } else { -1 };
                self.uni_angle = uniform::turn(self.uni_angle, by);
                self.shot_drag -= by as f32 * step;
            }
        } else {
            self.shot_drag = 0.0;
        }
        let rows = self.showcase_rows(tiles);
        for (row, r) in rows.iter().zip(&s.rows) {
            let rr = cx.rect(r);
            cx.p.hline(rr.x_range(), rr.bottom() - 1.0, egui::Stroke::new(1.0, LINE));
            let y = rr.top() + UNI_ROW_TEXT_Y * u;
            self.say(cx, 12, Pos2::new(rr.left(), y), Align::Min, &row.label, DIM);
            for (k, value) in [&row.a, &row.b].into_iter().enumerate() {
                let x = rr.left() + s.value_x[k];
                let room = if k == 0 { s.value_x[1] - s.value_x[0] } else { rr.right() - x } - 4.0 * u;
                let shown = lay::fit(&value.to_ascii_uppercase(), room, |t| self.text_w(cx, 12, t));
                self.say(cx, 12, Pos2::new(x, y), Align::Min, &shown, if row.marked[k] { FOCUS } else { TEXT });
            }
        }
        if let Some(t) = &selected {
            let text = self.cat.description(&t.desc);
            self.body(cx, cx.rect(&s.desc), 14.0, 2, &text, BODY);
        }
        let row = cx.rect(&s.row);
        self.draw_cmp_row(ui, cx, row, tiles, false)
    }

    /// Where a key button's words start (EQUIP, GIVE TO TEAM, the dossier's button) and the words cut to the room after
    /// its key
    pub(super) fn cmp_label(&self, cx: &Cx, r: Rect, key: &str, word: &str) -> (f32, String) {
        let u = cx.u;
        // The words start a label's gap after the key as drawn (a keycap can be wider than a picture), and are cut to
        // the room left before the button's right margin
        let kw = self.keycap_w(cx, key);
        let inset = CMP_KEY_X * u + kw + if kw > 0.0 { super::ops_gear::PROMPT_LABEL_GAP * u } else { 0.0 };
        (inset, lay::fit(word, r.width() - inset - CMP_KEY_X * u, |t| self.text_w(cx, 12, t)))
    }

    fn draw_give(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Gear) {
        let u = l.shared.u;
        let screen = cx.rect(&lay::R::new(0.0, 0.0, l.shared.size[0], l.shared.size[1]));
        cx.p.rect_filled(screen, 0.0, Color32::from_black_alpha(120));
        let entries = self.give_entries();
        let sel = self.give.map_or(0, |g| g.sel);
        let h = (entries.len() as f32 * 40.0 + 24.0) * u;
        let base = cx.rect(&l.give_menu);
        let r = Rect::from_min_size(Pos2::new(base.left(), base.bottom() - h), egui::vec2(base.width(), h));
        self.round(cx, r, 4.0, RAISED);
        self.outline(cx, r, 1.0, LINE);
        for (i, (label, what)) in entries.iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(r.left() + 8.0 * u, r.top() + 12.0 * u + i as f32 * 40.0 * u), egui::vec2(r.width() - 16.0 * u, 36.0 * u));
            if i == sel {
                self.round(cx, row, 3.0, SELECTED);
                self.ring(cx, row);
            }
            let text = lay::fit(&label.to_ascii_uppercase().replace("OTHERS", "others").replace("TO ALL TEAMS", "to all teams"), row.width() - 16.0 * u, |s| self.text_w(cx, 12, s));
            self.say_in(cx, 12, row, Align::Min, 10.0 * u, &text, TEXT);
            if ui.interact(row, egui::Id::new(("give", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.apply_give(*what);
            }
        }
        // A click outside closes it (not the click that opened it)
        if self.open_before.give && cx.ctx.input(|i| i.pointer.any_click()) && cx.ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| !r.contains(p)) {
            self.give = None;
        }
    }

    fn draw_kit_menu(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Gear) {
        let u = l.shared.u;
        let Some(k) = self.kits else { return };
        let screen = cx.rect(&lay::R::new(0.0, 0.0, l.shared.size[0], l.shared.size[1]));
        cx.p.rect_filled(screen, 0.0, Color32::from_black_alpha(120));
        let (w, h) = (360.0 * u, 160.0 * u);
        let r = Rect::from_center_size(screen.center(), egui::vec2(w, h));
        self.round(cx, r, 4.0, RAISED);
        self.outline(cx, r, 1.0, LINE);
        self.say(cx, 16, Pos2::new(r.left() + 20.0 * u, r.top() + 16.0 * u), Align::Min, if k.save { "SAVE KIT" } else { "LOAD KIT" }, TEXT);
        let saved = self.kit_root().map_or([false; kit_page::USER_KITS], |r| kit_page::saved_user_kits(&r));
        for n in 0..kit_page::USER_KITS {
            let (col, row) = (n % 5, n / 5);
            let kr = Rect::from_min_size(Pos2::new(r.left() + 20.0 * u + col as f32 * 64.0 * u, r.top() + 56.0 * u + row as f32 * 48.0 * u), egui::vec2(52.0 * u, 40.0 * u));
            let usable = k.save || saved[n];
            self.round(cx, kr, 3.0, if saved[n] { SELECTED } else { PANEL });
            self.say_in(cx, 16, kr, Align::Center, 0.0, &super::ops_gear::kit_slot_label(n), if usable { TEXT } else { LINE });
            if k.sel == n {
                self.ring(cx, kr);
            }
            if usable && ui.interact(kr, egui::Id::new(("kitpick", n)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.kit_confirm(KitMenu { sel: n, confirm: self.kits.and_then(|m| m.confirm), ..k });
            }
        }
        // A click outside closes it (not the click on SAVE KIT or LOAD KIT that opened it)
        if self.open_before.kits && cx.ctx.input(|i| i.pointer.any_click()) && cx.ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| !r.contains(p)) {
            self.kits = None;
        }
    }
}

#[allow(dead_code)]
const _TILE_COLS: usize = TILE_COLS;

/// A uniform's key in the favourites
fn uniform_key(name: &str) -> String {
    format!("uniform:{name}")
}

/// A weapon's or an item's key in the favourites, by its file
fn tile_key(slot: usize, file: &str) -> String {
    if slot < 2 { format!("weapon:{file}") } else { format!("item:{file}") }
}

/// AUTO KIT's button (par+: auto_kit, the gear-weapons-auto mock): its width and height at the loadout column's right
/// on the face's top line, and its menu (in from the button's right, down from its top, its width)
const AUTO_KIT_W: f32 = 132.0;

/// The mouse's drag across the UNIFORM showcase that turns it one step (par+: launcher_uniform)
const SHOT_DRAG_STEP: f32 = 40.0;
const AUTO_KIT_H: f32 = 32.0;
const AUTO_KIT_MENU_LEFT: f32 = 260.0;
const AUTO_KIT_MENU_DY: f32 = 38.0;
const AUTO_KIT_MENU_W: f32 = 560.0;
const AUTO_KIT_WORD: &str = "AUTO KIT";
const BESIDE_AUTO_KIT: f32 = 8.0;

/// AUTO KIT's button: right-aligned on the loadout column, on the face's top line
fn auto_kit_rect(l: &lay::Gear) -> lay::R {
    let u = l.shared.u;
    let col = l.slots[0];
    lay::R::new(col.x + col.w - AUTO_KIT_W * u, l.face.y, AUTO_KIT_W * u, AUTO_KIT_H * u)
}

/// A GEAR drag (par+: launcher_gear, the gear-weapons-drag mock): corners, the dragged slot's outline, the lit target's
/// outline, the ghost's corner under the pointer, its well and the picture's inset in it, the well's fill; the drop
/// box beside the target (out from its right, down from its top), its size, fill and text inset, its two lines' tops
/// and sizes
const DRAG_RADIUS: f32 = 4.0;
const DRAG_FROM_W: f32 = 2.0;
const DRAG_LIT_W: f32 = 3.0;
const GHOST_AT: f32 = 20.0;
const GHOST_WELL: [f32; 2] = [112.0, 44.0];
const GHOST_PAD: [f32; 2] = [8.0, 6.0];
const GHOST_FILL: [u8; 4] = [34, 38, 44, 230];
const DROP_BOX_DX: f32 = 16.0;
const DROP_BOX_DY: f32 = 30.0;
const DROP_BOX: [f32; 2] = [236.0, 52.0];
const DROP_BOX_FILL: Color32 = Color32::from_rgb(10, 12, 14);
const DROP_BOX_PAD: f32 = 10.0;
const DROP_HEAD_Y: f32 = 5.0;
const DROP_SUB_Y: f32 = 26.0;
const DROP_HEAD: f32 = 14.0;
const DROP_SUB: f32 = 13.0;

/// A face's kit popover (par+: launcher_gear, the gear-weapons-kit mock): the page's dimming, the face's outline out
/// from it, the panel's size, its left from the face's, its edge room on the screen, its foot above the face, the
/// arrow (in from the face's left, half its width, its height), the inset, the headshot and its team bar, the name's
/// and the specialty's lines, the rows' top, a row's label, picture and its size, its name's column and lines, the
/// sub-line's size, the rows' step, and the action row's gap and height
const POP_DIM: Color32 = Color32::from_black_alpha(120);
const POP_FACE_OUT: f32 = 3.0;
const POP_SIZE: [f32; 2] = [450.0, 456.0];
const POP_LEFT: f32 = 160.0;
const POP_EDGE: f32 = 16.0;
const POP_ABOVE: f32 = 18.0;
const POP_ARROW_X: f32 = 50.0;
const POP_ARROW_W: f32 = 10.0;
const POP_ARROW_H: f32 = 12.0;
const POP_PAD: f32 = 16.0;
const POP_FACE: f32 = 64.0;
const POP_TEAM_BAR: f32 = 4.0;
const POP_TEXT_DX: f32 = 16.0;
const POP_NAME_Y: f32 = 22.0;
const POP_SUB_Y: f32 = 50.0;
const POP_ROWS_Y: f32 = 100.0;
const POP_LABEL_Y: f32 = 10.0;
const POP_PIC_Y: f32 = 22.0;
const POP_PIC: [f32; 2] = [120.0, 34.0];
const POP_NAME_X: f32 = 150.0;
const POP_ROW_NAME_Y: f32 = 14.0;
const POP_ROW_SUB_Y: f32 = 34.0;
const POP_ROW_SUB: f32 = 13.0;
const POP_ROW_STEP: f32 = 56.0;
const POP_ROW_GAP: f32 = 8.0;
const POP_ACT_H: f32 = 36.0;

/// A weapon or item tile (par+: launcher_gear, the approved round-2 mock): the lit tile's ACCENT foot, the picture's
/// room (in from the sides, down from the top, its height, its most points a pixel), the words' inset, the name's and
/// the numbers' lines, the fire modes (in from the right, their step, their line), SD's line, the star's inset, and the
/// tile menu's width
const TILE_FOOT: f32 = 4.0;
const TILE_PIC_SIDE: f32 = 24.0;
const TILE_PIC_TOP: f32 = 12.0;
const TILE_PIC_H: f32 = 62.0;
const TILE_PIC_MOST: f32 = 1.6;
const TILE_TEXT_X: f32 = 14.0;
const TILE_NAME_Y: f32 = 86.0;
const TILE_LINE_Y: f32 = 108.0;
const TILE_MODES_X: f32 = 82.0;
const TILE_MODE_STEP: f32 = 22.0;
const TILE_MODES_Y: f32 = 110.0;
const TILE_SD_Y: f32 = 88.0;
const TILE_STAR_INSET: f32 = 16.0;
const TILE_MENU_W: f32 = 270.0;
/// A starred saved kit's star: in from the key's right edge, on its top edge, and its size
const KIT_STAR_IN: f32 = 4.0;
const KIT_STAR_R: f32 = 5.0;
/// The compare panel's OPTIONS and Help row: 8u over the action row
const ROW_STACK: f32 = 8.0;

/// The kit page's help file (text/interface/<language>/)
const KIT_HELP: &str = "PMKitHelp1.txt";

/// A compare button's key from its left edge (and its words' margin at the right), in units
const CMP_KEY_X: f32 = 8.0;
/// The uniform tiles (par+: launcher_uniform, the approved mock): the name's line above the tile's foot, the star
/// inset from the top right corner, its size and the room a click on it has, the FAVORITES chip's foot when on, the
/// tooltip's place from the pointer, and the showcase rows' text from a row's top
const UNI_NAME_FOOT: f32 = 30.0;
const UNI_STAR_INSET: f32 = 14.0;
const UNI_STAR_R: f32 = 7.0;
const UNI_STAR_HIT: f32 = 24.0;
const CHIP_FOOT: f32 = 4.0;
const UNI_TIP_DX: f32 = 16.0;
const UNI_TIP_DY: f32 = 24.0;
const UNI_ROW_TEXT_Y: f32 = 8.0;

#[cfg(test)]
mod flow_tests {
    use super::super::ops_gear::tests::{bare, weapons};
    use super::*;
    use super::super::focus::Dir;
    use super::super::ops_gear::Header;
    use crate::shell::kit_page::Item;
    use super::super::ops_gear::GearList;

    /// Three men on BLUE, two on RED, with the lists of `weapons` and the first man carrying pw_a
    fn gear() -> (tempfile::TempDir, OpsGear) {
        let (d, mut og) = bare(&[("A", "ASSAULT"), ("B", "ASSAULT"), ("C", "SNIPER"), ("D", "RECON"), ("E", "RECON")]);
        weapons(&mut og);
        for (k, team) in [(0, 0), (1, 0), (2, 0), (3, 1), (4, 1)] {
            roster_model::add_to_target(&mut og.plan, &og.ops, k, team, og.team_size, crate::shell::roster_page::roster_cap(og.team_size, crate::shell::roster_page::MOST_ON_ROSTER), None, &og.cat, &og.tables).unwrap();
        }
        let a = &mut og.plan.members[0];
        a.weapons = vec!["pw_a.wpn".to_string(), "none.wpn".to_string()];
        a.magazines = vec![5, 0];
        (d, og)
    }

    fn shape(og: &OpsGear) -> (Vec<Tile>, GearShape) {
        let tiles = og.tiles(og.slot_now());
        let s = og.gear_shape(tiles.len());
        (tiles, s)
    }

    fn press(og: &mut OpsGear, a: Action) -> Out {
        // Each press is a pass of its own
        og.pass += 1;
        let (tiles, s) = shape(og);
        og.gear_action(a, s, &tiles)
    }

    #[test]
    fn auto_kits_copy_row_names_the_man_as_a_word_not_in_capitals() {
        // gear-weapons-auto.png [M]: "Copy Chavez to all"
        let (_d, mut og) = gear();
        og.plan.members[0].name = "Chavez, Domingo".to_string();
        og.member = 0;
        let rows = og.auto_kit_items();
        assert_eq!(rows[2].label.split('\t').next(), Some("Copy Chavez to all"));
    }

    #[test]
    fn a_on_a_slot_opens_the_picker_and_a_on_a_tile_equips_it() {
        let (_d, mut og) = gear();
        og.sync_tab();
        press(&mut og, Action::Confirm);
        assert_eq!(og.gf.zone, GearZone::Tabs);
        press(&mut og, Action::Move(Dir::Down));
        assert_eq!(og.gf.zone, GearZone::Tiles);
        // The tile lit starts on what he carries: pw_a, the second of the list (none.wpn first)
        assert_eq!(og.gf.tile, 1);
        press(&mut og, Action::Move(Dir::Right));
        press(&mut og, Action::Move(Dir::Left));
        press(&mut og, Action::Move(Dir::Right));
        assert_eq!(og.gf.tile, 2);
        // Right of the last tile of the row is the compare; go back and equip pw_b
        press(&mut og, Action::Confirm);
        assert_eq!(og.plan.members[0].weapons[0], "pw_b.wpn");
        assert_eq!(og.plan.members[0].magazines[0], 3, "a weapon brings its own spare magazines");
    }

    #[test]
    fn the_compare_button_equips_what_is_picked() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.gf.zone = GearZone::Compare;
        og.gf.tile = 2;
        og.gf.button = og.cmp_acts().iter().position(|(a, _)| *a == Action::Confirm).unwrap();
        press(&mut og, Action::Confirm);
        assert_eq!(og.plan.members[0].weapons[0], "pw_b.wpn");
    }

    #[test]
    fn y_on_the_bar_pins_the_tile_focused_last() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.gf.zone = GearZone::Tiles;
        og.gf.tile = 2;
        og.gf.zone = GearZone::Bar;
        og.gf.cell = focus::cell_at(0, 1, og.team_size);
        assert!(og.prompts(Page::Gear).contains(&("Y", "Pin to compare")), "the bar's prompt says what Y does there");
        let before = roster_model::bar(&og.plan);
        press(&mut og, Action::Y);
        assert_eq!(og.pin.as_deref(), Some("pw_b.wpn"));
        assert_eq!(roster_model::bar(&og.plan), before, "Y on GEAR's bar moves nobody");
    }

    #[test]
    fn y_pins_the_picked_weapon_and_y_again_unpins() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.gf.zone = GearZone::Tiles;
        og.gf.tile = 2;
        press(&mut og, Action::Y);
        assert_eq!(og.pin.as_deref(), Some("pw_b.wpn"));
        press(&mut og, Action::Y);
        assert_eq!(og.pin, None);
    }

    #[test]
    fn the_triggers_switch_the_operator_round_the_bars_order() {
        let (_d, mut og) = gear();
        press(&mut og, Action::RT);
        let order: Vec<usize> = roster_model::bar(&og.plan).into_iter().flatten().collect();
        assert_eq!(og.member, order[1]);
        press(&mut og, Action::LT);
        press(&mut og, Action::LT);
        assert_eq!(og.member, *order.last().unwrap());
        assert_eq!(og.synced.map(|s| s.0), Some(og.member));
    }

    #[test]
    fn a_give_of_a_weapon_he_does_not_carry_reaches_him_too() {
        let (_d, mut og) = gear();
        og.sync_tab();
        let t = og.tile_for_file(0, "pw_b.wpn").unwrap();
        og.give_tile(&t, false);
        let primaries = |og: &OpsGear| og.plan.members.iter().map(|m| m.weapons.first().cloned().unwrap_or_default()).collect::<Vec<_>>();
        assert_eq!(primaries(&og)[..3], ["pw_b.wpn", "pw_b.wpn", "pw_b.wpn"], "his team, and he with them");
        assert!(primaries(&og)[3..].iter().all(|w| w != "pw_b.wpn"));
        assert_eq!(og.note.as_deref(), Some("pw_b.wpn given to 3 men"));
        let t = og.tile_for_file(0, "pw_a.wpn").unwrap();
        og.give_tile(&t, true);
        assert!(primaries(&og).iter().all(|w| w == "pw_a.wpn"), "{:?}", primaries(&og));
        assert_eq!(og.note.as_deref(), Some("pw_a.wpn given to 5 men"));
    }

    #[test]
    fn a_give_of_the_weapon_he_carries_hands_the_others_his_own() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.plan.members[0].magazines[0] = 9;
        og.plan.members[0].ammo = vec!["Slug".to_string(), String::new()];
        let t = og.tile_for_file(0, "pw_a.wpn").unwrap();
        og.give_tile(&t, false);
        for k in 1..3 {
            let m = &og.plan.members[k];
            assert_eq!((m.weapons[0].as_str(), m.magazines[0], m.ammo[0].as_str()), ("pw_a.wpn", 9, "Slug"), "man {k}");
        }
        assert_eq!(og.note.as_deref(), Some("pw_a.wpn given to 2 men"), "the others only");
        og.give_tile(&t, true);
        assert_eq!(og.plan.members[4].ammo[0], "Slug");
        assert_eq!(og.note.as_deref(), Some("pw_a.wpn given to 4 men"));
    }

    #[test]
    fn a_give_of_a_uniform_counts_him_when_he_does_not_wear_it() {
        let (_d, mut og) = uniform_gear();
        let t = og.tile_for_file(4, "heavy_black.eq").or_else(|| og.tile_for_file(4, "medium_black.eq")).unwrap();
        og.give_tile(&t, true);
        assert!(og.plan.members.iter().all(|m| m.equipment[0].0 == t.file), "every man, the one selected with them");
        assert_eq!(og.note, Some(format!("{} given to 5 men", t.label)));
        og.give_tile(&t, true);
        assert_eq!(og.note, Some(format!("{} given to 4 men", t.label)), "he wears it now");
        let t = og.tile_for_file(4, "light_grey.eq").unwrap();
        og.give_tile(&t, false);
        assert_eq!(og.note, Some(format!("{} given to 3 men", t.label)));
        assert_eq!(og.plan.members[0].equipment[0].0, "light_grey.eq");
    }

    #[test]
    fn a_give_from_a_tile_names_a_man_who_could_not_take_it() {
        let (_d, mut og) = gear();
        og.cat.special.push(Item { token: "ex_primmags.eq".to_string(), file: "ex_primmags.eq".to_string(), count: 3, ..Item::default() });
        for k in [0, 2] {
            og.plan.members[k].weapons[0] = "pw_a.wpn".to_string();
        }
        og.plan.members[1].weapons[0] = "none.wpn".to_string();
        og.gf.slot = 2;
        og.sync_tab();
        let t = og.tile_for_file(2, "ex_primmags.eq").unwrap();
        og.give_tile(&t, false);
        assert_eq!(og.note.as_deref(), Some("ex_primmags.eq given to 2 men; B could not take it"));
        assert_eq!(og.plan.members[0].equipment[1].0, "ex_primmags.eq");
    }

    /// `gear()` with ammunition: every man has the three-shell shotgun and the .45, the first the SMG
    fn ammo_gear() -> (tempfile::TempDir, OpsGear) {
        let (d, mut og) = gear();
        og.cat = gear_model::tests::ammo_install(d.path()).1;
        for (k, m) in og.plan.members.iter_mut().enumerate() {
            let primary = if k == 0 { ("smg.wpn", "9x19mm(FMJ)") } else { ("sg.wpn", "12-ga. 00 Buckshot") };
            m.weapons = vec![primary.0.to_string(), "p45.wpn".to_string()];
            m.ammo = vec![primary.1.to_string(), ".45 ACP (FMJ)".to_string()];
            m.magazines = vec![9, 8];
        }
        (d, og)
    }

    fn act(og: &mut OpsGear, a: Action) {
        let (_, tiles, shape) = og.gear_view();
        og.gear_action(a, shape, &tiles);
    }

    fn kinds_on(og: &OpsGear, slot: usize) -> Vec<&str> {
        og.plan.members.iter().map(|m| m.ammo[slot].as_str()).collect()
    }

    #[test]
    fn a_click_a_turn_and_a_ringed_a_choose_the_kind_alone() {
        let (_d, mut og) = ammo_gear();
        og.choose_kind(0, 1);
        assert_eq!(kinds_on(&og, 0)[0], "9x19mm(JHP)");
        assert_eq!(og.note.as_deref(), Some("JHP in the smg"));
        assert_eq!(og.plan.members[0].magazines, [9, 8]);
        assert_eq!(kinds_on(&og, 1)[0], ".45 ACP (FMJ)");
        // A and D, round at the ends
        act(&mut og, Action::Turn(1));
        assert_eq!(kinds_on(&og, 0)[0], "9x19mm(FMJ)");
        act(&mut og, Action::Turn(-1));
        assert_eq!(kinds_on(&og, 0)[0], "9x19mm(JHP)");
        // Down into the ring, left, A
        act(&mut og, Action::Move(focus::Dir::Down));
        assert_eq!((og.gf.zone, og.gf.ammo), (GearZone::Ammo, 1));
        act(&mut og, Action::Move(focus::Dir::Left));
        assert_eq!(kinds_on(&og, 0)[0], "9x19mm(JHP)", "moving chooses nothing");
        act(&mut og, Action::Confirm);
        assert_eq!((kinds_on(&og, 0)[0], og.gf.zone), ("9x19mm(FMJ)", GearZone::Ammo));
        assert_eq!(og.plan_members()[0].ammo[0], "9x19mm(FMJ)", "the men the mission starts with");
        act(&mut og, Action::Back);
        assert_eq!((og.gf.zone, og.gf.slot), (GearZone::Slots, 0));
    }

    #[test]
    fn x_from_the_ammunition_gives_the_slot_with_its_kind() {
        let (_d, mut og) = ammo_gear();
        og.plan.members[0].ammo[0] = "9x19mm(JHP)".to_string();
        act(&mut og, Action::Move(focus::Dir::Down));
        act(&mut og, Action::X);
        assert_eq!(kinds_on(&og, 0), ["9x19mm(JHP)", "9x19mm(JHP)", "9x19mm(JHP)", "12-ga. 00 Buckshot", "12-ga. 00 Buckshot"]);
        act(&mut og, Action::GiveAll);
        assert_eq!(kinds_on(&og, 0), ["9x19mm(JHP)"; 5]);
    }

    #[test]
    fn the_ring_goes_to_the_next_mans_kind_or_back_to_the_slot() {
        let (_d, mut og) = ammo_gear();
        og.plan.members[1].ammo[0] = "12-ga. Slug".to_string();
        act(&mut og, Action::Move(focus::Dir::Down));
        act(&mut og, Action::RT);
        og.gear_view();
        assert_eq!((og.member, og.gf.zone, og.gf.ammo), (1, GearZone::Ammo, 2));
        og.plan.members[1].weapons[0] = "one.wpn".to_string();
        og.gear_view();
        assert_eq!(og.gf.zone, GearZone::Slots);
    }

    #[test]
    fn a_turn_on_the_uniform_or_under_the_give_menu_changes_no_kind() {
        let (_d, mut og) = ammo_gear();
        og.gf.slot = UNIFORM;
        act(&mut og, Action::Turn(1));
        assert_ne!(og.uni_angle, 0);
        og.gf.slot = 0;
        og.give = Some(GiveMenu { sel: 0 });
        act(&mut og, Action::Turn(1));
        assert_eq!(kinds_on(&og, 0)[0], "9x19mm(FMJ)");
    }

    #[test]
    fn the_give_menu_on_the_ammunition_gives_the_kind_alone() {
        let (_d, mut og) = ammo_gear();
        act(&mut og, Action::Move(focus::Dir::Down));
        act(&mut og, Action::Move(focus::Dir::Right));
        act(&mut og, Action::Menu);
        let labels: Vec<String> = og.give_entries().into_iter().map(|e| e.0).collect();
        assert_eq!(&labels[..2], ["This ammunition to the team", "This ammunition to all teams"]);
        // The ringed kind, to the team: the shotguns do not take it
        act(&mut og, Action::Confirm);
        assert_eq!(og.note.clone(), Some(format!("JHP to 1 of 3 in {}", og.team_word(0))));
        assert_eq!(kinds_on(&og, 0), ["9x19mm(JHP)", "12-ga. 00 Buckshot", "12-ga. 00 Buckshot", "12-ga. 00 Buckshot", "12-ga. 00 Buckshot"]);
        assert_eq!(og.plan.members[1].weapons[0], "sg.wpn");
        // From a slot the menu has no such rows
        og.gf.zone = GearZone::Slots;
        assert!(og.give_entries().iter().all(|e| !e.0.starts_with("This ammunition")));
    }

    #[test]
    fn a_dragged_kind_reaches_the_man_or_the_team_that_can_take_it() {
        let (_d, mut og) = ammo_gear();
        let jhp = dnd::Payload::Kind { slot: 1, word: "JHP".to_string() };
        og.gear_drop(&jhp, &dnd::Target::Cell { team: 0, place: 1 });
        assert_eq!(kinds_on(&og, 1), [".45 ACP (FMJ)", ".45 ACP (JHP)", ".45 ACP (FMJ)", ".45 ACP (FMJ)", ".45 ACP (FMJ)"]);
        assert_eq!(og.note.as_deref(), Some("JHP to B"));
        og.gear_drop(&jhp, &dnd::Target::Team(1));
        assert_eq!(og.note.clone(), Some(format!("JHP to 2 of 2 in {}", og.team_word(1))));
        // A man whose gun does not take it
        og.gear_drop(&dnd::Payload::Kind { slot: 0, word: "Slug".to_string() }, &dnd::Target::Cell { team: 0, place: 0 });
        assert_eq!(og.note.as_deref(), Some("A's smg does not take Slug"));
        assert_eq!(kinds_on(&og, 0)[0], "9x19mm(FMJ)");
    }

    #[test]
    fn a_dragged_slot_and_the_tile_of_his_weapon_carry_his_kind() {
        let (_d, mut og) = ammo_gear();
        og.plan.members[0].ammo[0] = "9x19mm(JHP)".to_string();
        og.gear_drop(&dnd::Payload::Slot { slot: 0, file: "smg.wpn".to_string() }, &dnd::Target::Cell { team: 0, place: 1 });
        assert_eq!((kinds_on(&og, 0)[1], og.plan.members[1].magazines[0]), ("9x19mm(JHP)", 9));
        let t = Tile { file: "smg.wpn".to_string(), label: "SMG".to_string(), ..Tile::default() };
        og.give_tile(&t, false);
        assert_eq!(kinds_on(&og, 0)[2], "9x19mm(JHP)");
    }

    #[test]
    fn a_new_weapon_takes_its_first_kind_unless_keep_ammo_is_on() {
        let smg2 = Tile { file: "smg2.wpn".to_string(), label: "SMG 2".to_string(), ..Tile::default() };
        let smg = Tile { file: "smg.wpn".to_string(), label: "SMG".to_string(), ..Tile::default() };
        for (keep, want) in [(false, "9x19mm(FMJ)"), (true, "9x19mm(JHP)")] {
            let start = || {
                let (d, mut og) = ammo_gear();
                og.keep_ammo = keep;
                og.plan.members[0].ammo[0] = "9x19mm(JHP)".to_string();
                og.plan.members[1].weapons[0] = "smg2.wpn".to_string();
                og.plan.members[1].ammo[0] = "9x19mm(JHP)".to_string();
                (d, og)
            };
            // EQUIP, and again with the weapon he already has
            for tile in [&smg2, &smg] {
                let (_d, mut og) = start();
                og.equip(tile);
                assert_eq!(kinds_on(&og, 0)[0], want, "equip {} {keep}", tile.label);
            }
            // A dragged tile, on the slot and on a man
            let (_d, mut og) = start();
            let item = dnd::Payload::Item { slot: 0, file: "smg2.wpn".to_string() };
            og.gear_drop(&item, &dnd::Target::Slot(0));
            assert_eq!(kinds_on(&og, 0)[0], want, "dragged to the slot {keep}");
            let (_d, mut og) = start();
            og.plan.members[0].weapons[0] = "one.wpn".to_string();
            og.gear_drop(&dnd::Payload::Item { slot: 0, file: "smg.wpn".to_string() }, &dnd::Target::Cell { team: 0, place: 1 });
            assert_eq!(kinds_on(&og, 0)[1], want, "dragged to a man {keep}");
            // A tile's give
            let (_d, mut og) = start();
            og.plan.members[0].weapons[0] = "one.wpn".to_string();
            og.give_tile(&smg, false);
            assert_eq!(kinds_on(&og, 0)[1], want, "a tile's give {keep}");
        }
    }

    #[test]
    fn a_saved_kit_names_its_kinds_and_loads_them_back() {
        let (d, mut og) = ammo_gear();
        og.kit_dir = Some(d.path().to_path_buf());
        og.keep_ammo = false;
        og.plan.members[0].ammo[0] = "9x19mm(JHP)".to_string();
        og.apply_kit(true, 1);
        let lines = og.kit_lines(1).unwrap();
        assert_eq!((lines[0].1.as_str(), lines[1].1.as_str()), ("smg  JHP", "p45  FMJ"));
        og.plan.members[0].ammo[0] = "9x19mm(FMJ)".to_string();
        og.apply_kit(false, 1);
        assert_eq!(kinds_on(&og, 0)[0], "9x19mm(JHP)");
    }

    #[test]
    fn the_segments_lie_in_their_slot_and_the_column_stays_above_the_roster() {
        for size in [[1600.0, 900.0], [1024.0, 640.0]] {
            let l = lay::gear(size);
            let u = l.shared.u;
            let row = ammo_row(Pos2::new(l.slots[0].x + 10.0 * u, l.slots[0].bottom() - 36.0 * u), l.slots[0].w - 20.0 * u, u, &[30.0 * u; 3], &[25.0 * u; 3]);
            assert!(!row.stepper && row.boxes.len() == 3);
            assert!(row.boxes.iter().all(|b| b.right() <= l.slots[0].right() && b.bottom() <= l.slots[0].bottom()));
            assert!(l.kit_hints[0].bottom() <= lay::strip(size, 4, [2; lay::TEAMS]).rule_y, "{size:?}");
        }
        // Six long names: the stepper
        let row = ammo_row(Pos2::ZERO, 300.0, 1.0, &[90.0; 6], &[75.0; 6]);
        assert!(row.stepper);
        assert_eq!(row.boxes.iter().map(|b| b.width()).collect::<Vec<_>>(), [28.0, 244.0, 28.0]);
        let smaller = ammo_row(Pos2::ZERO, 300.0, 1.0, &[90.0; 3], &[75.0; 3]);
        assert_eq!((smaller.stepper, smaller.size), (false, 10));
    }

    #[test]
    fn a_scroll_on_the_compare_moves_the_description_and_elsewhere_the_tiles() {
        let (_d, mut og) = gear();
        og.gf.zone = GearZone::Compare;
        press(&mut og, Action::Scroll(1.0));
        assert!(og.desc_at.1 > 0.0 && og.tile_scroll == 0.0);
        og.gf.zone = GearZone::Tiles;
        press(&mut og, Action::Scroll(1.0));
        assert!(og.tile_scroll > 0.0);
    }

    #[test]
    fn x_gives_the_slot_to_the_team_and_the_whole_kit_to_the_roster() {
        let (_d, mut og) = gear();
        og.sync_tab();
        // A tap of X: this slot to BLUE's two others, no menu
        press(&mut og, Action::X);
        assert!(og.give.is_none());
        assert_eq!(og.plan.members[1].weapons[0], "pw_a.wpn");
        assert_eq!(og.plan.members[2].weapons[0], "pw_a.wpn");
        assert_ne!(og.plan.members[3].weapons[0], "pw_a.wpn", "another team keeps its own");
        // The give menu (A held on a slot): the whole kit to the roster, its fourth line (slot team, slot all teams,
        // kit team, kit all teams)
        og.plan.members[0].weapons[1] = "sw_a.wpn".to_string();
        og.gf.zone = GearZone::Slots;
        press(&mut og, Action::Menu);
        assert!(og.give.is_some(), "A held on a slot opens the give menu");
        for _ in 0..3 {
            press(&mut og, Action::Move(Dir::Down));
        }
        press(&mut og, Action::Confirm);
        assert!(og.plan.members.iter().all(|m| m.weapons[1] == "sw_a.wpn"));
    }

    #[test]
    fn b_closes_the_menu_and_then_the_picker_focus() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.gf.zone = GearZone::Tiles;
        og.give = Some(GiveMenu { sel: 0 });
        press(&mut og, Action::Back);
        assert!(og.give.is_none());
        assert_eq!(og.gf.zone, GearZone::Tiles);
        press(&mut og, Action::Back);
        assert_eq!(og.gf.zone, GearZone::Slots);
        assert_eq!(press(&mut og, Action::Back), Out::Back);
    }

    #[test]
    fn the_class_tab_follows_the_weapon_he_carries_and_resets_per_slot() {
        let (_d, mut og) = gear();
        og.sync_tab();
        assert_eq!(og.class_tab, 0, "these weapons have no class icon");
        assert_eq!(og.tiles(0).len(), 3);
        og.gf.slot = 2;
        og.sync_tab();
        assert_eq!(og.tiles(2).len(), 2);
        assert_eq!(og.tiles(4).len(), 1);
    }

    #[test]
    fn r3_and_l3_open_the_kit_picker_and_b_leaves_it() {
        let (_d, mut og) = gear();
        press(&mut og, Action::R3);
        assert!(matches!(og.kits, Some(KitMenu { save: true, .. })));
        press(&mut og, Action::Move(Dir::Right));
        assert_eq!(og.kits.map(|k| k.sel), Some(1));
        press(&mut og, Action::Move(Dir::Down));
        assert_eq!(og.kits.map(|k| k.sel), Some(6));
        press(&mut og, Action::Back);
        assert!(og.kits.is_none());
        press(&mut og, Action::L3);
        assert!(matches!(og.kits, Some(KitMenu { save: false, .. })));
    }

    #[test]
    fn an_empty_roster_ignores_the_gear_buttons() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        weapons(&mut og);
        assert_eq!(press(&mut og, Action::X), Out::Stay);
        assert!(og.give.is_none());
        assert_eq!(press(&mut og, Action::Start), Out::Stay, "nothing to play with");
    }

    fn classed(og: &mut OpsGear) {
        og.entries[0][1].class = "act_inv_rifle".to_string();
        og.entries[0][2].class = "act_inv_assault".to_string();
    }

    #[test]
    fn scrolling_does_not_pull_the_view_back_to_the_lit_tile() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.gf.zone = GearZone::Tiles;
        press(&mut og, Action::Move(Dir::Down));
        assert!(og.tile_follow, "a move follows the lit tile");
        press(&mut og, Action::Scroll(1.0));
        assert!(!og.tile_follow, "a scroll is the viewport's own");
    }

    #[test]
    fn the_compare_finds_the_equipped_weapon_whatever_the_class_tab() {
        let (_d, mut og) = gear();
        classed(&mut og);
        og.class_tab = 2;
        assert!(og.tiles(0).iter().all(|t| t.file != "pw_a.wpn"), "the filter hides it");
        assert!(og.tile_for_file(0, "pw_a.wpn").is_some());
    }

    #[test]
    fn a_slot_with_nothing_to_choose_does_not_move_the_focus_to_empty_tiles() {
        let (_d, mut og) = gear();
        og.cat.special.clear();
        og.gf.slot = 2;
        press(&mut og, Action::Confirm);
        assert_eq!(og.gf.zone, GearZone::Slots);
    }

    #[test]
    fn entering_a_slot_puts_the_focus_on_the_lit_tab_and_a_class_starts_at_the_top() {
        let (_d, mut og) = gear();
        classed(&mut og);
        og.sync_tab();
        assert_eq!(og.class_tab, 1);
        assert_eq!(og.gf.tab, 1);
        og.gf.zone = GearZone::Tabs;
        og.gf.tab = 2;
        og.gf.tile = 3;
        og.tile_scroll = 50.0;
        press(&mut og, Action::Confirm);
        assert_eq!((og.class_tab, og.gf.tile, og.tile_scroll), (2, 0, 0.0));
    }

    #[test]
    fn the_pin_belongs_to_its_slot() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.pin = Some("pw_b.wpn".to_string());
        press(&mut og, Action::Move(Dir::Down));
        assert_eq!(og.gf.slot, 1);
        assert_eq!(og.pin, None);
    }

    #[test]
    fn an_open_menu_is_modal() {
        let (_d, mut og) = gear();
        assert!(!og.modal_open());
        og.give = Some(GiveMenu { sel: 0 });
        assert!(og.modal_open());
        og.give = None;
        og.kits = Some(KitMenu { save: true, sel: 0, confirm: None });
        assert!(og.modal_open());
    }

    const KIT_TEXT: &str = "\"u1.eq\"\n\"pw_b.wpn\"\n\"\"\n\"none.wpn\"\n\"\"\n\"none.eq\"\n\"none.eq\"\n";

    #[test]
    fn saving_onto_a_used_slot_asks_before_it_replaces() {
        let (_d, mut og) = gear();
        let dir = tempfile::tempdir().unwrap();
        og.kit_dir = Some(dir.path().to_path_buf());
        let slot = dir.path().join(kit_page::user_kit_file(2));
        std::fs::write(&slot, KIT_TEXT).unwrap();
        press(&mut og, Action::R3);
        press(&mut og, Action::Move(Dir::Right));
        press(&mut og, Action::Move(Dir::Right));
        press(&mut og, Action::Confirm);
        assert_eq!(std::fs::read_to_string(&slot).unwrap(), KIT_TEXT, "not yet");
        assert_eq!(og.kits.and_then(|k| k.confirm), Some(2));
        press(&mut og, Action::Confirm);
        assert!(std::fs::read_to_string(&slot).unwrap().contains("pw_a.wpn"));
        assert!(og.kits.is_none());
    }

    #[test]
    fn a_key_and_a_click_in_one_frame_arm_a_replace_but_do_not_make_it() {
        let (d, mut og) = gear();
        let root = d.path().join("kits");
        std::fs::create_dir_all(&root).unwrap();
        og.kit_dir = Some(root.clone());
        super::super::kit_io::save(&root, 0, &kit_page::user_kit_text(&og.plan.members[0])).unwrap();
        og.plan.members[0].weapons = vec!["pw_b.wpn".to_string(), "none.wpn".to_string()];
        let file = root.join(kit_page::user_kit_file(0));
        let before = std::fs::read(&file).unwrap();
        let ctx = egui::Context::default();
        let frame = |og: &mut OpsGear, events: Vec<egui::Event>| {
            let input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
            ctx.run_ui(input, |ui| {
                og.show(ui, Header::default(), Page::Gear);
            });
        };
        frame(&mut og, vec![]);
        og.kits = Some(KitMenu { save: true, sel: 0, confirm: None });
        // The slot's middle, as the menu lays it out
        let size = [1280.0, 800.0];
        let u = lay::unit(size);
        let r = Rect::from_center_size(Pos2::new(640.0, 400.0), egui::vec2(360.0 * u, 160.0 * u));
        let at = Pos2::new(r.left() + 20.0 * u + 26.0 * u, r.top() + 56.0 * u + 20.0 * u);
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(&mut og, vec![egui::Event::PointerMoved(at)]);
        // Enter asks (arms), and the click on the same slot lands in the same frame
        let enter = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        frame(&mut og, vec![enter, click(true), click(false)]);
        assert_eq!(std::fs::read(&file).unwrap(), before, "one ask in one frame replaced the kit");
        assert_eq!(og.kits.and_then(|k| k.confirm), Some(0), "it is armed, waiting for the next ask");
        // The next frame's click is the second ask
        frame(&mut og, vec![click(true), click(false)]);
        assert_ne!(std::fs::read(&file).unwrap(), before, "the click of a later frame replaces it");
    }

    #[test]
    fn a_kit_with_an_unknown_primary_leaves_the_old_kit_in_place() {
        let (_d, mut og) = gear();
        let dir = tempfile::tempdir().unwrap();
        og.kit_dir = Some(dir.path().to_path_buf());
        std::fs::write(dir.path().join(kit_page::user_kit_file(0)), KIT_TEXT.replace("pw_b.wpn", "pw_zzz.wpn")).unwrap();
        let before = og.plan.members[0].clone();
        press(&mut og, Action::L3);
        press(&mut og, Action::Confirm);
        assert_eq!(og.plan.members[0], before);
        assert!(og.note.as_deref().is_some_and(|n| n.contains("kit")));
    }

    #[test]
    fn a_click_on_a_used_kit_slot_asks_first_like_the_key_does() {
        let (d, mut og) = gear();
        let root = d.path().join("kits");
        std::fs::create_dir_all(&root).unwrap();
        og.kit_dir = Some(root.clone());
        super::super::kit_io::save(&root, 0, &kit_page::user_kit_text(&og.plan.members[0])).unwrap();
        og.plan.members[0].weapons = vec!["pw_b.wpn".to_string(), "none.wpn".to_string()];
        let file = root.join(kit_page::user_kit_file(0));
        let before = std::fs::read(&file).unwrap();
        og.kits = Some(KitMenu { save: true, sel: 0, confirm: None });
        // What the click on slot 1 does
        let click = |og: &mut OpsGear| {
            og.pass += 1;
            let k = og.kits.unwrap();
            og.kit_confirm(KitMenu { sel: 0, confirm: og.kits.and_then(|m| m.confirm), ..k });
        };
        click(&mut og);
        assert_eq!(std::fs::read(&file).unwrap(), before, "the first click replaces nothing");
        assert_eq!(og.kits.and_then(|k| k.confirm), Some(0));
        click(&mut og);
        assert_ne!(std::fs::read(&file).unwrap(), before, "the second click replaces it");
    }

    /// GEAR on the UNIFORM slot: six uniforms with their armour files (a mod's GHILLIE among them), every man in Grey
    /// Medium
    fn uniform_gear() -> (tempfile::TempDir, OpsGear) {
        let (d, mut og) = gear();
        let files = [
            ("light_grey.eq", "Grey Light", "60", "light armor"),
            ("medium_grey.eq", "Grey Medium", "180", "standard armor"),
            ("heavy_grey.eq", "Grey Heavy", "260", "heavy armor"),
            ("light_black.eq", "Black Light", "60", "light armor"),
            ("medium_black.eq", "Black Medium", "180", "standard armor"),
            ("ghillie_wood.eq", "Wood Ghillie", "90", "light armor"),
        ];
        let kit = d.path().join("data/kit");
        std::fs::create_dir_all(&kit).unwrap();
        for (f, _, enc, prot) in files {
            std::fs::write(kit.join(f), format!("RSS_NONE\n\"\"\nBodyArmor\n{enc}\n\"{prot}\"\n\"{prot}\"\n\"light armor\"\n\"{prot}\"\n")).unwrap();
        }
        og.cat.uniforms = files.iter().map(|(f, n, ..)| Item { token: n.to_string(), file: f.to_string(), count: 1, ..Item::default() }).collect();
        for m in og.plan.members.iter_mut() {
            if m.equipment.is_empty() {
                m.equipment.push((String::new(), 1));
            }
            m.equipment[0] = ("medium_grey.eq".to_string(), 1);
        }
        og.gf.slot = 4;
        og.sync_tab();
        (d, og)
    }

    fn names(tiles: &[Tile]) -> Vec<String> {
        tiles.iter().map(|t| t.label.clone()).collect()
    }

    #[test]
    fn the_uniform_slot_has_weight_tabs_and_its_tiles_follow_them() {
        let (_d, mut og) = uniform_gear();
        let (tiles, s) = shape(&og);
        assert_eq!(s, GearShape { tabs: true, tab_count: 5, tile_count: 2, cols: 4, chips: 3, buttons: og.cmp_acts().len(), auto_kit: false, kinds: [0; 2], kind_now: [0; 2] }, "ALL, LIGHT, MEDIUM, HEAVY, GHILLIE");
        assert_eq!(og.class_tab, 2, "the tab of the uniform he wears");
        assert_eq!(names(&tiles), ["Grey Medium", "Black Medium"]);
        assert_eq!(og.gf.tile, 0, "lit on what he wears");
        og.gf.zone = GearZone::Tiles;
        press(&mut og, Action::Move(Dir::Up));
        press(&mut og, Action::Move(Dir::Left));
        press(&mut og, Action::Confirm);
        assert_eq!(names(&og.tiles(4)), ["Grey Light", "Black Light"]);
        og.class_tab = 4;
        assert_eq!(names(&og.tiles(4)), ["Wood Ghillie"], "a mod's word has its own tab");
        og.class_tab = 0;
        assert_eq!(og.tiles(4).len(), 6);
    }

    #[test]
    fn a_on_a_uniform_tile_equips_it_and_hold_x_gives_it_to_every_team() {
        let (_d, mut og) = uniform_gear();
        og.class_tab = 0;
        og.gf.zone = GearZone::Tiles;
        og.gf.tile = 4;
        press(&mut og, Action::Confirm);
        assert_eq!(og.plan.members[0].equipment[0].0, "medium_black.eq");
        press(&mut og, Action::GiveAll);
        assert!(og.plan.members.iter().all(|m| m.equipment[0].0 == "medium_black.eq"), "every team, RED too");
        assert_eq!(og.note.as_deref(), Some("Black Medium given to 4 men"));
        // The showcase's third button does the same from A
        og.plan.members[3].equipment[0].0 = "light_grey.eq".to_string();
        og.gf.zone = GearZone::Compare;
        og.gf.button = og.cmp_acts().iter().position(|(a, _)| *a == Action::GiveAll).unwrap();
        press(&mut og, Action::Confirm);
        assert_eq!(og.plan.members[3].equipment[0].0, "medium_black.eq");
    }

    #[test]
    fn the_showcase_marks_what_differs_on_the_selected_side() {
        let (_d, mut og) = uniform_gear();
        og.class_tab = 0;
        og.gf.tile = 2;
        let tiles = og.tiles(4);
        let rows = og.showcase_rows(&tiles);
        let row = |l: &str| rows.iter().find(|r| r.label == l).cloned().unwrap();
        assert_eq!((row("ENCUMBRANCE").a, row("ENCUMBRANCE").b, row("ENCUMBRANCE").marked), ("180".to_string(), "260".to_string(), [false, true]));
        assert_eq!((row("LEGS").b, row("LEGS").marked), ("light armor".to_string(), [false, false]));
        // Pinned: the pinned uniform's rows on the left
        og.pin = Some("heavy_grey.eq".to_string());
        assert!(og.showcase_rows(&tiles).iter().all(|r| r.marked == [false, false]), "Grey Heavy against itself");
    }

    #[test]
    fn hold_a_stars_a_uniform_and_favorites_shows_the_stars_alone() {
        let (_d, mut og) = uniform_gear();
        og.class_tab = 0;
        og.gf.zone = GearZone::Tiles;
        og.gf.tile = 2;
        // A held on a tile opens its menu; its last line stars the uniform
        let star = |og: &mut OpsGear| {
            press(og, Action::Menu);
            assert!(og.tile_menu.is_some(), "A held opens the tile's menu");
            let n = og.tile_menu_items(og.gf.tile).len() - 1;
            og.tile_menu_pick(n);
        };
        star(&mut og);
        assert!(og.favs.kits.contains("uniform:Grey Heavy"));
        assert_eq!(og.tile_menu_items(2).last().unwrap().label, "Remove from favorites");
        star(&mut og);
        assert!(!og.favs.kits.contains("uniform:Grey Heavy"), "again: unstarred");
        star(&mut og);
        og.gf.tile = 5;
        star(&mut og);
        // FAVORITES, the filter row's second control
        og.gf.zone = GearZone::Sort;
        og.gf.chip = 1;
        press(&mut og, Action::Confirm);
        assert_eq!(names(&og.tiles(4)), ["Grey Heavy", "Wood Ghillie"]);
        press(&mut og, Action::Confirm);
        assert_eq!(og.tiles(4).len(), 6, "off again");
    }

    #[test]
    fn the_pattern_list_narrows_the_tiles() {
        let (_d, mut og) = uniform_gear();
        og.class_tab = 0;
        assert_eq!(og.uniform_patterns(), ["Grey", "Black", "Wood"]);
        og.gf.zone = GearZone::Sort;
        og.gf.chip = 0;
        press(&mut og, Action::Confirm);
        assert!(og.sort_open && og.gear_list == GearList::Pattern, "A on PATTERN opens its list");
        let (rows, now) = og.sort_rows(Page::Gear);
        assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["All", "Grey", "Black", "Wood"]);
        assert_eq!(now, 0);
        og.sort_open = false;
        og.set_uniform_pattern(Some("Black".to_string()));
        assert_eq!(names(&og.tiles(4)), ["Black Light", "Black Medium"]);
        // The sort control lists only what a uniform can be sorted by
        og.gear_list = GearList::Sort;
        let (rows, _) = og.sort_rows(Page::Gear);
        assert_eq!(rows.len(), 2, "List order and Name");
    }

    #[test]
    fn double_click_equips_and_the_menu_equips_by_pad() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.class_tab = 0;
        let at = |og: &OpsGear, f: &str| og.tiles(0).iter().position(|t| t.file == f).unwrap();
        og.tile_double_clicked(at(&og, "pw_b.wpn"));
        assert_eq!(og.plan.members[0].weapons[0], "pw_b.wpn", "a double-click equips");
        // A held on a tile: its menu, Equip first, then the gives, the pin and the star
        og.gf.zone = GearZone::Tiles;
        og.gf.tile = at(&og, "pw_a.wpn");
        press(&mut og, Action::Menu);
        assert_eq!(og.tile_menu.map(|m| m.tile), Some(og.gf.tile));
        let labels: Vec<String> = og.tile_menu_items(og.gf.tile).into_iter().map(|i| i.label).collect();
        assert_eq!(labels, ["Equip", "Give to team", "Give to all teams", "Give to one man", "Pin to compare", "Add to favorites"]);
        let acts: Vec<Option<Action>> = og.tile_menu_items(og.gf.tile).into_iter().map(|i| i.act).collect();
        assert_eq!(acts, [Some(Action::Confirm), Some(Action::X), Some(Action::GiveAll), None, Some(Action::Y), None], "each line's own button");
        og.tile_menu_pick(0);
        assert!(og.tile_menu.is_none());
        assert_eq!(og.plan.members[0].weapons[0], "pw_a.wpn", "the menu's Equip");
    }

    #[test]
    fn the_tile_menu_gives_pins_and_stars_the_tile() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.class_tab = 0;
        let b = og.tiles(0).iter().position(|t| t.file == "pw_b.wpn").unwrap();
        og.gf.zone = GearZone::Tiles;
        og.gf.tile = b;
        let pick = |og: &mut OpsGear, n: usize| {
            og.open_tile_menu(b, Pos2::ZERO);
            og.tile_menu_pick(n);
        };
        pick(&mut og, 1);
        assert_eq!((og.plan.members[1].weapons[0].as_str(), og.plan.members[2].weapons[0].as_str()), ("pw_b.wpn", "pw_b.wpn"), "the tile, not what he carries, to his team");
        assert_eq!(og.plan.members[0].weapons[0], "pw_b.wpn", "he had it not: it is his too");
        assert_ne!(og.plan.members[3].weapons[0], "pw_b.wpn", "another team keeps its own");
        assert_eq!(og.note.as_deref(), Some("pw_b.wpn given to 3 men"));
        pick(&mut og, 2);
        assert!(og.plan.members[1..].iter().all(|m| m.weapons[0] == "pw_b.wpn"), "every team");
        pick(&mut og, 4);
        assert_eq!(og.pin.as_deref(), Some("pw_b.wpn"));
        pick(&mut og, 5);
        assert!(og.favs.kits.contains("weapon:pw_b.wpn"));
        og.gf.slot = 2;
        og.sync_tab();
        og.open_tile_menu(1, Pos2::ZERO);
        og.tile_menu_pick(5);
        assert!(og.favs.kits.contains("item:ex_frag.eq"), "an item's key");
    }

    #[test]
    fn a_saved_kit_key_shows_its_contents_on_hover() {
        let (d, mut og) = gear();
        og.kit_dir = Some(d.path().join("kits"));
        og.apply_kit(true, 0);
        let lines = og.kit_lines(0).expect("slot 1 holds a kit");
        let labels: Vec<&str> = lines.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels, ["PRIMARY", "SECONDARY", "ITEM 1", "ITEM 2", "UNIFORM"]);
        assert_eq!(lines[0].1, "pw_a.wpn", "the weapon's name as the string table gives it");
        assert_eq!(og.kit_lines(1), None, "an empty slot shows nothing");
        // A star on a saved kit, kept as saved:<n>
        og.toggle_kit_star(0);
        assert!(og.favs.kits.contains("saved:0"));
    }

    #[test]
    fn calibre_suppressed_and_favorites_chips_filter_the_weapon_tiles() {
        let (_d, mut og) = gear();
        og.entries[0][1].ammo = vec!["10mm (FMJ)".to_string()];
        og.entries[0][2].ammo = vec!["9mm (FMJ)".to_string()];
        og.sync_tab();
        og.class_tab = 0;
        let (_, s) = shape(&og);
        assert_eq!((s.chips, s.buttons), (4, og.cmp_acts().len()));
        og.gf.zone = GearZone::Sort;
        og.gf.chip = 0;
        press(&mut og, Action::Confirm);
        assert!(og.sort_open && og.gear_list == GearList::Calibre);
        let (rows, now) = og.sort_rows(Page::Gear);
        assert_eq!((rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), now), (vec!["All", "10mm", "9mm"], 0));
        og.gear_list_pick(2);
        assert_eq!(og.tiles(0).iter().map(|t| t.file.as_str()).collect::<Vec<_>>(), ["pw_b.wpn"]);
        og.gear_list_pick(0);
        og.sort_open = false;
        og.gf.chip = 1;
        press(&mut og, Action::Confirm);
        assert_eq!(og.gear_list, GearList::Suppressed);
        assert_eq!(og.sort_rows(Page::Gear).0.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Any", "Suppressed"]);
        og.sort_open = false;
        og.gear_list = GearList::Sort;
        og.favs.kits.insert("weapon:pw_a.wpn".to_string());
        og.gf.chip = 2;
        press(&mut og, Action::Confirm);
        assert_eq!(og.tiles(0).iter().map(|t| t.file.as_str()).collect::<Vec<_>>(), ["pw_a.wpn"], "the starred alone");
        og.gf.chip = 3;
        press(&mut og, Action::Confirm);
        assert!(og.sort_open && og.gear_list == GearList::Sort, "the last control is the sort");
        // An item slot: FAVORITES alone
        og.sort_open = false;
        og.gf.slot = 2;
        og.sync_tab();
        assert_eq!(shape(&og).1.chips, 1);
    }

    #[test]
    fn f1_opens_the_kit_help_and_the_action_row_reaches_options() {
        let (_d, mut og) = gear();
        og.sync_tab();
        press(&mut og, Action::Help);
        assert!(og.help.is_some(), "F1: the kit page's help");
        og.help = None;
        press(&mut og, Action::L3);
        assert!(og.help.is_none() && og.kits.is_some(), "L3 stays Load kit");
        og.kits = None;
        let row: Vec<&str> = og.cmp_acts().iter().map(|(_, w)| *w).collect();
        assert_eq!(row, ["Options", "Help", "Give to team", "All teams", "EQUIP"]);
        og.gf.zone = GearZone::Compare;
        og.gf.button = 0;
        assert_eq!(press(&mut og, Action::Confirm), Out::Options);
        og.gf.button = 1;
        press(&mut og, Action::Confirm);
        assert!(og.help.is_some(), "the row's Help, by the pad");
    }

    #[test]
    fn hold_x_gives_to_all_once_and_x_tap_gives_to_team() {
        let (_d, mut og) = gear();
        og.sync_tab();
        press(&mut og, Action::GiveAll);
        assert!(og.plan.members[1..].iter().all(|m| m.weapons[0] == "pw_a.wpn"), "every team");
        assert_eq!(og.note.as_deref(), Some("pw_a.wpn given to 4 men"));
        for m in og.plan.members[1..].iter_mut() {
            m.weapons[0] = "pw_b.wpn".to_string();
        }
        press(&mut og, Action::X);
        let got: Vec<&str> = og.plan.members.iter().map(|m| m.weapons[0].as_str()).collect();
        assert_eq!(got, ["pw_a.wpn", "pw_a.wpn", "pw_a.wpn", "pw_b.wpn", "pw_b.wpn"], "his team only");
        assert_eq!(og.note.as_deref(), Some("pw_a.wpn given to 2 men"));
        assert!(og.give.is_none(), "a tap gives, no menu");
        // A weapon the lists lack: nobody takes it, and the note names them
        og.plan.members[0].weapons[0] = "mod_rifle.wpn".to_string();
        press(&mut og, Action::GiveAll);
        assert_eq!(og.note.as_deref(), Some("mod_rifle.wpn given to nobody: B, C, D, E could not take it"));
    }

    #[test]
    fn a_tile_dropped_on_a_team_name_gives_it_to_that_team() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.gear_drop(&dnd::Payload::Item { slot: 0, file: "pw_b.wpn".to_string() }, &dnd::Target::Team(1));
        let red: Vec<&str> = rp::team_members(&og.plan, 1).into_iter().map(|m| og.plan.members[m].weapons[0].as_str()).collect();
        assert_eq!(red, ["pw_b.wpn", "pw_b.wpn"]);
        assert_eq!(og.note.as_deref(), Some("pw_b.wpn given to 2 men"));
        og.gear_drop(&dnd::Payload::Item { slot: 0, file: "pw_b.wpn".to_string() }, &dnd::Target::Slot(1));
        assert_eq!(og.note.as_deref(), Some("The SECONDARY slot cannot take it"));
        og.gear_drop(&dnd::Payload::Item { slot: 0, file: "pw_b.wpn".to_string() }, &dnd::Target::Slot(0));
        assert_eq!(og.plan.members[og.member].weapons[0], "pw_b.wpn", "its own slot equips");
    }

    #[test]
    fn a_kit_key_on_a_face_loads_his_kit() {
        let (d, mut og) = gear();
        og.kit_dir = Some(d.path().join("kits"));
        og.apply_kit(true, 0);
        let first_red = rp::team_members(&og.plan, 1)[0];
        og.plan.members[first_red].weapons[0] = "pw_b.wpn".to_string();
        og.gear_drop(&dnd::Payload::Kit(0), &dnd::Target::Cell { team: 1, place: 0 });
        assert_eq!(og.plan.members[first_red].weapons[0], "pw_a.wpn");
        assert_eq!(og.note.as_deref(), Some("kit 1 loaded onto 1 man"));
        og.gear_drop(&dnd::Payload::Kit(4), &dnd::Target::Cell { team: 1, place: 0 });
        assert_eq!(og.note.as_deref(), Some("Kit 5 is empty"));
    }

    #[test]
    fn copy_then_paste_kit_onto_another_man() {
        let (_d, mut og) = gear();
        og.sync_tab();
        // A on a face of GEAR's strip: his kit's popover (not a switch of the man kitted)
        og.gf.zone = GearZone::Bar;
        og.gf.cell = focus::cell_at(0, 0, og.team_size);
        let me = roster_model::bar(&og.plan)[0][0];
        press(&mut og, Action::Confirm);
        assert_eq!(og.kit_pop, Some(me));
        press(&mut og, Action::X);
        assert!(og.kit_clip.is_some(), "X copies his kit");
        press(&mut og, Action::Back);
        assert_eq!(og.kit_pop, None);
        let other = roster_model::bar(&og.plan)[1][1];
        og.plan.members[other].weapons[0] = "pw_b.wpn".to_string();
        og.open_kit_pop(other);
        press(&mut og, Action::Y);
        assert_eq!(og.plan.members[other].weapons[0], og.plan.members[me].weapons[0], "Y pastes it");
        press(&mut og, Action::Confirm);
        assert_eq!((og.member, og.kit_pop), (other, None), "A: EDIT makes him the man kitted");
        // A loadout's header dragged onto a face copies the whole kit too
        og.plan.members[other].weapons[0] = "pw_b.wpn".to_string();
        og.gear_drop(&dnd::Payload::Loadout(me), &dnd::Target::Cell { team: 1, place: 1 });
        assert_eq!(og.plan.members[other].weapons[0], og.plan.members[me].weapons[0]);
    }

    #[test]
    fn the_picker_gives_the_selected_tile_and_one_man_can_be_picked() {
        let (_d, mut og) = gear();
        og.sync_tab();
        // pw_a is equipped; the tile lit is pw_b
        let tiles = og.tiles(0);
        og.gf.zone = GearZone::Tiles;
        og.gf.tile = tiles.iter().position(|t| t.file == "pw_b.wpn").unwrap();
        press(&mut og, Action::X);
        let blue: Vec<&str> = rp::team_members(&og.plan, 0).into_iter().skip(1).map(|m| og.plan.members[m].weapons[0].as_str()).collect();
        assert_eq!(blue, ["pw_b.wpn", "pw_b.wpn"], "X on a tile gives that tile");
        assert_eq!(og.plan.members[og.member].weapons[0], "pw_b.wpn", "a weapon he had not is his too");
        // The tile menu's one-man give: the strip takes the pick, A on a face gives it to him
        let n = og.tile_menu_items(og.gf.tile).iter().position(|i| i.label == "Give to one man").expect("the one-man give");
        og.open_tile_menu(og.gf.tile, Pos2::ZERO);
        og.tile_menu_pick(n);
        assert_eq!(og.gf.zone, GearZone::Bar);
        let d = rp::team_members(&og.plan, 1)[0];
        og.gf.cell = focus::cell_at(1, 0, og.team_size);
        press(&mut og, Action::Confirm);
        assert_eq!(og.plan.members[d].weapons[0], "pw_b.wpn");
        assert!(og.kit_pop.is_none() && og.give_pick.is_none(), "a give, not his kit's popover");
    }

    #[test]
    fn a_loadout_slot_dropped_on_itself_keeps_the_plans_numbers() {
        let (_d, mut og) = gear();
        og.sync_tab();
        let me = og.member;
        og.plan.members[me].magazines[0] = 9;
        og.gear_drop(&dnd::Payload::Slot { slot: 0, file: "pw_a.wpn".to_string() }, &dnd::Target::Slot(0));
        assert_eq!(og.plan.members[me].magazines[0], 9, "no re-equip");
    }

    #[test]
    fn the_popover_and_the_header_drag_copy_the_kit_as_it_is() {
        let (_d, mut og) = gear();
        og.sync_tab();
        let me = og.member;
        og.plan.members[me].equipment = vec![("u1.eq".to_string(), 1), ("ex_frag.eq".to_string(), 2), ("none.eq".to_string(), 1)];
        og.open_kit_pop(me);
        press(&mut og, Action::X);
        press(&mut og, Action::Back);
        let other = rp::team_members(&og.plan, 1)[1];
        og.open_kit_pop(other);
        press(&mut og, Action::Y);
        assert_eq!(og.plan.members[other].equipment[1], ("ex_frag.eq".to_string(), 2), "two grenades as he had, not the list's three");
        press(&mut og, Action::Back);
        // A rifle in his pistol slot: the header drag refuses it as a paste would
        og.plan.members[me].weapons[1] = "pw_b.wpn".to_string();
        let before = og.plan.members[other].clone();
        og.gear_drop(&dnd::Payload::Loadout(me), &dnd::Target::Cell { team: 1, place: 1 });
        assert_eq!(og.plan.members[other], before);
        assert!(og.note.as_deref().is_some_and(|n| n.contains("not copied")), "{:?}", og.note);
    }

    #[test]
    fn copy_to_all_names_the_men_who_could_not_take_it() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.auto_kit = true;
        og.plan.members[0].weapons[0] = "mod_rifle.wpn".to_string();
        og.auto_kit_pick(2);
        assert_eq!(og.note.as_deref(), Some("A's kit given to 0 men; B, C, D, E could not take it"));
    }

    #[test]
    fn unstarring_the_last_favourite_moves_the_focus_and_the_uniform_says_how_to_turn() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.favs.kits.insert(tile_key(0, "pw_b.wpn"));
        og.set_gear_favs(true);
        og.gf.zone = GearZone::Tiles;
        og.gf.tile = 0;
        let t = og.tiles(0)[0].clone();
        og.toggle_star(&tile_key(0, &t.file), &t.label);
        assert!(og.tiles(0).is_empty());
        assert_ne!(og.gf.zone, GearZone::Tiles, "no tile left to ring");
        og.gf.slot = UNIFORM;
        og.sync_tab();
        og.gf.zone = GearZone::Tiles;
        assert!(og.strip_prompts(Page::Gear).iter().any(|(_, w)| *w == "Turn"), "{:?}", og.strip_prompts(Page::Gear));
    }

    #[cfg(unix)]
    #[test]
    fn a_hung_shot_job_is_stopped_and_the_next_starts_and_none_outlives_gear() {
        use std::os::unix::fs::PermissionsExt;
        let (d, mut og) = gear();
        // A stand-in rrlab that hangs, with a child of its own; its process and the child's ids noted
        let pids = d.path().join("pids.txt");
        let tool = d.path().join("rrlab");
        std::fs::write(&tool, format!("#!/bin/sh\nsleep 300 &\necho \"$$ $!\" >> {}\nwait\n", pids.display())).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        og.set_shot_tool(&tool, d.path(), Some(d.path()));
        og.shot_limit = std::time::Duration::from_millis(300);
        og.cat.uniforms.push(Item { token: "u2.eq".to_string(), file: "u2.eq".to_string(), count: 1, ..Item::default() });
        og.gf.slot = UNIFORM;
        og.sync_tab();
        let tiles = og.tiles(UNIFORM);
        og.pump_shots(&tiles);
        let first = og.shot_job.as_ref().map(|j| j.0.clone()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(600));
        og.pump_shots(&tiles);
        let second = og.shot_job.as_ref().map(|j| j.0.clone()).unwrap();
        assert_ne!(first, second, "the hung one was stopped, the next began");
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(og);
        std::thread::sleep(std::time::Duration::from_millis(300));
        let alive = |pid: &str| std::path::Path::new(&format!("/proc/{pid}")).exists() && !std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default().contains(") Z ");
        for line in std::fs::read_to_string(&pids).unwrap().lines() {
            for pid in line.split_whitespace() {
                assert!(!alive(pid), "process {pid} outlived GEAR");
            }
        }
    }

    #[test]
    fn a_slot_names_its_give_menu_and_a_right_click_opens_it() {
        let (_d, mut og) = gear();
        og.sync_tab();
        og.gf.zone = GearZone::Slots;
        assert!(og.strip_prompts(Page::Gear).iter().any(|(_, w)| *w == "Give menu"), "A held on a slot: the give menu");
        og.right_click_slot(1);
        assert!(og.give.is_some());
        assert_eq!((og.gf.zone, og.gf.slot), (GearZone::Slots, 1), "for the slot clicked");
    }

    #[test]
    fn auto_kit_shows_only_when_on_and_runs_each_way_from_its_menu() {
        let (d, mut og) = gear();
        og.sync_tab();
        og.gf.zone = GearZone::Slots;
        assert!(!shape(&og).1.auto_kit, "off: GEAR as the game has it");
        press(&mut og, Action::Move(Dir::Up));
        assert_eq!(og.gf.zone, GearZone::Slots);
        og.auto_kit = true;
        press(&mut og, Action::Move(Dir::Up));
        assert_eq!(og.gf.zone, GearZone::AutoKit);
        press(&mut og, Action::Confirm);
        assert!(og.auto_kit_menu, "A opens AUTO KIT's menu");
        let words: Vec<String> = og.auto_kit_items().iter().map(|i| i.label.split('\t').next().unwrap().to_string()).collect();
        assert_eq!(words, ["From the mission's plan", "By specialty", "Copy A to all"]);
        // No plan's men and no kit source: those two cannot be picked
        og.header.kit_type = None;
        og.header.campaign_kits = None;
        let on: Vec<bool> = og.auto_kit_items().iter().map(|i| i.enabled).collect();
        assert_eq!(on, [false, false, true]);
        // Copy A to all
        og.auto_kit_pick(2);
        assert!(!og.auto_kit_menu);
        assert!(og.plan.members.iter().all(|m| m.weapons[0] == "pw_a.wpn"));
        assert_eq!(og.note.as_deref(), Some("A's kit given to 4 men"));
        // By specialty for a custom Hostage Rescue: the Assault kit is there, the Sniper's and the Recon's are not
        og.header.kit_type = Some("hrc".to_string());
        std::fs::create_dir_all(d.path().join("data/kit")).unwrap();
        std::fs::write(d.path().join("data/kit/dk_custom_HRC_assault.kit"), "\"TEAM MEMBER\"\n\"Assault\"\n\"NONE\"\n\"NONE\"\n\"Primary\" \"pw_b.wpn\" 3\n\"Secondary\" \"sw_a.wpn\" 2\n\"team_hrt\"\n0\n3\n\"u1.eq\" 1\n\"ex_frag.eq\" 3\n\"none.eq\" 1\n").unwrap();
        og.auto_kit_pick(1);
        let got: Vec<&str> = og.plan.members.iter().map(|m| m.weapons[0].as_str()).collect();
        assert_eq!(got, ["pw_b.wpn", "pw_b.wpn", "pw_a.wpn", "pw_a.wpn", "pw_a.wpn"], "the two Assault men take theirs; the others keep theirs");
        assert_eq!(og.note.as_deref(), Some("Default kits given to 2 men; missing: dk_custom_HRC_sniper.kit, dk_custom_HRC_recon.kit"));
        // From the plan: the plan's man D has pw_b
        let mut d_plan = og.plan.members[3].clone();
        d_plan.weapons[0] = "pw_b.wpn".to_string();
        og.set_auto_source(vec![d_plan], None, None);
        assert!(og.auto_kit_items()[0].enabled);
        og.auto_kit_pick(0);
        assert_eq!(og.plan.members[3].weapons[0], "pw_b.wpn");
        assert_eq!(og.note.as_deref(), Some("The plan's kits given to 1 man"));
    }

    #[cfg(unix)]
    #[test]
    fn the_uniform_slot_asks_rrlab_for_shots_one_uniform_at_a_time() {
        use std::os::unix::fs::PermissionsExt;
        let (d, mut og) = gear();
        // A stand-in rrlab: notes the uniform it was asked for and writes its eight files
        let log = d.path().join("asked.txt");
        let tool = d.path().join("rrlab");
        let args = d.path().join("args.txt");
        std::fs::write(&tool, format!("#!/bin/sh\necho \"$*\" > {args}\nname=$2; out=$4; st=\"\"; while [ $# -gt 0 ]; do [ \"$1\" = --stamp ] && st=$2; shift; done\necho \"$name\" >> {log}\nfor a in 0 45 90 135 180 225 270 315; do : > \"$out/${{name}}_$a.png\"; done\nprintf %s \"$st\" > \"$out/$name.stamp\"\n", args = args.display(), log = log.display())).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        og.set_shot_tool(&d.path().join("missing"), d.path(), Some(d.path()));
        assert!(og.shot_tool.is_none(), "no rrlab: no shots");
        og.shot_checked = false;
        og.set_shot_tool(&tool, d.path(), Some(d.path()));
        let dir = og.shot_tool.as_ref().unwrap().dir.clone();
        assert!(dir.starts_with(d.path().join("rogue-reborn/uniform-shots")));
        std::fs::create_dir_all(&dir).unwrap();
        // Not asked for until the UNIFORM slot opens
        og.pump_shots(&[]);
        assert!(og.shot_job.is_none());
        og.gf.slot = UNIFORM;
        og.sync_tab();
        let tiles = og.tiles(UNIFORM);
        og.pump_shots(&tiles);
        let name = &og.shot_job.as_ref().expect("one rrlab at work").0;
        assert_eq!(name, "u1");
        for _ in 0..200 {
            og.pump_shots(&tiles);
            if og.shot_job.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(uniform::shots_made(&dir, "u1"));
        // rrlab draws from GEAR's own data view and is told the model's stamp
        let said = std::fs::read_to_string(&args).unwrap();
        assert!(said.contains("--root ") && said.contains("--stamp "), "{said}");
        // Made once: never asked again
        og.shots_asked = false;
        og.pump_shots(&tiles);
        og.pump_shots(&tiles);
        assert!(og.shot_job.is_none());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "u1\n");
    }

    #[test]
    fn a_d_and_the_right_stick_step_eight_angles() {
        let (_d, mut og) = gear();
        og.gf.slot = UNIFORM;
        og.sync_tab();
        assert_eq!(og.uni_angle, 0);
        press(&mut og, Action::Turn(1));
        assert_eq!(og.uni_angle, 1);
        for _ in 0..7 {
            press(&mut og, Action::Turn(1));
        }
        assert_eq!(og.uni_angle, 0, "eight steps: round");
        press(&mut og, Action::Turn(-1));
        assert_eq!(og.uni_angle, 7);
        // A, D and the right stick come as Turn from the keys and the pad
        assert_eq!(super::super::input::key_actions(&[egui::Event::Key { key: egui::Key::D, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]), vec![Action::Turn(1)]);
        // Off the UNIFORM slot nothing turns
        og.gf.slot = 0;
        og.sync_tab();
        press(&mut og, Action::Turn(1));
        assert_eq!(og.uni_angle, 7);
    }

    #[test]
    fn an_empty_roster_gives_nothing_and_says_nothing() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        weapons(&mut og);
        for a in [Action::GiveAll, Action::X, Action::Menu] {
            press(&mut og, a);
        }
        og.open_tile_menu(1, Pos2::ZERO);
        og.tile_menu_pick(2);
        og.gear_drop(&dnd::Payload::Item { slot: 0, file: "pw_a.wpn".to_string() }, &dnd::Target::Team(0));
        assert_eq!(og.note, None, "no man: nothing given, nothing said");
        assert!(og.plan.members.is_empty());
    }

    #[test]
    fn a_sort_keeps_the_weapon_lit_by_its_file() {
        let (_d, mut og) = gear();
        og.entries[0][0].name = "Mid".to_string();
        og.entries[0][1].name = "Zed".to_string();
        og.entries[0][2].name = "Abe".to_string();
        og.sync_tab();
        og.gf.tile = og.tiles(0).iter().position(|t| t.file == "pw_a.wpn").unwrap();
        og.set_gear_sort(GearSort::Name);
        assert_eq!(og.tiles(0)[og.gf.tile].file, "pw_a.wpn", "Zed is last by name and still the one lit");
    }
}
