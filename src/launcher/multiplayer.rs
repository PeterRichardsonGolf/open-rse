//! MULTIPLAYER: host a team game or join one through rr's own network play (`rr --host --level`, `rr --connect`). The
//! page offers only what rr's flags take; lobby screens are not built.

use std::collections::{HashMap, HashSet};

use eframe::egui::{self, Align, Id, Pos2, Rect, Vec2};

use super::draw::Ink;
use super::focus::{Action, Dir};
use super::names;
use super::prompts::{Glyphs, Set};
use super::run::LaunchSpec;
use super::tokens::{BODY, DIM, HOVER, LINE, PANEL, SELECTED, SPACE, TEXT};
use super::widgets;
use crate::gamedata::fold;

/// The tabs and the box (48u), a level's row (64u: its name over its game's line), the gap between rows and inside a
/// row (8u), the inset of a row's words and the space under the tabs (16u)
const ROW: f32 = SPACE[4];
const LEVEL_ROW: f32 = SPACE[4] + SPACE[1];
const GAP: f32 = SPACE[0];
const PAD: f32 = SPACE[1];
/// The page's title and the level picked (OCRB18), a level's name and the box's label (OCRB16), the sentences (Noto
/// 16), a level's game line (Noto 15)
const TITLE_TEXT: u32 = 18;
const LIST_TEXT: u32 = 16;
const BODY_TEXT: f32 = 16.0;
const SUB_TEXT: f32 = 15.0;
/// The action row's items in their order: MAIN MENU (the back-like tertiary) at the left end, OPTIONS, the start (the
/// primary) at the right end
const ROW_ITEMS: [Action; 3] = [Action::Back, Action::Options, Action::Start];
const BOX_ID: &str = "mp-address";

/// The action row's item of `a`
pub fn row_item(a: Action) -> Option<usize> {
    ROW_ITEMS.iter().position(|x| *x == a)
}

/// The page's two tabs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Host,
    Join,
}

/// A level rr can host a team game on
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    /// What `rr --level` takes: the map's folder and name ("Arena/arena"), or its name alone
    pub arg: String,
    /// The map's name without its code, the line under it (its game and operation) and its game
    pub map: String,
    pub sub: String,
    pub game: String,
}

/// What the page asks of the window
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Stay,
    Start,
    Back,
    Options,
}

/// The page's words: the game's string table's where it has them, else the launcher's own
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub title: String,
    pub host: String,
    pub join: String,
    pub address: String,
    pub host_tip: String,
    pub join_tip: String,
    pub create: String,
    pub join_now: String,
    pub options: String,
    pub back: String,
    pub back_tip: String,
    /// The launcher's own: the box's hint, the notes of a list with no level and of one being read, and why an address
    /// does not start
    pub hint: String,
    pub none: String,
    pub reading: String,
    pub no_port: String,
    pub no_v6: String,
}

impl Words {
    /// `said(key, own)`: the string table's words for `key`, else `own`
    pub fn from(said: impl Fn(&str, &str) -> String) -> Words {
        Words {
            title: said("MPMW_TITLE", "Multiplayer"),
            host: said("MPMW_HOST", "Host"),
            join: said("MPMW_JOIN", "Join"),
            address: said("OMW_NETWORK", "Server address"),
            host_tip: said("MPMW_CREATE_GAME_TT", "Host a team game on a level"),
            join_tip: said("MPMW_MANUAL_JOIN_TT", "Join the game at a server's address"),
            create: said("MPMW_CREATE_GAME", "Host"),
            join_now: said("MPMW_JOIN", "Join"),
            options: said("MPMW_OPTIONS", "Options"),
            back: said("MPMW_MAIN_MENU", "Home"),
            back_tip: said("MPMW_MAIN_MENU_TT", "Back to HOME"),
            hint: "address:port".to_string(),
            none: "No level here has bases for a team game.".to_string(),
            reading: "Reading the levels…".to_string(),
            no_port: "Give the server as address:port, with no spaces.".to_string(),
            no_v6: "rr joins a server by its name or its IPv4 address, not an IPv6 one.".to_string(),
        }
    }
}

/// Whether an address names a host and a port together, as rr's `--connect` needs (outer spaces trimmed): a name of
/// letters, digits, dots, dashes and underscores, or an IPv4 address (digits and dots, read as one), then `:` and a port
/// (1 to 65535). rr's socket is IPv4: an IPv6 address in brackets is not taken. Whether the name is found is rr's to say
fn has_port(address: &str) -> bool {
    let Some((host, port)) = address.trim().rsplit_once(':') else { return false };
    let host_ok = if host.chars().all(|c| c.is_ascii_digit() || c == '.') {
        host.parse::<std::net::Ipv4Addr>().is_ok()
    } else {
        !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    };
    host_ok && port.parse::<u16>().is_ok_and(|p| p != 0)
}

