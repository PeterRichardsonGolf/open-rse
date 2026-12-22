//! OPTIONS > CROSSHAIR (PLAN-launcher-crosshair, pass 2): the category tabs STOCK, BLACK OPS, KENNEY and CUSTOM over the
//! chosen category's body in the picker column, and on the right the stage: the shown set's sight drawn by the
//! engine's own rule at the size it has in the game's window, with an x4 loupe, a caption saying whether it is in use
//! or only shown, and a strip of every sight of the set. Focus (pad, keys) or the pointer on a set shows it on the
//! stage and saves nothing; A or a click uses it (written to rr's config at once, as before). Y goes back to Stock;
//! LT and RT step the categories; B goes back where OPTIONS was opened from. KENNEY fills the pack's shapes from their
//! vectors at each sight's own size, with an outline, sorted by family, and bakes the set for the game's window (again
//! when the window or the HUD's size changes); CUSTOM is a "coming" state until the maker is built.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use super::super::crosshair::{self, Category, Family, CATEGORIES};
use super::super::crosshair_layout::{self as xl, Body};
use super::super::draw::Ink;
use super::super::focus::{Action, Dir};
use super::super::input;
use super::super::kenney::{self, Entry, Source};
use super::super::prompts::{self, Glyphs};
use super::super::tokens::{ACCENT, BODY, DIM, FOCUS, HOVER, LINE, MENU_EDGE, PANEL, RADIUS, RAISED, SELECTED, TEXT};
use crate::reticle::{self, Reticle, Style};

use super::custom_page::{self, MOut};
#[cfg(test)]
use super::custom_page::SIX_KEPT;

/// Where the ring is in the crosshair's column: the picker, or the stage's sight strip
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum XZone {
    #[default]
    Picker,
    Strip,
}

/// What the stage can show: a set by name, a Kenney shape (by its place in the shapes) before it is written, a kept
/// custom crosshair (by its place), or the maker's
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Set(String),
    Shape(usize),
    Custom(usize),
    Edit,
}

/// The page's own state; made again each time OPTIONS is entered
#[derive(Debug, Default)]
pub struct State {
    pub cat: Category,
    pub zone: XZone,
    /// BLACK OPS: the family row and its chip with the ring
    pub row: usize,
    pub chip: usize,
    /// KENNEY: the row with the ring (0 SIZE, 1 COLOUR, 2 OUTLINE, 3 EACH SIGHT'S OWN SIZE, 4 SPREAD MARKERS, then
    /// `FAMILY_ROW` and `GRID_ROW`), the family shown (0 all) and the shape (its place among those shown)
    pub kenney_row: usize,
    pub family: usize,
    pub shape: usize,
    /// The sight on the stage (its place in the set's list)
    pub tile: usize,
    /// How far the picker and the shapes are scrolled (points; lines)
    pub scroll: f32,
    pub grid_row: usize,
    /// What the pointer is over this frame
    pub hover: Option<Target>,
    /// The ring was put on the set in use (done once each time the page is entered)
    pub entered: bool,
    /// CUSTOM: the row with the ring (the kept crosshairs, then NEW CROSSHAIR), the maker when open, the kept
    /// crosshairs (read once), what CUSTOM says (six kept), a share code to put on the clipboard
    pub custom_row: usize,
    pub maker: Option<custom_page::Maker>,
    pub slots: Option<Vec<crosshair::custom::Slot>>,
    pub custom_note: Option<String>,
    pub copy: Option<String>,
    /// The colours offered (read once)
    pub palette: Option<Vec<(String, [u8; 3])>>,
    /// The stage's background (a view of `crosshair_frames::VIEWS`)
    pub background: usize,
    /// The set rr's settings name that the install no longer has
    pub missing: Option<String>,
    /// The Kenney set was checked against the game's window (once each time the page is entered)
    pub baked: bool,
    /// Read once each time the page is entered: the sets of BLACK OPS, the Kenney shapes, the player weapons (each its
    /// reticle's name, its shown name and its spread numbers), and each set's reticle list
    pub sets: Option<Vec<String>>,
    pub shapes: Option<Vec<Entry>>,
    pub weapons: Option<Vec<(String, String, crate::sim::aim::Gun)>>,
    pub lists: HashMap<String, Option<String>>,
    /// Where the last frame drew each chip (its set) and each sight tile
    pub chip_rects: Vec<(String, Rect)>,
    pub tile_rects: Vec<Rect>,
}

/// What an action on the crosshair asks of the launcher
#[derive(Clone, Debug, PartialEq)]
pub enum XOut {
    Stay,
    /// Left past the column's left edge: the ring goes back to the groups
    Leave,
    Back,
    Use(Target),
    /// Y: back to Stock
    Reset,
    /// A KENNEY control stepped (its row, up or down, round from the last to the first)
    Kenney(usize, bool, bool),
    /// A KENNEY control set to a value by a click
    KenneySet(usize, usize),
    Category(Category),
    Tile(usize),
    /// CUSTOM: the maker opened on a kept crosshair, or on a new one; its menu opened on a kept one
    OpenMaker(Option<usize>),
    MakerMenu(usize),
    Maker(MOut),
    Background,
}

/// KENNEY's rows after its controls: the families' chips, then the shapes
pub const FAMILY_ROW: usize = xl::CONTROLS;
pub const GRID_ROW: usize = xl::CONTROLS + 1;

/// What the actions read: BLACK OPS' families, the shapes shown (their places in all the shapes), KENNEY's controls'
/// values now and how many each has (the families' chips last), the stage's sights' count
pub struct Model<'a> {
    pub families: &'a [Family],
    pub visible: &'a [usize],
    pub kenney: [(usize, usize); GRID_ROW],
    pub sights: usize,
    /// The kept custom crosshairs
    pub kept: usize,
}

/// The action `a` with the ring in the crosshair's column
pub fn act(st: &mut State, a: Action, m: &Model) -> XOut {
    let per = xl::KENNEY_PER_ROW;
    let shapes = m.visible.len();
    let on_kept = st.cat == Category::Custom && st.zone == XZone::Picker && st.custom_row < m.kept;
    match a {
        Action::Back => return XOut::Back,
        Action::Y if on_kept => return XOut::MakerMenu(st.custom_row),
        Action::X if on_kept => return XOut::OpenMaker(Some(st.custom_row)),
        Action::X => return XOut::Background,
        Action::Y => return XOut::Reset,
        Action::LT | Action::RT => {
            let at = CATEGORIES.iter().position(|c| *c == st.cat).unwrap_or(0);
            let to = if a == Action::LT { at.saturating_sub(1) } else { (at + 1).min(CATEGORIES.len() - 1) };
            if to != at {
                return XOut::Category(CATEGORIES[to]);
            }
            return XOut::Stay;
        }
        _ => {}
    }
    if st.zone == XZone::Strip {
        match a {
            Action::Move(Dir::Left) if st.tile > 0 => st.tile -= 1,
            Action::Move(Dir::Left | Dir::Up) => st.zone = XZone::Picker,
            Action::Move(Dir::Right) => st.tile = (st.tile + 1).min(m.sights.saturating_sub(1)),
            _ => {}
        }
        return XOut::Stay;
    }
    let to_strip = |st: &mut State| {
        st.zone = XZone::Strip;
        XOut::Stay
    };
    match st.cat {
        Category::Stock => match a {
            Action::Move(Dir::Left) => XOut::Leave,
            Action::Move(Dir::Right) => to_strip(st),
            Action::Confirm => XOut::Use(Target::Set(crosshair::STOCK.to_string())),
            _ => XOut::Stay,
        },
        Category::Custom => {
            st.custom_row = st.custom_row.min(m.kept);
            match a {
                Action::Move(Dir::Up) => st.custom_row = st.custom_row.saturating_sub(1),
                Action::Move(Dir::Down) => st.custom_row = (st.custom_row + 1).min(m.kept),
                Action::Move(Dir::Left) => return XOut::Leave,
                Action::Move(Dir::Right) => return to_strip(st),
                Action::Confirm if st.custom_row < m.kept => return XOut::Use(Target::Custom(st.custom_row)),
                Action::Confirm => return XOut::OpenMaker(None),
                _ => {}
            }
            XOut::Stay
        }
        Category::BlackOps => {
            let n = m.families.len();
            if n == 0 {
                return match a {
                    Action::Move(Dir::Left) => XOut::Leave,
                    Action::Move(Dir::Right) => to_strip(st),
                    _ => XOut::Stay,
                };
            }
            st.row = st.row.min(n - 1);
            let chips = m.families[st.row].variants.len();
            st.chip = st.chip.min(chips.saturating_sub(1));
            match a {
                Action::Move(Dir::Up) => st.row = st.row.saturating_sub(1),
                Action::Move(Dir::Down) => st.row = (st.row + 1).min(n - 1),
                Action::Move(Dir::Left) if st.chip > 0 => st.chip -= 1,
                Action::Move(Dir::Left) => return XOut::Leave,
                Action::Move(Dir::Right) if st.chip + 1 < chips => st.chip += 1,
                Action::Move(Dir::Right) => return to_strip(st),
                Action::Confirm => return XOut::Use(Target::Set(m.families[st.row].variants[st.chip].1.clone())),
                _ => {}
            }
            let chips = m.families[st.row].variants.len();
            st.chip = st.chip.min(chips.saturating_sub(1));
            XOut::Stay
        }
        Category::Kenney if st.kenney_row < GRID_ROW => {
            let r = st.kenney_row;
            match a {
                Action::Move(Dir::Up) => st.kenney_row = r.saturating_sub(1),
                Action::Move(Dir::Down) if r < FAMILY_ROW || shapes > 0 => {
                    st.kenney_row = r + 1;
                    st.shape = st.shape.min(shapes.saturating_sub(1));
                }
                Action::Move(Dir::Left) if m.kenney[r].0 == 0 => return XOut::Leave,
                Action::Move(Dir::Left) => return XOut::Kenney(r, false, false),
                Action::Move(Dir::Right) => return XOut::Kenney(r, true, false),
                Action::Confirm => return XOut::Kenney(r, true, true),
                _ => {}
            }
            XOut::Stay
        }
        Category::Kenney => {
            let i = st.shape;
            match a {
                Action::Move(Dir::Left) if i % per == 0 => return XOut::Leave,
                Action::Move(Dir::Left) => st.shape -= 1,
                Action::Move(Dir::Right) if i % per == per - 1 || i + 1 >= shapes => return to_strip(st),
                Action::Move(Dir::Right) => st.shape += 1,
                Action::Move(Dir::Up) if i < per => st.kenney_row = FAMILY_ROW,
                Action::Move(Dir::Up) => st.shape -= per,
                Action::Move(Dir::Down) if i + per < shapes => st.shape += per,
                Action::Confirm if i < shapes => return XOut::Use(Target::Shape(m.visible[i])),
                _ => {}
            }
            XOut::Stay
        }
    }
}

/// The target the ring is on in the picker (what the stage previews while the column has the ring)
fn ring_target(st: &State, m: &Model) -> Option<Target> {
    if st.zone != XZone::Picker {
        return None;
    }
    match st.cat {
        Category::Stock => Some(Target::Set(crosshair::STOCK.to_string())),
        Category::BlackOps => m.families.get(st.row).and_then(|f| f.variants.get(st.chip)).map(|(_, set)| Target::Set(set.clone())),
        Category::Kenney if st.kenney_row == GRID_ROW && st.shape < m.visible.len() => Some(Target::Shape(m.visible[st.shape])),
        Category::Custom if st.maker.is_some() => Some(Target::Edit),
        Category::Custom if st.custom_row < m.kept => Some(Target::Custom(st.custom_row)),
        _ => None,
    }
}

/// A sight of the set on the stage: its reticle, the name the list shows for it, the line under its tile, and its
/// spread at rest in the game's pixels
#[derive(Clone, Debug)]
pub struct Sight {
    pub reticle: Reticle,
    pub shown: String,
    pub line: String,
    pub spread: f32,
}

/// The page's words (the launcher's own)
const LEAD: &str = "What every sight shows, from the next mission on";
const CATEGORY: &str = "Category";
const IN_USE: &str = "IN USE";
const PREVIEW: &str = "PREVIEW";
const USE_IT: &str = "Use it";
const STRIP_TITLE: &str = "Every sight in this set: 1:1, or smaller where marked";
const STOCK_LINE: &str = "The reticles in the game's data, as installed";
const STOCK_NOTE: &str = "Stock is what the installed game draws with no set chosen.";
const STOCK_BACK: &str = "Y from anywhere on this page comes back to Stock.";
const KENNEY_LABELS: [&str; xl::CONTROLS] = ["SIZE", "COLOUR", "OUTLINE", "EACH SIGHT'S OWN SIZE", "SPREAD MARKERS"];
const MARKER_WORDS: [&str; 2] = ["OFF", "ON"];
const ALL_WORD: &str = "ALL";
const KENNEY_AGAIN: &str = "Changes apply at once: the set is written again for the next mission.";
const CUSTOM_KEYS: &str = "A uses the crosshair; X edits it; Y renames, copies or deletes it.";
const NO_SHAPES: &str = "No shapes found. Put the pack's PNG files in";
const LOUPE_WORD: &str = "X4";
const BACKGROUND: &str = "Background";
const FRAMES_COMING: &str = " Making the game frames ...";

