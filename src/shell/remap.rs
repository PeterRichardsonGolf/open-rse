//! The REMAP KEYS window over the options window: a group of actions at a time, each with the key
//! that does it

use super::layout::{Kind, Widget};
use super::tables::Tables;
use super::{Draw, Shell, GRID};
use crate::binds::{Input, DEFAULT_BINDS, PLAN_KEYS};

/// What a row of the window stands for
#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    /// An action or command a key is bound to, as a bind line writes it
    Bound(&'static str),
    /// A key of the planning map
    Plan(u8),
    /// An action this engine has not: the row shows the original's key and stays dark
    Lacking(Option<Input>),
}

use Act::{Bound, Lacking, Plan};

/// The eight groups, their rows in the original's order
pub const GROUPS: [&[Act]; 8] = [
    // MOVEMENT
    &[Bound("+forward"), Bound("+back"), Bound("+moveleft"), Bound("+moveright"), Bound("+turnleft"), Bound("+turnright"), Bound("+lookup"), Bound("+lookdown"), Bound("togglecrouch"), Bound("+speed"), Bound("+peekleft"), Bound("+peekright")],
    // ACTION
    &[Bound("use"), Bound("+attack"), Bound("reload"), Bound("firemode"), Bound("primary"), Bound("secondary"), Bound("item1"), Bound("item2"), Bound("nextitem")],
    // TEAM
    &[Bound("team prev"), Bound("team next"), Bound("squad hold"), Bound("team roe"), Bound("team speed"), Bound("team status"), Bound("gocode a"), Bound("gocode b"), Bound("gocode c"), Bound("gocode d"), Bound("team observe"), Bound("team holdcontrol"), Bound("team snipercontrol"), Bound("team flash"), Bound("team frag"), Bound("team breach"), Bound("team snipe"), Bound("team cover"), Bound("team defend")],
    // VIEW
    &[Bound("+walk"), Bound("nightvision"), Bound("view"), Bound("viewsize bigger"), Bound("viewsize smaller"), Bound("map"), Bound("map zoomin"), Bound("map zoomout"), Bound("map watchnext"), Bound("+centerview"), Bound("actionbar maps"), Bound("actionbar orders")],
    // COMMUNICATION
    &[Lacking(Some(Input::Apostrophe)), Lacking(Some(Input::Enter)), Lacking(Some(Input::RightAlt))],
    // OPTION
    &[Bound("autoaim"), Bound("reticle"), Bound("status"), Lacking(Some(Input::F12))],
    // PLANNING
    &[Plan(0), Plan(1), Plan(2), Plan(3), Plan(4), Plan(5), Plan(6), Plan(7), Plan(8), Plan(9), Plan(10), Plan(11), Plan(12), Plan(13)],
    // MP BOUND KEYS
    &[Lacking(Some(Input::Num0)), Lacking(Some(Input::Num1)), Lacking(Some(Input::Num2)), Lacking(Some(Input::Num3)), Lacking(Some(Input::Num4)), Lacking(Some(Input::Num5)), Lacking(Some(Input::Num6)), Lacking(Some(Input::Num7)), Lacking(Some(Input::Num8)), Lacking(Some(Input::Num9))],
];

/// The keys as they are bound: each key's command, and each planning row's key
#[derive(Clone, PartialEq)]
pub struct Keys {
    pub main: Vec<(Input, String)>,
    pub plan: Vec<(Input, u8)>,
}

impl Default for Keys {
    /// The built-in keys
    fn default() -> Self {
        let main = DEFAULT_BINDS.iter().filter_map(|line| {
            let (key, target) = line.strip_prefix("bind ")?.split_once(' ')?;
            Some((Input::from_name(key)?, target.trim_matches('"').to_string()))
        }).collect();
        Keys { main, plan: PLAN_KEYS.iter().enumerate().map(|(n, (_, k))| (*k, n as u8)).collect() }
    }
}

