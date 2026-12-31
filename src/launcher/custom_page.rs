//! OPTIONS > CROSSHAIR > CUSTOM (PLAN-launcher-crosshair P2.1 and P2.4): the list of the kept crosshairs (A uses one, X
//! edits it, Y its menu, NEW CROSSHAIR makes one) and the maker: the kept crosshairs' strip, five tabs of rows (LB RB),
//! left and right stepping a value, the on-screen keys for a colour's hex, a name or a share code, the menu (rename,
//! duplicate, copy or paste the share code, delete after asking), START using the crosshair. Every change is kept at
//! once in `custom-crosshairs.txt`; the game's set is written only on use.

use super::super::crosshair::custom::{self, Centre, Frame, Model, Slot};
use super::super::focus::{Action, Dir};

/// The tabs
pub const TABS: [&str; 5] = ["CENTRE", "INNER LINES", "MOVING LINES", "FRAME", "COLOUR"];

/// A row of the maker
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    CentreKind,
    CentreSize,
    Outline,
    InnerOn,
    InnerLength,
    InnerThickness,
    InnerGap,
    InnerOpacity,
    MovingOn,
    MovingLength,
    MovingThickness,
    MovingOpacity,
    MovingGap,
    MovingOutline,
    FrameKind,
    FrameSize,
    FrameThickness,
    Palette,
    Hex,
    Red,
    Green,
    Blue,
    Opacity,
    OwnSize,
}

/// How a row is changed
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Seg(Vec<String>),
    Slider { least: u32, most: u32 },
    Hex,
}

const OFF_ON: [&str; 2] = ["OFF", "ON"];

/// The rows of a tab, EACH SIGHT'S OWN SIZE under every tab
pub fn rows(tab: usize) -> Vec<Field> {
    use Field::*;
    let mut v = match tab {
        0 => vec![CentreKind, CentreSize, Outline],
        1 => vec![InnerOn, InnerLength, InnerThickness, InnerGap, InnerOpacity],
        2 => vec![MovingOn, MovingLength, MovingThickness, MovingOpacity, MovingGap, MovingOutline],
        3 => vec![FrameKind, FrameSize, FrameThickness],
        _ => vec![Palette, Hex, Red, Green, Blue, Opacity],
    };
    v.push(OwnSize);
    v
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| s.to_string()).collect()
}

/// A colour as six hex digits
pub fn hex(c: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// Six hex digits, with or without a #, as a colour
pub fn parse_hex(t: &str) -> Option<[u8; 3]> {
    let t = t.trim();
    let t = t.strip_prefix('#').unwrap_or(t);
    if t.len() != 6 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(t, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

impl Field {
    pub fn label(self) -> &'static str {
        use Field::*;
        match self {
            CentreKind => "SHAPE",
            CentreSize | FrameSize => "SIZE",
            Outline => "OUTLINE",
            InnerOn | MovingOn => "LINES",
            InnerLength | MovingLength => "LENGTH",
            InnerThickness | MovingThickness | FrameThickness => "THICKNESS",
            InnerGap | MovingGap => "GAP",
            InnerOpacity | MovingOpacity | Opacity => "OPACITY",
            MovingOutline => "OUTLINE",
            FrameKind => "FRAME",
            Palette => "PALETTE",
            Hex => "HEX",
            Red => "RED",
            Green => "GREEN",
            Blue => "BLUE",
            OwnSize => "EACH SIGHT'S OWN SIZE",
        }
    }

    pub fn kind(self, palette: &[(String, [u8; 3])]) -> Kind {
        use Field::*;
        let size = Kind::Slider { least: 0, most: custom::MOST_SIZE as u32 };
        let thick = Kind::Slider { least: 1, most: custom::MOST_THICK as u32 };
        let op = Kind::Slider { least: 0, most: custom::MOST_OPACITY as u32 };
        match self {
            CentreKind => Kind::Seg(words(&["NONE", "DOT", "PLUS"])),
            Outline => Kind::Seg(words(&["OFF", "1 PX", "2 PX", "3 PX"])),
            InnerOn | MovingOn | MovingOutline | OwnSize => Kind::Seg(words(&OFF_ON)),
            FrameKind => Kind::Seg(words(&["NONE", "RING", "SQUARE"])),
            Palette => Kind::Seg(palette.iter().map(|(w, _)| w.clone()).collect()),
            CentreSize | InnerLength | InnerGap | MovingLength | MovingGap | FrameSize => size,
            InnerThickness | MovingThickness | FrameThickness => thick,
            InnerOpacity | MovingOpacity | Opacity => op,
            Red | Green | Blue => Kind::Slider { least: 0, most: 255 },
            Hex => Kind::Hex,
        }
    }

    /// The row's value now (a segment's place; usize::MAX: none of the palette's colours)
    pub fn get(self, m: &Model, palette: &[(String, [u8; 3])]) -> u32 {
        use Field::*;
        match self {
            CentreKind => m.centre as u32,
            CentreSize => m.centre_size as u32,
            Outline => if m.outline { m.outline_px as u32 } else { 0 },
            InnerOn => m.inner.on as u32,
            InnerLength => m.inner.length as u32,
            InnerThickness => m.inner.thickness as u32,
            InnerGap => m.inner.gap as u32,
            InnerOpacity => m.inner.opacity as u32,
            MovingOn => m.moving.on as u32,
            MovingLength => m.moving.length as u32,
            MovingThickness => m.moving.thickness as u32,
            MovingOpacity => m.moving.opacity as u32,
            MovingGap => m.moving.gap as u32,
            MovingOutline => m.moving_outline as u32,
            Hex => 0,
            FrameKind => m.frame as u32,
            FrameSize => m.frame_size as u32,
            FrameThickness => m.frame_thickness as u32,
            Palette => palette.iter().position(|(_, c)| *c == m.colour).map_or(u32::MAX, |p| p as u32),
            Red => m.colour[0] as u32,
            Green => m.colour[1] as u32,
            Blue => m.colour[2] as u32,
            Opacity => m.opacity as u32,
            OwnSize => m.own_size as u32,
        }
    }

    /// The crosshair with the row at `v`, inside its range
    pub fn set(self, m: &mut Model, v: u32, palette: &[(String, [u8; 3])]) {
        use Field::*;
        let b = v.min(255) as u8;
        match self {
            CentreKind => m.centre = [Centre::None, Centre::Dot, Centre::Plus][v.min(2) as usize],
            CentreSize => m.centre_size = b,
            Outline => {
                m.outline = v > 0;
                if v > 0 {
                    m.outline_px = b;
                }
            }
            InnerOn => m.inner.on = v > 0,
            InnerLength => m.inner.length = b,
            InnerThickness => m.inner.thickness = b,
            InnerGap => m.inner.gap = b,
            InnerOpacity => m.inner.opacity = b,
            MovingOn => m.moving.on = v > 0,
            MovingLength => m.moving.length = b,
            MovingThickness => m.moving.thickness = b,
            MovingOpacity => m.moving.opacity = b,
            MovingGap => m.moving.gap = b,
            MovingOutline => m.moving_outline = v > 0,
            Hex => {}
            FrameKind => m.frame = [Frame::None, Frame::Ring, Frame::Square][v.min(2) as usize],
            FrameSize => m.frame_size = b,
            FrameThickness => m.frame_thickness = b,
            Palette => {
                if let Some((_, c)) = palette.get(v as usize) {
                    m.colour = *c;
                }
            }
            Red => m.colour[0] = b,
            Green => m.colour[1] = b,
            Blue => m.colour[2] = b,
            Opacity => m.opacity = b,
            OwnSize => m.own_size = v > 0,
        }
        *m = m.clamp();
    }

    /// The row stepped once up or down (round from the last to the first with `round`); None: it does not change
    pub fn stepped(self, m: &Model, palette: &[(String, [u8; 3])], up: bool, round: bool) -> Option<u32> {
        let now = self.get(m, palette);
        match self.kind(palette) {
            Kind::Seg(w) if w.is_empty() => None,
            Kind::Seg(w) => {
                let n = w.len() as u32;
                let now = if now == u32::MAX { if up { n - 1 } else { 0 } } else { now };
                Some(match (up, round) {
                    (true, true) => (now + 1) % n,
                    (true, false) => (now + 1).min(n - 1),
                    (false, _) => now.saturating_sub(1),
                })
            }
            Kind::Slider { least, most } => Some(if up { (now + 1).min(most) } else { now.saturating_sub(1).max(least) }),
            Kind::Hex => None,
        }
    }
}

/// The most of a paste looked at: more than any of the keys' fields holds
const PASTE_MOST: usize = 64;

/// What the on-screen keys type
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    Hex,
    Name,
    Code,
}

impl KeyKind {
    pub fn chars(self) -> &'static str {
        match self {
            KeyKind::Hex => "0123456789ABCDEF",
            KeyKind::Name => "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 -",
            KeyKind::Code => "0123456789ABCDEFGHJKMNPQRSTVWXYZ-",
        }
    }

    pub fn most(self) -> usize {
        match self {
            KeyKind::Hex => 6,
            KeyKind::Name => custom::NAME_CHARS,
            KeyKind::Code => 30,
        }
    }
}