/// Word sizes (the game's font) and body sizes (egui's), and sizes in units: the title's, a tab's, a row's name, a
/// chip's, the caption's set name and tag, a control's; Noto's line sizes; the chips' padding, the tag's inset and
/// height, the KENNEY controls' label room, swatch and gap, the loupe's mat, the sight tiles' well and inset, the
/// chosen part's accent foot and the in-use square on a tab
const TAB_TEXT: u32 = 16;
const NAME_TEXT: u32 = 16;
const CHIP_TEXT: u32 = 12;
const CAPTION_TEXT: u32 = 16;
const TAG_TEXT: u32 = 12;
const SMALL_TAG: u32 = 10;
const NOTE_TEXT: f32 = 14.0;
const LEAD_TEXT: f32 = 15.0;
const TILE_NAME: f32 = 13.0;
const TILE_LINE: f32 = 12.0;
const CHIP_PAD: f32 = 10.0;
const TAG_PAD: f32 = 8.0;
const TAG_H: f32 = 22.0;
const LABEL_W: f32 = 160.0;
const SWATCH: f32 = 16.0;
const SEG_PAD: f32 = 12.0;
const SEG_GAP: f32 = 4.0;
const MAT: f32 = 2.0;
const WELL: f32 = 100.0;
const WELL_IN: f32 = 4.0;
const FOOT: f32 = 3.0;
const SQUARE: f32 = 8.0;
const GAP: f32 = 12.0;
const LOUPE_ZOOM: f32 = 4.0;
/// A shape's picture in its grid tile
const THUMB_SHAPE: f32 = 56.0;
/// The loupe's and the tags' dark (`crosshair-1.png`)
const DARK: Color32 = Color32::from_rgb(10, 12, 14);

impl super::Launcher {
    /// The BLACK OPS sets: the install's `rets/`, then any of our user folder's that is not the launcher's own two
    pub(super) fn read_crosshair_sets(&self) -> Vec<String> {
        let mine = |n: &String| n != crosshair::SET && n != crosshair::CUSTOM_SET;
        let mut out: Vec<String> = crate::gamedata::reticle_sets(&self.root).into_iter().filter(mine).collect();
        for n in self.user.as_deref().map(crate::gamedata::reticle_sets).unwrap_or_default().into_iter().filter(mine) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
        out
    }

    fn shapes_folder(&self) -> PathBuf {
        crosshair::shapes_dir(&self.rr.parent().unwrap_or(Path::new(".")).join("addons"))
    }

    /// The player weapons of the install's kit lists in name order (primary `pw_` then secondary `sw_`, each file once)
    fn read_crosshair_weapons(&self) -> Vec<(String, String, crate::sim::aim::Gun)> {
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        for (which, prefix) in [(0, "pw_"), (1, "sw_")] {
            let mut here: Vec<(String, PathBuf)> = Vec::new();
            for root in self.dp.kit_roots(which) {
                for e in std::fs::read_dir(root.join("kit")).into_iter().flatten().flatten() {
                    let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                    if name.starts_with(prefix) && name.ends_with(".wpn") && !here.iter().any(|(n, _)| *n == name) {
                        here.push((name, e.path()));
                    }
                }
            }
            here.sort();
            files.extend(here);
        }
        files.into_iter().filter_map(|(_, f)| crate::weapon::read(&f).ok()).map(|w| (w.reticle.clone(), self.word(&w.id), w.gun.unwrap_or(crate::sim::aim::MP5K))).collect()
    }

    /// The folders a set's own data may be in: the install's `rets/`, then the user's folder (par+: launcher_options)
    pub(super) fn set_data_dirs(&self, set: &str) -> Vec<PathBuf> {
        [Some(self.root.clone()), self.user.clone()].into_iter().flatten().map(|r| r.join("rets").join(set).join("data")).filter(|d| d.is_dir()).collect()
    }

    /// The reticle list a set draws with: its own, else the install's (Stock's)
    pub(super) fn set_list(&mut self, set: &str) -> Option<String> {
        if let Some(t) = self.xpage.lists.get(set) {
            return t.clone();
        }
        let own = (set != crosshair::STOCK).then(|| self.set_data_dirs(set)).unwrap_or_default().into_iter().find_map(|d| std::fs::read(d.join("kit").join("reticules.txt")).ok());
        let text = own.or_else(|| self.dp.find("kit/reticules.txt").and_then(|p| std::fs::read(p).ok())).map(|b| String::from_utf8_lossy(&b).into_owned());
        self.xpage.lists.insert(set.to_string(), text.clone());
        text
    }