/// The original's number for a key, which orders the keys and numbers their names; None for a key
/// it has not
fn code(key: Input) -> Option<u32> {
    use Input::*;
    let letters = |from: Input, first: u8| first as u32 + (key as u32 - from as u32);
    if (A..=Z).contains(&key) {
        return Some(letters(A, b'A'));
    }
    if (Num0..=Num9).contains(&key) {
        return Some(letters(Num0, b'0'));
    }
    const FROM_ESCAPE: [Input; 66] = [
        Escape, LeftShift, RightShift, LeftCtrl, RightCtrl, LeftAlt, RightAlt, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15,
        Backspace, Tab, Enter, Pause, Space, PageUp, PageDown, End, Home, LeftArrow, UpArrow, RightArrow, DownArrow, Insert, Delete,
        Kp0, Kp1, Kp2, Kp3, Kp4, Kp5, Kp6, Kp7, Kp8, Kp9, KpStar, KpPlus, KpMinus, KpPeriod, KpSlash, NumLock, ScrollLock, CapsLock,
        Semicolon, Equals, Comma, Minus, Period, Slash, Grave, LeftBracket, Backslash, RightBracket, Apostrophe,
    ];
    const MOUSE: u32 = 0xc2;
    match key {
        Mouse1 => Some(MOUSE),
        Mouse2 => Some(MOUSE + 1),
        Mouse3 => Some(MOUSE + 2),
        WheelUp => Some(0x165),
        WheelDown => Some(0x166),
        _ => FROM_ESCAPE.iter().position(|k| *k == key).map(|n| 0x80 + n as u32),
    }
}

/// The name a row shows for its key
pub fn key_name(key: Option<Input>, tables: &Tables) -> String {
    let Some(key) = key else { return "--------".to_string() };
    match code(key) {
        Some(c) if c >= 0x80 => tables.text(&format!("RC_KEY_TEXT_{}", c - 0x7f)),
        Some(c) => char::from(c as u8).to_string(),
        None => "-----".to_string(),
    }
}

/// The first key of those, as the original orders them
fn first(keys: impl Iterator<Item = Input>) -> Option<Input> {
    keys.filter(|k| !k.is_pad()).min_by_key(|k| (code(*k).unwrap_or(u32::MAX), *k))
}

impl Keys {
    /// The key a row shows
    pub fn of(&self, act: Act) -> Option<Input> {
        match act {
            Bound(c) => first(self.main.iter().filter(|(_, t)| t == c).map(|(k, _)| *k)),
            Plan(n) => first(self.plan.iter().filter(|(_, p)| *p == n).map(|(k, _)| *k)),
            Lacking(k) => k,
        }
    }

    /// The keys the console has now
    pub fn of_console<T>(console: &crate::console::Console<T>) -> Keys {
        let b = console.bindings();
        Keys { main: b.iter().map(|(k, t)| (k, console.target_text(t))).collect(), plan: b.plan_keys() }
    }

    /// The row's action on a pressed key, as a swap within the row's table: the key that did the
    /// action gets what the pressed key did, if anything
    fn give(&mut self, act: Act, key: Input) {
        let first = self.of(act);
        match act {
            Bound(c) => swap(&mut self.main, c.to_string(), first, key),
            Plan(n) => swap(&mut self.plan, n, first, key),
            Lacking(_) => {}
        }
    }

    /// The original's own keys, which DEFAULT sets: the built-in ones, but for the five that the
    /// built-in ones take from the key file of the install. A pad's buttons are left as they are
    fn the_originals(&self) -> Keys {
        let mut keys = Keys::default();
        keys.main.retain(|(k, _)| !k.is_pad());
        keys.main.extend(self.main.iter().filter(|(k, _)| k.is_pad()).cloned());
        for (key, command) in [(Input::Mouse2, "+speed"), (Input::LeftShift, "+walk"), (Input::Z, "reload"), (Input::R, "squad hold"), (Input::F, "team roe")] {
            keys.main.retain(|(k, _)| *k != key);
            keys.main.push((key, command.to_string()));
        }
        keys
    }