/// Whether an address is an IPv6 one in brackets
fn bracketed(address: &str) -> bool {
    address.trim().starts_with('[')
}

/// The MULTIPLAYER page
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub tab: Tab,
    /// The level picked to host on (its `arg`)
    pub level: Option<String>,
    /// The server to join
    pub address: String,
    pub levels: Vec<Level>,
    /// The levels are being read (on a thread)
    pub reading: bool,
    /// The level the ring is on
    pub cursor: usize,
    /// The action row's item with the ring (None: the list or the box has it)
    pub row_focus: Option<usize>,
    /// How many levels the list shows (what Scroll moves the ring by)
    pub shown: usize,
    /// Where the tabs, the levels shown, the box, MAIN MENU and the primary were drawn last
    pub tab_rects: Vec<Rect>,
    pub level_rects: Vec<Rect>,
    pub box_rect: Option<Rect>,
    pub back_rect: Option<Rect>,
    pub primary_rect: Option<Rect>,
    /// The first level shown, the wheel's part of a row, and whether the list follows the ring
    top: usize,
    wheel: f32,
    follow: bool,
    /// A press of A on the box: the keys go into it
    edit: bool,
    /// The right stick was pushed last frame
    stick_held: bool,
    /// The levels read again changed the level picked (this frame's Start starts nothing)
    changed: bool,
    /// The levels were read once: only that first read picks a level of its own
    loaded: bool,
}

impl Page {
    /// The page on HOST with the list's first level picked
    pub fn new(levels: Vec<Level>) -> Page {
        let mut p = Page::default();
        p.set_levels(levels);
        p
    }

    /// The page while its levels are read
    pub fn reading() -> Page {
        Page { reading: true, ..Page::default() }
    }

    /// The levels read (again): the one picked stays picked while it is listed, else the first is
    /// The levels read (again): the one picked stays picked while it is listed; one that went leaves none picked (the
    /// player picks again); the first read picks the first
    pub fn set_levels(&mut self, levels: Vec<Level>) {
        self.levels = levels;
        self.reading = false;
        let had = self.level.take();
        let first = !std::mem::replace(&mut self.loaded, true);
        self.cursor = 0;
        match had.as_ref().and_then(|a| self.levels.iter().position(|l| &l.arg == a)) {
            Some(at) => self.pick(at),
            None if first && had.is_none() => self.pick(0),
            None => self.changed = had.is_some(),
        }
    }

    /// The right stick this frame (its value past the dead zone, None when let go): a push pages the list once, however
    /// long it is held (the pad sends its Scroll every frame it is held)
    pub fn stick(&mut self, v: Option<f32>) {
        let fresh = v.is_some() && !self.stick_held;
        self.stick_held = v.is_some();
        if let (true, Some(v)) = (fresh, v) {
            self.act(&[Action::Scroll(v.signum())], &mut Vec::new());
        }
    }

    /// The first level the list shows
    pub fn first_shown(&self) -> usize {
        self.top
    }

    /// What rr is started with for the tab shown
    pub fn spec(&self) -> LaunchSpec {
        match self.tab {
            Tab::Host => LaunchSpec { host: true, level: self.level.clone(), ..Default::default() },
            Tab::Join => LaunchSpec { connect: Some(self.address.trim().to_string()), ..Default::default() },
        }
    }

    /// Whether the tab shown has what its start needs
    pub fn can_start(&self) -> bool {
        match self.tab {
            Tab::Host => !self.reading && self.level.is_some(),
            Tab::Join => has_port(&self.address),
        }
    }