    /// The sights of a set, each with its shown name, its weapons' line and its spread at rest in a game window
    /// `view_h` high at the field of view `fov`
    fn sights_of(&mut self, text: &str, view_h: f32, fov: f32) -> Vec<Sight> {
        if self.xpage.weapons.is_none() {
            self.xpage.weapons = Some(self.read_crosshair_weapons());
        }
        let list = reticle::parse(text).unwrap_or_default();
        let shown = reticle::shown_names(text);
        let weapons = self.xpage.weapons.clone().unwrap_or_default();
        let named: Vec<(String, String)> = weapons.iter().map(|(r, n, _)| (r.clone(), n.clone())).collect();
        let each = crosshair::sight_weapons(&list, &named);
        list.into_iter()
            .zip(each)
            .map(|(r, ws)| {
                let spread = if r.name == "grenade" { 0.0 } else { weapons.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(&r.name)).map_or(0.0, |(_, _, g)| crosshair::rest_spread(g, fov, view_h)) };
                let name = shown.iter().find(|(k, _)| *k == r.name).map_or_else(|| r.name.clone(), |(_, s)| s.clone());
                Sight { line: crosshair::weapon_line(&r, &ws), shown: name, reticle: r, spread }
            })
            .collect()
    }

    /// The sights of `set` at the game's window the stage is for
    pub(super) fn stage_sights(&mut self, set: &str) -> Vec<Sight> {
        let (_, h) = self.game_window();
        let fov = self.rr_number("fov").unwrap_or(crate::fov::DEFAULT_FOV);
        self.set_list(set).map(|t| self.sights_of(&t, h, fov)).unwrap_or_default()
    }

    /// A number of rr's config
    fn rr_number(&self, name: &str) -> Option<f32> {
        crate::config::saved_value(&self.config, name).and_then(|v| v.parse().ok()).filter(|v: &f32| v.is_finite())
    }

    /// The game's window the stage draws for, in pixels: the screen the launcher is on (the game starts fullscreen on
    /// it), else the launcher's own window
    fn game_window(&self) -> (f32, f32) {
        self.xwindow
    }

    /// Whether the set in use is not Stock
    pub(super) fn crosshair_changed(&self) -> bool {
        self.reticle_set != crosshair::STOCK
    }

    /// The model the actions read now: BLACK OPS' families and the Kenney shapes shown
    fn crosshair_model(&mut self) -> (Vec<Family>, Vec<usize>) {
        if self.xpage.sets.is_none() {
            self.xpage.sets = Some(self.read_crosshair_sets());
        }
        let fams = crosshair::families(self.xpage.sets.as_deref().unwrap_or(&[]));
        (fams, self.visible_shapes())
    }

    /// The Kenney shapes: a `shapes.txt` in the shapes' folder beside rr, else the vectors kept with the launcher, else the PNGs there
    fn kenney_shapes(&mut self) -> &[Entry] {
        if self.xpage.shapes.is_none() {
            self.xpage.shapes = Some(kenney::load(&self.shapes_folder()));
        }
        self.xpage.shapes.as_deref().unwrap_or(&[])
    }

    /// The families' chips: ALL, then each family when the shapes have families
    fn kenney_families(&mut self) -> Vec<Option<kenney::Fam>> {
        let any = self.kenney_shapes().iter().any(|e| e.family.is_some());
        std::iter::once(None).chain(kenney::FAMILIES.into_iter().map(Some).filter(|_| any)).collect()
    }

    /// The shapes the chosen family shows, by their places in all the shapes
    pub(super) fn visible_shapes(&mut self) -> Vec<usize> {
        let fam = self.kenney_families().get(self.xpage.family).copied().flatten();
        self.kenney_shapes().iter().enumerate().filter(|(_, e)| fam.is_none() || e.family == fam).map(|(i, _)| i).collect()
    }

    /// The ring put on the set in use, once each time the page is entered (or on the set a headless picture asked for)
    pub(super) fn crosshair_enter(&mut self) {
        if self.xpage.entered {
            return;
        }
        self.xpage.entered = true;
        let (fams, visible) = self.crosshair_model();
        let on = self.focus_set.clone().unwrap_or_else(|| self.reticle_set.clone());
        // A headless picture may ask for a Kenney shape before it is used (`Kenney:<shape>`), or CUSTOM with crosshairs
        // made for it in memory only (`Custom:list`, `Custom:maker`, `Custom:colour`: the maker on COLOUR, its keys open)
        if let Some(which) = on.strip_prefix(&format!("{}:", crosshair::CUSTOM_SET)).map(str::to_string) {
            self.custom_proof(&which);
            return;
        }
        let (on, asked) = match on.split_once(':') {
            Some((k, name)) if k == crosshair::SET => (crosshair::SET.to_string(), Some(name.to_string())),
            _ => (on, None),
        };
        self.xpage.cat = crosshair::category(&on);
        // A set rr's settings name that the install no longer has: rr draws Stock, and so does the page
        if self.xpage.cat == Category::BlackOps && !fams.iter().any(|f| f.variants.iter().any(|(_, s)| *s == on)) {
            self.xpage.missing = Some(on.clone());
            self.xpage.cat = Category::Stock;
        }
        if self.xpage.cat == Category::Custom {
            let used = self.user.as_deref().and_then(crosshair::kept_custom);
            if let Some(k) = used.and_then(|m| self.custom_slots().iter().position(|s| s.model == m)) {
                self.xpage.custom_row = k;
            }
        }
        if let Some((r, c)) = fams.iter().enumerate().find_map(|(r, f)| f.variants.iter().position(|(_, s)| *s == on).map(|c| (r, c))) {
            self.xpage.row = r;
            self.xpage.chip = c;
        }
        if self.xpage.cat == Category::Kenney {
            let kept = asked.or_else(|| self.user.as_deref().and_then(crosshair::chosen_shape));
            let at = kept.and_then(|k| self.kenney_shapes().iter().position(|e| e.is(&k)));
            if let Some(i) = at.and_then(|i| visible.iter().position(|v| *v == i)) {
                self.xpage.kenney_row = GRID_ROW;
                self.xpage.shape = i;
            }
        }
    }

    /// The set the stage shows: the one under the pointer, else the one with the ring while the column has it, else
    /// the set in use (a Kenney shape not written yet shows as `Kenney:<file>`)
    pub(super) fn crosshair_shown(&mut self) -> Option<String> {
        Some(match self.crosshair_target() {
            Some(Target::Set(s)) => s,
            Some(Target::Shape(i)) => format!("{}:{}", crosshair::SET, self.kenney_shapes().get(i).map(|e| e.name.clone()).unwrap_or_default()),
            Some(Target::Custom(k)) => format!("{}:{k}", crosshair::CUSTOM_SET),
            Some(Target::Edit) => format!("{}:edit", crosshair::CUSTOM_SET),
            None => self.reticle_set.clone(),
        })
    }

    fn crosshair_target(&mut self) -> Option<Target> {
        if let Some(h) = self.xpage.hover.clone() {
            return Some(h);
        }
        if self.xpage.maker.is_some() {
            return Some(Target::Edit);
        }
        if self.opage.zone != super::options_page::Zone::Crosshair {
            return None;
        }
        let (fams, visible) = self.crosshair_model();
        let kept = self.custom_slots().len();
        let m = Model { families: &fams, visible: &visible, kenney: self.kenney_values(), sights: 0, kept };
        ring_target(&self.xpage, &m)
    }

    /// KENNEY's controls' values now and how many each has, the families' chips last
    pub(super) fn kenney_values(&mut self) -> [(usize, usize); GRID_ROW] {
        let fams = self.kenney_families().len();
        let palette = self.crosshair_palette();
        let colour = self.kenney_colour();
        [
            (self.shape_size, crosshair::SIZES.len()),
            (palette.iter().position(|(_, c)| *c == colour).unwrap_or(0), palette.len()),
            (self.shape_outline as usize, 2),
            (self.shape_own as usize, 2),
            (self.shape_markers as usize, 2),
            (self.xpage.family.min(fams - 1), fams),
        ]
    }

    /// The Kenney colour now: the one chosen, else the palette's first (Stock's)
    fn kenney_colour(&mut self) -> [u8; 3] {
        match self.shape_colour {
            Some(c) => c,
            None => self.crosshair_palette().first().map_or([255, 255, 255], |p| p.1),
        }
    }

    /// The Kenney choices now
    pub(super) fn kenney_look(&mut self) -> crosshair::Look {
        crosshair::Look {
            size: crosshair::SIZES[self.shape_size].1,
            colour: self.kenney_colour(),
            outline: self.shape_outline,
            own_size: self.shape_own,
            markers: self.shape_markers,
        }
    }

    /// What a Kenney set is baked for in the play window (none until its size is read)
    pub(super) fn kenney_bake(&self) -> Option<crosshair::Bake> {
        let (w, h) = self.game_window();
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let hud_scale = self.rr_number("hud_scale").unwrap_or(1.0);
        Some(crosshair::Bake { scale: crate::hud_layout::HudLayout::new(w, h, hud_scale).scale, outline: kenney::outline_px(h) })
    }

    /// Bakes the Kenney set in use again when it was made from vectors for another window or HUD size: the same shape
    /// and choices at the game's pixel size now
    pub(super) fn kenney_rebake(&mut self) {
        if self.reticle_set == crosshair::CUSTOM_SET {
            let (Some(user), Some(bake)) = (self.user.clone(), self.kenney_bake()) else { return };
            if crosshair::needs_custom_bake(&user, bake) {
                if let Some(m) = crosshair::kept_custom(&user) {
                    self.use_custom(&m);
                }
            }
            return;
        }
        if self.reticle_set != crosshair::SET {
            return;
        }
        let (Some(user), Some(bake)) = (self.user.clone(), self.kenney_bake()) else { return };
        if !crosshair::needs_bake(&user, bake) {
            return;
        }
        let (Some(look), Some(kept)) = (crosshair::kept_look(&user), crosshair::chosen_shape(&user)) else { return };
        let shape = self.kenney_shapes().iter().find(|e| e.is(&kept)).and_then(|e| match &e.source {
            Source::Vector(s) => Some(s.clone()),
            Source::Png(_) => None,
        });
        let (Some(shape), Some(list)) = (shape, self.set_list(crosshair::STOCK)) else { return };
        match crosshair::write_vector_set(&user, &list, &shape, &look, bake) {
            Ok(()) => self.textures.retain(|k, _| !k.contains(&format!("rets/{}/", crosshair::SET))),
            Err(e) => self.crosshair_note = Some(format!("Could not make the crosshair for this screen: {e:#}")),
        }
    }

    /// An action with the ring in the crosshair's column
    pub(super) fn crosshair_act(&mut self, a: Action) -> XOut {
        self.crosshair_enter();
        if self.xpage.maker.is_some() {
            let palette = self.crosshair_palette();
            let kept = self.custom_slots().len();
            let Some(m) = self.xpage.maker.as_mut() else { return XOut::Stay };
            return XOut::Maker(custom_page::maker_act(m, a, &palette, kept));
        }
        let (fams, visible) = self.crosshair_model();
        let shown = self.crosshair_shown().unwrap_or_default();
        // A shape or a custom crosshair not written yet has the install's sights
        let listed = if shown.contains(':') { crosshair::STOCK.to_string() } else { shown.clone() };
        let sights = self.stage_sights(&listed).len();
        let kept = self.custom_slots().len();
        self.xpage.custom_note = None;
        let m = Model { families: &fams, visible: &visible, kenney: self.kenney_values(), sights, kept };
        act(&mut self.xpage, a, &m)
    }

    /// Does what the crosshair asked; false when the page was left
    pub(super) fn crosshair_apply(&mut self, o: XOut) -> bool {
        match o {
            XOut::Stay => {}
            XOut::Leave => self.opage.zone = super::options_page::Zone::Groups,
            XOut::Back => {
                self.go_back();
                return false;
            }
            XOut::Use(Target::Set(s)) => self.choose_set(&s),
            XOut::Use(Target::Shape(i)) => {
                if let Some(e) = self.kenney_shapes().get(i).cloned() {
                    self.choose_shape(&e);
                }
            }
            XOut::Use(Target::Custom(k)) => {
                if let Some(s) = self.custom_slots().get(k).cloned() {
                    self.use_custom(&s.model);
                }
            }
            XOut::Use(Target::Edit) => return self.maker_apply(MOut::Use),
            XOut::OpenMaker(k) => self.open_maker(k),
            XOut::MakerMenu(k) => {
                self.open_maker(Some(k));
                if let Some(m) = self.xpage.maker.as_mut() {
                    m.menu = Some(0);
                }
            }
            XOut::Maker(o) => return self.maker_apply(o),
            XOut::Background => self.step_background(),
            XOut::Reset => {
                if self.crosshair_changed() {
                    self.choose_set(crosshair::STOCK);
                }
            }
            XOut::Kenney(row, up, round) => {
                let (now, n) = self.kenney_values()[row];
                let to = match (up, round) {
                    (true, true) => (now + 1) % n,
                    (true, false) => (now + 1).min(n - 1),
                    (false, _) => now.saturating_sub(1),
                };
                self.kenney_set(row, to);
            }
            XOut::KenneySet(row, to) => self.kenney_set(row, to),
            XOut::Category(c) => {
                self.xpage.cat = c;
                self.xpage.zone = XZone::Picker;
                self.xpage.row = 0;
                self.xpage.chip = 0;
                self.xpage.kenney_row = 0;
                self.xpage.family = 0;
                self.xpage.shape = 0;
                self.xpage.grid_row = 0;
                self.xpage.scroll = 0.0;
            }
            XOut::Tile(k) => self.xpage.tile = k,
        }
        true
    }

    fn kenney_set(&mut self, row: usize, to: usize) {
        match row {
            0 => self.shape_size = to.min(crosshair::SIZES.len() - 1),
            1 => {
                let palette = self.crosshair_palette();
                self.shape_colour = palette.get(to).or(palette.last()).map(|p| p.1);
            }
            2 => self.shape_outline = to > 0,
            3 => self.shape_own = to > 0,
            4 => self.shape_markers = to > 0,
            _ => {
                let fams = self.kenney_families().len();
                if to.min(fams - 1) != self.xpage.family {
                    self.xpage.family = to.min(fams - 1);
                    self.xpage.shape = 0;
                    self.xpage.grid_row = 0;
                }
                return;
            }
        }
        // A change of a choice writes the set in use again, with the same shape
        self.kenney_rewrite();
    }

    /// The Kenney set in use written again with the choices now (its shape kept)
    fn kenney_rewrite(&mut self) {
        if self.reticle_set != crosshair::SET {
            return;
        }
        let Some(kept) = self.user.as_deref().and_then(crosshair::chosen_shape) else { return };
        if let Some(e) = self.kenney_shapes().iter().find(|e| e.is(&kept)).cloned() {
            self.choose_shape(&e);
        }
    }

    /// What the foot says for the crosshair: the note (and whether it is a problem) and A's word
    pub(super) fn crosshair_foot(&mut self) -> (Option<(String, bool)>, &'static str) {
        let a_word = if self.xpage.cat == Category::Kenney && self.xpage.kenney_row < GRID_ROW { "Change" } else { "Use" };
        if let Some(n) = &self.crosshair_note {
            return (Some((format!("{n} {} stays in use.", crosshair::set_label(&self.reticle_set)), true)), a_word);
        }
        if let Some(m) = &self.xpage.maker {
            return (Some((self.maker_foot(m), m.note.is_some())), "Change");
        }
        if let Some(n) = &self.xpage.custom_note {
            return (Some((n.clone(), false)), a_word);
        }
        if let Some(gone) = self.xpage.missing.clone().filter(|g| *g == self.reticle_set) {
            return (Some((format!("{gone} is no longer in the install; Stock is used."), false)), a_word);
        }
        let shown = self.crosshair_shown().unwrap_or_default();
        let note = if shown != self.reticle_set {
            let set = self.prompt_set();
            let (a, b) = (prompts::word(set, Action::Confirm), prompts::word(set, Action::Back));
            format!("{} is shown, not used. {a} uses it; {b} or moving on keeps {}.", self.shown_label(&shown), crosshair::set_label(&self.reticle_set))
        } else if self.reticle_set == crosshair::SET {
            KENNEY_AGAIN.to_string()
        } else if self.xpage.cat == Category::Custom && self.xpage.custom_row < self.custom_slots().len() {
            CUSTOM_KEYS.to_string()
        } else if self.crosshair_changed() {
            "Stock is what the game ships with. Y goes back to it.".to_string()
        } else {
            "This is the crosshair the game ships with.".to_string()
        };
        (Some((note, false)), a_word)
    }

    /// A shown set's name: Stock, a Kenney shape by its file's stem, else the set's folder name
    fn shown_label(&mut self, shown: &str) -> String {
        if let Some((_, which)) = shown.split_once(':').filter(|(k, _)| *k == crosshair::CUSTOM_SET) {
            return self.custom_model(which).map(|(n, _)| n).unwrap_or_default();
        }
        match shown.split_once(':') {
            Some((k, file)) if k == crosshair::SET => format!("Kenney {}", file.trim_end_matches(".png").trim_start_matches("crosshair").trim_start_matches('-')),
            _ => crosshair::set_label(shown).to_string(),
        }
    }

    /// A reticle picture of a set as a texture (from the set's own textures, else the install's), kept by its file
    fn reticle_texture(&mut self, ctx: &egui::Context, set: &str, name: &str) -> Option<egui::TextureHandle> {
        if name.is_empty() {
            return None;
        }
        let dirs: Vec<PathBuf> = self.set_data_dirs(set).into_iter().map(|d| d.join("texture")).collect();
        let found = reticle::picture_files(name).iter().find_map(|f| dirs.iter().find_map(|d| crate::util::find_named(d, f)).or_else(|| self.dp.find(&format!("texture/{f}"))));
        let path = found?;
        let key = format!("ret:{}:{name}", path.display());
        if !self.textures.contains_key(&key) {
            let t = crate::rsb::read(&path).ok().map(|tex| {
                let rgba = reticle::picture_pixels(name, &tex.to_rgba8());
                ctx.load_texture(&key, egui::ColorImage::from_rgba_unmultiplied([tex.width as usize, tex.height as usize], &rgba), egui::TextureOptions::LINEAR)
            });
            self.textures.insert(key.clone(), t);
        }
        self.textures.get(&key).cloned().flatten()
    }

    /// The stage's backgrounds: taken by rr the first time the page opens when any is missing and DISPLAY's Crosshair
    /// backgrounds is on (rr beside the launcher, the game's window read), one at a time in the background; the stage
    /// shows each as it comes, each view's briefing picture until then
    fn crosshair_frames(&mut self, ctx: &egui::Context) {
        if !self.options.crosshair_frames {
            self.crosshair_frames_off();
            return;
        }
        if let Some(f) = self.xframes.as_mut() {
            if f.poll() {
                self.textures.retain(|k, _| !k.starts_with("frame:"));
            }
            return;
        }
        let Some(user) = self.user.clone() else { return };
        let dir = super::super::crosshair_frames::dir(&user, &self.root);
        let (w, h) = self.game_window();
        if super::super::crosshair_frames::all_made(&dir) || !self.rr.exists() || w < 1.0 || h < 1.0 {
            return;
        }
        let wake = ctx.clone();
        self.xframes = Some(super::super::crosshair_frames::Maker::start(self.rr.clone(), self.game_dir.clone(), dir, [w as u32, h as u32], move || wake.request_repaint()));
    }

    /// Backgrounds turned off: the views still to be taken are not
    pub(super) fn crosshair_frames_off(&mut self) {
        if let Some(f) = self.xframes.take() {
            f.stop();
        }
    }

    /// The background shown now as a texture, when its frame is there
    fn frame_texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let user = self.user.clone()?;
        let k = self.xpage.background % super::super::crosshair_frames::VIEWS.len();
        let key = format!("frame:{k}");
        if !self.textures.contains_key(&key) {
            let path = super::super::crosshair_frames::path(&super::super::crosshair_frames::dir(&user, &self.root), k);
            let t = std::fs::read(path).ok().and_then(|b| super::super::thumbs::decode(&b)).map(|(w, h, px)| {
                ctx.load_texture(&key, egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px), egui::TextureOptions::LINEAR)
            });
            self.textures.insert(key.clone(), t);
        }
        self.textures.get(&key).cloned().flatten()
    }

    /// What the stage shows behind the sight: the view's frame at its own pixels (false), or, until the frame is made,
    /// the first picture of the view's level's briefing, which covers the stage (true)
    pub(super) fn stage_background(&mut self, ctx: &egui::Context) -> Option<(egui::TextureHandle, bool)> {
        // The frames only with the setting on; off, the briefing pictures, as its row says
        if self.options.crosshair_frames {
            if let Some(t) = self.frame_texture(ctx) {
                return Some((t, false));
            }
        }
        let level = super::super::crosshair_frames::VIEWS[self.xpage.background % super::super::crosshair_frames::VIEWS.len()].level;
        let picture = [level.to_string(), format!("{level}_ASL")]
            .iter()
            .find_map(|m| super::briefing::load(&self.dp, &self.strings, m, crate::mission::Difficulty::default(), &[]).and_then(|b| b.pictures.first().cloned()))?;
        self.texture(ctx, &picture).map(|t| (t, true))
    }

    /// The next background
    pub(super) fn step_background(&mut self) {
        self.xpage.background = (self.xpage.background + 1) % super::super::crosshair_frames::VIEWS.len();
    }

    /// A Kenney shape as the centre picture the set would get: its brightness times its alpha as the alpha, white
    fn shape_texture(&mut self, ctx: &egui::Context, file: &Path) -> Option<egui::TextureHandle> {
        let key = format!("kshape:{}", file.display());
        if !self.textures.contains_key(&key) {
            let t = std::fs::read(file).ok().and_then(|b| super::thumbs::decode(&b)).map(|(w, h, px)| {
                let rgba: Vec<u8> = crosshair::grey(&px).into_iter().flat_map(|g| [255, 255, 255, g]).collect();
                ctx.load_texture(&key, egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba), egui::TextureOptions::LINEAR)
            });
            self.textures.insert(key.clone(), t);
        }
        self.textures.get(&key).cloned().flatten()
    }

    /// What a shown set draws with: its sights and, for each, the centre's and the arms' textures
    pub(super) fn shown_draw(&mut self, ctx: &egui::Context, shown: &str) -> Vec<(Sight, Option<egui::TextureHandle>, Option<egui::TextureHandle>)> {
        let (_, h) = self.game_window();
        let fov = self.rr_number("fov").unwrap_or(crate::fov::DEFAULT_FOV);
        // A custom crosshair not written yet: the set it would make, in memory
        if let Some((_, which)) = shown.split_once(':').filter(|(k, _)| *k == crosshair::CUSTOM_SET) {
            let (Some((_, model)), Some(list), Some(bake)) = (self.custom_model(which), self.set_list(crosshair::STOCK), self.kenney_bake()) else { return Vec::new() };
            let (text, pics) = crosshair::custom_set_files(&list, &model, bake);
            let code = crosshair::custom::encode(&model);
            let mut pictures: HashMap<String, Option<egui::TextureHandle>> = HashMap::new();
            for p in pics {
                let key = format!("cprev:{code}:{}:{bake:?}", p.file);
                let t = self.textures.entry(key.clone()).or_insert_with(|| {
                    Some(ctx.load_texture(&key, egui::ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.rgba), egui::TextureOptions::LINEAR))
                });
                pictures.insert(p.file, t.clone());
            }
            return self.sights_of(&text, h, fov).into_iter().map(|s| {
                // The binoculars keep the install's picture
                let c = match pictures.get(&s.reticle.center_texture) {
                    Some(t) => t.clone(),
                    None => self.reticle_texture(ctx, crosshair::STOCK, &s.reticle.center_texture.clone()),
                };
                let m = pictures.get(&s.reticle.marker_texture).cloned().flatten();
                (s, c, m)
            }).collect();
        }
        // A Kenney shape not written yet: the install's list restyled as the set would be, its centre the shape
        if let Some((_, name)) = shown.split_once(':').filter(|(k, _)| *k == crosshair::SET) {
            let Some(entry) = self.kenney_shapes().iter().find(|e| e.name == name).cloned() else { return Vec::new() };
            let Some(list) = self.set_list(crosshair::STOCK) else { return Vec::new() };
            let mut pictures: HashMap<String, Option<egui::TextureHandle>> = HashMap::new();
            let text = match &entry.source {
                Source::Png(path) => {
                    pictures.insert(crosshair::CENTER.to_string(), self.shape_texture(ctx, path));
                    let colour = self.kenney_colour();
                    crosshair::restyle(&list, crosshair::CENTER, crosshair::SIZES[self.shape_size].1, colour, self.shape_markers)
                }
                Source::Vector(shape) => {
                    let Some(bake) = self.kenney_bake() else { return Vec::new() };
                    let look = self.kenney_look();
                    let (text, pics) = crosshair::kenney_set_files(&list, shape, &look, bake);
                    for p in pics {
                        let key = format!("kprev:{}:{}:{look:?}:{bake:?}", entry.name, p.file);
                        let t = self.textures.entry(key.clone()).or_insert_with(|| {
                            Some(ctx.load_texture(&key, egui::ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.rgba), egui::TextureOptions::LINEAR))
                        });
                        pictures.insert(p.file, t.clone());
                    }
                    text
                }
            };
            return self.sights_of(&text, h, fov).into_iter().map(|s| {
                let c = match pictures.get(&s.reticle.center_texture) {
                    Some(t) => t.clone(),
                    None => self.reticle_texture(ctx, crosshair::STOCK, &s.reticle.center_texture.clone()),
                };
                let m = self.reticle_texture(ctx, crosshair::STOCK, &s.reticle.marker_texture.clone());
                (s, c, m)
            }).collect();
        }
        let Some(text) = self.set_list(shown) else { return Vec::new() };
        self.sights_of(&text, h, fov).into_iter().map(|s| {
            let c = self.reticle_texture(ctx, shown, &s.reticle.center_texture.clone());
            let m = self.reticle_texture(ctx, shown, &s.reticle.marker_texture.clone());
            (s, c, m)
        }).collect()
    }

    /// Draws the crosshair's title extras, its column and its stage; what the clicks asked
    #[allow(clippy::too_many_arguments)]
    pub(super) fn crosshair_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, whole: Rect, focused: bool) -> Vec<XOut> {
        self.crosshair_enter();
        let ctx = ink.cx.ctx.clone();
        let u = ink.cx.u;
        let mut out = Vec::new();
        let b = xl::body([whole.width(), whole.height()]);
        let rect = |r: &xl::R| Rect::from_min_size(whole.min + Vec2::new(r.x, r.y), Vec2::new(r.w, r.h));
        let ppp = ctx.pixels_per_point();
        let screen = ctx.input(|i| i.viewport().monitor_size).filter(|s| s.x > 0.0 && s.y > 0.0).unwrap_or(whole.size());
        self.xwindow = (screen.x * ppp, screen.y * ppp);
        if !self.xpage.baked {
            self.xpage.baked = true;
            self.kenney_rebake();
        }
        self.crosshair_frames(&ctx);
        if let Some(code) = self.xpage.copy.take() {
            ctx.copy_text(code);
        }
        let (fams, _) = self.crosshair_model();
        let shapes = self.kenney_shapes().len();
        let hud_scale = self.rr_number("hud_scale").unwrap_or(1.0);
        let game = self.game_window();
        let scale = crate::hud_layout::HudLayout::new(game.0, game.1, hud_scale).scale;
        self.xpage.hover = None;

        // ---- the title line: the CHANGED tag after CROSSHAIR, the lead, LT RT "Category" at the column's right end
        let title = rect(&b.title);
        let word_w = ink.text_w(22, settings_title());
        let mut x = title.left() + word_w + GAP * u;
        if self.crosshair_changed() {
            let tw = ink.text_w(SMALL_TAG, "CHANGED");
            let th = ink.face.height(&ctx, SMALL_TAG, u);
            let tag = Rect::from_center_size(Pos2::new(x + tw / 2.0 + 4.0 * u, title.center().y), Vec2::new(tw + 8.0 * u, th + 8.0 * u));
            ink.round(tag, 2.0, DARK);
            ink.say_in(SMALL_TAG, tag, Align::Center, 0.0, "CHANGED", ACCENT);
            x = tag.right() + 16.0 * u;
        }
        let keys = rect(&b.keys);
        let making = self.xpage.maker.is_some();
        let cat_g = ink.body_galley(NOTE_TEXT, if making { "" } else { CATEGORY }, TEXT, f32::INFINITY);
        let mut kx = keys.right() - cat_g.size().x;
        ink.cx.p.galley(Pos2::new(kx, keys.center().y - cat_g.size().y / 2.0), cat_g, TEXT);
        kx -= GAP * u / 2.0;
        for (act, step) in [(Action::RT, 1i32), (Action::LT, -1)].into_iter().filter(|_| !making) {
            let w = prompts::width(ink, g, set, act, input::binding(act).label);
            kx -= w;
            prompts::draw(ink, g, set, Pos2::new(kx, keys.center().y - prompts::KEYCAP_H * u / 2.0), act, input::binding(act).label, false);
            let hit = Rect::from_min_size(Pos2::new(kx, keys.center().y - prompts::KEYCAP_H * u / 2.0), Vec2::new(w, prompts::KEYCAP_H * u));
            if ui.interact(hit, egui::Id::new(("xh-cat-key", step)), Sense::click()).clicked() {
                let at = CATEGORIES.iter().position(|c| *c == self.xpage.cat).unwrap_or(0) as i32 + step;
                if let Some(c) = CATEGORIES.get(at.max(0) as usize) {
                    out.push(XOut::Category(*c));
                }
            }
            kx -= GAP * u / 2.0;
        }
        let lead = super::super::widgets::body_fit(ink, LEAD_TEXT, LEAD, (kx - x - GAP * u).max(0.0));
        let gl = ink.body_galley(LEAD_TEXT, &lead, DIM, f32::INFINITY);
        ink.cx.p.galley(Pos2::new(x, title.center().y - gl.size().y / 2.0), gl, DIM);

        // ---- the category tabs, each with its count; the tab holding the set in use, when it is not open, marked (the
        // maker takes their place)
        let in_use_cat = crosshair::category(&self.reticle_set);
        let kept = self.custom_slots().len();
        let counts = [None, Some(self.xpage.sets.as_ref().map_or(0, Vec::len)), Some(shapes), Some(kept)];
        for (k, c) in CATEGORIES.iter().enumerate().filter(|_| !making) {
            let r = rect(&b.tabs[k]);
            let resp = ui.interact(r, egui::Id::new(("xh-tab", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() && *c != self.xpage.cat {
                out.push(XOut::Category(*c));
            }
            let on = *c == self.xpage.cat;
            ink.round(r, RADIUS, if on { SELECTED } else { PANEL });
            if on {
                ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
            }
            ink.say_in(TAB_TEXT, r, Align::Min, 16.0 * u, c.word(), if on || resp.hovered() { TEXT } else { BODY });
            let mut right = r.right() - 16.0 * u;
            if let Some(n) = counts[k] {
                let t = n.to_string();
                ink.say_in(CHIP_TEXT, Rect::from_min_max(r.min, Pos2::new(right, r.bottom())), Align::Max, 0.0, &t, DIM);
                right -= ink.text_w(CHIP_TEXT, &t) + SQUARE * u;
            }
            if *c == in_use_cat && !on {
                ink.round(Rect::from_center_size(Pos2::new(right - SQUARE * u / 2.0, r.center().y), Vec2::splat(SQUARE * u)), 2.0, ACCENT);
            }
        }

        // ---- the chosen category's body
        let content = rect(&b.content);
        let column_pointer = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| rect(&b.column).contains(p));
        let ring = |st: &State, zone_on: bool| focused && st.zone == XZone::Picker && zone_on;
        self.xpage.chip_rects.clear();
        match self.xpage.cat {
            Category::Stock => {
                let one = xl::stock(&b);
                let r = rect(&one.row);
                let resp = ui.interact(r, egui::Id::new("xh-stock"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if resp.hovered() {
                    self.xpage.hover = Some(Target::Set(crosshair::STOCK.to_string()));
                }
                if resp.clicked() {
                    out.push(XOut::Use(Target::Set(crosshair::STOCK.to_string())));
                }
                let using = self.reticle_set == crosshair::STOCK;
                let ring_on = ring(&self.xpage, true);
                self.picker_row(ink, r, using, resp.hovered(), ring_on, crosshair::STOCK, "STOCK", Some(STOCK_LINE), scale);
                let mut note = STOCK_NOTE.to_string();
                if let Some(a) = crosshair::active_line(&self.root) {
                    note += &format!(" Black Ops's own reticle tool last copied {a} into this install (rets/.active), so Stock looks like it here.");
                }
                ink.body(rect(&one.note), NOTE_TEXT, 4, &format!("{note}\n\n{STOCK_BACK}"), DIM);
            }
            Category::BlackOps => {
                let widths: Vec<Vec<f32>> = fams.iter().map(|f| if f.chips() { f.variants.iter().map(|(v, _)| ink.text_w(CHIP_TEXT, &v.to_uppercase()) + 2.0 * CHIP_PAD * u).collect() } else { Vec::new() }).collect();
                // The ring's row kept in view
                let probe = xl::picker_rows(&b, &widths, 0.0);
                if let Some(r) = probe.get(self.xpage.row).filter(|_| focused) {
                    let top = r.row.y - b.content.y;
                    if top < self.xpage.scroll {
                        self.xpage.scroll = top;
                    } else if r.row.bottom() - self.xpage.scroll > b.content.bottom() {
                        self.xpage.scroll = r.row.bottom() - b.content.bottom();
                    }
                }
                let wheel = if column_pointer { ctx.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
                let most = probe.last().map_or(0.0, |r| (r.row.bottom() - b.content.bottom()).max(0.0));
                self.xpage.scroll = (self.xpage.scroll - wheel).clamp(0.0, most);
                let rows = xl::picker_rows(&b, &widths, self.xpage.scroll);
                let cx_c = super::super::draw::Cx { ctx: ctx.clone(), p: ink.cx.p.with_clip_rect(content), u, origin: ink.cx.origin };
                let ink_c = Ink { cx: &cx_c, face: ink.face };
                for (k, (f, pr)) in fams.iter().zip(&rows).enumerate() {
                    let r = rect(&pr.row);
                    if !r.intersects(content) {
                        continue;
                    }
                    let holds = f.variants.iter().any(|(_, s)| *s == self.reticle_set);
                    let row_resp = ui.interact(r.intersect(content), egui::Id::new(("xh-row", k)), Sense::click());
                    let first = f.variants.iter().find(|(_, s)| *s == self.reticle_set).or(f.variants.first()).map(|(_, s)| s.clone()).unwrap_or_default();
                    if !f.chips() {
                        if row_resp.hovered() {
                            self.xpage.hover = Some(Target::Set(first.clone()));
                        }
                        if row_resp.clicked() {
                            out.push(XOut::Use(Target::Set(first.clone())));
                        }
                    }
                    let ring_row = ring(&self.xpage, self.xpage.row == k) && !f.chips();
                    let hover_row = row_resp.hovered() && !f.chips();
                    self.picker_row(&ink_c, r, holds, hover_row, ring_row, &first, &f.name.to_uppercase(), None, scale);
                    if f.chips() {
                        for (c, ((v, s), cr)) in f.variants.iter().zip(&pr.chips).enumerate() {
                            let cr = rect(cr);
                            self.xpage.chip_rects.push((s.clone(), cr));
                            let resp = ui.interact(cr.intersect(content), egui::Id::new(("xh-chip", s.as_str())), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                            if resp.hovered() {
                                self.xpage.hover = Some(Target::Set(s.clone()));
                            }
                            if resp.clicked() {
                                out.push(XOut::Use(Target::Set(s.clone())));
                            }
                            let using = *s == self.reticle_set;
                            let label = fit_words(&ink_c, CHIP_TEXT, &v.to_uppercase(), cr.width() - 2.0 * CHIP_PAD * u);
                            let ring_chip = ring(&self.xpage, self.xpage.row == k && self.xpage.chip == c);
                            chip(&ink_c, cr, &label, using, resp.hovered(), ring_chip);
                        }
                    }
                }
            }
            Category::Kenney => self.kenney_body(ui, ink, &b, whole, focused, &mut out),
            Category::Custom if making => self.maker_draw(ui, ink, g, set, &b, whole, focused, scale, &mut out),
            Category::Custom => self.custom_body(ui, ink, g, set, &b, whole, focused, scale, &mut out),
        }
        if !column_pointer && self.xpage.hover.is_some() && self.xpage.cat != Category::Kenney {
            self.xpage.hover = None;
        }

        // ---- the stage: the shown set's sight at its size in the game's window, the loupe, the caption, the strip
        let shown = self.crosshair_shown().unwrap_or_default();
        let parts = self.shown_draw(&ctx, &shown);
        self.xpage.tile = self.xpage.tile.min(parts.len().saturating_sub(1));
        let stage = rect(&b.stage);
        ink.round(stage, RADIUS, Color32::BLACK);
        // The background: the view's frame, a pixel of it a pixel of the game's window, its middle on the stage's
        let background = self.stage_background(&ctx);
        if let Some((t, true)) = &background {
            // A briefing picture: the stage's whole face, cut to its shape
            let [w, h] = t.size().map(|n| n.max(1) as f32);
            let fill = (stage.width() / w).max(stage.height() / h);
            let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), Vec2::new((stage.width() / (w * fill)).min(1.0), (stage.height() / (h * fill)).min(1.0)));
            ink.cx.p.with_clip_rect(stage.shrink(1.0)).image(t.id(), stage, uv, Color32::WHITE);
        }
        if let Some((t, false)) = background {
            let (gw, gh) = (game.0.max(1.0), game.1.max(1.0));
            let (sx, sy) = ((stage.width() * ppp / gw).min(1.0), (stage.height() * ppp / gh).min(1.0));
            let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), Vec2::new(sx, sy));
            let shown = Rect::from_center_size(stage.center(), Vec2::new(sx * gw / ppp, sy * gh / ppp));
            ink.cx.p.with_clip_rect(stage.shrink(1.0)).image(t.id(), shown, uv, Color32::WHITE);
        }
        ink.cx.p.rect_stroke(stage, RADIUS * u, Stroke::new(1.0, LINE), StrokeKind::Inside);
        if let Some((s, c, m)) = parts.get(self.xpage.tile) {
            let p = ink.cx.p.with_clip_rect(stage.shrink(1.0));
            paint_sight(&p, s, c.as_ref(), m.as_ref(), scale / ppp, s.spread / ppp, stage.center());
            let loupe = rect(&b.loupe);
            ink.round(loupe.expand(MAT * u), 2.0, DARK);
            ink.cx.p.rect_filled(loupe, 0.0, Color32::BLACK);
            let lp = ink.cx.p.with_clip_rect(loupe);
            paint_sight(&lp, s, c.as_ref(), m.as_ref(), LOUPE_ZOOM * scale / ppp, LOUPE_ZOOM * s.spread / ppp, loupe.center());
            ink.cx.p.rect_stroke(loupe.expand(MAT * u), 2.0, Stroke::new(1.0, MENU_EDGE), StrokeKind::Outside);
            let tag = Rect::from_min_size(Pos2::new(loupe.left(), loupe.bottom() - 16.0 * u), Vec2::new(ink.text_w(SMALL_TAG, LOUPE_WORD) + 8.0 * u, 16.0 * u));
            ink.fill(tag, DARK);
            ink.say_in(SMALL_TAG, tag, Align::Center, 0.0, LOUPE_WORD, BODY);
        }
        // The caption: the shown set, IN USE or PREVIEW (with A Use it), and what the stage shows
        let cap = rect(&b.caption);
        let name = self.shown_label(&shown).to_uppercase();
        let name = fit_words(ink, CAPTION_TEXT, &name, cap.width() / 2.0);
        ink.say_in(CAPTION_TEXT, cap, Align::Min, 0.0, &name, TEXT);
        let using = shown == self.reticle_set;
        let word = if using { IN_USE } else { PREVIEW };
        let tag = Rect::from_min_size(Pos2::new(cap.left() + ink.text_w(CAPTION_TEXT, &name) + GAP * u, cap.center().y - TAG_H * u / 2.0), Vec2::new(ink.text_w(TAG_TEXT, word) + 2.0 * TAG_PAD * u, TAG_H * u));
        ink.cx.p.rect_stroke(tag, 2.0, Stroke::new(1.0, if using { ACCENT } else { MENU_EDGE }), StrokeKind::Inside);
        ink.say_in(TAG_TEXT, tag, Align::Center, 0.0, word, if using { ACCENT } else { TEXT });
        if !using {
            let px = tag.right() + 16.0 * u;
            let w = prompts::draw(ink, g, set, Pos2::new(px, cap.center().y - prompts::KEYCAP_H * u / 2.0), Action::Confirm, input::binding(Action::Confirm).label, false);
            let gl = ink.body_galley(NOTE_TEXT, USE_IT, TEXT, f32::INFINITY);
            ink.cx.p.galley(Pos2::new(px + w + 8.0 * u, cap.center().y - gl.size().y / 2.0), gl, TEXT);
        }
        if let Some((s, _, _)) = parts.get(self.xpage.tile) {
            let lead = if using { String::new() } else { format!("In use: {}. ", crosshair::set_label(&self.reticle_set)) };
            let making = if self.xframes.as_ref().is_some_and(|f| !f.finished()) { FRAMES_COMING } else { "" };
            let line = format!("{lead}{} at its in-game size in a {:.0} x {:.0} window, the spread at rest.{making}", s.shown, game.0, game.1);
            ink.body(rect(&b.caption2), NOTE_TEXT, 1, &line, DIM);
        }
        // Right end of the caption: "Background", X, the view's name
        let view = super::super::crosshair_frames::VIEWS[self.xpage.background % super::super::crosshair_frames::VIEWS.len()].name;
        let vg = ink.body_galley(NOTE_TEXT, view, BODY, f32::INFINITY);
        let mut bx = cap.right() - vg.size().x;
        let vgw = vg.size().x;
        ink.cx.p.galley(Pos2::new(bx, cap.center().y - vg.size().y / 2.0), vg, BODY);
        let xw = prompts::width(ink, g, set, Action::X, input::binding(Action::X).label);
        bx -= 8.0 * u + xw;
        prompts::draw(ink, g, set, Pos2::new(bx, cap.center().y - prompts::KEYCAP_H * u / 2.0), Action::X, input::binding(Action::X).label, false);
        let bg = ink.body_galley(NOTE_TEXT, BACKGROUND, DIM, f32::INFINITY);
        let bgw = bg.size().x;
        ink.cx.p.galley(Pos2::new(bx - 8.0 * u - bgw, cap.center().y - bg.size().y / 2.0), bg, DIM);
        let hit = Rect::from_min_max(Pos2::new(bx - 8.0 * u - bgw, cap.top()), Pos2::new(bx + xw + 8.0 * u + vgw, cap.bottom()));
        if ui.interact(hit, egui::Id::new("xh-background"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            out.push(XOut::Background);
        }
        let st = rect(&b.strip_title);
        let gl = ink.body_galley(NOTE_TEXT, STRIP_TITLE, DIM, f32::INFINITY);
        ink.cx.p.galley(Pos2::new(st.left(), st.center().y - gl.size().y / 2.0), gl, DIM);
        // The sight strip
        self.xpage.tile_rects.clear();
        for (k, tr) in b.tiles.iter().enumerate() {
            let r = rect(tr);
            self.xpage.tile_rects.push(r);
            let Some((s, c, m)) = parts.get(k) else { continue };
            let resp = ui.interact(r, egui::Id::new(("xh-tile", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                out.push(XOut::Tile(k));
            }
            let on = k == self.xpage.tile;
            ink.round(r, RADIUS, if on { SELECTED } else { PANEL });
            if on {
                ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - 4.0 * u), r.max), ACCENT);
            }
            if resp.hovered() && !on {
                ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(1.0, HOVER), StrokeKind::Inside);
            }
            if focused && self.xpage.zone == XZone::Strip && on {
                ink.ring(r);
            }
            let well = Rect::from_min_size(r.min + Vec2::splat(WELL_IN * u), Vec2::splat(WELL * u));
            ink.fill(well, Color32::BLACK);
            let k_scale = crosshair::tile_scale(&s.reticle, scale, s.spread, WELL * u * ppp) as f32;
            let p = ink.cx.p.with_clip_rect(well);
            paint_sight(&p, s, c.as_ref(), m.as_ref(), scale / k_scale / ppp, s.spread / k_scale / ppp, well.center());
            if k_scale > 1.0 {
                let t = format!("1:{k_scale:.0}");
                let tag = Rect::from_min_size(well.min, Vec2::new(ink.text_w(SMALL_TAG, &t) + 8.0 * u, 16.0 * u));
                ink.fill(tag, DARK);
                ink.say_in(SMALL_TAG, tag, Align::Center, 0.0, &t, BODY);
            }
            let words_w = r.width() - 2.0 * WELL_IN * u;
            let n = super::super::widgets::body_fit(ink, TILE_NAME, &s.shown, words_w);
            let gl = ink.body_galley(TILE_NAME, &n, if on { TEXT } else { BODY }, f32::INFINITY);
            let y = well.bottom() + 4.0 * u;
            let h = gl.size().y;
            ink.cx.p.galley(Pos2::new(well.left(), y), gl, TEXT);
            let l = super::super::widgets::body_fit(ink, TILE_LINE, &s.line, words_w);
            let gl = ink.body_galley(TILE_LINE, &l, DIM, f32::INFINITY);
            ink.cx.p.galley(Pos2::new(well.left(), y + h), gl, DIM);
        }
        out
    }

    /// A picker row with no chips (or a family's), its thumbnail of the set's first sight at 1:1, its name and line
    #[allow(clippy::too_many_arguments)]
    fn picker_row(&mut self, ink: &Ink, r: Rect, holds: bool, hovered: bool, ring: bool, thumb_set: &str, name: &str, line: Option<&str>, scale: f32) {
        let u = ink.cx.u;
        let ctx = ink.cx.ctx.clone();
        ink.round(r, RADIUS, if holds { SELECTED } else { PANEL });
        if holds && line.is_some() {
            ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - 4.0 * u), r.max), ACCENT);
        }
        if hovered && !holds {
            ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(1.0, HOVER), StrokeKind::Inside);
        }
        let thumb = Rect::from_min_size(r.min + Vec2::new(12.0 * u, 10.0 * u), Vec2::splat(56.0 * u));
        ink.round(thumb, RADIUS, Color32::BLACK);
        if let Some((s, c, m)) = self.shown_draw(&ctx, thumb_set).into_iter().next() {
            let ppp = ctx.pixels_per_point();
            paint_sight(&ink.cx.p.with_clip_rect(thumb), &s, c.as_ref(), m.as_ref(), scale / ppp, s.spread / ppp, thumb.center());
        }
        ink.cx.p.rect_stroke(thumb, RADIUS * u, Stroke::new(1.0, LINE), StrokeKind::Inside);
        ink.say(NAME_TEXT, Pos2::new(r.left() + 84.0 * u, r.top() + 12.0 * u), Align::Min, name, TEXT);
        if let Some(l) = line {
            ink.body(Rect::from_min_size(Pos2::new(r.left() + 84.0 * u, r.top() + 38.0 * u), Vec2::new(r.width() - 100.0 * u, 20.0 * u)), NOTE_TEXT, 1, l, DIM);
        }
        if ring {
            ink.ring(r);
        }
    }

    /// KENNEY's body: SIZE, COLOUR, OUTLINE, EACH SIGHT'S OWN SIZE and SPREAD MARKERS as segmented controls, the
    /// families' chips, then the family's shapes in a grid, each drawn as the set would bake it
    #[allow(clippy::too_many_arguments)]
    fn kenney_body(&mut self, ui: &mut egui::Ui, ink: &Ink, b: &Body, whole: Rect, focused: bool, out: &mut Vec<XOut>) {
        let u = ink.cx.u;
        let ctx = ink.cx.ctx.clone();
        let rect = |r: &xl::R| Rect::from_min_size(whole.min + Vec2::new(r.x, r.y), Vec2::new(r.w, r.h));
        let shapes: Vec<Entry> = self.kenney_shapes().to_vec();
        let visible = self.visible_shapes();
        let palette = self.crosshair_palette();
        let ring_on = |row: usize, st: &State| focused && st.zone == XZone::Picker && st.kenney_row == row;
        // The ring's line of shapes kept in view
        let probe = xl::kenney(b, visible.len(), self.xpage.grid_row);
        let line = self.xpage.shape / xl::KENNEY_PER_ROW;
        if focused && self.xpage.kenney_row == GRID_ROW {
            if line < self.xpage.grid_row {
                self.xpage.grid_row = line;
            } else if line >= self.xpage.grid_row + probe.lines {
                self.xpage.grid_row = line + 1 - probe.lines;
            }
        }
        let grid_pointer = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| rect(&probe.grid).contains(p));
        let wheel = if grid_pointer { ctx.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
        let total_lines = visible.len().div_ceil(xl::KENNEY_PER_ROW);
        let most = total_lines.saturating_sub(probe.lines);
        if wheel < 0.0 {
            self.xpage.grid_row = (self.xpage.grid_row + 1).min(most);
        } else if wheel > 0.0 {
            self.xpage.grid_row = self.xpage.grid_row.saturating_sub(1);
        }
        let k = xl::kenney(b, visible.len(), self.xpage.grid_row);
        // The controls
        let words: [Vec<String>; xl::CONTROLS] = [
            crosshair::SIZES.iter().map(|(n, _)| n.to_uppercase()).collect(),
            palette.iter().map(|(n, _)| n.to_uppercase()).collect(),
            MARKER_WORDS.iter().map(|w| w.to_string()).collect(),
            MARKER_WORDS.iter().map(|w| w.to_string()).collect(),
            MARKER_WORDS.iter().map(|w| w.to_string()).collect(),
        ];
        let values = self.kenney_values();
        for (row, r) in k.controls.iter().enumerate() {
            let r = rect(r);
            ink.say_in(CHIP_TEXT, r, Align::Min, 0.0, KENNEY_LABELS[row], BODY);
            let mut x = r.left() + LABEL_W * u;
            let start = x;
            for (v, w) in words[row].iter().enumerate() {
                let swatch = if row == 1 { SWATCH * u + 8.0 * u } else { 0.0 };
                let sw = ink.text_w(CHIP_TEXT, w) + 2.0 * SEG_PAD * u + swatch;
                let sr = Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new(sw, r.height()));
                let resp = ui.interact(sr, egui::Id::new(("xh-k", row, v)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() {
                    out.push(XOut::KenneySet(row, v));
                }
                let on = values[row].0 == v;
                ink.round(sr, RADIUS, if on { SELECTED } else { RAISED });
                if on {
                    ink.fill(Rect::from_min_max(Pos2::new(sr.left(), sr.bottom() - FOOT * u), sr.max), ACCENT);
                }
                if row == 1 {
                    let [cr, cg, cb] = palette[v].1;
                    ink.fill(Rect::from_min_size(Pos2::new(sr.left() + SEG_PAD * u, sr.center().y - SWATCH * u / 2.0), Vec2::splat(SWATCH * u)), Color32::from_rgb(cr, cg, cb));
                }
                ink.say_in(CHIP_TEXT, Rect::from_min_max(Pos2::new(sr.left() + swatch, sr.top()), sr.max), Align::Center, 0.0, w, if on || resp.hovered() { TEXT } else { BODY });
                x = sr.right() + SEG_GAP * u;
            }
            if ring_on(row, &self.xpage) {
                ink.ring(Rect::from_min_max(Pos2::new(start, r.top()), Pos2::new(x - SEG_GAP * u, r.bottom())));
            }
        }
        ink.cx.p.hline(rect(&b.content).x_range(), whole.top() + k.rule_y + 6.0 * u, Stroke::new(1.0, LINE));
        if shapes.is_empty() {
            let msg = format!("{NO_SHAPES} {}.", self.shapes_folder().display());
            ink.body(rect(&k.grid), NOTE_TEXT, 3, &msg, DIM);
            return;
        }
        // The families' chips: ALL and each family with its count
        let fams = self.kenney_families();
        let fr = rect(&k.families);
        let mut x = fr.left();
        for (v, fam) in fams.iter().enumerate() {
            let n = shapes.iter().filter(|e| fam.is_none() || e.family == *fam).count();
            let label = format!("{} {n}", fam.map_or(ALL_WORD, |f| f.word()));
            let cr = Rect::from_min_size(Pos2::new(x, fr.top()), Vec2::new(ink.text_w(CHIP_TEXT, &label) + 2.0 * CHIP_PAD * u, fr.height()));
            let resp = ui.interact(cr, egui::Id::new(("xh-fam", v)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                out.push(XOut::KenneySet(FAMILY_ROW, v));
            }
            let on = values[FAMILY_ROW].0 == v;
            chip(ink, cr, &label, on, resp.hovered(), on && ring_on(FAMILY_ROW, &self.xpage));
            x = cr.right() + SEG_GAP * 2.0 * u;
        }
        let kept = self.user.as_deref().and_then(crosshair::chosen_shape).filter(|_| self.reticle_set == crosshair::SET);
        let [cr, cg, cb] = self.kenney_colour();
        let tint = Color32::from_rgb(cr, cg, cb);
        let thumb_px = (THUMB_SHAPE * u * ctx.pixels_per_point()).round().max(1.0) as u32;
        for (at, tr) in &k.tiles {
            let r = rect(tr);
            let i = visible[*at];
            let e = &shapes[i];
            let resp = ui.interact(r, egui::Id::new(("xh-shape", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.hovered() {
                self.xpage.hover = Some(Target::Shape(i));
            }
            if resp.clicked() {
                out.push(XOut::Use(Target::Shape(i)));
            }
            let using = kept.as_deref().is_some_and(|k| e.is(k));
            ink.round(r, RADIUS, if using { SELECTED } else { PANEL });
            if using {
                ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
            }
            let (tex, colour) = match &e.source {
                Source::Vector(shape) => (self.vector_texture(&ctx, shape, thumb_px), Color32::WHITE),
                Source::Png(path) => (self.shape_texture(&ctx, path), tint),
            };
            if let Some(t) = tex {
                ink.cx.p.image(t.id(), Rect::from_center_size(r.center(), Vec2::splat(THUMB_SHAPE * u)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), colour);
            }
            if resp.hovered() && !using {
                ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(1.0, HOVER), StrokeKind::Inside);
            }
            if ring_on(GRID_ROW, &self.xpage) && self.xpage.shape == *at {
                ink.ring(r);
            }
        }
        // The grid's scroll bar
        if total_lines > k.lines {
            let grid = rect(&k.grid);
            let track = Rect::from_min_size(Pos2::new(grid.right() + 6.0 * u, grid.top()), Vec2::new(4.0 * u, grid.height()));
            ink.round(track, 2.0, RAISED);
            let f = k.lines as f32 / total_lines as f32;
            let t = self.xpage.grid_row as f32 / total_lines as f32;
            ink.round(Rect::from_min_size(Pos2::new(track.left(), track.top() + t * track.height()), Vec2::new(track.width(), f * track.height())), 2.0, FOCUS);
        }
    }

    /// A shape filled from its vectors at `px` pixels in the colour and outline chosen, as a texture
    fn vector_texture(&mut self, ctx: &egui::Context, shape: &kenney::Shape, px: u32) -> Option<egui::TextureHandle> {
        let look = self.kenney_look();
        let outline = if look.outline { 1.0 } else { 0.0 };
        let key = format!("kvec:{}:{px}:{:?}:{outline}", shape.name, look.colour);
        let t = self.textures.entry(key.clone()).or_insert_with(|| {
            let rgba = kenney::raster(shape, px, px, look.colour, outline);
            Some(ctx.load_texture(&key, egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &rgba), egui::TextureOptions::LINEAR))
        });
        t.clone()
    }
}

/// The group's own word (the title line draws it; the tag and the lead follow it)
fn settings_title() -> &'static str {
    super::super::settings::GROUPS[super::super::settings::CROSSHAIR]
}

/// `text` in the game's font at `listed`, cut with ".." to `w` when it is wider
pub(super) fn fit_words(ink: &Ink, listed: u32, text: &str, w: f32) -> String {
    if ink.text_w(listed, text) <= w + 0.5 {
        return text.to_string();
    }
    format!("{}..", super::super::ops_layout::fit(text, w, |t| ink.text_w(listed, &format!("{t}.."))))
}

/// A variant's chip: RAISED with BODY, or (in use) SELECTED with TEXT and the accent foot; the hover outline, the ring
fn chip(ink: &Ink, r: Rect, label: &str, using: bool, hovered: bool, ring: bool) {
    let u = ink.cx.u;
    ink.round(r, RADIUS, if using { SELECTED } else { RAISED });
    if using {
        ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
    }
    if hovered && !using {
        ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(1.0, HOVER), StrokeKind::Inside);
    }
    ink.say_in(CHIP_TEXT, r, Align::Center, 0.0, label, if using { TEXT } else { BODY });
    if ring {
        ink.ring(r);
    }
}