    /// The console's lines that turn these keys into those
    fn lines_to(&self, to: &Keys) -> Vec<String> {
        let mut lines = Vec::new();
        for &key in Input::ALL {
            let main = |keys: &Keys| keys.main.iter().find(|(k, _)| *k == key).map(|(_, c)| c.clone());
            match (main(self), main(to)) {
                (was, Some(c)) if was.as_ref() != Some(&c) => lines.push(format!("bind {} \"{}\"", key.name(), c.replace('\\', "\\\\").replace('"', "\\\""))),
                (Some(_), None) => lines.push(format!("unbind {}", key.name())),
                _ => {}
            }
            let plan = |keys: &Keys| keys.plan.iter().find(|(k, _)| *k == key).map(|(_, n)| *n);
            let now = plan(to);
            if plan(self) != now {
                let act = now.and_then(|n| PLAN_KEYS.get(n as usize)).map_or("none", |(name, _)| name);
                lines.push(format!("planbind {} {act}", key.name()));
            }
        }
        lines
    }
}

fn swap<T: Clone>(table: &mut Vec<(Input, T)>, act: T, first: Option<Input>, key: Input) {
    if first == Some(key) {
        return;
    }
    let take = |table: &mut Vec<(Input, T)>, key: Input| table.iter().position(|(k, _)| *k == key).map(|at| table.remove(at).1);
    let old = take(table, key);
    if let Some(first) = first {
        take(table, first);
        if let Some(old) = old {
            table.push((first, old));
        }
    }
    table.push((key, act));
}

// The window's buttons; 0 to 7 are the groups
const ACCEPT: i64 = 8;
const CANCEL: i64 = 9;
const DEFAULT: i64 = 10;
const EDIT: i64 = 11;
const IMPORT: i64 = 12;
const ROWS: i64 = 100;
const MESSAGES: usize = 7;

const BUTTON_X: i32 = 24;
const GROUP_TOP: i32 = 56;
const GROUP_PITCH: i32 = 32;
const IMPORT_Y: i32 = 322;
const ACCEPT_Y: i32 = 365;
const CANCEL_Y: i32 = 397;
const DEFAULT_Y: i32 = 429;
const EDIT_AT: [i32; 2] = [372, 352];
const FRAME: [f32; 4] = [166.0, 56.0, 446.0, 413.0];
const ROW_TOP: i32 = 64;
const ROW_PITCH: i32 = 20;
/// A row as the pointer takes it
const ROW: [i32; 3] = [174, 432, 18];
const KEY_BOX: [f32; 3] = [174.0, 90.0, 17.0];
const ACTION_BOX: [f32; 3] = [267.0, 337.0, 17.0];
const KEY_NAME: [f32; 2] = [175.0, 88.0];
const ACTION_NAME_X: f32 = 271.0;
const NAME_Y: f32 = 65.0;
const TITLE_AT: [f32; 2] = [27.0, 20.0];
const GROUP_TITLE_X: f32 = 307.0;
const TITLE_GAP: usize = 10;
const TITLE_FONT: &str = "IMPACT24_A";
const FONT: &str = "IMPACT14_A";
const WAITING_ART: &str = "keymappings_selection";

pub struct Remap {
    pub group: usize,
    pub widgets: Vec<Widget>,
    /// The keys as the window has them, which ACCEPT binds
    keys: Keys,
    /// The row that waits for a key
    waiting: Option<usize>,
    /// The options window's focus, to go back to
    return_focus: Option<usize>,
}

impl Shell {
    pub fn set_bindings(&mut self, keys: Keys) {
        self.keys = keys;
    }

    /// A key while the window is open; true when the window has taken it
    pub fn remap_key(&mut self, input: Input, down: bool) -> bool {
        let Some((group, waiting)) = self.remap.as_ref().map(|r| (r.group, r.waiting)) else { return false };
        let Some(row) = waiting else {
            // With no row waiting Escape does nothing
            return input == Input::Escape;
        };
        if !down {
            return false;
        }
        // The left button over a group's button shows that group
        if input == Input::Mouse1 {
            let group_button = self.focusable().into_iter().find(|(i, r)| self.widgets()[*i].id < ACCEPT && super::contains(*r, self.pointer));
            if let Some((i, _)) = group_button {
                let group = self.widgets()[i].id as usize;
                self.show_group(group);
                return true;
            }
        }
        let act = GROUPS[group][row];
        // Escape and a pad's back end the waiting. A pad has no keyboard key to give, and the map
        // takes no mouse button
        let ends = matches!(input, Input::Escape | Input::PadB);
        let refused = input.is_pad() || input.reserved().is_some() || (matches!(act, Plan(_)) && input.is_mouse()) || (input.is_wheel() && matches!(act, Bound(c) if c.starts_with('+')));
        if let Some(r) = self.remap.as_mut() {
            if !ends && !refused {
                r.keys.give(act, input);
            }
            if ends || !refused {
                r.waiting = None;
            }
        }
        true
    }