    /// Why what was typed does not start (an address with no port), for the page to say
    pub fn note<'a>(&self, w: &'a Words) -> Option<&'a str> {
        let why = if bracketed(&self.address) { &w.no_v6 } else { &w.no_port };
        (self.tab == Tab::Join && !self.address.trim().is_empty() && !has_port(&self.address)).then_some(why.as_str())
    }

    fn pick(&mut self, at: usize) {
        if let Some(l) = self.levels.get(at) {
            self.cursor = at;
            self.level = Some(l.arg.clone());
            self.follow = true;
        }
    }

    /// The frame's pad and key actions; the ones the action row takes are left in `row` for it
    pub fn act(&mut self, acts: &[Action], row: &mut Vec<Action>) -> Out {
        let mut out = Out::Stay;
        let last = self.levels.len().saturating_sub(1);
        for &a in acts {
            // The action row holds the ring: the moves, A and B are its own
            if self.row_focus.is_some() && matches!(a, Action::Move(_) | Action::Confirm | Action::Back) {
                row.push(a);
                continue;
            }
            match (a, self.tab) {
                (Action::LB, _) => self.show_tab(Tab::Host),
                (Action::RB, _) => self.show_tab(Tab::Join),
                (Action::Move(Dir::Up), Tab::Host) => self.pick(self.cursor.saturating_sub(1)),
                // Down past the last level, or from the box, puts the ring on the action row's OPTIONS
                (Action::Move(Dir::Down), Tab::Host) if self.cursor < last => self.pick(self.cursor + 1),
                (Action::Move(Dir::Down), _) => self.row_focus = row_item(Action::Options),
                // Scroll (the right stick, Page Up / Down) moves the ring a page of levels
                // (not while the action row has the ring: the list it hides stays as it is)
                (Action::Scroll(v), Tab::Host) if v > 0.0 && self.row_focus.is_none() => self.pick((self.cursor + self.shown.max(1)).min(last)),
                (Action::Scroll(v), Tab::Host) if v < 0.0 && self.row_focus.is_none() => self.pick(self.cursor.saturating_sub(self.shown.max(1))),
                // A on a level picks it and moves the ring to the start; on the box it puts the keys in the box
                // (with no level listed, or while they are read, there is nothing to start: the ring stays)
                (Action::Confirm, Tab::Host) if !self.reading && !self.levels.is_empty() => {
                    self.pick(self.cursor);
                    self.row_focus = row_item(Action::Start);
                }
                (Action::Confirm, Tab::Join) => self.edit = true,
                (Action::Start, _) if self.can_start() => out = Out::Start,
                (Action::Back, _) => out = Out::Back,
                _ => {}
            }
        }
        out
    }

    fn show_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.row_focus = None;
    }

    /// Draws the page and takes the frame's actions (`acts`: the pad's and the keys', none while the box has the keys:
    /// `typing`) and the mouse (a right-click on the page's ground is a Back); `say`: a start under way or one that
    /// failed, said under the tooltip
    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, ink: &Ink, g: &mut Glyphs, set: Set, ui: &mut egui::Ui, w: &Words, acts: &[Action], typing: bool, say: Option<&str>) -> Out {
        let cx = ink.cx;
        let (ctx, u) = (cx.ctx.clone(), cx.u);
        let win = ctx.content_rect();
        // The ground first, under every control: a right-click on it is a Back
        let ground = ui.interact(win, Id::unique("mp-ground"), egui::Sense::click());
        let grid = super::ops_layout::page_grid([win.width(), win.height()]);
        let mut row_acts = Vec::new();
        let level_before = self.level.clone();
        let mut out = if typing { Out::Stay } else { self.act(acts, &mut row_acts) };
        // The title in the header band, a rule under it
        let (header, left, right) = (cx.rect(&grid.header), cx.rect(&grid.left), cx.rect(&grid.right));
        ink.say_in(TITLE_TEXT, Rect::from_min_max(Pos2::new(left.left(), header.top()), header.max), Align::Min, 0.0, &w.title, TEXT);
        ink.fill(Rect::from_min_size(Pos2::new(0.0, header.bottom()), Vec2::new(win.width(), u.max(1.0))), LINE);
        // The tabs, side by side over the left column
        let tab_w = (left.width() - GAP * u) / 2.0;
        self.tab_rects = (0..2).map(|k| Rect::from_min_size(Pos2::new(left.left() + k as f32 * (tab_w + GAP * u), left.top()), Vec2::new(tab_w, ROW * u))).collect();
        for (k, (tab, label)) in [(Tab::Host, &w.host), (Tab::Join, &w.join)].into_iter().enumerate() {
            let count = (tab == Tab::Host && !self.reading).then_some(self.levels.len());
            if widgets::tab(ink, ui, Id::unique(("mp-tab", k)), self.tab_rects[k], label, count, self.tab == tab).clicked() {
                self.show_tab(tab);
            }
        }
        let body = Rect::from_min_max(Pos2::new(left.left(), self.tab_rects[0].bottom() + PAD * u), left.max);
        let ring = self.row_focus.is_none() && !typing;
        match self.tab {
            Tab::Host => {
                self.box_rect = None;
                self.draw_levels(ink, ui, body, w, ring);
            }
            Tab::Join => {
                self.level_rects.clear();
                self.draw_box(ink, ui, body, w, ring && !super::ops_gear::typing(&ctx));
            }
        }
        // The action row: MAIN MENU, OPTIONS, and the tab's start as the primary
        let row = cx.rect(&grid.action);
        let word = if self.tab == Tab::Host { &w.create } else { &w.join_now };
        let tertiary = Some((ROW_ITEMS[0], w.back.as_str()));
        let secondaries = [(ROW_ITEMS[1], w.options.as_str())];
        let primary = Some((ROW_ITEMS[2], word.as_str(), self.can_start()));
        let items = widgets::row_items(ink, g, set, row, tertiary, &secondaries, primary);
        let rect_of = |a: Action| items.iter().find(|i| i.act == a).map(|i| i.rect);
        (self.back_rect, self.primary_rect) = (rect_of(Action::Back), rect_of(Action::Start));
        // The right column: the level picked, the tab's tooltip (MAIN MENU's while it has the ring or the mouse), why
        // the address does not start, what the launcher has to say
        let mut y = right.top();
        if let (Tab::Host, Some(l)) = (self.tab, self.level.as_ref().and_then(|a| self.levels.iter().find(|l| &l.arg == a))) {
            ink.say(TITLE_TEXT, Pos2::new(right.left(), y), Align::Min, &l.map, TEXT);
            y += ink.face.height(&ctx, TITLE_TEXT, u) + GAP * u;
            if !l.sub.is_empty() {
                let g = ink.body_galley(BODY_TEXT, &l.sub, DIM, right.width());
                y += g.size().y;
                cx.p.galley(Pos2::new(right.left(), y - g.size().y), g, DIM);
            }
            y += PAD * u;
        }
        let on_back = self.row_focus == row_item(Action::Back) || ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| self.back_rect.is_some_and(|r| r.contains(p)));
        let tip = if on_back { &w.back_tip } else if self.tab == Tab::Host { &w.host_tip } else { &w.join_tip };
        for text in [Some(tip.as_str()), self.note(w), say].into_iter().flatten() {
            let g = ink.body_galley(BODY_TEXT, text, BODY, right.width());
            let h = g.size().y;
            cx.p.galley(Pos2::new(right.left(), y), g, BODY);
            y += h + PAD * u;
        }
        match widgets::action_row(ink, g, set, ui, Id::unique("mp-row"), row, tertiary, &secondaries, primary, &row_acts, &mut self.row_focus) {
            Some(Action::Back) => out = Out::Back,
            Some(Action::Options) => out = Out::Options,
            Some(Action::Start) => out = Out::Start,
            _ => {}
        }
        if ground.secondary_clicked() && !typing {
            out = Out::Back;
        }
        // A Start in the frame the level picked changed (read again, or moved) starts nothing: the player sees the pick first
        if out == Out::Start && (std::mem::take(&mut self.changed) || self.level != level_before) && self.tab == Tab::Host {
            out = Out::Stay;
        }
        self.changed = false;
        out
    }

    /// Who has the page's input: its tab and the action row's ring (a press of A under way when it changes is dropped)
    pub fn input_owner(&self) -> (Tab, Option<usize>) {
        (self.tab, self.row_focus)
    }

    /// HOST's levels in `area`: a click picks one, the wheel scrolls, the ring's row is kept in sight
    fn draw_levels(&mut self, ink: &Ink, ui: &egui::Ui, area: Rect, w: &Words, ring: bool) {
        let (ctx, u) = (ink.cx.ctx.clone(), ink.cx.u);
        self.level_rects.clear();
        if self.reading || self.levels.is_empty() {
            let note = if self.reading { &w.reading } else { &w.none };
            ink.cx.p.galley(area.min, ink.body_galley(BODY_TEXT, note, DIM, area.width()), DIM);
            return;
        }
        let pitch = (LEVEL_ROW + GAP) * u;
        let shown = (((area.height() + GAP * u) / pitch).floor() as usize).max(1);
        self.shown = shown;
        let most = self.levels.len().saturating_sub(shown);
        let (over, dy) = ctx.input(|i| (i.pointer.hover_pos().is_some_and(|p| area.contains(p)), i.smooth_scroll_delta.y));
        if over && dy != 0.0 {
            self.wheel -= dy / pitch;
            self.follow = false;
            let rows = self.wheel.trunc();
            self.wheel -= rows;
            self.top = (self.top as f32 + rows).clamp(0.0, most as f32) as usize;
        }
        if std::mem::take(&mut self.follow) {
            if self.cursor < self.top {
                self.top = self.cursor;
            } else if self.cursor >= self.top + shown {
                self.top = self.cursor + 1 - shown;
            }
        }
        self.top = self.top.min(most);
        for at in self.top..(self.top + shown).min(self.levels.len()) {
            let r = Rect::from_min_size(Pos2::new(area.left(), area.top() + (at - self.top) as f32 * pitch), Vec2::new(area.width(), LEVEL_ROW * u));
            let resp = ui.interact(r, Id::unique(("mp-level", at)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                self.pick(at);
                self.row_focus = None;
            }
            let level = &self.levels[at];
            let picked = self.level.as_deref() == Some(level.arg.as_str());
            ink.round(r, super::tokens::RADIUS, if picked { SELECTED } else { PANEL });
            if resp.hovered() {
                ink.outline(r, 1.0, HOVER);
            }
            let colour = if picked { TEXT } else { BODY };
            if level.sub.is_empty() {
                ink.say_in(LIST_TEXT, r, Align::Min, PAD * u, &level.map, colour);
            } else {
                // The map's name over its game's line
                ink.say(LIST_TEXT, Pos2::new(r.left() + PAD * u, r.top() + GAP * u), Align::Min, &level.map, colour);
                let g = ink.body_galley(SUB_TEXT, &level.sub, DIM, r.width() - 2.0 * PAD * u);
                ink.cx.p.galley(Pos2::new(r.left() + PAD * u, r.bottom() - GAP * u - g.size().y), g, DIM);
            }
            if ring && at == self.cursor {
                ink.ring(r);
            }
            self.level_rects.push(r);
        }
    }

    /// JOIN's address box in `area`, under its label: letters go to it while it has the keys (a click, or A on it)
    fn draw_box(&mut self, ink: &Ink, ui: &mut egui::Ui, area: Rect, w: &Words, ring: bool) {
        let (ctx, u) = (ink.cx.ctx.clone(), ink.cx.u);
        ink.say(LIST_TEXT, area.min, Align::Min, &w.address, BODY);
        let top = area.top() + ink.face.height(&ctx, LIST_TEXT, u) + GAP * u;
        let r = Rect::from_min_size(Pos2::new(area.left(), top), Vec2::new(area.width(), ROW * u));
        self.box_rect = Some(r);
        let id = Id::unique(BOX_ID);
        let edit = egui::TextEdit::singleline(&mut self.address).id(id).hint_text(w.hint.as_str()).font(ink.body_font(BODY_TEXT)).margin(Vec2::new(PAD * u, GAP * u)).min_size(r.size());
        ui.put(r, edit);
        if std::mem::take(&mut self.edit) {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        if ring {
            ink.ring(r);
        }
    }
}

/// The level a multiplayer mission file (`stem`, its file name without extension) is for, when it lists bases for a
/// team game (what rr's host needs): its map's folder and name (the first quoted line and the `// Map Directory` line,
/// as rr matches a mission to its map), and the mission's name (the `// Mission Name` line, through the string table;
/// the map's file name without one) as the launcher names levels (`names::level_name`: the map's name without its
/// code, over its game and operation)
pub fn level_of(stem: &str, text: &str, strings: &HashMap<String, String>) -> Option<Level> {
    let quoted = |l: &str| l.split('"').nth(1).map(str::to_string);
    let map = text.lines().map(str::trim).find(|l| l.starts_with('"')).and_then(quoted)?;
    if crate::levels::bases_in(text).is_empty() {
        return None;
    }
    let file = std::path::Path::new(&map).file_stem()?.to_string_lossy().into_owned();
    let folder = text.lines().find(|l| l.contains("// Map Directory")).and_then(quoted).filter(|f| !f.is_empty());
    let name = text.lines().find(|l| l.contains("// Mission Name")).and_then(quoted).filter(|n| !n.is_empty());
    let title = name.map_or_else(|| file.clone(), |n| strings.get(&n).cloned().unwrap_or(n));
    let n = names::level_name(stem, &title, strings, None);
    let arg = folder.map_or_else(|| file.clone(), |f| format!("{f}/{file}"));
    Some(Level { arg, sub: names::sub_line(&n), map: n.map, game: n.game })
}

/// Where a game comes in the launcher's list of games (`names::PACKS`); a level of no listed game after them all
fn game_rank(game: &str) -> usize {
    names::PACKS.iter().position(|(_, g)| *g == game).unwrap_or(names::PACKS.len())
}

/// The levels from the multiplayer missions (`(file stem, text)`) that rr can find by `--level`: its maps
/// (`levels::list_levels`, as folder and name) hold the one named (a name alone must name one map), each level once,
/// grouped by the game it comes from and by name inside one
pub fn hosted(texts: impl IntoIterator<Item = (String, String)>, maps: &[(String, String)], strings: &HashMap<String, String>) -> Vec<Level> {
    let found = |arg: &str| {
        let want = fold(arg);
        let n = maps.iter().filter(|(dir, name)| match want.split_once('/') {
            Some((d, m)) => fold(dir) == d && fold(name) == m,
            None => fold(name) == want,
        }).count();
        n == 1
    };
    let mut seen = HashSet::new();
    let mut out: Vec<Level> = texts.into_iter().filter_map(|(stem, t)| level_of(&stem, &t, strings)).filter(|l| found(&l.arg) && seen.insert(fold(&l.arg))).collect();
    out.sort_by(|a, b| (game_rank(&a.game), fold(&a.map), fold(&a.arg)).cmp(&(game_rank(&b.game), fold(&b.map), fold(&b.arg))));
    out
}

/// The levels of the game's multiplayer missions (`*_MUL.mis`, Latin-1 as the game's text files) rr can host on
pub fn levels(strings: &HashMap<String, String>) -> Vec<Level> {
    let maps: Vec<(String, String)> = crate::levels::list_levels().into_iter().map(|(dir, name, _)| (dir, name)).collect();
    let texts = crate::gamedata::list("data/mission").into_iter()
        .filter(|p| p.file_name().is_some_and(|n| fold(&n.to_string_lossy()).ends_with("_mul.mis")))
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), crate::gamedata::read(&p).ok()?)))
        .map(|(stem, bytes)| (stem, bytes.iter().map(|&b| b as char).collect::<String>()));
    hosted(texts, &maps, strings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::focus::Dir;
    use super::super::run::command_line;

    fn words(spec: &LaunchSpec) -> Vec<String> {
        command_line(spec).into_iter().map(|w| w.to_string_lossy().into_owned()).collect()
    }

    fn level(arg: &str, map: &str, game: &str) -> Level {
        Level { arg: arg.into(), map: map.into(), sub: game.into(), game: game.into() }
    }

    fn arena() -> Level {
        level("Arena/arena", "Arena War", "Black Ops")
    }

    #[test]
    fn host_and_join_make_rr_s_own_flags() {
        let mut p = Page { levels: vec![arena()], ..Page::default() };
        assert!(!p.can_start(), "no level picked");
        p.level = Some("Arena/arena".into());
        assert!(p.can_start());
        assert_eq!(words(&p.spec()), ["--host", "--level", "Arena/arena"]);
        p.tab = Tab::Join;
        assert!(!p.can_start(), "no address");
        p.address = " server:4000 ".into();
        assert!(p.can_start());
        assert_eq!(words(&p.spec()), ["--connect", "server:4000"]);
    }

    #[test]
    fn join_needs_the_servers_port() {
        let mut p = Page { tab: Tab::Join, ..Page::default() };
        let w = Words::from(|_, own| own.to_string());
        assert_eq!(p.note(&w), None, "nothing typed: nothing to say");
        for typed in ["server", "server:", ":4000", "server:port", "server:70000", "server name:4000", "a:b:4000", "server :4000"] {
            p.address = typed.into();
            assert!(!p.can_start(), "{typed} starts");
            assert_eq!(p.note(&w), Some(w.no_port.as_str()), "{typed}");
            let mut row = Vec::new();
            assert_eq!(p.act(&[Action::Start], &mut row), Out::Stay);
        }
        for typed in ["server:27960", "other:4000", " server:4000 ", "other-host_2:4000"] {
            p.address = typed.into();
            assert!(p.can_start(), "{typed}");
            assert_eq!(p.note(&w), None);
        }
    }

    const MUL: &str = "\"arena.map\"\t// Map Filename\n\"Arena\"\t// Map Directory\n\"BO Arena War\"\t// Mission Name\n\"NONE\"\t// Default Plan\n\n\
        1\t\t// Number of base pairs\n\"BLUE VS GOLD\"\n0 0 0\n10 0 10\n\"BLUE BASE\"\n100 0 100\n110 0 110\n\"GOLD BASE\"\n";

    fn mul(map: &str, folder: &str, name: &str) -> String {
        MUL.replace("arena.map", map).replace("\"Arena\"", &format!("\"{folder}\"")).replace("BO Arena War", name)
    }

    #[test]
    fn a_level_is_offered_only_with_bases_for_a_team_game() {
        let none = HashMap::new();
        assert_eq!(level_of("BO_Arena_MUL", MUL, &none), Some(arena()));
        // No bases: rr's host could not start a team game there
        assert_eq!(level_of("BO_Arena_MUL", &MUL.replace("1\t\t// Number", "0\t\t// Number"), &none), None);
        assert_eq!(level_of("a_mul", "\"a.map\"\n\"A\"\t// Map Directory\n\"x\"\n", &none), None);
        // No folder named: the map's name alone
        let bare = MUL.replace("\"Arena\"\t// Map Directory\n", "");
        assert_eq!(level_of("BO_Arena_MUL", &bare, &none).map(|l| l.arg), Some("arena".to_string()));
    }

    #[test]
    fn a_level_is_named_by_its_map_without_the_code_over_its_game_and_operation() {
        let strings = HashMap::from([("MSN_NAME_BT01".to_string(), "Op Day".to_string()), ("MPN_BT01".to_string(), "BT01 Japanese Embassy".to_string())]);
        let l = level_of("bt01_mul", &mul("bt01.map", "BT01", "MPN_BT01"), &strings).unwrap();
        assert_eq!((l.map.as_str(), l.sub.as_str(), l.game.as_str()), ("Japanese Embassy", "Black Thorn \u{b7} Op Day", "Black Thorn"));
        // The levels are grouped by the game they come from (in the launcher's list of games), by name inside one; a
        // level of no listed game comes last, after Black Ops's
        let maps: Vec<(String, String)> = ["rsmp01", "bt01", "bt02", "arena", "gone"].iter().map(|m| (m.to_uppercase(), m.to_string())).collect();
        let texts = [
            ("arena_mul", MUL.replace("\"Arena\"", "\"ARENA\"")),
            ("gone_mul", mul("gone.map", "GONE", "Gone")),
            ("bt02_mul", mul("bt02.map", "BT02", "BT02 Cruise Ship")),
            ("rsmp01_mul", mul("rsmp01.map", "RSMP01", "RSMP01 Chalet")),
            ("bt01_mul", mul("bt01.map", "BT01", "BT01 Japanese Embassy")),
        ].map(|(s, t)| (s.to_string(), t));
        let got: Vec<String> = hosted(texts, &maps, &HashMap::new()).into_iter().map(|l| l.map).collect();
        assert_eq!(got, ["Chalet", "Cruise Ship", "Japanese Embassy", "Arena War", "Gone"]);
    }

    #[test]
    fn the_levels_are_the_maps_rr_finds_once_each_by_name() {
        let none = HashMap::new();
        let bern = mul("bern.map", "Bern", "Bern");
        let gone = mul("gone.map", "Gone", "Gone");
        let maps = [("ARENA".to_string(), "Arena".to_string()), ("Bern".to_string(), "bern".to_string())];
        let texts = [("a", MUL.to_string()), ("b", bern), ("c", MUL.to_lowercase()), ("d", gone)].map(|(s, t)| (s.to_string(), t));
        let got = hosted(texts, &maps, &none);
        assert_eq!(got.iter().map(|l| l.arg.as_str()).collect::<Vec<_>>(), ["Arena/arena", "Bern/bern"], "by game then name, once, only maps rr has");
        // A name alone that two folders hold: rr could not tell which
        let bare = MUL.replace("\"Arena\"\t// Map Directory\n", "");
        let two = [("A".to_string(), "arena".to_string()), ("B".to_string(), "arena".to_string())];
        assert!(hosted([("a".to_string(), bare.clone())], &two, &none).is_empty());
        assert_eq!(hosted([("a".to_string(), bare)], &two[..1], &none).len(), 1);
    }

    #[test]
    fn levels_read_again_keep_the_pick_and_the_address() {
        let bern = level("Bern/bern", "Bern", "");
        let mut p = Page::reading();
        assert!(p.reading && p.levels.is_empty());
        p.set_levels(vec![arena(), bern.clone()]);
        assert!(!p.reading);
        assert_eq!(p.level.as_deref(), Some("Arena/arena"), "the first level picked");
        p.pick(1);
        p.address = "server:4000".into();
        p.tab = Tab::Join;
        p.reading = true;
        p.set_levels(vec![bern.clone(), arena()]);
        assert_eq!((p.level.as_deref(), p.cursor, p.address.as_str(), p.tab), (Some("Bern/bern"), 0, "server:4000", Tab::Join));
        // The level picked is gone: none is picked until the player picks one
        p.set_levels(vec![arena()]);
        assert_eq!((p.level.as_deref(), p.cursor), (None, 0));
    }

    #[test]
    fn the_pad_and_keys_move_tabs_levels_and_the_row() {
        let mut p = Page::new(vec![arena(), level("Bern/bern", "Bern", "")]);
        let mut row = Vec::new();
        // The list's first level is the one picked when the page opens on it
        assert_eq!(p.level.as_deref(), Some("Arena/arena"));
        assert_eq!(p.act(&[Action::Move(Dir::Down)], &mut row), Out::Stay);
        assert_eq!((p.cursor, p.level.as_deref()), (1, Some("Bern/bern")));
        assert_eq!(p.act(&[Action::Move(Dir::Up)], &mut row), Out::Stay);
        assert_eq!(p.level.as_deref(), Some("Arena/arena"));
        // Down past the last level puts the ring on the action row's OPTIONS, whose moves are then the row's
        p.act(&[Action::Move(Dir::Down), Action::Move(Dir::Down)], &mut row);
        assert_eq!(p.row_focus, row_item(Action::Options));
        p.act(&[Action::Move(Dir::Right), Action::Confirm], &mut row);
        assert_eq!(row, [Action::Move(Dir::Right), Action::Confirm]);
        // A on a level puts the ring on the start
        p.row_focus = None;
        row.clear();
        p.act(&[Action::Confirm], &mut row);
        assert_eq!(p.row_focus, row_item(Action::Start));
        p.row_focus = None;
        // Start (F) starts what can start; B (Esc) leaves
        assert_eq!(p.act(&[Action::Start], &mut row), Out::Start);
        assert_eq!(p.act(&[Action::Back], &mut row), Out::Back);
        // RB (E) and LB (Q) switch the tabs
        p.act(&[Action::RB], &mut row);
        assert_eq!(p.tab, Tab::Join);
        assert_eq!(p.act(&[Action::Start], &mut row), Out::Stay, "nothing to join yet");
        p.act(&[Action::LB], &mut row);
        assert_eq!(p.tab, Tab::Host);
        assert!(row.is_empty());
    }

    #[test]
    fn scroll_moves_the_ring_a_page_of_levels() {
        let levels: Vec<Level> = (0..30).map(|k| level(&format!("L/l{k}"), &format!("Level {k}"), "")).collect();
        let mut p = Page::new(levels);
        p.shown = 10;
        let mut row = Vec::new();
        p.act(&[Action::Scroll(1.0)], &mut row);
        assert_eq!((p.cursor, p.level.as_deref()), (10, Some("L/l10")));
        p.act(&[Action::Scroll(1.0), Action::Scroll(1.0)], &mut row);
        assert_eq!(p.cursor, 29, "stops at the last");
        p.act(&[Action::Scroll(-1.0)], &mut row);
        assert_eq!(p.cursor, 19);
        p.act(&[Action::Scroll(-1.0), Action::Scroll(-1.0)], &mut row);
        assert_eq!(p.cursor, 0, "stops at the first");
    }

    #[test]
    fn a_held_stick_pages_once_per_push_and_the_keys_page_each_press() {
        let levels: Vec<Level> = (0..30).map(|k| level(&format!("L/l{k}"), &format!("Level {k}"), "")).collect();
        let mut p = Page::new(levels);
        p.shown = 10;
        for _ in 0..5 {
            p.stick(Some(0.7));
        }
        assert_eq!(p.cursor, 10, "one held push, one page");
        p.stick(Some(-0.7));
        assert_eq!(p.cursor, 10, "still held");
        p.stick(None);
        p.stick(Some(0.7));
        assert_eq!(p.cursor, 20, "a new push, a new page");
        p.stick(None);
        let mut row = Vec::new();
        p.act(&[Action::Scroll(-1.0)], &mut row);
        p.act(&[Action::Scroll(-1.0)], &mut row);
        assert_eq!(p.cursor, 0, "each Page Up press pages");
    }

    #[test]
    fn scroll_and_a_leave_the_list_alone_while_the_row_or_the_reading_has_it() {
        let levels: Vec<Level> = (0..30).map(|k| level(&format!("L/l{k}"), &format!("Level {k}"), "")).collect();
        let mut p = Page::new(levels);
        p.shown = 10;
        p.row_focus = row_item(Action::Options);
        let mut row = Vec::new();
        p.act(&[Action::Scroll(1.0)], &mut row);
        p.stick(Some(0.7));
        assert_eq!((p.cursor, p.level.as_deref(), p.row_focus), (0, Some("L/l0"), row_item(Action::Options)), "the row keeps the ring, the list stays");
        assert!(row.is_empty());
        // A while the levels are read: nothing to start, the ring stays on the list
        let mut r = Page::reading();
        r.act(&[Action::Confirm], &mut row);
        assert_eq!(r.row_focus, None);
        let mut empty = Page::new(Vec::new());
        empty.act(&[Action::Confirm], &mut row);
        assert_eq!(empty.row_focus, None);
    }

    #[test]
    fn host_waits_for_its_levels_and_a_level_that_went_needs_a_fresh_pick() {
        let bern = level("Bern/bern", "Bern", "");
        let mut p = Page::new(vec![arena(), bern.clone()]);
        p.pick(1);
        assert!(p.can_start());
        // Read again: no start while the levels are read
        p.reading = true;
        assert!(!p.can_start(), "HOST offered its old pick while the levels were read");
        let mut row = Vec::new();
        assert_eq!(p.act(&[Action::Start], &mut row), Out::Stay);
        // The pick went: nothing is picked, Start does nothing, A picks the level the ring is on
        p.set_levels(vec![arena()]);
        assert!(!p.can_start(), "a level the player did not pick was offered");
        assert_eq!(p.act(&[Action::Start], &mut row), Out::Stay);
        p.act(&[Action::Confirm], &mut row);
        assert_eq!(p.level.as_deref(), Some("Arena/arena"));
        assert!(p.can_start());
    }

    #[test]
    fn join_refuses_an_ipv6_address_and_a_malformed_ipv4_one_saying_why() {
        let mut p = Page { tab: Tab::Join, ..Page::default() };
        let w = Words::from(|_, own| own.to_string());
        assert!(!w.no_v6.is_empty());
        for typed in ["[abcd:ef]:4000", "[abc]:4000"] {
            p.address = typed.into();
            assert!(!p.can_start(), "{typed} starts: rr's socket is IPv4");
            assert_eq!(p.note(&w), Some(w.no_v6.as_str()), "{typed}");
        }
        // Four numbers and dots is an IPv4 address: std's reading of one decides
        let bad = [999, 1, 1, 1].map(|n| n.to_string()).join(".");
        p.address = format!("{bad}:4000");
        assert!(!p.can_start(), "{bad} starts");
        let good = [10, 0, 0, 1].map(|n| n.to_string()).join(".");
        p.address = format!("{good}:4000");
        assert!(p.can_start(), "{good} does not start");
    }

    #[test]
    fn every_refresh_that_drops_the_pick_leaves_none_picked() {
        let bern = level("Bern/bern", "Bern", "");
        let mut p = Page::new(vec![arena(), bern.clone()]);
        p.pick(1);
        p.set_levels(vec![arena()]);
        assert_eq!(p.level, None);
        p.set_levels(vec![arena()]);
        assert_eq!(p.level, None, "the second read picked the first level");
    }
}