/// Paints a sight as rr draws it (`hud.rs`): the centre picture in the centre colour, then the four arms in the marker
/// colour (their picture, or plain without one), at `scale` points a unit and the arms at `spread` points, round `at`
pub(super) fn paint_sight(p: &egui::Painter, s: &Sight, centre: Option<&egui::TextureHandle>, marker: Option<&egui::TextureHandle>, scale: f32, spread: f32, at: Pos2) {
    let parts = s.reticle.original_parts(spread, scale);
    let (c, arms) = crosshair::screen_rects(&parts, [at.x, at.y]);
    let rgb = |v: [u8; 3]| Color32::from_rgb(v[0], v[1], v[2]);
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let r = |v: [f32; 4]| Rect::from_min_max(Pos2::new(v[0], v[1]), Pos2::new(v[2], v[3]));
    if let Some(t) = centre {
        p.image(t.id(), r(c), uv, rgb(s.reticle.center_color));
    }
    if s.reticle.style == Style::Cross {
        for a in arms {
            match marker {
                Some(t) => {
                    p.image(t.id(), r(a), uv, rgb(s.reticle.marker_color));
                }
                None => {
                    p.rect_filled(r(a), 0.0, rgb(s.reticle.marker_color));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::catalog::{MissionRef, Mode};
    use super::super::super::crosshair::{self, Category};
    use super::super::super::flow::Screen;
    use super::super::super::focus::{Action, Dir};
    use super::super::super::settings;
    use super::super::options_page::Zone;
    use super::super::Launcher;
    use super::*;
    use eframe::egui;
    use std::path::Path;

    const LIST: &str = "2\t\t// Number of reticules\n\"original cross\"\t\"R6 Reticule\"\n\"binocular\"\t\"Binocular\"\n\n\"OriginalR6\"\n\"original cross\"\n1.0\n10.0\n8.00\n8.00\n153 0 0\n73 0 0\n\"reticule.bmp\"\n\"reticuleCenter.bmp\"\n\n\"RangeFinder\"\n\"binocular\"\n200.0\n100.0\n153 0 0\n255 0 0\n-7.0\t80.0\n\"reticuleCenter_binoc.bmp\"\n";

    /// A launcher over an install with the reticle list, three Black Ops sets and one Kenney shape, on HOME
    fn install(dir: &Path) -> Launcher {
        std::fs::create_dir_all(dir.join("data/kit")).unwrap();
        std::fs::write(dir.join("data/kit/reticules.txt"), LIST).unwrap();
        for set in ["Dot - Cyan", "Dot - Green", "Lonely"] {
            std::fs::create_dir_all(dir.join("rets").join(set).join("data")).unwrap();
        }
        // The two Dot sets have their own single colours
        for (set, c) in [("Dot - Cyan", "0 255 255"), ("Dot - Green", "0 255 0")] {
            std::fs::create_dir_all(dir.join("rets").join(set).join("data/kit")).unwrap();
            std::fs::write(dir.join("rets").join(set).join("data/kit/reticules.txt"), LIST.replace("153 0 0\n73 0 0", &format!("{c}\n{c}"))).unwrap();
        }
        let shapes = crosshair::shapes_dir(&dir.join("addons"));
        std::fs::create_dir_all(&shapes).unwrap();
        crate::png::write_png(&shapes.join("crosshair001.png"), 4, 4, &[255; 48]).unwrap();
        std::fs::write(shapes.join(super::super::super::kenney::SHAPES_FILE), super::super::super::kenney::tests::FIXTURE).unwrap();
        let mut l = Launcher::new_in(dir.join("no-such-rr"), None, dir, Some(dir.join("scratch")));
        l.catalog.custom = vec![(Mode::Assault, vec![MissionRef { id: "M".into(), title: "Mission".into(), mode: Mode::Assault, picture: None, viewer: None }])];
        l.textures.insert("rr:m".to_string(), None);
        l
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

    fn click(l: &mut Launcher, ctx: &egui::Context, at: egui::Pos2) {
        let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        step(l, ctx, vec![egui::Event::PointerMoved(at)], vec![]);
        step(l, ctx, vec![b(true)], vec![]);
        step(l, ctx, vec![b(false)], vec![]);
    }

    fn saved_set(dir: &Path) -> Option<String> {
        crate::config::saved_value(&Ok(dir.join("scratch/rr.cfg")), "reticle_set")
    }

    /// OPTIONS on CROSSHAIR with the pad's ring in the crosshair's own column
    fn on_crosshair(l: &mut Launcher, ctx: &egui::Context) {
        l.open_options(settings::CROSSHAIR);
        step(l, ctx, vec![], vec![]);
        pad(l, ctx, Action::Move(Dir::Right));
        assert_eq!(l.opage.zone, Zone::Crosshair, "Right from the groups goes into the crosshair");
    }

    #[test]
    fn the_page_opens_on_the_category_in_use_and_lt_rt_step_the_categories() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        assert_eq!(l.xpage.cat, Category::Stock, "Stock is in use");
        pad(&mut l, &ctx, Action::RT);
        assert_eq!(l.xpage.cat, Category::BlackOps);
        key(&mut l, &ctx, egui::Key::C);
        assert_eq!(l.xpage.cat, Category::Kenney, "C is RT");
        pad(&mut l, &ctx, Action::RT);
        pad(&mut l, &ctx, Action::RT);
        assert_eq!(l.xpage.cat, Category::Custom, "no category after the last");
        key(&mut l, &ctx, egui::Key::Z);
        assert_eq!(l.xpage.cat, Category::Kenney, "Z is LT");
        // A set in use from BLACK OPS opens there next time
        l.reticle_set = "Dot - Green".into();
        l.go(Screen::Home);
        on_crosshair(&mut l, &ctx);
        assert_eq!((l.xpage.cat, l.xpage.row, l.xpage.chip), (Category::BlackOps, 0, 1), "the ring starts on the chip in use");
    }

    #[test]
    fn focus_previews_and_saves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        pad(&mut l, &ctx, Action::RT);
        assert_eq!(l.crosshair_shown().as_deref(), Some("Dot - Cyan"), "the focused chip is on the stage");
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(l.crosshair_shown().as_deref(), Some("Dot - Green"));
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        assert_eq!(l.crosshair_shown().as_deref(), Some("Lonely"), "a row with no chips is the choice");
        assert_eq!(saved_set(dir.path()), None, "a preview wrote the config");
        assert_eq!(l.reticle_set, "default");
        // Back on the groups the stage shows the set in use
        for _ in 0..3 {
            pad(&mut l, &ctx, Action::Move(Dir::Left));
        }
        assert_eq!(l.opage.zone, Zone::Groups);
        assert_eq!(l.crosshair_shown().as_deref(), Some("default"));
    }

    #[test]
    fn a_uses_and_changed_follows() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        pad(&mut l, &ctx, Action::RT);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(saved_set(dir.path()).as_deref(), Some("Dot - Green"));
        assert_eq!(l.reticle_set, "Dot - Green");
        assert!(l.crosshair_changed());
        // The mouse: a click on a chip uses it
        step(&mut l, &ctx, vec![], vec![]);
        let cyan = l.xpage.chip_rects.iter().find(|(set, _)| set == "Dot - Cyan").expect("a Dot - Cyan chip").1.center();
        click(&mut l, &ctx, cyan);
        assert_eq!(saved_set(dir.path()).as_deref(), Some("Dot - Cyan"));
        assert!(l.running.is_none());
    }

    #[test]
    fn y_on_default_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        pad(&mut l, &ctx, Action::Y);
        assert!(!dir.path().join("scratch/rr.cfg").exists(), "Y on Stock wrote the config");
        pad(&mut l, &ctx, Action::RT);
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(saved_set(dir.path()).as_deref(), Some("Dot - Cyan"));
        // T is Y
        key(&mut l, &ctx, egui::Key::T);
        assert_eq!(saved_set(dir.path()).as_deref(), Some("default"));
        assert!(!l.crosshair_changed());
    }

    #[test]
    fn the_crosshair_group_saves_as_the_old_page_did() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        // KENNEY: the controls, then the shapes; A on a shape writes the Kenney set and uses it
        pad(&mut l, &ctx, Action::RT);
        pad(&mut l, &ctx, Action::RT);
        assert_eq!(l.xpage.cat, Category::Kenney);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(l.shape_size, 2, "Right on SIZE steps it");
        // SIZE, COLOUR, OUTLINE, EACH SIGHT'S OWN SIZE, SPREAD MARKERS, the families, then the shapes
        for _ in 0..6 {
            pad(&mut l, &ctx, Action::Move(Dir::Down));
        }
        assert_eq!(l.xpage.kenney_row, GRID_ROW);
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(saved_set(dir.path()).as_deref(), Some(crosshair::SET));
        let user = dir.path().join("scratch/user");
        assert_eq!(crosshair::chosen_shape(&user).as_deref(), Some("crosshair-000"), "the first of the pack's vector shapes");
        let list = crate::reticle::read(&user.join("rets/Kenney/data/kit/reticules.txt")).unwrap();
        // Large, each sight its own size: 4/3 of the R6 reticle's own 8
        assert!((list[0].center_width - 8.0 * crosshair::SIZES[2].1 / crosshair::SIZES[1].1).abs() < 0.01, "the size chosen was written");
        let pic = &crate::reticle::picture_files(&list[0].center_texture)[0];
        assert!(user.join("rets/Kenney/data/texture").join(pic).exists(), "the sight's own picture, baked for the game's window");
        assert_eq!(crosshair::kept_look(&user).map(|k| (k.outline, k.own_size)), Some((true, true)), "outline and own size are on at first");
        assert_eq!(set_label_of(&l), "Kenney");
    }

    #[test]
    fn the_kenney_families_filter_the_grid() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        pad(&mut l, &ctx, Action::RT);
        pad(&mut l, &ctx, Action::RT);
        for _ in 0..5 {
            pad(&mut l, &ctx, Action::Move(Dir::Down));
        }
        assert_eq!(l.xpage.kenney_row, FAMILY_ROW);
        assert_eq!(l.xpage.family, 0, "ALL first");
        assert_eq!(l.visible_shapes().len(), 3);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(l.xpage.family, 1);
        assert_eq!(l.visible_shapes(), [1], "RINGS: the fixture's one ring");
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(crosshair::chosen_shape(&dir.path().join("scratch/user")).as_deref(), Some("crosshair-012"));
    }

    #[test]
    fn the_kenney_set_is_baked_again_when_the_window_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = install(dir.path());
        let user = dir.path().join("scratch/user");
        let shape = super::super::super::kenney::parse(super::super::super::kenney::tests::FIXTURE).remove(1);
        let look = crosshair::Look { size: 24.0, colour: [255, 255, 255], outline: true, own_size: true, markers: true };
        crosshair::write_vector_set(&user, LIST, &shape, &look, crosshair::Bake { scale: 2.25, outline: 1.0 }).unwrap();
        l.reticle_set = crosshair::SET.to_string();
        // A 1440-line screen: 3 pixels a unit
        l.xwindow = (2560.0, 1440.0);
        l.kenney_rebake();
        assert!(!crosshair::needs_bake(&user, crosshair::Bake { scale: 3.0, outline: 1.0 }));
        let list = crate::reticle::read(&user.join("rets/Kenney/data/kit/reticules.txt")).unwrap();
        let pic = user.join("rets/Kenney/data/texture").join(&crate::reticle::picture_files(&list[0].center_texture)[0]);
        assert_eq!(crate::rsb::read(&pic).map(|t| (t.width, t.height)).unwrap(), (48, 48));
        assert_eq!(crosshair::chosen_shape(&user).as_deref(), Some("crosshair-012"), "the same shape");
        assert_eq!(crosshair::kept_look(&user), Some(look), "and the same choices");
    }

    #[test]
    fn a_proof_puts_the_ring_on_a_kenney_shape() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        l.focus_set = Some("Kenney:crosshair-012".to_string());
        on_crosshair(&mut l, &ctx);
        assert_eq!((l.xpage.cat, l.xpage.kenney_row), (Category::Kenney, GRID_ROW));
        assert_eq!(l.crosshair_shown().as_deref(), Some("Kenney:crosshair-012"), "the stage shows the shape before it is used");
        assert_eq!(saved_set(dir.path()), None, "and nothing is saved");
    }

    #[test]
    fn the_foot_names_the_keys_the_prompts_show() {
        for (prompts, want) in [
            ("keys", "Enter uses it; Esc or moving on keeps Stock."),
            ("xbox", "A uses it; B or moving on keeps Stock."),
            ("playstation", "Cross uses it; Circle or moving on keeps Stock."),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let ctx = egui::Context::default();
            let mut l = install(dir.path());
            l.options.prompts = prompts;
            on_crosshair(&mut l, &ctx);
            pad(&mut l, &ctx, Action::RT);
            let (note, _) = l.crosshair_foot();
            let note = note.unwrap().0;
            assert!(note.ends_with(want), "{prompts}: {note}");
        }
    }

    fn set_label_of(l: &Launcher) -> String {
        crosshair::set_label(&l.reticle_set).to_string()
    }

    #[test]
    fn b_goes_back_where_options_was_opened_and_left_reaches_the_groups() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        pad(&mut l, &ctx, Action::Move(Dir::Left));
        assert_eq!(l.opage.zone, Zone::Groups);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        // The stage's sight strip: Right past the picker, Left back
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(l.xpage.zone, XZone::Strip);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(l.xpage.tile, 1, "the strip moves the stage's sight");
        pad(&mut l, &ctx, Action::Move(Dir::Up));
        assert_eq!(l.xpage.zone, XZone::Picker);
        key(&mut l, &ctx, egui::Key::Escape);
        assert_eq!(l.screen, Screen::Home);
    }

    fn user(dir: &Path) -> std::path::PathBuf {
        dir.join("scratch/user")
    }

    fn keep(dir: &Path, slots: &[crosshair::custom::Slot]) {
        std::fs::create_dir_all(user(dir)).unwrap();
        std::fs::write(user(dir).join(crosshair::custom::FILE), crosshair::custom::slots_text(slots)).unwrap();
    }

    fn kept(dir: &Path) -> Vec<crosshair::custom::Slot> {
        crosshair::custom::read_slots(&std::fs::read_to_string(user(dir).join(crosshair::custom::FILE)).unwrap_or_default())
    }

    fn lime() -> crosshair::custom::Model {
        crosshair::custom::Model { colour: [160, 255, 0], ..Default::default() }
    }

    fn on_custom(l: &mut Launcher, ctx: &egui::Context) {
        on_crosshair(l, ctx);
        for _ in 0..3 {
            pad(l, ctx, Action::RT);
        }
        assert_eq!(l.xpage.cat, Category::Custom);
    }

    #[test]
    fn kenney_colours_are_the_palette_read_from_the_install() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        let p = l.crosshair_palette();
        assert_eq!(p.iter().map(|(w, c)| (w.as_str(), *c)).collect::<Vec<_>>(), [("STOCK", [153, 0, 0]), ("CYAN", [0, 255, 255]), ("GREEN", [0, 255, 0]), ("ORANGE", [255, 128, 0])]);
        assert_eq!(l.kenney_values()[1], (0, 4), "Stock's colour first");
        assert_eq!(l.kenney_look().colour, [153, 0, 0]);
    }

    #[test]
    fn changing_a_kenney_choice_rewrites_the_set_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        pad(&mut l, &ctx, Action::RT);
        pad(&mut l, &ctx, Action::RT);
        for _ in 0..6 {
            pad(&mut l, &ctx, Action::Move(Dir::Down));
        }
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(crosshair::kept_look(&user(dir.path())).map(|k| k.size), Some(crosshair::SIZES[1].1));
        // Back up to SIZE: a step writes the set again with the same shape
        for _ in 0..6 {
            pad(&mut l, &ctx, Action::Move(Dir::Up));
        }
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(crosshair::kept_look(&user(dir.path())).map(|k| k.size), Some(crosshair::SIZES[2].1));
        assert_eq!(crosshair::chosen_shape(&user(dir.path())).as_deref(), Some("crosshair-000"));
        // Colour too
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(crosshair::kept_look(&user(dir.path())).map(|k| k.colour), Some([0, 255, 255]));
    }

    #[test]
    fn custom_lists_the_kept_crosshairs_and_a_uses_one() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        keep(dir.path(), &[crosshair::custom::Slot { name: "LIME DOT".into(), model: lime() }, crosshair::custom::Slot { name: "PLAIN".into(), model: Default::default() }]);
        let mut l = install(dir.path());
        on_custom(&mut l, &ctx);
        assert_eq!(l.crosshair_shown().as_deref(), Some("Custom:0"), "the first kept crosshair previews");
        assert_eq!(saved_set(dir.path()), None);
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(saved_set(dir.path()).as_deref(), Some(crosshair::CUSTOM_SET));
        assert_eq!(crosshair::kept_custom(&user(dir.path())), Some(lime()));
        assert_eq!(l.crosshair_shown().as_deref(), Some("Custom:0"));
    }

    #[test]
    fn new_crosshair_opens_the_maker_and_keeps_each_change() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_custom(&mut l, &ctx);
        // No crosshair kept: the ring is on NEW CROSSHAIR; A makes one and opens the maker
        pad(&mut l, &ctx, Action::Confirm);
        assert!(l.xpage.maker.is_some());
        assert_eq!(kept(dir.path()).len(), 1);
        assert_eq!(kept(dir.path())[0].name, "CROSSHAIR 1");
        assert_eq!(l.crosshair_shown().as_deref(), Some("Custom:edit"));
        // LB RB are the maker's tabs, not the OPTIONS groups
        pad(&mut l, &ctx, Action::RB);
        assert_eq!(l.xpage.maker.as_ref().map(|m| m.tab), Some(1));
        assert_eq!(l.screen, Screen::Options(settings::CROSSHAIR));
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!(kept(dir.path())[0].model.inner.length, crosshair::custom::Model::default().inner.length + 1, "kept as it changes");
        assert_eq!(saved_set(dir.path()), None, "not used yet");
        // START uses it
        pad(&mut l, &ctx, Action::Start);
        assert_eq!(saved_set(dir.path()).as_deref(), Some(crosshair::CUSTOM_SET));
        assert_eq!(crosshair::kept_custom(&user(dir.path())), Some(kept(dir.path())[0].model));
        // B closes the maker, not OPTIONS
        pad(&mut l, &ctx, Action::Back);
        assert!(l.xpage.maker.is_none());
        assert_eq!(l.screen, Screen::Options(settings::CROSSHAIR));
    }

    #[test]
    fn a_bad_share_code_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        keep(dir.path(), &[crosshair::custom::Slot { name: "PLAIN".into(), model: Default::default() }]);
        let mut l = install(dir.path());
        on_custom(&mut l, &ctx);
        pad(&mut l, &ctx, Action::X);
        assert!(l.xpage.maker.is_some(), "X edits the kept crosshair");
        let good = crosshair::custom::encode(&lime());
        let mut bad: Vec<char> = good.chars().collect();
        bad[5] = if bad[5] == '7' { '8' } else { '7' };
        l.crosshair_apply(XOut::Maker(super::super::custom_page::MOut::Paste(bad.into_iter().collect())));
        assert_eq!(l.xpage.maker.as_ref().and_then(|m| m.note.clone()).as_deref(), Some(crosshair::custom::CodeError::Bad.words()));
        assert_eq!(kept(dir.path())[0].model, crosshair::custom::Model::default());
        l.crosshair_apply(XOut::Maker(super::super::custom_page::MOut::Paste(good)));
        assert_eq!(kept(dir.path())[0].model, lime());
    }

    #[test]
    fn six_kept_make_no_seventh() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let six: Vec<_> = (0..6).map(|i| crosshair::custom::Slot { name: format!("C{i}"), model: Default::default() }).collect();
        keep(dir.path(), &six);
        let mut l = install(dir.path());
        on_custom(&mut l, &ctx);
        for _ in 0..8 {
            pad(&mut l, &ctx, Action::Move(Dir::Down));
        }
        assert_eq!(l.xpage.custom_row, 6, "the ring reaches NEW");
        pad(&mut l, &ctx, Action::Confirm);
        assert!(l.xpage.maker.is_none());
        assert_eq!(kept(dir.path()).len(), 6);
        assert_eq!(l.crosshair_foot().0.map(|n| n.0).as_deref(), Some(SIX_KEPT));
    }

    #[test]
    fn y_on_a_kept_crosshair_opens_its_menu_and_delete_asks_first() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        keep(dir.path(), &[crosshair::custom::Slot { name: "A".into(), model: lime() }, crosshair::custom::Slot { name: "B".into(), model: Default::default() }]);
        let mut l = install(dir.path());
        on_custom(&mut l, &ctx);
        pad(&mut l, &ctx, Action::Y);
        assert_eq!(l.xpage.maker.as_ref().and_then(|m| m.menu), Some(0));
        assert_eq!(saved_set(dir.path()), None, "Y here is the menu, not back to Stock");
        // Duplicate
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(kept(dir.path()).len(), 3);
        assert_eq!(kept(dir.path())[2].model, lime());
        // Delete, after asking
        pad(&mut l, &ctx, Action::Y);
        for _ in 0..5 {
            pad(&mut l, &ctx, Action::Move(Dir::Down));
        }
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(kept(dir.path()).len(), 3, "asked first");
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(kept(dir.path()).len(), 2);
    }

    #[test]
    fn x_steps_the_stage_background_and_the_frames_are_made_once() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        assert_eq!(l.xpage.background, 0);
        pad(&mut l, &ctx, Action::X);
        assert_eq!(l.xpage.background, 1);
        for _ in 0..super::super::super::crosshair_frames::VIEWS.len() - 1 {
            pad(&mut l, &ctx, Action::X);
        }
        assert_eq!(l.xpage.background, 0, "round");
        // No rr beside the launcher: no frames asked for, the stage says so
        assert!(l.xframes.is_none());
    }

    #[test]
    fn until_the_frames_are_made_the_stage_shows_the_briefing_picture() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // BT09 Assault's briefing, its first picture a 2x2 bitmap
        std::fs::create_dir_all(dir.path().join("data/text/briefing")).unwrap();
        std::fs::write(dir.path().join("data/text/briefing/BT09_ASL.brf"), b"MSN_ASSAULT\nLOC\nDATE\nTIME\n\n1 // pictures\n\"bt09_pic.bmp\"\n\"BT09.asl\"\n1\n\"\" \"mo.bmp\" \"orders.txt\" \"mo.wav\"\n0\n0\n0\n").unwrap();
        std::fs::create_dir_all(dir.path().join("data/bitmap")).unwrap();
        std::fs::write(dir.path().join("data/bitmap/bt09_pic.rsb"), crosshair::rsb_565(2, 2, &[200; 4])).unwrap();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        let (t, cover) = l.stage_background(&ctx).expect("the briefing picture");
        assert!(cover, "a briefing picture covers the stage");
        assert_eq!(t.size(), [2, 2]);
        // A frame, once made, takes its place at its own pixels
        let frames = super::super::super::crosshair_frames::dir(&dir.path().join("scratch/user"), dir.path());
        std::fs::create_dir_all(&frames).unwrap();
        crate::png::write_png(&super::super::super::crosshair_frames::path(&frames, 0), 4, 2, &[9; 24]).unwrap();
        l.textures.retain(|k, _| !k.starts_with("frame"));
        let (t, cover) = l.stage_background(&ctx).unwrap();
        assert!(!cover);
        assert_eq!(t.size(), [4, 2]);
    }

    #[test]
    fn with_backgrounds_off_the_stage_shows_the_briefing_even_when_frames_are_made() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        std::fs::create_dir_all(dir.path().join("data/text/briefing")).unwrap();
        std::fs::write(dir.path().join("data/text/briefing/BT09_ASL.brf"), b"MSN_ASSAULT\nLOC\nDATE\nTIME\n\n1 // pictures\n\"bt09_pic.bmp\"\n\"BT09.asl\"\n1\n\"\" \"mo.bmp\" \"orders.txt\" \"mo.wav\"\n0\n0\n0\n").unwrap();
        std::fs::create_dir_all(dir.path().join("data/bitmap")).unwrap();
        std::fs::write(dir.path().join("data/bitmap/bt09_pic.rsb"), crosshair::rsb_565(2, 2, &[200; 4])).unwrap();
        let frames = super::super::super::crosshair_frames::dir(&dir.path().join("scratch/user"), dir.path());
        std::fs::create_dir_all(&frames).unwrap();
        crate::png::write_png(&super::super::super::crosshair_frames::path(&frames, 0), 4, 2, &[9; 24]).unwrap();
        let mut l = install(dir.path());
        l.options.crosshair_frames = false;
        on_crosshair(&mut l, &ctx);
        let (t, cover) = l.stage_background(&ctx).expect("the briefing picture");
        assert!(cover && t.size() == [2, 2], "the setting off shows the briefing, as its row says");
    }

    #[test]
    fn the_frames_are_taken_only_with_their_setting_on() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // An rr that makes nothing
        let rr = dir.path().join("rr");
        std::fs::write(&rr, "#!/bin/sh\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&rr, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut l = install(dir.path());
        l.rr = rr.clone();
        l.options.crosshair_frames = false;
        on_crosshair(&mut l, &ctx);
        assert!(l.xframes.is_none(), "off: none taken");
        let mut l = install(dir.path());
        l.rr = rr;
        assert!(l.options.crosshair_frames, "on at first");
        on_crosshair(&mut l, &ctx);
        assert!(l.xframes.is_some());
    }

    #[test]
    fn a_kept_set_the_install_lacks_shows_stock_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        l.reticle_set = "Gone - Away".to_string();
        on_crosshair(&mut l, &ctx);
        assert_eq!(l.xpage.cat, Category::Stock);
        let note = l.crosshair_foot().0.unwrap().0;
        assert_eq!(note, "Gone - Away is no longer in the install; Stock is used.");
    }

    #[test]
    fn the_stage_shows_the_lists_sights_with_their_names() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = install(dir.path());
        on_crosshair(&mut l, &ctx);
        let sights = l.stage_sights("default");
        assert_eq!(sights.iter().map(|s| s.shown.as_str()).collect::<Vec<_>>(), ["R6 Reticule", "Binocular"]);
        assert_eq!(sights[1].line, "Binoculars");
    }
}