    pub(super) fn open_remap(&mut self) {
        self.remap = Some(Remap { group: 0, widgets: Vec::new(), keys: self.keys.clone(), waiting: None, return_focus: self.focus });
        self.show_group(0);
    }

    fn close_remap(&mut self) {
        let back = self.remap.take().and_then(|r| r.return_focus);
        self.focus = back.or_else(|| self.default_focus());
    }

    fn show_group(&mut self, group: usize) {
        // The button the window's others are made like: the options window's own for this one
        let Some(model) = self.options_widgets.iter().find(|w| w.id == 91).cloned() else { return };
        let focused = self.remap.as_ref().and_then(|r| self.focus.and_then(|f| r.widgets.get(f)).map(|w| w.id));
        let button = |id: i64, x: i32, y: i32| {
            let n = if id == IMPORT { 13 } else { id + 1 };
            let colour = |c: &str| Some(format!("RSC_RC_TEXT_BUTTON_{c}"));
            Widget { id, x, y, text_key: Some(format!("RC_BUTTON_{n}")), tooltip_key: Some(format!("RC_BUTTON_{n}_TT")), colour_normal: colour("NORMAL"), colour_pressed: colour("PRESSED"), colour_highlighted: colour("HIGHLIGHTED"), ..model.clone() }
        };
        // The rows come first, so that the focus starts on them
        let mut widgets: Vec<Widget> = (0..GROUPS[group].len() as i32).map(|r| Widget { kind: Kind::Button, id: ROWS + r as i64, x: ROW[0], y: ROW_TOP + ROW_PITCH * r, w: ROW[1], h: ROW[2], bitmap: None, text_key: None, text: None, tooltip_key: None, ..model.clone() }).collect();
        widgets.extend((0..GROUPS.len() as i32).map(|g| button(g as i64, BUTTON_X, GROUP_TOP + GROUP_PITCH * g)));
        widgets.extend([button(IMPORT, BUTTON_X, IMPORT_Y), button(ACCEPT, BUTTON_X, ACCEPT_Y), button(CANCEL, BUTTON_X, CANCEL_Y), button(DEFAULT, BUTTON_X, DEFAULT_Y)]);
        if group == MESSAGES {
            widgets.push(button(EDIT, EDIT_AT[0], EDIT_AT[1]));
        }
        if let Some(r) = self.remap.as_mut() {
            r.group = group;
            r.waiting = None;
            r.widgets = widgets;
        }
        let at = focused.filter(|id| *id < ROWS).and_then(|id| self.widgets().iter().position(|w| w.id == id));
        self.focus = None;
        self.focus = at.or_else(|| self.default_focus());
    }

    /// A bumper steps through the groups
    pub(super) fn remap_tab(&mut self, by: i32) {
        if let Some(r) = &self.remap {
            let group = (r.group as i32 + by).rem_euclid(GROUPS.len() as i32) as usize;
            self.show_group(group);
        }
    }

    fn row_act(&self, id: i64) -> Option<Act> {
        let r = self.remap.as_ref()?;
        GROUPS[r.group].get(usize::try_from(id - ROWS).ok()?).copied()
    }

    /// Nothing reads the original's key file or its bound messages here, so IMPORT and EDIT
    /// MESSAGES are dark, and so is a row of an action this engine has not
    pub(super) fn remap_disabled(&self, w: &Widget) -> bool {
        matches!(w.id, IMPORT | EDIT) || matches!(self.row_act(w.id), Some(Lacking(_)))
    }