/// Keys a line on the on-screen keys
pub const KEYS_PER_LINE: usize = 8;

/// The on-screen keys open: what they type, the text so far, the key with the ring
#[derive(Clone, Debug, PartialEq)]
pub struct Keys {
    pub kind: KeyKind,
    pub text: String,
    pub at: usize,
}

impl Keys {
    pub fn new(kind: KeyKind, text: &str) -> Keys {
        let mut k = Keys { kind, text: String::new(), at: 0 };
        k.typed(text);
        k
    }

    /// A paste: a colour takes the place of the one there, and only when the whole of it is one (`parse_hex`), else
    /// nothing changes and false is given; a name or a code is typed
    pub fn pasted(&mut self, t: &str) -> bool {
        if self.kind != KeyKind::Hex {
            self.typed(t);
            return true;
        }
        let colour = parse_hex(t);
        if let Some(c) = colour {
            self.text = hex(c);
        }
        colour.is_some()
    }

    /// Characters typed (from the keyboard or a paste): the ones the keys have, in capitals, up to the most
    pub fn typed(&mut self, t: &str) {
        let mut room = self.kind.most().saturating_sub(self.text.chars().count());
        for c in t.chars().map(|c| c.to_ascii_uppercase()) {
            // Full: the rest of a long paste is not looked at
            if room == 0 {
                break;
            }
            if self.kind.chars().contains(c) {
                self.text.push(c);
                room -= 1;
            }
        }
    }
}

/// The menu's entries (Y on a kept crosshair)
pub const MENU: [&str; 5] = ["RENAME", "DUPLICATE", "COPY THE SHARE CODE", "PASTE A SHARE CODE", "DELETE"];

/// Where the ring is in the maker
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MZone {
    Saved,
    #[default]
    Rows,
}

/// The maker open on a kept crosshair
#[derive(Clone, Debug, PartialEq)]
pub struct Maker {
    pub slot: usize,
    pub model: Model,
    pub tab: usize,
    pub row: usize,
    pub zone: MZone,
    /// The kept crosshair (or NEW, after the last) with the ring in the strip
    pub saved_at: usize,
    pub keys: Option<Keys>,
    pub menu: Option<usize>,
    pub confirm_delete: bool,
    /// What the last change could not do
    pub note: Option<String>,
}

impl Maker {
    pub fn new(slot: usize, model: Model) -> Maker {
        Maker { slot, model, tab: 0, row: 0, zone: MZone::Rows, saved_at: slot, keys: None, menu: None, confirm_delete: false, note: None }
    }
}

/// What an action in the maker asks of the launcher
#[derive(Clone, Debug, PartialEq)]
pub enum MOut {
    Stay,
    /// The crosshair changed: keep it
    Changed,
    Close,
    Use,
    Edit(usize),
    New,
    Rename(String),
    Duplicate,
    Copy,
    Paste(String),
    Delete,
    Sight(i32),
    Background,
}

/// The action `a` in the maker, with `kept` crosshairs kept
pub fn maker_act(m: &mut Maker, a: Action, palette: &[(String, [u8; 3])], kept: usize) -> MOut {
    if let Some(k) = m.keys.as_mut() {
        let n = k.kind.chars().len();
        match a {
            Action::Move(Dir::Left) => k.at = k.at.saturating_sub(1),
            Action::Move(Dir::Right) => k.at = (k.at + 1).min(n - 1),
            Action::Move(Dir::Up) => k.at = k.at.saturating_sub(KEYS_PER_LINE),
            Action::Move(Dir::Down) => k.at = (k.at + KEYS_PER_LINE).min(n - 1),
            Action::Confirm => {
                let c = k.kind.chars().chars().nth(k.at).unwrap_or(' ');
                k.typed(&c.to_string());
            }
            Action::X => {
                k.text.pop();
            }
            Action::Y => return keys_done(m, palette),
            Action::Back => m.keys = None,
            _ => {}
        }
        return MOut::Stay;
    }
    if m.confirm_delete {
        match a {
            Action::Confirm => {
                m.confirm_delete = false;
                m.menu = None;
                return MOut::Delete;
            }
            Action::Back => m.confirm_delete = false,
            _ => {}
        }
        return MOut::Stay;
    }
    if let Some(at) = m.menu {
        match a {
            Action::Move(Dir::Up) => m.menu = Some(at.saturating_sub(1)),
            Action::Move(Dir::Down) => m.menu = Some((at + 1).min(MENU.len() - 1)),
            Action::Back | Action::Y => m.menu = None,
            Action::Confirm => {
                m.menu = None;
                return match at {
                    0 => {
                        m.keys = Some(Keys::new(KeyKind::Name, ""));
                        MOut::Stay
                    }
                    1 => MOut::Duplicate,
                    2 => MOut::Copy,
                    3 => {
                        m.keys = Some(Keys::new(KeyKind::Code, ""));
                        MOut::Stay
                    }
                    _ => {
                        m.menu = Some(at);
                        m.confirm_delete = true;
                        MOut::Stay
                    }
                };
            }
            _ => {}
        }
        return MOut::Stay;
    }
    match a {
        Action::Back => return MOut::Close,
        Action::Start => return MOut::Use,
        Action::Y => {
            m.menu = Some(0);
            return MOut::Stay;
        }
        Action::LT => return MOut::Sight(-1),
        Action::RT => return MOut::Sight(1),
        Action::X => return MOut::Background,
        Action::LB | Action::RB => {
            let t = if a == Action::LB { m.tab.saturating_sub(1) } else { (m.tab + 1).min(TABS.len() - 1) };
            if t != m.tab {
                m.tab = t;
                m.row = 0;
                m.zone = MZone::Rows;
            }
            return MOut::Stay;
        }
        _ => {}
    }
    if m.zone == MZone::Saved {
        // The kept crosshairs, then NEW while there is room
        let places = if kept < custom::SLOTS { kept + 1 } else { kept };
        match a {
            Action::Move(Dir::Left) => m.saved_at = m.saved_at.saturating_sub(1),
            Action::Move(Dir::Right) => m.saved_at = (m.saved_at + 1).min(places.saturating_sub(1)),
            Action::Move(Dir::Down) => m.zone = MZone::Rows,
            Action::Confirm if m.saved_at >= kept => return MOut::New,
            Action::Confirm if m.saved_at != m.slot => return MOut::Edit(m.saved_at),
            Action::Confirm => m.zone = MZone::Rows,
            _ => {}
        }
        return MOut::Stay;
    }
    let fields = rows(m.tab);
    m.row = m.row.min(fields.len() - 1);
    let f = fields[m.row];
    match a {
        Action::Move(Dir::Up) if m.row == 0 => {
            m.zone = MZone::Saved;
            m.saved_at = m.slot;
        }
        Action::Move(Dir::Up) => m.row -= 1,
        Action::Move(Dir::Down) => m.row = (m.row + 1).min(fields.len() - 1),
        Action::Move(d @ (Dir::Left | Dir::Right)) => {
            if let Some(v) = f.stepped(&m.model, palette, d == Dir::Right, false) {
                return change(m, f, v, palette);
            }
        }
        Action::Confirm if f == Field::Hex => m.keys = Some(Keys::new(KeyKind::Hex, &hex(m.model.colour))),
        Action::Confirm => {
            if matches!(f.kind(palette), Kind::Seg(_)) {
                if let Some(v) = f.stepped(&m.model, palette, true, true) {
                    return change(m, f, v, palette);
                }
            }
        }
        _ => {}
    }
    MOut::Stay
}

/// The row `f` set to `v`: Changed when the crosshair is not as it was
pub fn change(m: &mut Maker, f: Field, v: u32, palette: &[(String, [u8; 3])]) -> MOut {
    let was = m.model;
    f.set(&mut m.model, v, palette);
    m.note = None;
    if m.model != was { MOut::Changed } else { MOut::Stay }
}