    pub(super) fn remap_press(&mut self, id: i64) {
        match id {
            0..=7 => self.show_group(id as usize),
            ACCEPT => {
                if let Some(keys) = self.remap.as_ref().map(|r| r.keys.clone()) {
                    self.effects.extend(self.keys.lines_to(&keys).into_iter().map(super::Effect::Cvar));
                    self.keys = keys;
                }
                self.close_remap();
            }
            CANCEL => self.close_remap(),
            DEFAULT => {
                if let Some(r) = self.remap.as_mut() {
                    r.keys = r.keys.the_originals();
                    r.waiting = None;
                }
            }
            _ if self.row_act(id).is_some() => {
                if let Some(r) = self.remap.as_mut() {
                    r.waiting = usize::try_from(id - ROWS).ok();
                }
            }
            _ => {}
        }
    }

    pub(super) fn remap_back(&mut self) {
        self.close_remap();
    }

    pub(super) fn draw_remap(&self, out: &mut Vec<Draw>) {
        let Some(r) = &self.remap else { return };
        let colour = |k: &str| self.tables.colour(Some(k));
        let window = [0.0, 0.0, GRID[0], GRID[1]];
        out.push(Draw::Fill { rect: window, colour: colour("RSC_RC_RECT_FILL") });
        let border = colour("RSC_RC_RECT_BORDER");
        out.push(Draw::Outline { rect: window, colour: border });
        out.push(Draw::Outline { rect: FRAME, colour: border });
        let titles = [("RC_TITLE".to_string(), TITLE_AT[0]), (format!("RC_BUTTON_{}", r.group + 1), GROUP_TITLE_X)];
        for (key, x) in titles {
            let text = self.tables.text(&key);
            // Each title twice: its shadow a unit right and down, then itself
            self.text(out, TITLE_FONT, Some(TITLE_GAP), &text, x + 1.0, TITLE_AT[1] + 1.0, colour("RSC_RC_TEXT_TITLE_2"));
            self.text(out, TITLE_FONT, Some(TITLE_GAP), &text, x, TITLE_AT[1], colour("RSC_RC_TEXT_TITLE_1"));
        }
        // The group's rows are numbered on through the groups before it
        let before: usize = GROUPS[..r.group].iter().map(|g| g.len()).sum();
        for (n, act) in GROUPS[r.group].iter().enumerate() {
            let down = (ROW_PITCH * n as i32) as f32;
            let y = ROW_TOP as f32 + down;
            out.push(Draw::Outline { rect: [KEY_BOX[0], y, KEY_BOX[1], KEY_BOX[2]], colour: border });
            out.push(Draw::Outline { rect: [ACTION_BOX[0], y, ACTION_BOX[1], ACTION_BOX[2]], colour: border });
            // The row with the focus is lit, so that a pad shows where it is
            let lit = self.focus.and_then(|f| r.widgets.get(f)).is_some_and(|w| w.id == ROWS + n as i64);
            let dim = if matches!(act, Lacking(_)) { 2 } else { 1 };
            let waits = r.waiting == Some(n);
            if waits {
                self.bitmap(out, WAITING_ART, 0, 1, KEY_BOX[0], y);
            }
            let (key_colour, name_colour) = if waits {
                ("RSC_RC_TEXT_NAME_HIGHLIGHTED", "RSC_RC_TEXT_KEY_DESC")
            } else if lit { ("RSC_RC_TEXT_NAME_HIGHLIGHTED", "RSC_RC_TEXT_NAME_HIGHLIGHTED") } else { ("RSC_RC_TEXT_NAME", "RSC_RC_TEXT_KEY_DESC") };
            let key = key_name(r.keys.of(*act), &self.tables);
            let width = self.assets.text_width(FONT, None, &key);
            self.text(out, FONT, None, &key, (KEY_NAME[0] + (KEY_NAME[1] - width) / 2.0).round(), NAME_Y + down, colour(key_colour).map(|c| c / dim));
            let name = self.tables.text(&format!("RC_KEY_{}", before + n + 1));
            self.text(out, FONT, None, &name, ACTION_NAME_X, NAME_Y + down, colour(name_colour).map(|c| c / dim));
        }
        self.draw_widgets(out, &r.widgets, false, true);
    }
}

#[cfg(test)]
mod center_view_tests {
    use super::*;

    // Its row among the VIEW keys is a working one, showing the built-in key
    #[test]
    fn the_center_view_row_is_bound() {
        assert!(matches!(GROUPS[3][9], Bound("+centerview")));
        assert!(Keys::default().main.contains(&(Input::Kp5, "+centerview".to_string())));
    }
}