/// Y on the on-screen keys: what they typed taken
fn keys_done(m: &mut Maker, _palette: &[(String, [u8; 3])]) -> MOut {
    let Some(k) = m.keys.take() else { return MOut::Stay };
    match k.kind {
        KeyKind::Hex => match parse_hex(&k.text) {
            Some(c) if c != m.model.colour => {
                m.model.colour = c;
                m.note = None;
                MOut::Changed
            }
            Some(_) => MOut::Stay,
            None => {
                m.note = Some(HEX_SHORT.to_string());
                m.keys = Some(k);
                MOut::Stay
            }
        },
        KeyKind::Name => MOut::Rename(k.text),
        KeyKind::Code => MOut::Paste(k.text),
    }
}

/// What the keys say when a hex colour is short
pub const HEX_SHORT: &str = "A colour is six hex digits, 0-9 and A-F.";

/// A new crosshair's name: CROSSHAIR and the first number no kept one has
pub fn new_name(slots: &[Slot]) -> String {
    (1..).map(|n| format!("CROSSHAIR {n}")).find(|n| !slots.iter().any(|s| s.name == *n)).unwrap_or_default()
}

/// The words of CUSTOM and the maker (the launcher's own)
pub const SIX_KEPT: &str = "Six crosshairs are kept: delete one to make another.";
/// Said when the kept crosshair in use is deleted
pub const DELETED_USED: &str = "The crosshair in use was deleted: Stock is used now.";
const NEW_WORD: &str = "NEW CROSSHAIR";
const NEW_LINE: &str = "Make one, or paste a share code";
const KEPT_NOTE: &str = "kept. Each is kept as its name and its share code.";
const MAKER_TITLE: &str = "CUSTOM CROSSHAIR";
const MAKER_BACK: &str = "Custom";
const MAKER_KEPT: &str = "Kept as you change it";
const EDIT_WORD: &str = "Edit";
const MORE_WORD: &str = "More";
const MENU_HINT: &str = "Rename, duplicate, share code, delete";
const CODE_WORD: &str = "Share code";
const NEW_SLOT: &str = "NEW";
const OWN_HINT: &str = "Lengths, gaps and the frame follow each sight; thickness stays";
const COPIED: &str = "The share code is copied.";
const KEYS_TYPE: &str = "Type";
const KEYS_DELETE: &str = "Delete";
const KEYS_DONE: &str = "Done";
const KEYS_CANCEL: &str = "Cancel";
const KEEP_WORD: &str = "Keep";
const ASK_DELETE: &str = "Delete it?";

use std::path::PathBuf;

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use super::super::crosshair;
use super::super::crosshair_layout::{self as xl, Body};
use super::super::draw::Ink;
use super::super::prompts::{self, Glyphs};
use super::super::tokens::{ACCENT, BG, BODY, DIM, EMPTY_EDGE, HOVER, LINE, MENU_EDGE, PANEL, RADIUS, RAISED, SELECTED, TEXT};
use super::crosshair_page::{Target, XOut, XZone};

/// Sizes in units: the game's font's sizes; the body's; the segment's padding, gap and the swatch; the slider's track,
/// thumb; the keys' side and gap; the menu's row; the accent foot
const NAME_TEXT: u32 = 16;
const SMALL_TEXT: u32 = 12;
const NOTE_TEXT: f32 = 14.0;
const VALUE_TEXT: f32 = 13.0;
const SEG_PAD: f32 = 12.0;
const SEG_GAP: f32 = 4.0;
const SWATCH: f32 = 16.0;
const TRACK: f32 = 4.0;
const THUMB: [f32; 2] = [12.0, 24.0];
const KEY: f32 = 32.0;
const KEY_GAP: f32 = 8.0;
const MENU_ROW: f32 = 36.0;
const MENU_W: f32 = 300.0;
const FOOT: f32 = 3.0;
const PAD: f32 = 12.0;

impl super::Launcher {
    /// The user data folder's file of kept crosshairs
    fn custom_file(&self) -> Option<PathBuf> {
        self.user.as_ref().map(|u| u.join(custom::FILE))
    }

    /// The kept crosshairs (read once each time the page is entered)
    pub(super) fn custom_slots(&mut self) -> Vec<Slot> {
        if self.xpage.slots.is_none() {
            let text = self.custom_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
            self.xpage.slots = Some(custom::read_slots(&text));
        }
        self.xpage.slots.clone().unwrap_or_default()
    }

    /// Keeps `slots` in the file at once; false, and the slots as they were, when the file could not take them
    pub(super) fn keep_slots(&mut self, slots: Vec<Slot>) -> bool {
        let result = self.custom_file().ok_or_else(|| "no user data folder (HOME is not set)".to_string()).and_then(|f| {
            // The lines this launcher cannot read stay in the file; a file that cannot be read is left as it is
            crate::launcher::keep_file::save(&f, |old| custom::slots_text(&slots) + &custom::unread_slots(old)).map_err(|e| e.to_string())
        });
        match result {
            Ok(()) => self.xpage.slots = Some(slots),
            Err(e) => {
                self.crosshair_note = Some(format!("Could not keep the crosshair: {e}."));
                return false;
            }
        }
        true
    }

    /// The colours offered (Kenney and Custom): read once each time the page is entered
    pub(super) fn crosshair_palette(&mut self) -> Vec<(String, [u8; 3])> {
        if self.xpage.palette.is_none() {
            let stock = self.set_list(crosshair::STOCK).unwrap_or_default();
            let names = self.xpage.sets.clone().unwrap_or_else(|| self.read_crosshair_sets());
            let sets: Vec<(String, String)> = names.into_iter().filter_map(|n| self.own_list(&n).map(|t| (n, t))).collect();
            self.xpage.palette = Some(crosshair::palette(&stock, &sets));
        }
        self.xpage.palette.clone().unwrap_or_default()
    }

    /// A set's own reticle list (none when it has none of its own)
    fn own_list(&self, set: &str) -> Option<String> {
        let dir = self.set_data_dirs(set).into_iter().next()?;
        let path = dir.join("kit").join("reticules.txt");
        std::fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// The crosshair the stage previews for `which` ("edit": the maker's; else a kept one's place)
    pub(super) fn custom_model(&mut self, which: &str) -> Option<(String, Model)> {
        if which == "edit" {
            let (slot, model) = self.xpage.maker.as_ref().map(|m| (m.slot, m.model))?;
            let name = self.custom_slots().get(slot).map(|s| s.name.clone()).unwrap_or_default();
            return Some((name, model));
        }
        let k: usize = which.parse().ok()?;
        self.custom_slots().get(k).map(|s| (s.name.clone(), s.model))
    }

    /// The kept crosshair the Custom set was made from (whether it is the set in use is another matter)
    pub(super) fn used_slot(&mut self) -> Option<usize> {
        let slots = self.custom_slots();
        crosshair::used_slot(&self.our_sets()?, &slots)
    }

    /// Writes the Custom set from `m`, the kept crosshair `slot`, and uses it
    pub(super) fn use_custom(&mut self, m: &Model, slot: Option<usize>) {
        let Some(list) = self.set_list(crosshair::STOCK) else {
            self.crosshair_note = Some("The game's reticle list (kit/reticules.txt) was not found.".to_string());
            return;
        };
        let (Some(ours), Some(bake)) = (self.our_sets(), self.kenney_bake()) else {
            self.crosshair_note = Some("Could not make the crosshair: no user data folder, or the screen's size is still being read.".to_string());
            return;
        };
        let mut save = self.set_saver(crosshair::CUSTOM_SET);
        match crosshair::write_custom_set(&ours, &list, m, bake, &mut save) {
            Ok(()) => {
                if let Some((k, s)) = slot.and_then(|k| self.custom_slots().get(k).cloned().map(|s| (k, s))) {
                    crosshair::keep_used_slot(&ours, k, &s.name);
                }
                self.now_uses(crosshair::CUSTOM_SET);
            }
            Err(e) => self.crosshair_note = Some(format!("Could not make the crosshair: {e:#}.")),
        }
    }

    /// Uses the crosshair last made or changed in the maker, when it is not in use yet: the maker was left
    pub(super) fn use_made(&mut self) {
        if let Some((k, m)) = self.xpage.made.take() {
            self.use_custom(&m, Some(k));
        }
    }

    /// Opens the maker on the kept crosshair `k`, or on a new one (none when six are kept)
    pub(super) fn open_maker(&mut self, k: Option<usize>) {
        let mut slots = self.custom_slots();
        let k = match k {
            Some(k) if k < slots.len() => k,
            Some(_) => return,
            None if slots.len() >= custom::SLOTS => {
                self.xpage.custom_note = Some(SIX_KEPT.to_string());
                return;
            }
            None => {
                let name = new_name(&slots);
                slots.push(Slot { name, model: Model { colour: self.crosshair_palette().first().map_or([255, 255, 255], |p| p.1), ..Model::default() } });
                let k = slots.len() - 1;
                self.keep_slots(slots.clone());
                self.xpage.made = Some((k, slots[k].model));
                k
            }
        };
        self.xpage.maker = Some(Maker::new(k, slots[k].model));
        self.xpage.custom_row = k;
        self.xpage.zone = XZone::Picker;
    }

    /// Does what the maker asked; false when the page was left
    pub(super) fn maker_apply(&mut self, o: MOut) -> bool {
        let Some(mut m) = self.xpage.maker.take() else { return true };
        let mut slots = self.custom_slots();
        let mut keep = false;
        match o {
            MOut::Stay => {}
            MOut::Changed => keep = true,
            MOut::Close => {
                self.xpage.custom_row = m.slot;
                self.use_made();
                return true;
            }
            MOut::Use => {
                self.xpage.made = None;
                self.use_custom(&m.model, Some(m.slot));
            }
            MOut::Edit(k) => {
                if let Some(s) = slots.get(k) {
                    m = Maker { zone: MZone::Saved, saved_at: k, ..Maker::new(k, s.model) };
                }
            }
            MOut::New => {
                self.xpage.maker = Some(m);
                let tab = self.xpage.maker.as_ref().map_or(0, |m| m.tab);
                self.open_maker(None);
                if let Some(n) = self.xpage.maker.as_mut() {
                    n.tab = tab;
                } else {
                    self.xpage.maker = Some(Maker::new(self.xpage.custom_row, slots.get(self.xpage.custom_row).map_or_else(Model::default, |s| s.model)));
                }
                return true;
            }
            MOut::Rename(name) => {
                let used = self.used_slot();
                if let Some(s) = slots.get_mut(m.slot) {
                    s.name = custom::clean_name(&name);
                    if let Some(ours) = self.our_sets().filter(|_| used == Some(m.slot)) {
                        crosshair::keep_used_slot(&ours, m.slot, &s.name);
                    }
                }
                self.keep_slots(slots);
                self.xpage.maker = Some(m);
                return true;
            }
            MOut::Duplicate => {
                if slots.len() >= custom::SLOTS {
                    m.note = Some(SIX_KEPT.to_string());
                } else if let Some(s) = slots.get(m.slot).cloned() {
                    let name = custom::clean_name(&format!("{} 2", s.name));
                    slots.push(Slot { name, model: m.model });
                    self.keep_slots(slots);
                }
                self.xpage.maker = Some(m);
                return true;
            }
            MOut::Copy => {
                self.xpage.copy = Some(custom::encode(&m.model));
                m.note = Some(COPIED.to_string());
            }
            MOut::Paste(code) => match custom::decode(&code) {
                Ok(model) => {
                    m.model = model;
                    m.note = None;
                    keep = true;
                }
                Err(e) => m.note = Some(e.words().to_string()),
            },
            MOut::Delete => {
                let used = self.used_slot();
                self.xpage.made = None;
                if m.slot < slots.len() {
                    slots.remove(m.slot);
                }
                // Still in the file, it is still a slot: nothing else changes
                if !self.keep_slots(slots.clone()) {
                    self.xpage.maker = Some(m);
                    return true;
                }
                let mut said = None;
                match used {
                    // The one in use: the game would go on with a crosshair that is on no list
                    Some(k) if k == m.slot && self.uses(crosshair::CUSTOM_SET) => {
                        self.choose_set(crosshair::STOCK);
                        said = Some(DELETED_USED.to_string()).filter(|_| self.crosshair_note.is_none());
                    }
                    // One before it: its place is one less
                    Some(k) if k > m.slot => {
                        if let Some((ours, s)) = self.our_sets().zip(slots.get(k - 1)) {
                            crosshair::keep_used_slot(&ours, k - 1, &s.name);
                        }
                    }
                    _ => {}
                }
                self.xpage.custom_note = said.clone();
                self.xpage.custom_row = m.slot.min(slots.len());
                if slots.is_empty() {
                    return true;
                }
                let k = m.slot.min(slots.len() - 1);
                self.xpage.maker = Some(Maker { tab: m.tab, note: said, ..Maker::new(k, slots[k].model) });
                return true;
            }
            MOut::Sight(step) => {
                let n = self.stage_sights(&format!("{}:edit", crosshair::CUSTOM_SET)).len();
                self.xpage.tile = (self.xpage.tile as i32 + step).clamp(0, n.saturating_sub(1) as i32) as usize;
            }
            MOut::Background => self.step_background(),
        }
        if keep {
            if let Some(s) = slots.get_mut(m.slot) {
                s.model = m.model;
            }
            self.xpage.made = Some((m.slot, m.model));
            self.keep_slots(slots);
        }
        self.xpage.maker = Some(m);
        true
    }

    /// CUSTOM's body: a row per kept crosshair (thumbnail, name, share code; on the ring's row X Edit and Y More), the
    /// NEW CROSSHAIR row, the note of how many are kept
    #[allow(clippy::too_many_arguments)]
    pub(super) fn custom_body(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, b: &Body, whole: Rect, focused: bool, scale: f32, out: &mut Vec<XOut>) {
        let u = ink.cx.u;
        let rect = |r: &xl::R| Rect::from_min_size(whole.min + Vec2::new(r.x, r.y), Vec2::new(r.w, r.h));
        let slots = self.custom_slots();
        let l = xl::custom_list(b, slots.len());
        let ring_on = |row: usize, st: &super::crosshair_page::State| focused && st.zone == XZone::Picker && st.custom_row == row && st.maker.is_none();
        let in_use = self.used_slot().filter(|_| self.uses(crosshair::CUSTOM_SET));
        for (k, s) in slots.iter().enumerate() {
            let r = rect(&l.rows[k]);
            let resp = ui.interact(r, egui::Id::new(("xh-custom", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            // The words on the row take the pointer from it: it is still the row the pointer is on
            let over = ui.rect_contains_pointer(r);
            if over {
                self.xpage.hover = Some(Target::Custom(k));
            }
            if resp.clicked() {
                out.push(XOut::Use(Target::Custom(k)));
            }
            let using = in_use == Some(k);
            let ring = ring_on(k, &self.xpage);
            ink.round(r, RADIUS, if using { SELECTED } else { PANEL });
            if using {
                ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
            }
            if over && !using {
                ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(1.0, HOVER), StrokeKind::Inside);
            }
            let thumb = Rect::from_min_size(r.min + Vec2::new(12.0 * u, 10.0 * u), Vec2::splat(56.0 * u));
            ink.fill(thumb, Color32::BLACK);
            self.custom_thumb(ink, &k.to_string(), thumb, scale);
            ink.say(NAME_TEXT, Pos2::new(r.left() + 84.0 * u, r.top() + 12.0 * u), Align::Min, &s.name, TEXT);
            let gl = ink.body_galley(NOTE_TEXT, &custom::encode(&s.model), DIM, f32::INFINITY);
            ink.cx.p.galley(Pos2::new(r.left() + 84.0 * u, r.top() + 40.0 * u), gl, DIM);
            if ring {
                ink.ring(r);
            }
            if ring || over {
                let mut x = r.right() - PAD * u;
                for (act, word, o) in [(Action::Y, MORE_WORD, XOut::MakerMenu(k)), (Action::X, EDIT_WORD, XOut::OpenMaker(Some(k)))] {
                    let right = x;
                    let gl = ink.body_galley(NOTE_TEXT, word, TEXT, f32::INFINITY);
                    x -= gl.size().x;
                    ink.cx.p.galley(Pos2::new(x, r.center().y - gl.size().y / 2.0), gl, TEXT);
                    x -= 8.0 * u + prompts::width(ink, g, set, act, super::super::input::binding(act).label);
                    prompts::draw(ink, g, set, Pos2::new(x, r.center().y - prompts::KEYCAP_H * u / 2.0), act, super::super::input::binding(act).label, false);
                    let hit = Rect::from_min_max(Pos2::new(x, r.top()), Pos2::new(right, r.bottom()));
                    self.xpage.hits.push((word, hit));
                    if ui.interact(hit, egui::Id::new(("xh-custom-word", k, word)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        out.push(o);
                    }
                    x -= 2.0 * PAD * u;
                }
            }
        }
        let r = rect(&l.new);
        let full = slots.len() >= custom::SLOTS;
        let resp = ui.interact(r, egui::Id::new("xh-custom-new"), Sense::click()).on_hover_cursor(if full { CursorIcon::NotAllowed } else { CursorIcon::PointingHand });
        if resp.clicked() {
            out.push(XOut::OpenMaker(None));
        }
        ink.round(r, RADIUS, BG);
        ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(1.0, if resp.hovered() && !full { HOVER } else { EMPTY_EDGE }), StrokeKind::Inside);
        let c = if full { DIM } else { TEXT };
        ink.say(NAME_TEXT, Pos2::new(r.left() + 84.0 * u, r.top() + 12.0 * u), Align::Min, NEW_WORD, c);
        let line = if full { SIX_KEPT } else { NEW_LINE };
        let gl = ink.body_galley(NOTE_TEXT, line, DIM, f32::INFINITY);
        ink.cx.p.galley(Pos2::new(r.left() + 84.0 * u, r.top() + 40.0 * u), gl, DIM);
        if ring_on(slots.len(), &self.xpage) {
            ink.ring(r);
        }
        self.bloom_control(ui, ink, rect(&l.bloom), ring_on(slots.len() + 1, &self.xpage), out);
        let note = format!("{} of {} {KEPT_NOTE}", slots.len(), custom::SLOTS);
        ink.body(rect(&l.note), NOTE_TEXT, 1, &note, DIM);
    }

    /// A kept crosshair (or the maker's, "edit") drawn into `well` as its R6 Reticule at 1:1
    fn custom_thumb(&mut self, ink: &Ink, which: &str, well: Rect, scale: f32) {
        let ctx = ink.cx.ctx.clone();
        let shown = format!("{}:{which}", crosshair::CUSTOM_SET);
        let parts = self.shown_draw(&ctx, &shown);
        if let Some((s, c, m)) = parts.first() {
            let p = ink.cx.p.with_clip_rect(well);
            let ppp = ctx.pixels_per_point();
            super::crosshair_page::paint_sight(&p, s, c.as_ref(), m.as_ref(), scale / ppp, s.spread / ppp, well.center());
        }
    }

    /// The maker: its title line, the kept crosshairs' strip with its keys, the tabs, the tab's rows, the share code;
    /// over them the on-screen keys, the menu or the question before a delete
    #[allow(clippy::too_many_arguments)]
    pub(super) fn maker_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, b: &Body, whole: Rect, focused: bool, scale: f32, out: &mut Vec<XOut>) {
        let Some(m) = self.xpage.maker.clone() else { return };
        let u = ink.cx.u;
        let ctx = ink.cx.ctx.clone();
        let rect = |r: &xl::R| Rect::from_min_size(whole.min + Vec2::new(r.x, r.y), Vec2::new(r.w, r.h));
        let palette = self.crosshair_palette();
        let slots = self.custom_slots();
        let fields = rows(m.tab);
        let mr = xl::maker_rects(b, fields.len());
        let popup = m.keys.is_some() || m.menu.is_some() || m.confirm_delete;
        let send = |out: &mut Vec<XOut>, o: MOut| out.push(XOut::Maker(o));
        // ---- the title line: B "Custom", CUSTOM CROSSHAIR, "Kept as you change it"
        let head = rect(&mr.head);
        let w = prompts::draw(ink, g, set, Pos2::new(head.left(), head.center().y - prompts::KEYCAP_H * u / 2.0), Action::Back, super::super::input::binding(Action::Back).label, false);
        let gl = ink.body_galley(NOTE_TEXT, MAKER_BACK, BODY, f32::INFINITY);
        let back_r = Rect::from_min_size(Pos2::new(head.left(), head.top()), Vec2::new(w + 8.0 * u + gl.size().x, head.height()));
        ink.cx.p.galley(Pos2::new(head.left() + w + 8.0 * u, head.center().y - gl.size().y / 2.0), gl, BODY);
        if ui.interact(back_r, egui::Id::new("xh-m-back"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            send(out, MOut::Close);
        }
        ink.say_in(NAME_TEXT, Rect::from_min_max(Pos2::new(back_r.right() + 28.0 * u, head.top()), head.max), Align::Min, 0.0, MAKER_TITLE, TEXT);
        let gl = ink.body_galley(NOTE_TEXT, MAKER_KEPT, DIM, f32::INFINITY);
        ink.cx.p.galley(Pos2::new(head.right() - gl.size().x, head.center().y - gl.size().y / 2.0), gl, DIM);
        ink.cx.p.hline(head.x_range(), whole.top() + mr.rule1_y, Stroke::new(1.0, LINE));
        // ---- the kept crosshairs, then NEW, then empty places
        for (k, sr) in mr.slots.iter().enumerate() {
            let r = rect(sr);
            let ring = focused && !popup && m.zone == MZone::Saved && m.saved_at == k;
            if let Some(s) = slots.get(k) {
                let resp = ui.interact(r, egui::Id::new(("xh-m-slot", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() && k != m.slot {
                    send(out, MOut::Edit(k));
                }
                let on = k == m.slot;
                ink.round(r, RADIUS, if on { SELECTED } else { PANEL });
                if on {
                    ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
                }
                if resp.hovered() && !on {
                    ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(1.0, HOVER), StrokeKind::Inside);
                }
                let thumb = Rect::from_min_size(r.min + Vec2::splat(8.0 * u), Vec2::splat(r.height() - 16.0 * u));
                ink.fill(thumb, Color32::BLACK);
                let which = if on { "edit".to_string() } else { k.to_string() };
                self.custom_thumb(ink, &which, thumb, scale);
                let text_r = Rect::from_min_max(Pos2::new(thumb.right() + 8.0 * u, r.top()), r.max);
                let mut words = s.name.splitn(2, ' ');
                let (a, b2) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
                let fit = |t: &str| super::crosshair_page::fit_words(ink, SMALL_TEXT, t, text_r.width() - 4.0 * u);
                ink.say(SMALL_TEXT, Pos2::new(text_r.left(), text_r.top() + 18.0 * u), Align::Min, &fit(a), TEXT);
                ink.say(SMALL_TEXT, Pos2::new(text_r.left(), text_r.top() + 36.0 * u), Align::Min, &fit(b2), TEXT);
            } else if k == slots.len() {
                let resp = ui.interact(r, egui::Id::new("xh-m-new"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() {
                    send(out, MOut::New);
                }
                ink.round(r, RADIUS, BG);
                ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(1.0, if resp.hovered() { HOVER } else { EMPTY_EDGE }), StrokeKind::Inside);
                ink.say_in(SMALL_TEXT, r, Align::Center, 0.0, NEW_SLOT, TEXT);
            } else {
                ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(1.0, LINE), StrokeKind::Inside);
            }
            if ring {
                ink.ring(r);
            }
        }
        // A Edit, Y the menu
        let kl = rect(&mr.keys_line);
        let mut x = kl.left();
        for (act, word) in [(Action::Confirm, EDIT_WORD), (Action::Y, MENU_HINT)] {
            let w = prompts::draw(ink, g, set, Pos2::new(x, kl.center().y - prompts::KEYCAP_H * u / 2.0), act, super::super::input::binding(act).label, false);
            let gl = ink.body_galley(NOTE_TEXT, word, BODY, f32::INFINITY);
            let hit = Rect::from_min_size(Pos2::new(x, kl.top()), Vec2::new(w + 8.0 * u + gl.size().x, kl.height()));
            ink.cx.p.galley(Pos2::new(x + w + 8.0 * u, kl.center().y - gl.size().y / 2.0), gl, BODY);
            if act == Action::Y && ui.interact(hit, egui::Id::new("xh-m-menu"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.xpage.maker.as_mut().map(|m| m.menu = Some(0));
            }
            x = hit.right() + 3.0 * PAD * u;
        }
        ink.cx.p.hline(head.x_range(), whole.top() + mr.rule2_y, Stroke::new(1.0, LINE));
        // ---- the tabs
        for (k, tr) in mr.tabs.iter().enumerate() {
            let r = rect(tr);
            let resp = ui.interact(r, egui::Id::new(("xh-m-tab", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                if let Some(mm) = self.xpage.maker.as_mut() {
                    mm.tab = k;
                    mm.row = 0;
                    mm.zone = MZone::Rows;
                }
            }
            let on = k == m.tab;
            ink.round(r, RADIUS, if on { SELECTED } else { PANEL });
            if on {
                ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
            }
            ink.say_in(SMALL_TEXT, r, Align::Min, 16.0 * u, TABS[k], if on || resp.hovered() { TEXT } else { BODY });
        }
        // ---- the rows
        let px_of = |half_units: u32| half_units as f32 * 0.5 * scale;
        for (k, f) in fields.iter().enumerate() {
            let r = rect(&mr.rows[k]);
            ink.say_in(SMALL_TEXT, r, Align::Min, 0.0, f.label(), BODY);
            let cx0 = whole.left() + mr.control_x;
            let ring = focused && !popup && m.zone == MZone::Rows && m.row == k;
            let now = f.get(&m.model, &palette);
            let control = match f.kind(&palette) {
                Kind::Seg(words) => {
                    let mut x = cx0;
                    for (v, w) in words.iter().enumerate() {
                        let swatch = if *f == Field::Palette { (SWATCH + 8.0) * u } else { 0.0 };
                        let sw = ink.text_w(SMALL_TEXT, w) + 2.0 * SEG_PAD * u + swatch;
                        let sr = Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new(sw, r.height()));
                        let resp = ui.interact(sr, egui::Id::new(("xh-m-seg", m.tab, k, v)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                        if resp.clicked() {
                            if let Some(mm) = self.xpage.maker.as_mut() {
                                mm.zone = MZone::Rows;
                                mm.row = k;
                                let o = change(mm, *f, v as u32, &palette);
                                send(out, o);
                            }
                        }
                        let on = now == v as u32;
                        ink.round(sr, RADIUS, if on { SELECTED } else { RAISED });
                        if on {
                            ink.fill(Rect::from_min_max(Pos2::new(sr.left(), sr.bottom() - FOOT * u), sr.max), ACCENT);
                        }
                        if *f == Field::Palette {
                            let [cr, cg, cb] = palette[v].1;
                            ink.fill(Rect::from_min_size(Pos2::new(sr.left() + SEG_PAD * u, sr.center().y - SWATCH * u / 2.0), Vec2::splat(SWATCH * u)), Color32::from_rgb(cr, cg, cb));
                        }
                        ink.say_in(SMALL_TEXT, Rect::from_min_max(Pos2::new(sr.left() + swatch, sr.top()), sr.max), Align::Center, 0.0, w, if on || resp.hovered() { TEXT } else { BODY });
                        x = sr.right() + SEG_GAP * u;
                    }
                    if *f == Field::OwnSize {
                        let gl = ink.body_galley(NOTE_TEXT, OWN_HINT, DIM, f32::INFINITY);
                        if x + 12.0 * u + gl.size().x <= r.right() {
                            ink.cx.p.galley(Pos2::new(x + 8.0 * u, r.center().y - gl.size().y / 2.0), gl, DIM);
                        }
                    }
                    Rect::from_min_max(Pos2::new(cx0, r.top()), Pos2::new(x - SEG_GAP * u, r.bottom()))
                }
                Kind::Slider { least, most } => {
                    let track = Rect::from_min_size(Pos2::new(cx0, r.center().y - TRACK * u / 2.0), Vec2::new(mr.slider_w, TRACK * u));
                    let hit = Rect::from_min_max(Pos2::new(cx0, r.top()), Pos2::new(cx0 + mr.slider_w, r.bottom()));
                    let resp = ui.interact(hit, egui::Id::new(("xh-m-slide", m.tab, k)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
                    if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged()) {
                        let t = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
                        let v = (least as f32 + t * (most - least) as f32).round() as u32;
                        if let Some(mm) = self.xpage.maker.as_mut() {
                            mm.zone = MZone::Rows;
                            mm.row = k;
                            let o = change(mm, *f, v, &palette);
                            send(out, o);
                        }
                    }
                    if resp.hovered() {
                        let wheel = ctx.input(|i| i.smooth_scroll_delta.y);
                        if wheel != 0.0 {
                            if let Some(v) = f.stepped(&m.model, &palette, wheel > 0.0, false) {
                                if let Some(mm) = self.xpage.maker.as_mut() {
                                    let o = change(mm, *f, v, &palette);
                                    send(out, o);
                                }
                            }
                        }
                    }
                    ink.round(track, 2.0, LINE);
                    let t = (now.saturating_sub(least)) as f32 / (most - least).max(1) as f32;
                    ink.round(Rect::from_min_max(track.min, Pos2::new(track.left() + t * track.width(), track.bottom())), 2.0, BODY);
                    let thumb = Rect::from_center_size(Pos2::new(track.left() + t * track.width(), r.center().y), Vec2::new(THUMB[0] * u, THUMB[1] * u));
                    ink.round(thumb, 2.0, TEXT);
                    let value = match f {
                        Field::InnerOpacity | Field::MovingOpacity | Field::Opacity => format!("{:.0}%", (now as f32 + 1.0) / 16.0 * 100.0),
                        Field::Red | Field::Green | Field::Blue => now.to_string(),
                        _ => format!("{:.1}", now as f32 * 0.5),
                    };
                    let vx = track.right() + 20.0 * u;
                    ink.say(SMALL_TEXT, Pos2::new(vx, r.center().y - 6.0 * u), Align::Min, &value, TEXT);
                    if !matches!(f, Field::InnerOpacity | Field::MovingOpacity | Field::Opacity | Field::Red | Field::Green | Field::Blue) {
                        let px = format!("{:.0} px", px_of(now));
                        let gl = ink.body_galley(VALUE_TEXT, &px, DIM, f32::INFINITY);
                        ink.cx.p.galley(Pos2::new(vx + ink.text_w(SMALL_TEXT, &value) + 12.0 * u, r.center().y - gl.size().y / 2.0), gl, DIM);
                    }
                    hit
                }
                Kind::Hex => {
                    let field = Rect::from_min_size(Pos2::new(cx0, r.top()), Vec2::new(140.0 * u, r.height()));
                    let resp = ui.interact(field, egui::Id::new("xh-m-hex"), Sense::click()).on_hover_cursor(CursorIcon::Text);
                    if resp.clicked() {
                        if let Some(mm) = self.xpage.maker.as_mut() {
                            mm.zone = MZone::Rows;
                            mm.row = k;
                            mm.keys = Some(Keys::new(KeyKind::Hex, &hex(mm.model.colour)));
                        }
                    }
                    ink.round(field, RADIUS, Color32::BLACK);
                    ink.cx.p.rect_stroke(field, RADIUS * u, Stroke::new(1.0, MENU_EDGE), StrokeKind::Inside);
                    let typed = m.keys.as_ref().filter(|k| k.kind == KeyKind::Hex).map(|k| k.text.clone()).unwrap_or_else(|| hex(m.model.colour));
                    ink.say_in(SMALL_TEXT, field, Align::Min, 10.0 * u, &format!("#{typed}"), TEXT);
                    let sw = Rect::from_min_size(Pos2::new(field.right() + 12.0 * u, r.center().y - 12.0 * u), Vec2::splat(24.0 * u));
                    let [cr, cg, cb] = m.model.colour;
                    ink.fill(sw, Color32::from_rgb(cr, cg, cb));
                    let w = prompts::draw(ink, g, set, Pos2::new(sw.right() + 16.0 * u, r.center().y - prompts::KEYCAP_H * u / 2.0), Action::Confirm, super::super::input::binding(Action::Confirm).label, false);
                    let gl = ink.body_galley(NOTE_TEXT, "Type it", BODY, f32::INFINITY);
                    ink.cx.p.galley(Pos2::new(sw.right() + 24.0 * u + w, r.center().y - gl.size().y / 2.0), gl, BODY);
                    field
                }
            };
            if ring {
                ink.ring(control.expand(2.0 * u));
            }
        }
        // ---- the share code
        let cr = rect(&mr.code);
        let gl = ink.body_galley(NOTE_TEXT, CODE_WORD, DIM, f32::INFINITY);
        let gw = gl.size().x;
        ink.cx.p.galley(Pos2::new(cr.left(), cr.center().y - gl.size().y / 2.0), gl, DIM);
        ink.say(SMALL_TEXT, Pos2::new(cr.left() + gw + 24.0 * u, cr.center().y - 6.0 * u), Align::Min, &custom::encode(&m.model), TEXT);
        // ---- what is open over the rows
        if let Some(k) = &m.keys {
            let anchor = match k.kind {
                KeyKind::Hex => mr.rows[fields.iter().position(|f| *f == Field::Hex).unwrap_or(0)],
                _ => mr.keys_line,
            };
            let n = k.kind.chars().chars().count();
            let lines = n.div_ceil(KEYS_PER_LINE);
            let w = (KEYS_PER_LINE as f32 * (KEY + KEY_GAP) + KEY_GAP) * u;
            let h = (lines as f32 * (KEY + KEY_GAP) + KEY_GAP + 44.0 + if k.kind == KeyKind::Hex { 0.0 } else { 40.0 }) * u;
            let pr = rect(&xl::popover(b, &anchor, w.max(380.0 * u), h));
            ink.round(pr, RADIUS, PANEL);
            ink.cx.p.rect_stroke(pr, RADIUS * u, Stroke::new(1.0, MENU_EDGE), StrokeKind::Inside);
            let mut top = pr.top() + KEY_GAP * u;
            if k.kind != KeyKind::Hex {
                let field = Rect::from_min_size(Pos2::new(pr.left() + KEY_GAP * u, top), Vec2::new(pr.width() - 2.0 * KEY_GAP * u, KEY * u));
                ink.round(field, RADIUS, Color32::BLACK);
                ink.say_in(SMALL_TEXT, field, Align::Min, 10.0 * u, &format!("{}_", k.text), TEXT);
                top = field.bottom() + KEY_GAP * u;
            }
            for (i, c) in k.kind.chars().chars().enumerate() {
                let kr = Rect::from_min_size(Pos2::new(pr.left() + KEY_GAP * u + (i % KEYS_PER_LINE) as f32 * (KEY + KEY_GAP) * u, top + (i / KEYS_PER_LINE) as f32 * (KEY + KEY_GAP) * u), Vec2::splat(KEY * u));
                let resp = ui.interact(kr, egui::Id::new(("xh-m-key", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() {
                    if let Some(kk) = self.xpage.maker.as_mut().and_then(|m| m.keys.as_mut()) {
                        kk.at = i;
                        kk.typed(&c.to_string());
                    }
                }
                ink.round(kr, RADIUS, if resp.hovered() { SELECTED } else { RAISED });
                let label = if c == ' ' { "SP".to_string() } else { c.to_string() };
                ink.say_in(SMALL_TEXT, kr, Align::Center, 0.0, &label, TEXT);
                if i == k.at && focused {
                    ink.ring(kr);
                }
            }
            let py = pr.bottom() - 30.0 * u;
            let mut x = pr.left() + KEY_GAP * u;
            for (act, word) in [(Action::Confirm, KEYS_TYPE), (Action::X, KEYS_DELETE), (Action::Y, KEYS_DONE), (Action::Back, KEYS_CANCEL)] {
                let w = prompts::draw(ink, g, set, Pos2::new(x, py), act, super::super::input::binding(act).label, false);
                let gl = ink.body_galley(NOTE_TEXT, word, BODY, f32::INFINITY);
                let gw = gl.size().x;
                ink.cx.p.galley(Pos2::new(x + w + 6.0 * u, py + prompts::KEYCAP_H * u / 2.0 - gl.size().y / 2.0), gl, BODY);
                let hit = Rect::from_min_size(Pos2::new(x, py), Vec2::new(w + 6.0 * u + gw, prompts::KEYCAP_H * u));
                self.xpage.hits.push((word, hit));
                if ui.interact(hit, egui::Id::new(("xh-m-keys-word", word)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    if let Some(mm) = self.xpage.maker.as_mut() {
                        let o = maker_act(mm, act, &palette, slots.len());
                        send(out, o);
                    }
                }
                x += w + gw + 20.0 * u;
            }
            // The keyboard types straight in: its letters, Backspace, Enter (done) and Esc (cancel)
            let (text, back, enter, esc, paste) = ctx.input(|i| {
                let mut t = String::new();
                let mut paste = String::new();
                for e in &i.events {
                    match e {
                        egui::Event::Text(s) => t.push_str(s),
                        // No more of a paste than the keys could ever take is copied
                        egui::Event::Paste(s) => paste.extend(s.chars().take(PASTE_MOST)),
                        _ => {}
                    }
                }
                (t, i.key_pressed(egui::Key::Backspace), i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape), paste)
            });
            if let Some(mm) = self.xpage.maker.as_mut() {
                if let Some(kk) = mm.keys.as_mut() {
                    kk.typed(&text);
                    if !paste.is_empty() {
                        mm.note = (!kk.pasted(&paste)).then(|| HEX_SHORT.to_string());
                    }
                    if back {
                        kk.text.pop();
                    }
                }
                if esc {
                    mm.keys = None;
                } else if enter {
                    let o = maker_act(mm, Action::Y, &palette, slots.len());
                    send(out, o);
                }
            }
        } else if m.confirm_delete || m.menu.is_some() {
            let slot_r = mr.slots[m.slot.min(custom::SLOTS - 1)];
            let pr = rect(&xl::popover(b, &mr.keys_line, MENU_W * u, (MENU.len() as f32 * MENU_ROW + 2.0 * KEY_GAP + if m.confirm_delete { MENU_ROW } else { 0.0 }) * u));
            let _ = slot_r;
            ink.round(pr, RADIUS, PANEL);
            ink.cx.p.rect_stroke(pr, RADIUS * u, Stroke::new(1.0, MENU_EDGE), StrokeKind::Inside);
            for (i, word) in MENU.iter().enumerate() {
                let r = Rect::from_min_size(Pos2::new(pr.left() + KEY_GAP * u, pr.top() + KEY_GAP * u + i as f32 * MENU_ROW * u), Vec2::new(pr.width() - 2.0 * KEY_GAP * u, MENU_ROW * u));
                let resp = ui.interact(r, egui::Id::new(("xh-m-menu-row", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                self.xpage.hits.push((word, r));
                if resp.clicked() {
                    if let Some(mm) = self.xpage.maker.as_mut() {
                        // DELETE clicked again after it asked: yes
                        mm.confirm_delete &= i + 1 == MENU.len();
                        mm.menu = Some(i);
                        let o = maker_act(mm, Action::Confirm, &palette, slots.len());
                        send(out, o);
                    }
                }
                let on = m.menu == Some(i);
                if on || resp.hovered() {
                    ink.round(r, RADIUS, RAISED);
                }
                ink.say_in(SMALL_TEXT, r, Align::Min, PAD * u, word, if on { TEXT } else { BODY });
                if on && focused && !m.confirm_delete {
                    ink.ring(r);
                }
            }
            if m.confirm_delete {
                let r = Rect::from_min_size(Pos2::new(pr.left() + KEY_GAP * u, pr.bottom() - KEY_GAP * u - MENU_ROW * u), Vec2::new(pr.width() - 2.0 * KEY_GAP * u, MENU_ROW * u));
                let gl = ink.body_galley(NOTE_TEXT, ASK_DELETE, ACCENT, f32::INFINITY);
                let mut x = r.left() + PAD * u + gl.size().x + PAD * u;
                ink.cx.p.galley(Pos2::new(r.left() + PAD * u, r.center().y - gl.size().y / 2.0), gl, ACCENT);
                for (act, word) in [(Action::Confirm, KEYS_DELETE), (Action::Back, KEEP_WORD)] {
                    let w = prompts::draw(ink, g, set, Pos2::new(x, r.center().y - prompts::KEYCAP_H * u / 2.0), act, super::super::input::binding(act).label, false);
                    let gl = ink.body_galley(NOTE_TEXT, word, TEXT, f32::INFINITY);
                    let hit = Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new(w + 6.0 * u + gl.size().x, r.height()));
                    ink.cx.p.galley(Pos2::new(x + w + 6.0 * u, r.center().y - gl.size().y / 2.0), gl, TEXT);
                    self.xpage.hits.push((word, hit));
                    if ui.interact(hit, egui::Id::new(("xh-m-ask", word)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        if let Some(mm) = self.xpage.maker.as_mut() {
                            let o = maker_act(mm, act, &palette, slots.len());
                            send(out, o);
                        }
                    }
                    x = hit.right() + PAD * u;
                }
            }
        }
    }

    /// A headless picture's CUSTOM: three crosshairs made in memory (no file written), and the maker open on the first
    /// for `maker`, on its COLOUR tab with the hex keys open for `colour`
    pub(super) fn custom_proof(&mut self, which: &str) {
        use super::crosshair_page::{XZone as Z};
        let palette = self.crosshair_palette();
        let first = palette.get(1).map_or([255, 255, 255], |p| p.1);
        let slots = vec![
            Slot { name: "DOT LINES".into(), model: Model { colour: first, ..Model::default() } },
            Slot { name: "RING".into(), model: Model { centre: Centre::Dot, frame: Frame::Ring, frame_size: 14, inner: custom::Lines { on: false, ..Model::default().inner }, colour: palette.last().map_or([255, 128, 0], |p| p.1), ..Model::default() } },
            Slot { name: "PLUS".into(), model: Model { centre: Centre::Plus, centre_size: 12, inner: custom::Lines { on: false, ..Model::default().inner }, ..Model::default() } },
        ];
        self.xpage.slots = Some(slots.clone());
        self.xpage.cat = crosshair::Category::Custom;
        self.xpage.zone = Z::Picker;
        if which == "maker" || which == "colour" {
            let mut m = Maker::new(0, slots[0].model);
            m.tab = if which == "colour" { 4 } else { 1 };
            m.row = 1;
            if which == "colour" {
                m.keys = Some(Keys::new(KeyKind::Hex, &hex(m.model.colour)));
            }
            self.xpage.maker = Some(m);
        }
    }

    /// The foot's note while the maker is open
    pub(super) fn maker_foot(&self, m: &Maker) -> String {
        if let Some(n) = &m.note {
            return n.clone();
        }
        let set = self.prompt_set();
        let start = prompts::word(set, Action::Start);
        if self.xpage.made.is_some() {
            return format!("Left / right steps the value, up / down the rows. {start} uses it now, leaving the maker does too.");
        }
        format!("Left / right steps the value, up / down the rows. {start} uses it; {} is in use.", crosshair::set_label(&self.reticle_set))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pal() -> Vec<(String, [u8; 3])> {
        vec![("STOCK".into(), [153, 0, 0]), ("ORANGE".into(), [255, 128, 0])]
    }

    fn maker() -> Maker {
        Maker::new(0, Model::default())
    }

    #[test]
    fn lb_rb_step_the_tabs_and_left_right_step_the_values() {
        let mut m = maker();
        assert_eq!(rows(0)[0], Field::CentreKind);
        assert_eq!(maker_act(&mut m, Action::RB, &pal(), 1), MOut::Stay);
        assert_eq!((m.tab, m.row), (1, 0));
        maker_act(&mut m, Action::Move(Dir::Down), &pal(), 1);
        assert_eq!(rows(1)[m.row], Field::InnerLength);
        let was = m.model.inner.length;
        assert_eq!(maker_act(&mut m, Action::Move(Dir::Right), &pal(), 1), MOut::Changed);
        assert_eq!(m.model.inner.length, was + 1);
        // At the end of its range a value stays, and nothing changed
        m.model.inner.length = custom::MOST_SIZE;
        assert_eq!(maker_act(&mut m, Action::Move(Dir::Right), &pal(), 1), MOut::Stay);
        // Thickness never under its least
        m.row = 2;
        m.model.inner.thickness = 1;
        assert_eq!(maker_act(&mut m, Action::Move(Dir::Left), &pal(), 1), MOut::Stay);
        // Every tab ends with EACH SIGHT'S OWN SIZE; the moving lines' gap and outline are changed as any other
        assert!((0..TABS.len()).all(|t| rows(t).last() == Some(&Field::OwnSize)));
        m.tab = 2;
        m.row = rows(2).iter().position(|f| *f == Field::MovingGap).unwrap();
        assert_eq!(maker_act(&mut m, Action::Move(Dir::Right), &pal(), 1), MOut::Changed);
        maker_act(&mut m, Action::Move(Dir::Down), &pal(), 1);
        assert_eq!(rows(2)[m.row], Field::MovingOutline);
        assert_eq!(maker_act(&mut m, Action::Confirm, &pal(), 1), MOut::Changed);
        assert_eq!((m.model.moving.gap, m.model.moving_outline), (1, true));
        // LB past the first tab stays; RB past the last stays
        m.tab = 0;
        maker_act(&mut m, Action::LB, &pal(), 1);
        assert_eq!(m.tab, 0);
    }

    #[test]
    fn up_from_the_first_row_reaches_the_kept_crosshairs_and_new() {
        let mut m = maker();
        maker_act(&mut m, Action::Move(Dir::Up), &pal(), 2);
        assert_eq!(m.zone, MZone::Saved);
        maker_act(&mut m, Action::Move(Dir::Right), &pal(), 2);
        assert_eq!(maker_act(&mut m, Action::Confirm, &pal(), 2), MOut::Edit(1));
        maker_act(&mut m, Action::Move(Dir::Right), &pal(), 2);
        assert_eq!(maker_act(&mut m, Action::Confirm, &pal(), 2), MOut::New, "NEW after the kept ones");
        // Six kept: no NEW
        let mut full = maker();
        full.zone = MZone::Saved;
        for _ in 0..10 {
            maker_act(&mut full, Action::Move(Dir::Right), &pal(), custom::SLOTS);
        }
        assert_eq!(full.saved_at, custom::SLOTS - 1);
        assert_eq!(maker_act(&mut full, Action::Confirm, &pal(), custom::SLOTS), MOut::Edit(custom::SLOTS - 1));
    }

    #[test]
    fn the_hex_keys_type_a_colour() {
        let mut m = maker();
        m.tab = 4;
        m.row = 1;
        maker_act(&mut m, Action::Confirm, &pal(), 1);
        assert_eq!(m.keys.as_ref().map(|k| k.text.as_str()), Some("FFFFFF"), "the colour now");
        for _ in 0..6 {
            maker_act(&mut m, Action::X, &pal(), 1);
        }
        // A0FF00: A is the 11th key
        m.keys.as_mut().unwrap().typed("a0ff0");
        assert_eq!(maker_act(&mut m, Action::Y, &pal(), 1), MOut::Stay, "five digits are not a colour");
        assert_eq!(m.note.as_deref(), Some(HEX_SHORT));
        assert!(m.keys.is_some(), "the keys stay open");
        m.keys.as_mut().unwrap().at = 0;
        maker_act(&mut m, Action::Confirm, &pal(), 1);
        assert_eq!(maker_act(&mut m, Action::Y, &pal(), 1), MOut::Changed);
        assert_eq!(m.model.colour, [160, 255, 0]);
        assert!(m.keys.is_none());
        // The palette's row shows no colour of its own for it
        assert_eq!(Field::Palette.get(&m.model, &pal()), u32::MAX);
        // B on the keys cancels
        maker_act(&mut m, Action::Confirm, &pal(), 1);
        m.keys.as_mut().unwrap().typed("1");
        maker_act(&mut m, Action::Back, &pal(), 1);
        assert_eq!(m.model.colour, [160, 255, 0]);
    }

    #[test]
    fn y_opens_the_menu_and_delete_asks_first() {
        let mut m = maker();
        maker_act(&mut m, Action::Y, &pal(), 1);
        assert_eq!(m.menu, Some(0));
        maker_act(&mut m, Action::Move(Dir::Down), &pal(), 1);
        assert_eq!(maker_act(&mut m, Action::Confirm, &pal(), 1), MOut::Duplicate);
        maker_act(&mut m, Action::Y, &pal(), 1);
        for _ in 0..MENU.len() {
            maker_act(&mut m, Action::Move(Dir::Down), &pal(), 1);
        }
        assert_eq!(maker_act(&mut m, Action::Confirm, &pal(), 1), MOut::Stay, "Delete asks first");
        assert!(m.confirm_delete);
        assert_eq!(maker_act(&mut m, Action::Back, &pal(), 1), MOut::Stay);
        assert!(!m.confirm_delete);
        maker_act(&mut m, Action::Y, &pal(), 1);
        m.menu = Some(4);
        maker_act(&mut m, Action::Confirm, &pal(), 1);
        assert_eq!(maker_act(&mut m, Action::Confirm, &pal(), 1), MOut::Delete);
        // Rename opens the name keys; Y gives the name
        maker_act(&mut m, Action::Y, &pal(), 1);
        maker_act(&mut m, Action::Confirm, &pal(), 1);
        m.keys.as_mut().unwrap().typed("lime dot|");
        assert_eq!(maker_act(&mut m, Action::Y, &pal(), 1), MOut::Rename("LIME DOT".into()));
        // Paste opens the code keys
        m.menu = Some(3);
        maker_act(&mut m, Action::Confirm, &pal(), 1);
        m.keys.as_mut().unwrap().typed("x1-2gmg8");
        assert_eq!(maker_act(&mut m, Action::Y, &pal(), 1), MOut::Paste("X1-2GMG8".into()));
    }

    #[test]
    fn start_uses_b_closes_and_lt_rt_x_act_on_the_stage() {
        let mut m = maker();
        assert_eq!(maker_act(&mut m, Action::Start, &pal(), 1), MOut::Use);
        assert_eq!(maker_act(&mut m, Action::RT, &pal(), 1), MOut::Sight(1));
        assert_eq!(maker_act(&mut m, Action::X, &pal(), 1), MOut::Background);
        assert_eq!(maker_act(&mut m, Action::Back, &pal(), 1), MOut::Close);
        assert_eq!(new_name(&[Slot { name: "CROSSHAIR 1".into(), model: Model::default() }]), "CROSSHAIR 2");
    }

    #[test]
    fn a_huge_paste_stops_at_the_keys_room() {
        let mut k = Keys::new(KeyKind::Code, "");
        let huge = "A".repeat(20_000_000);
        let t = std::time::Instant::now();
        k.typed(&huge);
        assert!(t.elapsed() < std::time::Duration::from_millis(20), "{:?}", t.elapsed());
        assert_eq!(k.text.chars().count(), KeyKind::Code.most());
    }
}
