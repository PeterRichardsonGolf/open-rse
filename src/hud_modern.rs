//! The modern HUD: where its panels go and what they say.
//!
//! The layout is a virtual 600 units high, scaled by the window's height. Each panel holds to a
//! corner of the window (the bottom centre one to the middle of the bottom edge), so on a wide
//! window the panels sit at the real corners and nothing is stretched sideways. The facts the
//! panels show are gathered here from the sim; `hud_modern.rs` in the game's own folder draws them.

use std::path::Path;

use crate::plan::RoeMode;
use crate::sim::squad::{Order, Squad};
use crate::sim::squad::team::TeamLine;
use crate::sim::{PLAYER_HP, PlayerState, Sim};
use crate::weapon::Weapon;

/// The height of the layout space, in units
pub const VIRTUAL_HEIGHT: f32 = 600.0;

/// The names of the styles, by the `hud_style` setting's value
pub const STYLE_NAMES: [&str; 2] = ["modern", "original"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudStyle {
    Modern,
    Original,
}

impl HudStyle {
    pub fn from_index(i: usize) -> HudStyle {
        if i == 0 { HudStyle::Modern } else { HudStyle::Original }
    }
}

// The design's numbers, in units of the 600-high layout space (see PLAN-hud-pass.md)

/// How far from the anchor area's edges the top-left text, every column box and every bottom
/// baseline stand
pub const MARGIN: f32 = 8.0;
/// A side column's axis, in from its side, and half its width
pub const AXIS: f32 = 76.0;
pub const COLUMN_HALF: f32 = 68.0;
/// The capitals' height of the three type sizes: L (words), M (the magazines, the grenade count) and C (the
/// rounds), from the game's own sizes at 1080 (1.8 pixels to a unit)
pub const CAP_L: f32 = 15.0 / 1.8;
pub const CAP_M: f32 = 22.0 / 1.8;
pub const CAP_C: f32 = 34.0 / 1.8;
/// Baseline to baseline of the lines of words
pub const PITCH: f32 = 13.0;
/// The spacing scale: inside a group, between the parts of a line, and between blocks
pub const GAP: f32 = 4.0;
pub const GROUP: f32 = 6.0;
pub const CHIP_GAP: f32 = 12.0;
/// A health dot's diameter and the step between dots' middles
pub const DOT: f32 = 9.0;
pub const DOT_STEP: f32 = 16.0;
/// The ring's width on the wounded and dead dots, and the strike through the dead one
pub const DOT_RING: f32 = 1.5;
pub const DOT_STRIKE: f32 = 2.0;
/// The baselines: the top three lines, and the two of the bottom row
pub const T1: f32 = MARGIN + CAP_L;
pub const T2: f32 = T1 + PITCH;
pub const T3: f32 = T2 + PITCH + GROUP;
pub const B0: f32 = VIRTUAL_HEIGHT - MARGIN;
pub const B1: f32 = B0 - CAP_L - 2.0 * GAP - DOT;
/// One other team's block above the next
pub const TEAM_PITCH: f32 = 46.0;
/// The box a weapon's picture is fitted into, and the grenade glyph's
pub const ICON_BOX: [f32; 2] = [72.0, 22.0];
pub const CHIP_ICON: [f32; 2] = [36.0, 18.0];
/// The stance box, the figure in it, and how far a lean turns it
pub const STANCE: f32 = 36.0;
pub const STANCE_ICON: f32 = 28.0;
pub const LEAN_DEG: f32 = 20.0;
/// The objective line's width
pub const OBJECTIVE_W: f32 = 200.0;
/// Text is never fitted smaller than this capital height
pub const MIN_CAP: f32 = 6.0;
/// The widest the anchor area is, as a shape, by default: 16:9
pub const DEFAULT_MAX_ASPECT: f32 = 16.0 / 9.0;
/// Fewer rounds than this show as low
pub const LOW_AMMO: u32 = 3;
/// The text column of the top left, in from the anchor area's left: after the dot
pub const TEXT_IN: f32 = MARGIN + DOT + GAP;

/// The room reserved for the count row of the weapon block when it is edge-aligned (rounds, magazines
/// and fire mode), and for the grenade chip's text
pub const WEAPON_ROW_W: f32 = 100.0;
pub const CHIP_BLOCK_W: f32 = 60.0;

/// How the side columns line up: on their axes (`Centred`), or against the margin (`Edge`: the right
/// side's text right-aligned, the bottom left's picture, name and count row left-aligned)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnAlign {
    Centred,
    Edge,
}

/// The rule in force (the edge-aligned columns were chosen)
pub const COLUMN_ALIGN: ColumnAlign = ColumnAlign::Edge;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Operator,
    Team,
    Weapon,
    Grenade,
    Stance,
    Mission,
}

/// The three type sizes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    L,
    M,
    C,
    /// The words in boxes: tracked
    P,
    /// The waypoint's distance
    S,
    /// The caption under the crosshair: M's size, tracked
    Cap,
}

impl Role {
    /// The height of its capitals, in units
    pub fn cap(self) -> f32 {
        match self {
            Role::L => CAP_L,
            Role::M => CAP_M,
            Role::C => CAP_C,
            Role::P => CAP_P,
            Role::S => CAP_S,
            Role::Cap => CAP_M,
        }
    }
}

/// The game's six antialiased OCR-B fonts, smallest first, with each one's capital height and the row
/// its baseline is on, in its own pixels (measured on the `H`)
pub const FONTS: [&str; 6] = ["OCRB10_A", "OCRB12_A", "OCRB16_A", "OCRB18_A", "OCRB22_A", "OCRB24_A"];
pub const FONT_CAP: [u32; 6] = [7, 8, 11, 12, 15, 17];
pub const FONT_BASELINE: [u32; 6] = [9, 11, 15, 17, 20, 22];
/// How near a font at a whole multiple must come to the wanted capital height
const SNAP: f32 = 0.12;

/// A font and the size it is drawn at: a whole multiple is drawn with its pixels square, any other as
/// a smoothed copy
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontPick {
    pub font: usize,
    pub scale: f32,
}

impl FontPick {
    pub fn crisp(&self) -> bool {
        self.scale.fract() == 0.0
    }

    /// The capital height it draws, in pixels
    pub fn cap_px(&self) -> f32 {
        FONT_CAP[self.font] as f32 * self.scale
    }

    /// The row of the drawn text its baseline is on, in pixels
    pub fn baseline_px(&self) -> f32 {
        FONT_BASELINE[self.font] as f32 * self.scale
    }
}

/// Where a teammate's tag is set, in units from the window's top left: its middle and its baseline.
/// `at` is the head in pixels from the window's bottom left; the text sits a little above it, in the
/// role of the operator's name.
pub fn tag_anchor(at: [f32; 2], window_h: f32, scale: f32) -> (f32, f32) {
    (at[0] / scale, (window_h - at[1]) / scale - GAP)
}

/// The font and size for capitals `cap_u` units high at `s` pixels to a unit: for a whole multiple
/// 1 to 4 in that order, the font whose capitals at that multiple come within 12% of the wanted height
/// (the nearest); else the smallest font with capitals at least that tall, scaled down; else the
/// biggest, scaled up
pub fn pick(cap_u: f32, s: f32) -> FontPick {
    let want = cap_u * s;
    for m in 1..=4 {
        let off = |i: usize| ((FONT_CAP[i] * m) as f32 - want).abs();
        let near = (0..FONTS.len()).filter(|&i| off(i) / want <= SNAP).min_by(|&a, &b| off(a).total_cmp(&off(b)));
        if let Some(font) = near {
            return FontPick { font, scale: m as f32 };
        }
    }
    match (0..FONTS.len()).find(|&i| FONT_CAP[i] as f32 >= want) {
        Some(font) => FontPick { font, scale: want / FONT_CAP[font] as f32 },
        None => FontPick { font: FONTS.len() - 1, scale: want / FONT_CAP[FONTS.len() - 1] as f32 },
    }
}

/// What is drawn for a line that must fit `box_u` units: the pick, and the text (cut at a whole word if
/// no size down to a 6 unit capital makes it fit). `width` is a font's width of a text in its own
/// pixels.
pub fn fit_line(text: &str, role: Role, s: f32, box_u: f32, width: &dyn Fn(usize, &str) -> f32) -> (FontPick, String) {
    let first = pick_for(role, s);
    let room = box_u * s;
    let wide = |p: FontPick, t: &str| width(p.font, t) * p.scale;
    if wide(first, text) <= room {
        return (first, text.to_string());
    }
    // Every whole size smaller than this one, the biggest first, down to the smallest allowed
    let mut smaller: Vec<FontPick> = (1..=4u32).flat_map(|m| (0..FONTS.len()).map(move |font| FontPick { font, scale: m as f32 }))
        .filter(|p| p.cap_px() < first.cap_px() && p.cap_px() >= MIN_CAP * s).collect();
    smaller.sort_by(|a, b| b.cap_px().total_cmp(&a.cap_px()));
    if let Some(p) = smaller.iter().find(|&&p| wide(p, text) <= room) {
        return (*p, text.to_string());
    }
    let last = smaller.last().copied().unwrap_or(first);
    (last, cut_to_words(text, &|t| wide(last, t), room))
}

/// `text` without its last words until `width` of it is at most `room` (one word is always kept)
pub fn cut_to_words(text: &str, width: &dyn Fn(&str) -> f32, room: f32) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    (1..=words.len()).rev().map(|n| words[..n].join(" ")).find(|t| width(t) <= room).unwrap_or_else(|| words.first().map_or(String::new(), |w| w.to_string()))
}

/// The mission's lines as (label, value) pairs: a line "LABEL: value" splits at its colon, and a line
/// with none is a label alone
pub fn mission_pairs(lines: &[String]) -> Vec<(String, String)> {
    lines.iter().map(|l| match l.split_once(": ") {
        Some((k, v)) => (k.to_string(), v.to_string()),
        None => (l.clone(), String::new()),
    }).collect()
}

/// The game's small glyph for a grenade, by its simulation name (the chip beside the gun)
pub fn chip_glyph(sim_name: &str) -> Option<&'static str> {
    let n = sim_name.to_ascii_lowercase();
    if n.contains("flash") {
        Some("act_inv_flash.rsb")
    } else if n.contains("smoke") {
        Some("act_inv_smoke.rsb")
    } else if n.contains("frag") || n.contains("grenade") {
        Some("act_inv_grenade.rsb")
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModernLayout {
    /// Pixels to a unit
    pub scale: f32,
    /// The window's size in pixels
    pub width: f32,
    pub height: f32,
    /// The widest the anchor area is, as a shape (0: the whole window)
    pub max_aspect: f32,
}

/// How the text meets the point it is given
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Centre,
    Right,
}

/// What the test run's card keeps clear of, in the modern HUD's units from the window's top left
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardClearance {
    pub left: f32,
    pub right: f32,
    /// The least y of the card's top, at the top right and the top left
    pub top_right: f32,
    pub top_left: f32,
    /// The greatest y of the card's bottom, at the bottom right and the bottom left
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl ModernLayout {
    pub fn new(window_w: f32, window_h: f32, hud_scale: f32, max_aspect: f32) -> ModernLayout {
        let (w, h) = (window_w.max(1.0), window_h.max(1.0));
        ModernLayout { scale: h / VIRTUAL_HEIGHT * hud_scale, width: w, height: h, max_aspect }
    }

    /// The window's width in units
    pub fn units_wide(&self) -> f32 {
        self.width / self.scale
    }

    pub fn units_high(&self) -> f32 {
        self.height / self.scale
    }

    /// The anchor area's left and right edges, in units from the window's left: the whole window, or
    /// a middle of it no wider than `max_aspect` times its height
    pub fn left(&self) -> f32 {
        let area = if self.max_aspect > 0.0 { self.width.min(self.height * self.max_aspect) } else { self.width };
        (self.width - area) / 2.0 / self.scale
    }

    pub fn right(&self) -> f32 {
        self.units_wide() - self.left()
    }

    /// The middle of the anchor area
    pub fn centre(&self) -> f32 {
        (self.left() + self.right()) / 2.0
    }

    /// The left and the right column's axes
    pub fn axis_left(&self) -> f32 {
        self.left() + AXIS
    }

    pub fn axis_right(&self) -> f32 {
        self.right() - AXIS
    }

    /// Where a row of `n` dots has its middle in the right column: on the axis, or with the last
    /// dot's edge on the margin
    pub fn right_dots_middle(&self, n: usize) -> f32 {
        match COLUMN_ALIGN {
            ColumnAlign::Centred => self.axis_right(),
            ColumnAlign::Edge => self.right() - MARGIN - (DOT_STEP * (n.max(1) as f32 - 1.0) + DOT) / 2.0,
        }
    }

    /// Where the right column's text is placed, and how it lines up there
    pub fn right_text(&self) -> (f32, TextAlign) {
        match COLUMN_ALIGN {
            ColumnAlign::Centred => (self.axis_right(), TextAlign::Centre),
            ColumnAlign::Edge => (self.right() - MARGIN, TextAlign::Right),
        }
    }

    /// The left of the bottom left column's picture, name and count row, or its middle when centred
    pub fn left_column(&self) -> (f32, TextAlign) {
        match COLUMN_ALIGN {
            ColumnAlign::Centred => (self.axis_left(), TextAlign::Centre),
            ColumnAlign::Edge => (self.left() + MARGIN, TextAlign::Left),
        }
    }

    /// The grenade chip's left edge, from how wide the weapon's picture is and where the count row ends
    pub fn chip_x(&self, picture_w: f32, row_end: f32) -> f32 {
        match COLUMN_ALIGN {
            ColumnAlign::Centred => (self.axis_left() + COLUMN_HALF).max(row_end) + CHIP_GAP,
            ColumnAlign::Edge => (self.left() + MARGIN + picture_w).max(row_end) + CHIP_GAP,
        }
    }

    /// How wide the weapon block's reserved box is: the column, or (edge-aligned) its count row
    fn weapon_width(&self) -> f32 {
        match COLUMN_ALIGN {
            ColumnAlign::Centred => 2.0 * COLUMN_HALF,
            ColumnAlign::Edge => WEAPON_ROW_W,
        }
    }

    /// A panel's rectangle in units, the ink box the design reserves for it (the text's own widths
    /// vary): left, top, width and height, from the window's top left
    pub fn rect(&self, panel: Panel) -> [f32; 4] {
        let (l, r) = (self.left(), self.right());
        let icon_top = B1 - CAP_L - GAP - ICON_BOX[1];
        match panel {
            Panel::Operator => [l + MARGIN, MARGIN, 2.0 * COLUMN_HALF, T2 - MARGIN],
            Panel::Team => [r - MARGIN - 2.0 * COLUMN_HALF, MARGIN, 2.0 * COLUMN_HALF, T2 - MARGIN],
            Panel::Weapon => [l + MARGIN, icon_top, self.weapon_width(), B0 - icon_top],
            Panel::Grenade => {
                let top = B1 - CAP_L - GAP - CHIP_ICON[1];
                [self.chip_x(ICON_BOX[0], l + MARGIN + self.weapon_width()), top, CHIP_BLOCK_W, B0 - top]
            }
            Panel::Stance => [self.centre() - STANCE / 2.0, B0 - STANCE, STANCE, STANCE],
            // Three lines of status, a hostage line and the objective, from the text column
            Panel::Mission => [l + TEXT_IN, T3 - CAP_L, OBJECTIVE_W, 4.0 * PITCH + CAP_L],
        }
    }

    /// The block of other team number `k` (0 the lowest), in units: from its name's top to its
    /// state's baseline
    pub fn other_team(&self, k: usize) -> [f32; 4] {
        let top = B1 - CAP_L - TEAM_PITCH * k as f32;
        [self.right() - MARGIN - 2.0 * COLUMN_HALF, top, 2.0 * COLUMN_HALF, B0 - TEAM_PITCH * k as f32 - top]
    }

    /// A rectangle in units as one in pixels
    pub fn pixels(&self, r: [f32; 4]) -> [f32; 4] {
        r.map(|v| v * self.scale)
    }

    /// How far below the top the kill feed starts, in units, to stand clear of the panels at the
    /// top
    pub fn clear_of_top(&self) -> f32 {
        let r = self.rect(Panel::Mission);
        r[1] + r[3] + 6.0
    }

    /// Where the test run's card must stand clear of the HUD, in units from the window's top left:
    /// its left and right limits, the lowest its top may be at the top right (below the readout when
    /// `dev_lines` of it are shown) and top left (below `mission_lines` of status and the objective),
    /// and the highest its bottom may be at the bottom right (above `others` other teams) and
    /// bottom left (above the weapon's picture)
    pub fn card_clearance(&self, others: usize, dev_lines: usize, mission_lines: usize) -> CardClearance {
        let below = if dev_lines > 0 { T3 + PITCH * (dev_lines as f32 - 1.0) } else { T2 };
        CardClearance {
            left: self.left() + MARGIN,
            right: self.right() - MARGIN,
            top_right: below + 8.0,
            top_left: T3 + PITCH * mission_lines as f32 + 8.0,
            bottom_right: if others == 0 { B0 } else { B1 - TEAM_PITCH * (others as f32 - 1.0) - CAP_L - 8.0 },
            bottom_left: B1 - CAP_L - GAP - ICON_BOX[1] - 8.0,
        }
    }
}

/// How well a member of the team is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Healthy,
    Wounded,
    Incapacitated,
    Dead,
}

/// Below this much health a living operative is incapacitated
pub const INCAPACITATED_HP: f32 = 25.0;

impl Health {
    /// From health, the wounds taken and whether they have fallen for good
    pub fn of(hp: f32, wounds: u8, fallen: bool) -> Health {
        if fallen || hp <= 0.0 {
            Health::Dead
        } else if hp < INCAPACITATED_HP {
            Health::Incapacitated
        } else if wounds > 0 || hp < PLAYER_HP {
            Health::Wounded
        } else {
            Health::Healthy
        }
    }

    pub fn of_player(p: &PlayerState) -> Health {
        Health::of(p.hp, p.wounds, p.respawn_at.is_some())
    }

    /// The colour of its dot: the game's own four, from `team_healthlite.rsb`
    pub fn color(self) -> [f32; 3] {
        let [r, g, b] = match self {
            Health::Healthy => [82.0, 182.0, 41.0],
            Health::Wounded => [255.0, 247.0, 0.0],
            Health::Incapacitated => [230.0, 101.0, 25.0],
            Health::Dead => [255.0, 0.0, 0.0],
        };
        [r / 255.0, g / 255.0, b / 255.0]
    }

    /// The shape of its dot, so that colour is not the only thing that tells them apart
    pub fn shape(self) -> crate::hud_mask::DotShape {
        use crate::hud_mask::DotShape;
        match self {
            Health::Healthy => DotShape::Disc,
            Health::Wounded => DotShape::HalfFilled,
            Health::Incapacitated => DotShape::Diamond,
            Health::Dead => DotShape::Struck,
        }
    }
}

/// The team's rules of engagement as the HUD says them, by the planner's names (a team with none
/// assaults)
pub fn roe_text(mode: Option<RoeMode>) -> &'static str {
    match mode {
        Some(RoeMode::SilentEngage) => "INFILTRATE",
        Some(RoeMode::Recon) => "RECON",
        Some(RoeMode::Escort) => "ESCORT",
        Some(RoeMode::Engage) | None => "ASSAULT",
    }
}

/// The other teams' blocks, from the squad's status lines (the player's own team is left out)
pub fn other_teams(lines: &[TeamLine]) -> Vec<TeamBlock> {
    lines.iter().filter(|l| !l.player).map(|l| TeamBlock {
        number: l.number,
        name: team_name(l.number as usize),
        members: (0..l.total).map(|k| if k < l.up { Health::Healthy } else { Health::Dead }).collect(),
        state: l.action.clone(),
    }).collect()
}

/// What the squad's order is called
pub fn order_text(order: Order) -> &'static str {
    match order {
        Order::Follow => "FOLLOWING",
        Order::Hold => "HOLDING",
        Order::Go { .. } => "MOVING",
        Order::Stack { .. } => "STACKING",
    }
}

/// The colours of the teams, in the order they are numbered: team 0 is blue. A guess.
pub const TEAM_COLOURS: [&str; 4] = ["BLUE", "RED", "GREEN", "GOLD"];

pub fn team_name(index: usize) -> String {
    format!("{} TEAM", TEAM_COLOURS[index % TEAM_COLOURS.len()])
}

/// One of the other teams' blocks
#[derive(Clone, Debug, PartialEq)]
pub struct TeamBlock {
    /// The plan's number, which sets the box's colour
    pub number: u32,
    pub name: String,
    pub members: Vec<Health>,
    pub state: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lean {
    None,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Posture {
    pub crouched: bool,
    pub lean: Lean,
    /// What the operator box's figure shows
    pub stance: Stance,
}

/// Whose picture goes on the weapon panel
#[derive(Clone, Debug, PartialEq)]
pub enum IconKey {
    /// A gun, by its file's name
    Gun(String),
    /// A grenade, by its simulation name
    Grenade(String),
    /// A gadget, by its simulation name
    Item(String),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Carried {
    pub name: String,
    pub icon: Option<IconKey>,
    /// The big number: rounds in the magazine, or grenades
    pub count: String,
    /// Magazines left, as "x N"; none for a grenade
    pub mags: Option<String>,
    /// How the gun fires, as the HUD says it (SINGLE, BURST, AUTO); none for a grenade or a gadget
    pub mode: Option<&'static str>,
    /// The gun is being reloaded: the HUD says so in place of the rounds
    pub reloading: bool,
    /// Fewer than `LOW_AMMO` rounds are left in the magazine
    pub low: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub operator: String,
    pub health: Health,
    pub roe: &'static str,
    pub team: Vec<Health>,
    pub order: String,
    pub others: Vec<TeamBlock>,
    pub in_hand: Carried,
    /// The grenade, small beside the panel, while a gun is in hand
    pub grenade: Option<Carried>,
    pub posture: Posture,
    /// The objective to do now, in capitals, which the mission block shows as a line of its own
    pub objective: Option<String>,
    /// The team's number, which sets the player's own boxes' colour
    pub own_team: u32,
    /// Draw the coloured boxes (`hud_panels`)
    pub panels: bool,
    /// The messages at the top centre, the newest last
    pub status: Vec<String>,
    /// The caption under the crosshair
    pub caption: Option<String>,
    /// The waypoint, when there is one
    pub waypoint: Option<WaypointFacts>,
    /// What the use key would do, and whose action it is
    pub context: Option<(UseAction, Reach)>,
    /// The player's own timed action, which takes the bottom centre slot from the context icon
    pub action: Option<crate::action_bar::ActionBar>,
}

/// What the bottom centre slot holds: the action's box while an action runs, else the context icon
/// when the use key would do something, never both
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Action,
    Context,
    Empty,
}

pub fn bottom_centre_slot(action: bool, context: bool) -> Slot {
    if action {
        Slot::Action
    } else if context {
        Slot::Context
    } else {
        Slot::Empty
    }
}

fn grenade_of(p: &PlayerState) -> Option<Carried> {
    let label = p.grenade_label()?;
    Some(Carried { name: label, icon: Some(IconKey::Grenade(p.gear.def().name.clone())), count: p.grenades_left.to_string(), ..Carried::default() })
}

impl Facts {
    /// What the panels show for the player in slot `me`, their team `team` (slots) and its squad
    pub fn gather(sim: &Sim, me: usize, team: &[usize], squad: Option<&Squad>, default_gun: Option<&Weapon>) -> Facts {
        let p = &sim.players[me];
        let operator = squad.map(|s| s.name_of(me)).filter(|n| !n.starts_with("Member ")).unwrap_or_else(|| "You".to_string());
        let gadget = sim.gadgets.loadout_of(me).and_then(|l| l.in_hand());
        let in_hand = if let Some(i) = gadget {
            // A gadget out: its name and picture, and how many of it for what is used up
            let spent = matches!(i.def.kind, crate::equipment::ItemKind::Charge(_));
            Carried { name: i.def.label(crate::weapon::texts()), icon: Some(IconKey::Item(i.def.name.clone())), count: if spent { i.left.to_string() } else { String::new() }, ..Carried::default() }
        } else if p.equipped_grenade {
            grenade_of(p).unwrap_or(Carried { name: "GRENADE".to_string(), icon: Some(IconKey::Grenade(p.gear.def().name.clone())), count: p.grenades_left.to_string(), ..Carried::default() })
        } else {
            let gun = p.arms.weapon().or(default_gun);
            let (name, icon, size) = gun.map_or((String::new(), None, 1), |w| (w.display_name().to_ascii_uppercase(), Some(IconKey::Gun(w.file.clone())), w.magazine.max(1)));
            let reloading = p.reload_until.is_some();
            Carried {
                name, icon, count: p.ammo.to_string(), mags: Some(format!("x {}", p.reserve.div_ceil(size))),
                mode: p.arms.mode().map(|m| m.name()), reloading, low: !reloading && p.ammo < LOW_AMMO,
            }
        };
        Facts {
            operator,
            health: Health::of_player(p),
            roe: roe_text(squad.map(|s| s.mode())),
            // The teammates, not the player: the player has the dot at the top left
            team: team.iter().filter(|&&s| s != me).map(|&s| Health::of_player(&sim.players[s])).collect(),
            order: squad.map_or("HOLDING".to_string(), |s| s.order_caption(sim.time).map_or_else(|| order_text(s.order()).to_string(), str::to_string)),
            others: squad.map_or_else(Vec::new, |s| other_teams(&s.team_lines(sim, me))),
            grenade: if p.equipped_grenade || gadget.is_some() { None } else { grenade_of(p) },
            in_hand,
            posture: Posture {
                crouched: p.player.crouched,
                stance: if p.player.crouched { Stance::Crouch } else { Stance::Stand },
                lean: match p.peek {
                    Some(k) if k.right => Lean::Right,
                    Some(_) => Lean::Left,
                    None => Lean::None,
                },
            },
            objective: None,
            own_team: squad.map_or(0, |s| s.team.number),
            panels: true,
            status: Vec::new(),
            caption: None,
            waypoint: None,
            context: None,
            action: None,
        }
    }
}

/// The first quoted name ending in `.rsb` in an item's file (`.wpn` or `.eq`): the picture of it
/// the inventory shows (the weapon's second line, the item's fifth)
pub fn inventory_picture(text: &str) -> Option<String> {
    text.lines().filter_map(|line| line.split('"').nth(1).map(str::to_string)).find(|name| name.to_ascii_lowercase().ends_with(".rsb"))
}

/// The inventory picture of the item whose simulation name is `name`, among the `.eq` files in
/// `kit`
pub fn grenade_picture(kit: &Path, name: &str) -> Option<String> {
    std::fs::read_dir(kit).ok()?.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("eq")))
        .find_map(|p| {
            let text = String::from_utf8_lossy(&std::fs::read(&p).ok()?).to_string();
            let sim_name = text.lines().filter_map(|l| l.split('"').nth(1)).next()?.to_string();
            if sim_name.eq_ignore_ascii_case(name) { inventory_picture(&text) } else { None }
        })
}

// ---- The panels, the waypoint and the status lines (PLAN-waypoints.md, v6). Every value is a
// named constant, grouped as the plan's section 3: STOCK (from the stock game), CHOSEN (a chosen
// override of a stock value), MEASURED (from the reference shots), ours.

/// MEASURED: the stock box is 156 units wide in its 800x600 space; ours follows the window's
/// shape up to 16:9
pub const PANEL_W43: f32 = 156.0;
pub const PANEL_W_MAX_ASPECT: f32 = 16.0 / 9.0;
/// MEASURED: the top boxes, the weapon box, the other teams' boxes and their pitch
pub const TOP_H: f32 = 40.5;
pub const WEAPON_H: f32 = 81.0;
pub const TEAM_H: f32 = 41.0;
pub const TEAM_BOX_PITCH: f32 = 41.5;
/// Box edge to ink in the top and weapon boxes; in the other teams' boxes
pub const PAD: f32 = 8.0;
pub const TEAM_PAD: f32 = 5.0;
/// STOCK: baseline to baseline of the two lines of a top box
pub const LINE_P: f32 = 15.0;
/// The words in boxes (role P: OCRB24 x1 at 1080) and the waypoint's distance (role S)
pub const CAP_P: f32 = 17.0 / 1.8;
pub const CAP_S: f32 = 8.0 / 1.8;
/// Extra advance between the letters of role P and of the caption, in units (whole font pixels,
/// none beside a space)
pub const P_TRACK: f32 = 1.6;
/// Dots in boxes
pub const DOT_P: f32 = 7.5;
pub const DOT_STEP_P: f32 = 13.0;
/// The operator box's baselines: the name's and the rules of engagement's
pub const T1P: f32 = PAD + CAP_P;
pub const T2P: f32 = T1P + LINE_P;
/// The stance figure: its slot, the gap to the health dot, its frame's top left in the box (from the
/// anchor area's left and the box's top), the frame's size, and the ring
pub const FIG_SLOT: f32 = 32.0;
pub const FIG_GAP: f32 = 6.0;
pub const FIG_ORIGIN: [f32; 2] = [8.07, 7.42];
pub const FIG_FRAME: [f32; 2] = [32.0, 25.7];
pub const FIG_RING: f32 = 1.0;
/// Where the operator's name starts, in from the anchor area's left: after the figure, the dot
pub const NAME_IN: f32 = PAD + FIG_SLOT + FIG_GAP + DOT_P + 4.0;
/// Where the health dot's left edge and the rules of engagement are, in from the anchor area's left
pub const DOT_IN: f32 = PAD + FIG_SLOT + FIG_GAP;
/// The weapon box: one scale for every gun's inventory canvas (144 x 62), and the rhythm from the
/// box's top: gun ink bottom, name baseline, divider, rounds baseline (MEASURED)
pub const CANVAS_SCALE: f32 = 0.42;
pub const W_GUN_BASE: f32 = 28.3;
pub const W_NAME_BASE: f32 = 48.3;
pub const W_DIV: f32 = 53.9;
pub const W_B0: f32 = 77.2;
/// The least gap between the divider and the rounds' solid ink (the digits stand a row over the
/// capitals, so the 4u of the capital's rows is 3.2u of ink), and between the strip and the rounds
pub const ROUNDS_CLEAR: f32 = 3.2;
pub const STRIP_CLEAR: f32 = 6.0;
/// The item section's width, the glyph fitted into it, and the magazine strip
pub const NADE_W: f32 = 44.0;
pub const NADE_GLYPH: [f32; 2] = [28.0, 22.0];
pub const STRIP: [f32; 2] = [14.0, CAP_C];
/// MEASURED: status lines at the top centre: first baseline, pitch, and the most lines
pub const STATUS_B1: f32 = 33.6;
pub const STATUS_PITCH: f32 = 19.0;
pub const STATUS_MAX: usize = 4;
/// MEASURED: the caption's centre line
pub const CAPTION_Y: f32 = 358.0;
/// The context box at the bottom centre, and its icon
pub const STANCE_PANEL: f32 = 44.0;
pub const CTX_ICON: f32 = 28.0;
/// STOCK states of the context icon, as colour values out of 255: the player's own action, and the
/// team's
pub const CTX_OWN: u8 = 230;
pub const CTX_ORDER: u8 = 135;
/// The boxes' fill alpha (MEASURED) and the thin light line: its colour and alpha
pub const PANEL_ALPHA: u8 = 120;
pub const PANEL_LINE: [u8; 4] = [230, 230, 230, 110];
/// The boxes' fills by team colour (blue, red, green, gold), as the plan's section 3 says
pub const PANEL_FILL: [[u8; 3]; 4] = [[39, 69, 110], [136, 25, 21], [44, 76, 27], [82, 67, 13]];

/// STOCK: the waypoint marker texture size; MEASURED: the dot disc and ring; ours: the arrow, long and narrow (2:1), of about the dot ink area
pub const WP_SIZE: f32 = 20.0;
pub const WP_RING: f32 = 1.5;
pub const WP_ARROW_SIZE: f32 = 36.0;
/// STOCK: the distance's place under the centre; CHOSEN: its alpha (the stock's 0.4 is faint)
pub const WP_DIST_TOP: f32 = 18.0;
pub const WP_DIST_ALPHA: f32 = 0.6;
/// The action word's gap above the ring
pub const WP_ACTION_GAP: f32 = 4.0;
/// STOCK: the ellipse the arrows ride, as a part of the anchor area's width and of 600
pub const OVAL_RX: f32 = 0.45;
pub const OVAL_RY: f32 = 0.45;
/// An arrow is pulled in until it clears every block by this much
pub const BLOCK_CLEAR: f32 = 4.0;
/// The dot's keep-out round the crosshair: at least this, leaving at this much more
pub const KEEP_OUT_MIN: f32 = 40.0;
pub const KEEP_OUT_LEAVE: f32 = 6.0;
/// The dot's face while kept out, and a move's face at the nearest and farthest
pub const KEEP_OUT_ALPHA: f32 = 0.4;
pub const FADE_NEAR: f32 = 150.0;
pub const FADE_FAR: f32 = 500.0;

/// Whether the player stands, crouches or lies prone (the simulation has no prone yet: the HUD can
/// be made to show it, `hud_stance`)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stance {
    Stand,
    Crouch,
    Prone,
}

impl Stance {
    pub const ALL: [Stance; 3] = [Stance::Stand, Stance::Crouch, Stance::Prone];

    /// The addon art's name
    pub fn name(self) -> &'static str {
        match self {
            Stance::Stand => "stand",
            Stance::Crouch => "crouch",
            Stance::Prone => "prone",
        }
    }
}

/// What the use key would do for the player now
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseAction {
    GetOffLadder,
    ClimbLadder,
    TakeAlong,
    Stay,
    OpenDoor,
    CloseDoor,
    LockedDoor,
}

impl UseAction {
    /// The icon's file in `assets/ctx/` (without its extension)
    pub fn icon(self) -> &'static str {
        match self {
            UseAction::GetOffLadder | UseAction::ClimbLadder => "ladder",
            UseAction::TakeAlong => "walk",
            UseAction::Stay => "hand",
            UseAction::OpenDoor => "exit-door",
            UseAction::CloseDoor => "door",
            UseAction::LockedDoor => "padlock",
        }
    }
}

/// Whose action it is: the player's own, within reach, or one the player's team could be ordered to
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Own,
    Order,
}

/// The words with their tracking: how many letter gaps a text has (a gap is between two letters
/// that are not spaces)
pub fn track_gaps(text: &str) -> usize {
    let c: Vec<char> = text.chars().collect();
    c.windows(2).filter(|w| w[0] != ' ' && w[1] != ' ').count()
}

/// Whole font pixels of extra advance for role P at `s` pixels to a unit with the font at `scale`
pub fn track_px(s: f32, scale: f32) -> usize {
    (P_TRACK * s / scale).round().max(0.0) as usize
}

/// The font for a role at `s`: S never goes below the smallest font at its own pixels
pub fn pick_for(role: Role, s: f32) -> FontPick {
    let p = pick(role.cap(), s);
    if role == Role::S && p.scale < 1.0 { FontPick { font: 0, scale: 1.0 } } else { p }
}

/// How wide `text` draws in `role` at `s`, in units: `width` is a font's width of a text in its own
/// pixels; a tracked role adds its letter gaps
pub fn text_width(text: &str, role: Role, s: f32, width: &dyn Fn(usize, &str) -> f32) -> f32 {
    let p = pick_for(role, s);
    let own = width(p.font, text);
    let extra = if role.tracked() { (track_px(s, p.scale) * track_gaps(text)) as f32 } else { 0.0 };
    ((own + extra) * p.scale).round() / s
}

/// A rectangle's corners as [x0, y0, x1, y1] in units, grown by `by` on every side
pub fn grown(r: [f32; 4], by: f32) -> [f32; 4] {
    [r[0] - by, r[1] - by, r[2] + by, r[3] + by]
}

pub fn meet(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// The boxes of the panels, as corners [x0, y0, x1, y1] in units from the window's top left. The
/// outer sides run to the window's edge.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelBoxes {
    pub operator: [f32; 4],
    pub team: [f32; 4],
    pub weapon: [f32; 4],
    /// The other teams' boxes, the lowest first
    pub others: Vec<[f32; 4]>,
    pub context: [f32; 4],
}

/// Where the weapon box's cells and baselines are, in units
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeaponGrid {
    pub boxed: [f32; 4],
    pub b0: f32,
    pub b1: f32,
    pub div: f32,
    pub pic_base: f32,
    /// The gun section: its left (the anchor area's) and right, and its middle
    pub gun_left: f32,
    pub gun_right: f32,
    pub gx: f32,
    /// With an item: the thin vertical line's x and the item section's middle
    pub line_x: Option<f32>,
    pub item_x: Option<f32>,
    /// The middle of the item's top cell, between the box's top and the divider
    pub cell_mid: f32,
}

/// What the waypoint is drawn as
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// On the point: its middle, and kept out round the crosshair
    Dot { x: f32, y: f32, keep_out: bool },
    /// Turned toward the point on the ellipse: its middle and its bearing (radians, 0 to the right,
    /// y down)
    Arrow { x: f32, y: f32, angle: f32 },
    None,
}

/// What the waypoint needs of the world: the lifted point's view vector (right, up, depth), how far
/// off it is, the view, the words, and the keep-out state
#[derive(Clone, Debug, PartialEq)]
pub struct WaypointFacts {
    pub view: [f32; 3],
    pub dist: f32,
    /// Half the picture's height in tangent, and the window's shape
    pub half_tan: f32,
    pub aspect: f32,
    /// Half the horizontal view's angle, in radians
    pub half_fov: f32,
    /// The action word over the dot (none for a plain move, or when the caption has it)
    pub action: Option<String>,
    /// A move's fade by distance applies
    pub fades: bool,
    /// How far the gun's spread opens the crosshair, in units
    pub spread: f32,
    pub now: f32,
}

impl ModernLayout {
    /// The window's shape
    pub fn aspect(&self) -> f32 {
        self.width / self.height
    }

    /// A panel's width: the stock's 156 units at 4:3, growing with the window's shape up to 16:9
    pub fn panel_w(&self) -> f32 {
        PANEL_W43 * self.aspect().min(PANEL_W_MAX_ASPECT) / (4.0 / 3.0)
    }

    /// Where the operator's name starts, in units from the window's left
    pub fn name_x(&self) -> f32 {
        self.left() + NAME_IN
    }

    /// The weapon box's cells. `gun_name_w` is the name's width in units; the box widens when the
    /// name does not fit its section between two pads.
    pub fn weapon_grid(&self, gun_name_w: f32, item: bool) -> WeaponGrid {
        let (l, pw) = (self.left(), self.panel_w());
        let space = pw - if item { NADE_W } else { 0.0 } - 2.0 * PAD;
        let right = l + pw + (gun_name_w - space).max(0.0);
        let top = VIRTUAL_HEIGHT - WEAPON_H;
        let line = right - NADE_W;
        let gun_right = if item { line } else { right };
        WeaponGrid {
            boxed: [0.0, top, right, VIRTUAL_HEIGHT],
            b0: top + W_B0,
            b1: top + W_NAME_BASE,
            div: top + W_DIV,
            pic_base: top + W_GUN_BASE,
            gun_left: l,
            gun_right,
            gx: (l + gun_right) / 2.0,
            line_x: item.then_some(line),
            item_x: item.then_some((line + right) / 2.0),
            cell_mid: (top + top + W_DIV) / 2.0,
        }
    }

    /// Every box. `name_w` is the operator's full name's width, `gun_name_w` the gun's, `item`
    /// whether a grenade or gadget is carried, `others` how many other teams there are.
    pub fn panel_boxes(&self, name_w: f32, gun_name_w: f32, item: bool, others: usize) -> PanelBoxes {
        let (l, r, pw, wide) = (self.left(), self.right(), self.panel_w(), self.units_wide());
        let op_right = (l + pw).max(self.name_x() + name_w + PAD);
        let others = (0..others).map(|k| {
            let y1 = VIRTUAL_HEIGHT - k as f32 * TEAM_BOX_PITCH;
            [r - pw, y1 - TEAM_H, wide, y1]
        }).collect();
        let c = self.centre();
        PanelBoxes {
            operator: [0.0, 0.0, op_right, TOP_H],
            team: [r - pw, 0.0, wide, TOP_H],
            weapon: self.weapon_grid(gun_name_w, item).boxed,
            others,
            context: [c - STANCE_PANEL / 2.0, VIRTUAL_HEIGHT - STANCE_PANEL, c + STANCE_PANEL / 2.0, VIRTUAL_HEIGHT],
        }
    }

    /// The first baseline of the mission's lines with panels on: 8 units under the operator box
    pub fn mission_top(&self) -> f32 {
        TOP_H + PAD + CAP_L
    }

    /// The status lines' block: `lines` lines, the widest `width` units, centred on the area
    pub fn status_block(&self, lines: usize, width: f32) -> Option<[f32; 4]> {
        if lines == 0 {
            return None;
        }
        let c = self.centre();
        Some([c - width / 2.0, STATUS_B1 - CAP_P, c + width / 2.0, STATUS_B1 + (lines - 1) as f32 * STATUS_PITCH + 3.0])
    }

    /// What a waypoint keeps clear of: the boxes (panels on) or the ink areas (off), the mission's
    /// lines, and the status lines. `others` is how many other teams there are.
    pub fn blocks(&self, boxes: Option<&PanelBoxes>, others: usize, status: Option<[f32; 4]>) -> Vec<[f32; 4]> {
        let corners = |r: [f32; 4]| [r[0], r[1], r[0] + r[2], r[1] + r[3]];
        let mut out: Vec<[f32; 4]> = match boxes {
            Some(b) => {
                let mut v = vec![b.operator, b.team, b.weapon, b.context];
                v.extend(b.others.iter().copied());
                let xd = self.left() + DOT_IN;
                v.push([xd, TOP_H + PAD, xd + OBJECTIVE_W, TOP_H + PAD + 4.0 * PITCH + 2.0]);
                v
            }
            None => {
                let mut v: Vec<[f32; 4]> = [Panel::Operator, Panel::Team, Panel::Weapon, Panel::Grenade, Panel::Stance, Panel::Mission].iter().map(|&p| corners(self.rect(p))).collect();
                v.extend((0..others).map(|k| corners(self.other_team(k))));
                v
            }
        };
        out.extend(status);
        out
    }

    /// The box a marker takes with its words: a marker `size` units across at (`x`, `y`), the action
    /// word above it when there is one, the distance under it
    pub fn marker_box(&self, x: f32, y: f32, size: f32, word_w: f32, action: bool) -> [f32; 4] {
        let half = (size / 2.0).max(word_w / 2.0);
        let top = if action { y - size / 2.0 - WP_ACTION_GAP - CAP_L } else { y - size / 2.0 };
        [x - half, top, x + half, y + WP_DIST_TOP + CAP_S]
    }

    /// Where the waypoint goes and what it is: the rules of the plan's section 4. `word_w` is the
    /// widest of its words in units; `was_kept` whether the dot was kept out last frame (the leave
    /// distance is a little more, so the dot does not flicker).
    pub fn waypoint_place(&self, f: &WaypointFacts, word_w: f32, blocks: &[[f32; 4]], was_kept: bool) -> Place {
        let [right, up, depth] = f.view;
        let (cx, cy) = (self.units_wide() / 2.0, VIRTUAL_HEIGHT / 2.0);
        let action = f.action.is_some();
        // A point ahead and inside the horizontal view is a dot, if its box clears the blocks
        if depth > 1.0 {
            let angle = right.hypot(up).atan2(depth);
            let (nx, ny) = (right / depth / (f.half_tan * f.aspect), up / depth / f.half_tan);
            let (x, y) = (cx + nx * self.units_wide() / 2.0, cy - ny * VIRTUAL_HEIGHT / 2.0);
            let b = grown(self.marker_box(x, y, WP_SIZE, word_w, action), BLOCK_CLEAR);
            if angle <= f.half_fov && nx.abs() < 1.0 && ny.abs() < 1.0 && !blocks.iter().any(|&k| meet(b, k)) {
                let keep = (KEEP_OUT_MIN).max(f.spread + 8.0);
                let limit = if was_kept { keep + KEEP_OUT_LEAVE } else { keep };
                return Place::Dot { x, y, keep_out: (x - cx).hypot(y - cy) < limit };
            }
        }
        // Else an arrow on the ellipse, toward the bearing (a point behind is not mirrored in the
        // bearing: right and up already say which side)
        let (mut dx, mut dy) = (right, -up);
        let n = dx.hypot(dy);
        if n < 1e-3 {
            (dx, dy) = (0.0, 1.0);
        } else {
            (dx, dy) = (dx / n, dy / n);
        }
        let (rx, ry) = (OVAL_RX * (self.right() - self.left()), OVAL_RY * VIRTUAL_HEIGHT);
        let mut t = 1.0 / ((dx / rx).powi(2) + (dy / ry).powi(2)).sqrt();
        let angle = dy.atan2(dx);
        let at = |t: f32| (cx + dx * t, cy + dy * t);
        while t > 0.0 {
            let (x, y) = at(t);
            let b = grown(self.marker_box(x, y, WP_ARROW_SIZE, word_w, action), BLOCK_CLEAR);
            if !blocks.iter().any(|&k| meet(b, k)) {
                break;
            }
            t -= 2.0;
        }
        let (x, y) = at(t.max(0.0));
        Place::Arrow { x, y, angle }
    }
}

impl Role {
    /// Whether its letters are tracked (given extra advance)
    pub fn tracked(self) -> bool {
        matches!(self, Role::P | Role::Cap)
    }
}

/// The messages stacked at the top centre: the newest at the bottom, at most `STATUS_MAX`, each
/// until its own time
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusStack {
    lines: Vec<(f32, String)>,
    /// A message that stays while it is true (the round's banner, the mission's end), the newest
    live: Option<String>,
}

impl StatusStack {
    /// A message that stays until `until`; one already there with the same words and end is not
    /// added again
    pub fn push(&mut self, text: &str, until: f32) {
        if text.is_empty() || self.lines.iter().any(|(u, t)| *u == until && t == text) {
            return;
        }
        self.lines.push((until, text.to_string()));
        if self.lines.len() > STATUS_MAX {
            self.lines.remove(0);
        }
    }

    /// The message that stays while it is true, or none
    pub fn set_live(&mut self, text: Option<String>) {
        self.live = text.filter(|t| !t.is_empty());
    }

    /// The lines to show at `now`, the oldest first: those not past their time, then the live one;
    /// never more than `STATUS_MAX`
    pub fn lines(&mut self, now: f32) -> Vec<String> {
        self.lines.retain(|(until, _)| *until > now);
        let mut out: Vec<String> = self.lines.iter().map(|(_, t)| t.clone()).collect();
        out.extend(self.live.clone());
        let extra = out.len().saturating_sub(STATUS_MAX);
        out.drain(..extra);
        out
    }
}

/// The words that keep their capitals in a sentence: the go codes and the team's name
const PROPER: [&str; 5] = ["ALPHA", "BRAVO", "CHARLIE", "DELTA", "RAINBOW"];

/// A message in the game's sentence case: "DOOR OPENING" is "Door opening"; a word that is a proper
/// name (the go codes, RAINBOW) keeps its capitals
pub fn sentence_case(text: &str) -> String {
    let mut first = true;
    let words: Vec<String> = text.split(' ').map(|w| {
        let bare = w.trim_matches(|c: char| !c.is_alphanumeric());
        let out = if PROPER.contains(&bare) {
            w.to_string()
        } else if first {
            let lower = w.to_lowercase();
            let mut c = lower.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
        } else {
            w.to_lowercase()
        };
        if !w.is_empty() {
            first = false;
        }
        out
    }).collect();
    words.join(" ")
}

/// A waypoint face's alpha for a point `dist` units away: a plain move fades to 0.55 near and is
/// full beyond 500 (smoothstep from 150); a point with an action (`fades` false) never fades
pub fn face_alpha(fades: bool, dist: f32) -> f32 {
    if !fades {
        return 1.0;
    }
    let t = ((dist - FADE_NEAR) / (FADE_FAR - FADE_NEAR)).clamp(0.0, 1.0);
    0.55 + 0.45 * t * t * (3.0 - 2.0 * t)
}

/// A font's digits' ink height in its own pixels: the rows of 0 to 9 that draw solid (coverage of
/// 200 and over; the rows of faint edge are not counted)
pub fn digit_ink(font: &crate::ui::font::Font) -> f32 {
    let h = font.cell[1];
    let rows: Vec<usize> = font.layout("0123456789").into_iter().flat_map(|(cell, left, width, _)| {
        (0..h).filter(move |&y| (left..left + width).any(|x| font.coverage[(cell * h + y) * font.cell[0] + x] >= 200)).collect::<Vec<_>>()
    }).collect();
    match (rows.iter().min(), rows.iter().max()) {
        (Some(a), Some(b)) => (b + 1 - a) as f32,
        _ => 0.0,
    }
}

/// The font for the rounds in the weapon box: `ink` is a font's digits' height in its own pixels
/// (`digit_ink`, the rows that draw solid). The role's own pick (`pick_for(Role::C)`) stays wherever its ink
/// clears the divider by `ROUNDS_CLEAR` units; only where it does not, the
/// size nearest the wanted capital height whose ink clears it is taken, never one scaled 3x or more.
pub fn rounds_pick(s: f32, ink: &dyn Fn(usize) -> f32) -> FontPick {
    let limit = (W_B0 - W_DIV - ROUNDS_CLEAR) * s;
    let first = pick_for(Role::C, s);
    if ink(first.font) * first.scale <= limit {
        return first;
    }
    let want = CAP_C * s;
    let mut best: Option<(FontPick, f32)> = None;
    for font in 0..FONTS.len() {
        for m in 1..=2u32 {
            let h = ink(font) * m as f32;
            if h > limit {
                continue;
            }
            let off = (h - want).abs();
            if best.is_none_or(|(_, o)| off < o - 1e-3) {
                best = Some((FontPick { font, scale: m as f32 }, off));
            }
        }
    }
    best.map_or(FontPick { font: 0, scale: 1.0 }, |b| b.0)
}

/// A team's colour number, for the boxes' fills
pub fn team_fill(team: u32) -> [u8; 3] {
    PANEL_FILL[team as usize % PANEL_FILL.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The five sizes the design is checked at, and 16:10 and 4:3 besides
    const WINDOWS: [(f32, f32); 7] = [(1024.0, 768.0), (1280.0, 1024.0), (1920.0, 1080.0), (2560.0, 1440.0), (2560.0, 1080.0), (3840.0, 2160.0), (1280.0, 720.0)];
    const PANELS: [Panel; 6] = [Panel::Operator, Panel::Team, Panel::Weapon, Panel::Grenade, Panel::Stance, Panel::Mission];

    fn layout(w: f32, h: f32, aspect: f32) -> ModernLayout {
        ModernLayout::new(w, h, 1.0, aspect)
    }

    #[test]
    fn a_tag_is_set_upright_over_the_head_in_units_from_the_top() {
        // A head 300 pixels up in a 1080 high window at 1.8 pixels to a unit: 780 pixels from the top
        let (x, base) = tag_anchor([960.0, 300.0], 1080.0, 1.8);
        assert!((x - 533.333).abs() < 0.01);
        assert!((base - (780.0 / 1.8 - GAP)).abs() < 0.001);
        // Higher on the screen is smaller from the top
        assert!(tag_anchor([960.0, 600.0], 1080.0, 1.8).1 < base);
    }

    #[test]
    fn the_layout_is_600_units_high_whatever_the_window() {
        for (w, h) in WINDOWS {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            assert!((l.units_high() - 600.0).abs() < 1e-3);
            assert!((l.scale - h / 600.0).abs() < 1e-6);
        }
    }

    #[test]
    fn the_tokens_make_the_baselines_the_design_gives() {
        assert!((T1 - 16.333).abs() < 1e-3 && (T2 - 29.333).abs() < 1e-3 && (T3 - 48.333).abs() < 1e-3);
        assert!((B0 - 592.0).abs() < 1e-6 && (B1 - 566.667).abs() < 1e-3);
        assert!((CAP_L - 8.333).abs() < 1e-3 && (CAP_M - 12.222).abs() < 1e-3 && (CAP_C - 18.889).abs() < 1e-3);
    }

    #[test]
    fn the_anchor_area_is_the_whole_window_to_16_9_and_a_16_9_middle_beyond() {
        // 16:9 and narrower: the window's own edges
        for (w, h) in [(1920.0, 1080.0), (1280.0, 1024.0), (1024.0, 768.0)] {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            assert!(l.left().abs() < 1e-3 && (l.right() - l.units_wide()).abs() < 1e-3, "{w}x{h}");
        }
        // 21:9: a 1920 wide middle of 2560, 320 pixels in from each side
        let l = layout(2560.0, 1080.0, DEFAULT_MAX_ASPECT);
        assert!((l.left() * l.scale - 320.0).abs() < 0.5, "{}", l.left() * l.scale);
        assert!(((l.right() - l.left()) * l.scale - 1920.0).abs() < 0.5);
        assert!((l.centre() * l.scale - 1280.0).abs() < 0.5, "the stance is at the screen's middle");
        // With 0 the real corners
        let l = layout(2560.0, 1080.0, 0.0);
        assert!(l.left().abs() < 1e-3 && (l.right() * l.scale - 2560.0).abs() < 0.01);
        // 3840x2160 is 16:9 exactly
        assert!(layout(3840.0, 2160.0, DEFAULT_MAX_ASPECT).left().abs() < 1e-3);
    }

    #[test]
    fn every_block_is_inside_the_window_less_the_margin_at_every_size_and_both_aspect_settings() {
        for aspect in [DEFAULT_MAX_ASPECT, 0.0] {
            for (w, h) in WINDOWS {
                let l = layout(w, h, aspect);
                let mut all: Vec<[f32; 4]> = PANELS.iter().map(|&p| l.rect(p)).collect();
                all.extend((0..3).map(|k| l.other_team(k)));
                for r in all {
                    let [x, y, bw, bh] = r;
                    let ok = x >= l.left() + MARGIN - 1e-3 && x + bw <= l.right() - MARGIN + 1e-3 && y >= MARGIN - 1e-3 && y + bh <= VIRTUAL_HEIGHT - MARGIN + 1e-3;
                    assert!(ok, "{r:?} is outside the margin of a {w}x{h} window at aspect {aspect}");
                }
            }
        }
    }

    #[test]
    fn no_two_blocks_overlap_at_any_size() {
        let overlap = |a: [f32; 4], b: [f32; 4]| a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3];
        for aspect in [DEFAULT_MAX_ASPECT, 0.0] {
            for (w, h) in WINDOWS {
                let l = layout(w, h, aspect);
                let mut all: Vec<(String, [f32; 4])> = PANELS.iter().map(|&p| (format!("{p:?}"), l.rect(p))).collect();
                all.extend((0..3).map(|k| (format!("other {k}"), l.other_team(k))));
                for (i, (an, a)) in all.iter().enumerate() {
                    for (bn, b) in &all[i + 1..] {
                        assert!(!overlap(*a, *b), "{an} {a:?} and {bn} {b:?} overlap at {w}x{h}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_columns_hold_to_the_anchor_areas_edges_and_the_stance_to_its_middle() {
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1080.0), (1280.0, 1024.0)] {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            let s = l.scale;
            let (wp, tm) = (l.rect(Panel::Weapon), l.rect(Panel::Team));
            assert!((wp[0] - (l.left() + MARGIN)).abs() < 1e-3 && (wp[1] + wp[3] - B0).abs() < 1e-3, "bottom left");
            assert!((tm[0] + tm[2] - (l.right() - MARGIN)).abs() < 1e-3 && (tm[1] - MARGIN).abs() < 1e-3, "top right");
            let st = l.pixels(l.rect(Panel::Stance));
            assert!((st[0] + st[2] / 2.0 - (l.centre() * s)).abs() < 0.01, "stance in the middle of the area");
            // Panel sizes follow the height, so nothing is stretched sideways
            assert!((l.pixels(tm)[2] / h - 136.0 / 600.0).abs() < 1e-5);
        }
    }

    #[test]
    fn the_right_column_lines_up_against_the_margin_when_edge_aligned() {
        assert_eq!(COLUMN_ALIGN, ColumnAlign::Edge);
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        assert_eq!(l.right_text(), (l.right() - MARGIN, TextAlign::Right));
        // A row of three dots: its last dot's edge is on the margin
        let mid = l.right_dots_middle(3);
        assert!((mid + (DOT_STEP * 2.0 + DOT) / 2.0 - (l.right() - MARGIN)).abs() < 1e-4);
        assert_eq!(l.left_column(), (l.left() + MARGIN, TextAlign::Left));
        // The chip follows the longer of the picture and the count row
        assert!((l.chip_x(50.0, 20.0) - (l.left() + MARGIN + 50.0 + CHIP_GAP)).abs() < 1e-4);
        assert!((l.chip_x(50.0, 120.0) - (120.0 + CHIP_GAP)).abs() < 1e-4);
    }

    #[test]
    fn the_other_teams_are_46_units_apart_and_the_first_is_at_the_top() {
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        for k in 0..2 {
            assert!((l.other_team(k)[1] - l.other_team(k + 1)[1] - TEAM_PITCH).abs() < 1e-4);
        }
        // About 12 units between blocks
        let gap = l.other_team(0)[1] - (l.other_team(1)[1] + l.other_team(1)[3]);
        assert!((gap - 12.33).abs() < 0.1, "{gap}");
        // The state of block k is on B0 - 46k and its name on B1 - 46k
        assert!((l.other_team(0)[1] + l.other_team(0)[3] - B0).abs() < 1e-4);
    }

    #[test]
    fn the_mission_block_clears_the_operator_and_the_feed_clears_the_mission_block() {
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let (op, ms) = (l.rect(Panel::Operator), l.rect(Panel::Mission));
        assert!(op[1] + op[3] <= ms[1]);
        assert!(l.clear_of_top() >= ms[1] + ms[3]);
    }

    #[test]
    fn the_cards_clearances_sit_beyond_the_huds_blocks() {
        let l = layout(2560.0, 1080.0, DEFAULT_MAX_ASPECT);
        let c = l.card_clearance(3, 0, 3);
        assert!((c.left - (l.left() + MARGIN)).abs() < 1e-3 && (c.right - (l.right() - MARGIN)).abs() < 1e-3);
        assert!((c.top_right - (T2 + 8.0)).abs() < 1e-3, "8 units below the order line");
        assert!((c.bottom_right - (l.other_team(2)[1] - 8.0)).abs() < 1e-3, "8 units above the top of the stack");
        assert!(c.bottom_left < l.rect(Panel::Weapon)[1], "above the picture row");
        assert!(c.top_left > l.rect(Panel::Mission)[1], "below the mission lines");
        // The dev readout pushes the top right down, a line at a time
        assert!((l.card_clearance(0, 2, 0).top_right - (T3 + PITCH + 8.0)).abs() < 1e-3);
    }

    #[test]
    fn the_font_pick_is_what_the_design_table_says_at_each_size() {
        let fonts = |s: f32| [Role::L, Role::M, Role::C].map(|r| { let p = pick(r.cap(), s); (FONTS[p.font], p.scale) });
        assert_eq!(fonts(720.0 / 600.0), [("OCRB16_A", 1.0), ("OCRB22_A", 1.0), ("OCRB16_A", 2.0)]);
        for h in [1024.0, 1080.0] {
            assert_eq!(fonts(h / 600.0), [("OCRB22_A", 1.0), ("OCRB16_A", 2.0), ("OCRB24_A", 2.0)], "{h}");
        }
        assert_eq!(fonts(1440.0 / 600.0), [("OCRB16_A", 2.0), ("OCRB22_A", 2.0), ("OCRB22_A", 3.0)]);
        assert_eq!(fonts(2160.0 / 600.0), [("OCRB22_A", 2.0), ("OCRB22_A", 3.0), ("OCRB24_A", 4.0)]);
        // A size none of the multiples reach is a smoothed copy
        let p = pick(CAP_L, 0.5);
        assert!(!p.crisp(), "{p:?}");
    }

    #[test]
    fn the_fonts_tables_agree_with_the_games_fonts() {
        let dir = std::path::Path::new("data/font");
        if !dir.is_dir() {
            return;
        }
        for (i, name) in FONTS.iter().enumerate() {
            let font = crate::ui::font::Font::read(dir, name).unwrap_or_else(|e| panic!("{name}: {e:#}"));
            let h = font.cell[1];
            let layout = font.layout("H");
            let (cell, left, width, _) = layout[0];
            let rows: Vec<usize> = (0..h).filter(|&y| (left..left + width).any(|x| font.coverage[(cell * h + y) * font.cell[0] + x] >= 64)).collect();
            let (top, bottom) = (*rows.first().unwrap(), *rows.last().unwrap());
            assert_eq!((bottom - top + 1) as u32, FONT_CAP[i], "{name}'s capitals");
            assert_eq!(bottom as u32 + 1, FONT_BASELINE[i], "{name}'s baseline row");
        }
    }

    #[test]
    fn a_line_too_wide_for_its_box_is_drawn_smaller_and_then_cut_at_a_word() {
        // A font's width is 10 pixels a character, in its own pixels
        let width = |_: usize, t: &str| t.chars().count() as f32 * 10.0;
        let s = 1.8;
        // Fits: untouched, at its pick
        let (p, t) = fit_line("ASSAULT", Role::L, s, 136.0, &width);
        assert_eq!((p, t.as_str()), (pick(CAP_L, s), "ASSAULT"));
        // Too wide at the pick but fits at a smaller whole size
        let (p, t) = fit_line("NEUTRALIZE ALL WORKS", Role::L, s, 136.0, &|f: usize, t: &str| t.chars().count() as f32 * FONT_CAP[f] as f32);
        assert!(p.cap_px() < pick(CAP_L, s).cap_px() && t == "NEUTRALIZE ALL WORKS", "{p:?} {t}");
        // Too wide at every size: cut at the last whole word that fits, never below a 6 unit capital
        let (p, t) = fit_line("DISABLE THE SECURITY SYSTEM BEFORE THE ALARM IS RAISED", Role::L, s, 100.0, &width);
        assert!(p.cap_px() >= MIN_CAP * s - 1e-3, "{p:?}");
        assert!(width(p.font, &t) * p.scale <= 100.0 * s && !t.ends_with(' ') && "DISABLE THE SECURITY SYSTEM BEFORE THE ALARM IS RAISED".starts_with(t.as_str()), "{t}");
        assert!(t.split(' ').count() < 9, "words are dropped: {t}");
        // One long word is kept whole
        assert_eq!(cut_to_words("SUPERCALIFRAGILISTIC", &|t| t.len() as f32, 5.0), "SUPERCALIFRAGILISTIC");
    }

    #[test]
    fn the_objective_is_fitted_by_width_in_place_of_a_character_count() {
        let width = |_: usize, t: &str| t.chars().count() as f32 * 7.0;
        let (_, short) = fit_line("RESCUE ALL HOSTAGES", Role::L, 1.8, OBJECTIVE_W, &width);
        assert_eq!(short, "RESCUE ALL HOSTAGES");
        // Wider than 200 units whatever the size down to the smallest: cut at a word
        let (p, long) = fit_line(&"SECURE THE BUILDING ".repeat(8), Role::L, 1.8, OBJECTIVE_W, &width);
        assert!(width(p.font, &long) * p.scale <= OBJECTIVE_W * 1.8, "{long}");
        assert!(long.split(' ').all(|w| w == "SECURE" || w == "THE" || w == "BUILDING"), "cut at a whole word: {long}");
    }

    #[test]
    fn the_status_lines_split_into_labels_and_values() {
        let lines: Vec<String> = ["TERRORISTS: 9/9", "TIME: 0:00", "KILLS: 0", "ROUND 1  BLUE 0  GOLD 0"].map(String::from).to_vec();
        assert_eq!(mission_pairs(&lines), vec![("TERRORISTS".into(), "9/9".into()), ("TIME".into(), "0:00".into()), ("KILLS".into(), "0".into()), ("ROUND 1  BLUE 0  GOLD 0".into(), String::new())]);
    }

    #[test]
    fn a_grenade_has_the_games_glyph_by_its_name() {
        assert_eq!(chip_glyph("Flashbang"), Some("act_inv_flash.rsb"));
        assert_eq!(chip_glyph("FragGrenade"), Some("act_inv_grenade.rsb"));
        assert_eq!(chip_glyph("SmokeGrenade"), Some("act_inv_smoke.rsb"));
        assert_eq!(chip_glyph("Claymore Mine"), None);
    }

    #[test]
    fn the_team_row_has_the_teammates_and_not_the_player() {
        use crate::collision::{CollisionWorld, Params};
        use crate::sim::Config;
        use std::rc::Rc;
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        for k in 0..4 {
            sim.add_player([k as f32 * 50.0, 0.0, -350.0]).unwrap();
        }
        let f = Facts::gather(&sim, 0, &[0, 1, 2, 3], None, None);
        assert_eq!(f.team.len(), 3, "the player and three others: three dots");
        let alone = Facts::gather(&sim, 0, &[0], None, None);
        assert!(alone.team.is_empty(), "no teammates, no row");
        // A teammate down is a dead dot, the others still healthy
        sim.players[2].hp = 0.0;
        let f = Facts::gather(&sim, 0, &[0, 1, 2, 3], None, None);
        assert_eq!(f.team, vec![Health::Healthy, Health::Dead, Health::Healthy]);
    }

    #[test]
    fn the_order_place_shows_the_word_of_the_last_order_for_a_while_then_the_squads_order() {
        use crate::collision::{CollisionWorld, Params};
        use crate::sim::Config;
        use crate::sim::squad::Command;
        use std::rc::Rc;
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]).unwrap();
        let mut squad = Squad::new(None);
        assert_eq!(Facts::gather(&sim, 0, &[0], Some(&squad), None).order, "FOLLOWING");
        squad.command(&mut sim, 0, Command::GoCode(0));
        assert_eq!(Facts::gather(&sim, 0, &[0], Some(&squad), None).order, "GO CODE ALPHA");
        sim.time += crate::sim::squad::ORDER_SHOWN + 0.1;
        assert_eq!(Facts::gather(&sim, 0, &[0], Some(&squad), None).order, "FOLLOWING");
        // The rules of engagement follow the squad's own
        assert_eq!(Facts::gather(&sim, 0, &[0], Some(&squad), None).roe, "ASSAULT");
        squad.command(&mut sim, 0, Command::TeamRoe);
        let f = Facts::gather(&sim, 0, &[0], Some(&squad), None);
        assert_eq!((f.roe, f.order.as_str()), ("INFILTRATE", "ROE MODE: INFILTRATE"));
    }

    #[test]
    fn the_gun_in_hand_has_its_fire_mode_and_says_when_it_is_low_or_reloading() {
        use crate::collision::{CollisionWorld, Params};
        use crate::sim::Config;
        use std::rc::Rc;
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]).unwrap();
        let f = Facts::gather(&sim, 0, &[0], None, None).in_hand;
        assert!(!f.low && !f.reloading && f.count == "30" && f.mags.is_some());
        sim.players[0].ammo = 2;
        let f = Facts::gather(&sim, 0, &[0], None, None).in_hand;
        assert!(f.low, "fewer than 3 rounds");
        sim.players[0].ammo = 3;
        assert!(!Facts::gather(&sim, 0, &[0], None, None).in_hand.low);
        sim.players[0].ammo = 1;
        sim.players[0].reload_until = Some(99.0);
        let f = Facts::gather(&sim, 0, &[0], None, None).in_hand;
        assert!(f.reloading && !f.low, "a gun being reloaded is not low");
    }

    #[test]
    fn health_is_a_colour_by_how_the_operative_is() {
        assert_eq!(Health::of(100.0, 0, false), Health::Healthy);
        assert_eq!(Health::of(70.0, 1, false), Health::Wounded);
        assert_eq!(Health::of(100.0, 1, false), Health::Wounded);
        assert_eq!(Health::of(10.0, 3, false), Health::Incapacitated);
        assert_eq!(Health::of(0.0, 3, false), Health::Dead);
        assert_eq!(Health::of(100.0, 0, true), Health::Dead);
        let rgb = |h: Health| h.color().map(|v| (v * 255.0).round() as u8);
        let [r, g, b] = rgb(Health::Healthy);
        assert!(g > r && g > b, "green-dominant");
        assert_eq!(rgb(Health::Healthy), [82, 182, 41]);
        let [r, g, b] = rgb(Health::Wounded);
        assert!(r > 200 && g > 200 && b < 50, "yellow");
        let [r, g, b] = rgb(Health::Incapacitated);
        assert!(r > g && g > b && g > 60, "orange: r > g > b");
        assert_eq!(rgb(Health::Dead), [255, 0, 0], "pure red");
    }

    #[test]
    fn each_health_has_its_own_shape() {
        use crate::hud_mask::DotShape;
        let shapes = [Health::Healthy, Health::Wounded, Health::Incapacitated, Health::Dead].map(Health::shape);
        assert_eq!(shapes, [DotShape::Disc, DotShape::HalfFilled, DotShape::Diamond, DotShape::Struck]);
    }

    #[test]
    fn orders_and_teams_are_named() {
        assert_eq!(order_text(Order::Follow), "FOLLOWING");
        assert_eq!(order_text(Order::Hold), "HOLDING");
        assert_eq!(order_text(Order::Go { point: [0.0; 3], reached: false }), "MOVING");
        assert_eq!(order_text(Order::Stack { door: 0, point: [0.0; 3], reached: false }), "STACKING");
        assert_eq!(roe_text(None), "ASSAULT");
        assert_eq!(roe_text(Some(RoeMode::SilentEngage)), "INFILTRATE");
        assert_eq!(roe_text(Some(RoeMode::Recon)), "RECON");
        assert_eq!([team_name(0), team_name(1), team_name(2), team_name(3)], ["BLUE TEAM", "RED TEAM", "GREEN TEAM", "GOLD TEAM"]);
    }

    #[test]
    fn a_picture_is_the_first_rsb_in_the_items_file() {
        let wpn = "ST_EQP_MP5SD5\r\n\"pw_mp5sd_inv.rsb\"\r\n\"act_inv_assault.rsb\"\r\n30\r\n";
        assert_eq!(inventory_picture(wpn).as_deref(), Some("pw_mp5sd_inv.rsb"));
        let eq = "ST_EQP_FLASHBANG\t// Position\r\n\"Flashbang\"\t\t// Simulation name\r\nGrenade\r\n5\r\n\"ex_flash_inv.rsb\"\t// Bitmap\r\n";
        assert_eq!(inventory_picture(eq).as_deref(), Some("ex_flash_inv.rsb"));
        assert_eq!(inventory_picture("nothing here\r\n"), None);
    }

    // ---- the panels, the waypoint and the status lines

    /// A font's width: 5 pixels a letter, 2 between
    fn w5(_: usize, t: &str) -> f32 {
        if t.is_empty() { 0.0 } else { t.chars().count() as f32 * 7.0 - 2.0 }
    }

    const ROSTER: [&str; 6] = ["Kazimiera Rakuzanka", "Santiago Arnavisca", "Domingo Chavez", "Edward Price", "Renee Raymond", "Karl Haider"];

    #[test]
    fn the_roles_have_the_plans_sizes_and_fonts() {
        assert!((CAP_P - 9.444).abs() < 1e-3 && (CAP_S - 4.444).abs() < 1e-3 && (T1P - 17.444).abs() < 1e-3 && (T2P - 32.444).abs() < 1e-3);
        let fonts = |s: f32| [Role::P, Role::S, Role::Cap].map(|r| { let p = pick_for(r, s); (FONTS[p.font], p.scale) });
        assert_eq!(fonts(1080.0 / 600.0)[0], ("OCRB24_A", 1.0));
        assert_eq!(fonts(720.0 / 600.0)[0], ("OCRB16_A", 1.0));
        assert_eq!(fonts(1440.0 / 600.0)[0], ("OCRB16_A", 2.0));
        assert_eq!(fonts(2160.0 / 600.0)[0], ("OCRB24_A", 2.0));
        assert_eq!(fonts(1080.0 / 600.0)[1], ("OCRB12_A", 1.0));
        // The distance never goes under the smallest font at its own pixels
        assert_eq!(pick_for(Role::S, 0.5), FontPick { font: 0, scale: 1.0 });
        assert!(Role::P.tracked() && Role::Cap.tracked() && !Role::L.tracked() && !Role::S.tracked());
    }

    #[test]
    fn tracking_is_whole_font_pixels_and_never_beside_a_space() {
        assert_eq!(track_gaps("AB"), 1);
        assert_eq!(track_gaps("A B"), 0);
        assert_eq!(track_gaps("ABC DE"), 3);
        assert_eq!(track_gaps(""), 0);
        // 1.6 units at 1080 (1.8 px/u) is 3 pixels at x1, 1 pixel (1.44 -> 1) at x2... in font pixels
        assert_eq!(track_px(1.8, 1.0), 3);
        assert_eq!(track_px(2.4, 2.0), 2);
        let plain = text_width("AB", Role::L, 1.8, &w5);
        let tracked = text_width("AB", Role::P, 1.8, &w5);
        assert!(tracked > plain || pick_for(Role::P, 1.8).scale != pick_for(Role::L, 1.8).scale);
        // A tracked text is its own width plus its gaps, in whole font pixels, rounded to a pixel
        let p = pick_for(Role::P, 1.8);
        let want = ((w5(0, "ABCD") + (track_px(1.8, p.scale) * 3) as f32) * p.scale).round() / 1.8;
        assert!((text_width("ABCD", Role::P, 1.8, &w5) - want).abs() < 1e-4);
    }

    #[test]
    fn the_boxes_are_the_stocks_size_by_window_shape() {
        // 800x600 (the stock's own): 156 wide, 40.5 and 81 high
        let l = layout(800.0, 600.0, DEFAULT_MAX_ASPECT);
        let b = l.panel_boxes(0.0, 0.0, false, 2);
        assert!((l.panel_w() - 156.0).abs() < 1e-3);
        assert!((b.operator[2] - 156.0).abs() < 1e-3 && (b.operator[3] - 40.5).abs() < 1e-3);
        assert!(((b.weapon[3] - b.weapon[1]) - 81.0).abs() < 1e-3);
        // 1920x1080: 208 units, 374 by 73 pixels, 146 pixels high for the weapon box
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let b = l.panel_boxes(0.0, 0.0, false, 2);
        let px = |u: f32| u * l.scale;
        assert!((px(l.panel_w()) - 374.0).abs() < 0.5, "{}", px(l.panel_w()));
        assert!((px(b.operator[3]) - 73.0).abs() < 0.5 && (px(b.weapon[3] - b.weapon[1]) - 146.0).abs() < 0.5);
        assert!((px(b.team[2] - b.team[0]) - 374.0).abs() < 0.5, "the team box reaches the window's edge");
        // The pitch of the other teams' boxes: 41.5 units, 74 pixels high at 1080, never overlapping
        assert!((b.others[0][1] - b.others[1][1] - TEAM_BOX_PITCH).abs() < 1e-3);
        assert!((px(b.others[0][3] - b.others[0][1]) - 73.8).abs() < 0.5);
        // 21:9 and 1440x1080 keep the widths: 208 and 156
        assert!((layout(2560.0, 1080.0, DEFAULT_MAX_ASPECT).panel_w() - 208.0).abs() < 1e-3);
        assert!((layout(1440.0, 1080.0, DEFAULT_MAX_ASPECT).panel_w() - 156.0).abs() < 1e-3);
        // 5:4: 146 units
        assert!((layout(1280.0, 1024.0, DEFAULT_MAX_ASPECT).panel_w() - 146.25).abs() < 1e-3);
    }

    #[test]
    fn on_a_21_9_window_the_outer_sides_run_to_the_windows_edges() {
        let l = layout(2560.0, 1080.0, DEFAULT_MAX_ASPECT);
        let b = l.panel_boxes(0.0, 0.0, false, 1);
        assert_eq!((b.operator[0], b.weapon[0], b.team[2], b.others[0][2]), (0.0, 0.0, l.units_wide(), l.units_wide()));
        // Their content stays in the anchor area: the operator box's right is the area's left + 208
        assert!((b.operator[2] - (l.left() + l.panel_w())).abs() < 1e-3);
        assert!((b.team[0] - (l.right() - l.panel_w())).abs() < 1e-3);
    }

    #[test]
    fn the_boxes_never_overlap_and_their_lines_have_their_pads() {
        for (w, h) in WINDOWS {
            for item in [false, true] {
                let l = layout(w, h, DEFAULT_MAX_ASPECT);
                let b = l.panel_boxes(l_name(&l, "Kazimiera Rakuzanka"), 60.0, item, 3);
                let mut all = vec![("operator", b.operator), ("team", b.team), ("weapon", b.weapon), ("context", b.context)];
                for (k, o) in b.others.iter().enumerate() {
                    all.push(if k == 0 { ("other0", *o) } else if k == 1 { ("other1", *o) } else { ("other2", *o) });
                }
                for (i, (an, a)) in all.iter().enumerate() {
                    for (bn, c) in &all[i + 1..] {
                        assert!(!meet(*a, *c), "{an} {a:?} meets {bn} {c:?} at {w}x{h}");
                    }
                }
                // The operator box's lines: baselines with an 8 unit pad above the first cap and below the second baseline
                assert!(T1P - CAP_P >= PAD - 1e-3 && T2P <= TOP_H - PAD + 0.1);
                // The other teams' lines: name, dots, state between the 5 unit pads
                for o in &b.others {
                    let (nb, sb) = (o[1] + TEAM_PAD + CAP_P, o[3] - TEAM_PAD);
                    assert!(nb - CAP_P >= o[1] + TEAM_PAD - 1e-3 && sb <= o[3] - TEAM_PAD + 1e-3 && sb - nb > CAP_P + DOT_P, "{o:?}");
                }
            }
        }
    }

    fn l_name(l: &ModernLayout, name: &str) -> f32 {
        // The tracked width of a name in units at this layout, with the test font
        text_width(name, Role::P, l.scale, &w5)
    }

    #[test]
    fn every_roster_name_is_inside_its_box_minus_a_pad_and_a_long_name_widens_the_box() {
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (2560.0, 1440.0), (3840.0, 2160.0), (800.0, 600.0), (1280.0, 1024.0)] {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            for name in ROSTER {
                // A name's width: about 6.7 units a letter in the tracked role P at 1080, more where the box is narrow
                let nw = name.chars().count() as f32 * if h > 1000.0 && w < 1300.0 { 8.0 } else { 6.7 };
                let b = l.panel_boxes(nw, 0.0, false, 0);
                assert!(l.name_x() + nw <= b.operator[2] - PAD + 1e-3, "{name} at {w}x{h}");
                assert!(b.operator[2] >= l.left() + l.panel_w() - 1e-3, "never narrower than the stock's width");
            }
        }
        // The widest name widens the box at 5:4 and not at 16:9
        let wide = 19.0 * 6.7;
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        assert!((l.panel_boxes(wide, 0.0, false, 0).operator[2] - 208.0).abs() < 1e-3, "at 16:9 every roster name fits 208 units");
        let l = layout(1280.0, 1024.0, DEFAULT_MAX_ASPECT);
        assert!(l.panel_boxes(wide, 0.0, false, 0).operator[2] > l.panel_w() + 30.0);
    }

    #[test]
    fn the_widened_operator_box_never_meets_the_team_box_or_the_status_lines() {
        for (w, h) in [(800.0, 600.0), (1280.0, 1024.0), (1024.0, 768.0), (1920.0, 1080.0), (2560.0, 1080.0)] {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            let b = l.panel_boxes(19.0 * 8.0, 0.0, false, 3);
            // The widest status line: "A hostage was killed by RAINBOW" 31 letters at 7.4 units
            let status = l.status_block(4, 31.0 * 7.4).unwrap();
            assert!(!meet(b.operator, b.team) && !meet(b.operator, status) && !meet(b.team, status), "{w}x{h}: {:?} {status:?}", b.operator);
        }
    }

    #[test]
    fn the_weapon_box_has_the_stock_rhythm_and_two_sections_with_an_item() {
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let g = l.weapon_grid(60.0, true);
        let top = g.boxed[1];
        assert!((g.pic_base - top - 28.3).abs() < 1e-3 && (g.b1 - top - 48.3).abs() < 1e-3 && (g.div - top - 53.9).abs() < 1e-3 && (g.b0 - top - 77.2).abs() < 1e-3);
        // The rhythm: 3.8 from the bottom, the divider 4 clear of the name's baseline and the rounds' cap top
        assert!((g.boxed[3] - g.b0 - 3.8).abs() < 1e-3);
        assert!(g.div - g.b1 >= 4.0 && g.b0 - CAP_C - g.div >= 4.0, "{} {}", g.div - g.b1, g.b0 - CAP_C - g.div);
        // The line is 44 from the right edge and the sections' middles are between their edges
        let (x, nx) = (g.line_x.unwrap(), g.item_x.unwrap());
        assert!((g.boxed[2] - x - NADE_W).abs() < 1e-3);
        assert!((nx - (x + g.boxed[2]) / 2.0).abs() < 1e-3 && (g.gx - (g.gun_left + x) / 2.0).abs() < 1e-3);
        // The glyph's cell middle: equal padding to the top and the divider
        assert!((g.cell_mid - top - (g.div - g.cell_mid)).abs() < 1e-3);
        // Without an item there is no line and the gun section is the whole box
        let g = l.weapon_grid(60.0, false);
        assert_eq!((g.line_x, g.item_x), (None, None));
        assert!((g.gun_right - g.boxed[2]).abs() < 1e-3);
    }

    #[test]
    fn a_gun_name_too_wide_for_its_section_widens_the_weapon_box() {
        let l = layout(1280.0, 1024.0, DEFAULT_MAX_ASPECT);
        let narrow = l.weapon_grid(60.0, true);
        let long = l.weapon_grid(120.0, true);
        let space = l.panel_w() - NADE_W - 2.0 * PAD;
        assert!((narrow.boxed[2] - (l.left() + l.panel_w())).abs() < 1e-3);
        assert!((long.boxed[2] - narrow.boxed[2] - (120.0 - space)).abs() < 1e-3);
        // The name then has exactly its two pads
        assert!(((long.gun_right - long.gun_left) - 120.0 - 2.0 * PAD).abs() < 1e-3);
    }

    #[test]
    fn the_status_lines_stack_at_the_top_centre_newest_last_at_most_four() {
        let mut s = StatusStack::default();
        for (i, t) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            s.push(t, 10.0 + i as f32);
        }
        assert_eq!(s.lines(0.0), vec!["b", "c", "d", "e"], "four, the newest last");
        // Each has its own life
        assert_eq!(s.lines(12.5), vec!["d", "e"]);
        // The same message with the same end is not stacked twice
        let mut s = StatusStack::default();
        s.push("A hostage has died", 5.0);
        s.push("A hostage has died", 5.0);
        assert_eq!(s.lines(0.0).len(), 1);
        assert_eq!(sentence_case("DOOR OPENING"), "Door opening");
        assert_eq!(sentence_case("GO CODE: ALPHA"), "Go code: ALPHA");
        assert_eq!(sentence_case("A hostage was killed by RAINBOW"), "A hostage was killed by RAINBOW");
        assert_eq!(sentence_case("MISSION FAILED"), "Mission failed");
        // A live message sits at the bottom and goes when it is cleared; the four still hold
        let mut s = StatusStack::default();
        for t in ["a", "b", "c", "d"] {
            s.push(t, 99.0);
        }
        s.set_live(Some("Mission failed".to_string()));
        assert_eq!(s.lines(0.0), vec!["b", "c", "d", "Mission failed"]);
        s.set_live(None);
        assert_eq!(s.lines(0.0), vec!["a", "b", "c", "d"]);
        // The block is centred on the area, its first baseline at 33.6
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let r = l.status_block(3, 200.0).unwrap();
        assert!(((r[0] + r[2]) / 2.0 - l.centre()).abs() < 1e-3);
        assert!((r[1] - (STATUS_B1 - CAP_P)).abs() < 1e-3 && (r[3] - (STATUS_B1 + 2.0 * STATUS_PITCH + 3.0)).abs() < 1e-3);
        assert_eq!(l.status_block(0, 0.0), None);
    }

    fn wp(view: [f32; 3]) -> WaypointFacts {
        WaypointFacts { view, dist: 600.0, half_tan: 0.5773, aspect: 16.0 / 9.0, half_fov: 0.9, action: None, fades: true, spread: 0.0, now: 0.0 }
    }

    #[test]
    fn a_point_ahead_is_a_dot_where_it_projects_and_one_beside_the_view_is_an_arrow() {
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let blocks = l.blocks(None, 0, None);
        // Straight ahead and a little above: the dot, in the upper half
        match l.waypoint_place(&wp([0.0, 60.0, 600.0]), 30.0, &blocks, false) {
            Place::Dot { x, y, keep_out } => {
                assert!((x - l.units_wide() / 2.0).abs() < 1e-3 && y < 300.0 && y > 200.0, "{x} {y}");
                assert!(!keep_out, "52 units out, past the 40 unit keep-out");
            }
            other => panic!("{other:?}"),
        }
        // Far to the left (out of the view): an arrow on the left of the ellipse, turned left
        match l.waypoint_place(&wp([-2000.0, 0.0, 300.0]), 30.0, &blocks, false) {
            Place::Arrow { x, y, angle } => {
                assert!(x < l.units_wide() / 2.0 - 100.0 && (y - 300.0).abs() < 1.0, "{x} {y}");
                assert!((angle.abs() - std::f32::consts::PI).abs() < 0.05, "{angle}");
            }
            other => panic!("{other:?}"),
        }
        // Behind and to the right: the arrow is on the right (the bearing is the side), never mirrored left
        match l.waypoint_place(&wp([500.0, 0.0, -400.0]), 30.0, &blocks, false) {
            Place::Arrow { x, angle, .. } => assert!(x > l.units_wide() / 2.0 && angle.abs() < 0.1, "{x} {angle}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_dot_is_kept_out_near_the_crosshair_and_leaves_a_little_later() {
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let blocks = l.blocks(None, 0, None);
        let near = |view| match l.waypoint_place(&wp(view), 30.0, &blocks, false) { Place::Dot { keep_out, .. } => keep_out, _ => panic!() };
        assert!(near([0.0, 0.0, 600.0]), "on the crosshair");
        // 43 units from the middle: out, but still kept when it was kept (leave at +6)
        let view = [0.0, 600.0 * 0.5773 * 43.0 / 300.0, 600.0];
        assert!(!near(view));
        assert!(matches!(l.waypoint_place(&wp(view), 30.0, &blocks, true), Place::Dot { keep_out: true, .. }));
    }

    #[test]
    fn no_marker_or_word_box_meets_a_block_at_any_bearing_at_the_test_windows_panels_on_or_off() {
        for (w, h) in WINDOWS {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            let boxes = l.panel_boxes(150.0, 60.0, true, 3);
            let status = l.status_block(4, 230.0);
            for panels in [true, false] {
                let blocks = l.blocks(panels.then_some(&boxes), 3, status);
                for deg in (0..360).step_by(7) {
                    let a = (deg as f32).to_radians();
                    for depth in [-300.0, 300.0, 900.0] {
                        let mut f = wp([a.cos() * 900.0, a.sin() * 900.0, depth]);
                        f.action = Some("WAIT ALPHA".to_string());
                        let (x, y, size) = match l.waypoint_place(&f, 70.0, &blocks, false) {
                            Place::Dot { x, y, .. } => (x, y, WP_SIZE),
                            Place::Arrow { x, y, .. } => (x, y, WP_ARROW_SIZE),
                            Place::None => continue,
                        };
                        let b = l.marker_box(x, y, size, 70.0, true);
                        for k in &blocks {
                            // An arrow pulled all the way in to the middle may not clear a block that sits on it
                            assert!(!meet(b, *k) || (x - l.units_wide() / 2.0).abs() < 25.0, "{w}x{h} panels {panels} bearing {deg} depth {depth}: {b:?} meets {k:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_context_actions_name_their_icons() {
        assert_eq!(UseAction::OpenDoor.icon(), "exit-door");
        assert_eq!(UseAction::CloseDoor.icon(), "door");
        assert_eq!(UseAction::LockedDoor.icon(), "padlock");
        assert_eq!(UseAction::TakeAlong.icon(), "walk");
        assert_eq!(UseAction::Stay.icon(), "hand");
        assert_eq!(UseAction::ClimbLadder.icon(), UseAction::GetOffLadder.icon());
        assert_eq!(Stance::ALL.map(Stance::name), ["stand", "crouch", "prone"]);
        assert_eq!(team_fill(1), [136, 25, 21]);
        assert_eq!(team_fill(5), team_fill(1));
    }

    #[test]
    fn a_point_with_an_action_never_fades_and_a_move_does() {
        assert_eq!(face_alpha(false, 10.0), 1.0);
        assert_eq!(face_alpha(false, 300.0), 1.0);
        assert!((face_alpha(true, 100.0) - 0.55).abs() < 1e-6);
        assert!(face_alpha(true, 300.0) > 0.55 && face_alpha(true, 300.0) < 1.0);
        assert_eq!(face_alpha(true, 900.0), 1.0);
    }

    #[test]
    fn the_rounds_keep_the_approved_face_where_it_clears_and_step_down_only_where_it_does_not() {
        let dir = std::path::Path::new("data/font");
        if !dir.is_dir() {
            return;
        }
        let fonts: Vec<crate::ui::font::Font> = FONTS.iter().map(|n| crate::ui::font::Font::read(dir, n).unwrap()).collect();
        let ink = |i: usize| digit_ink(&fonts[i]);
        // 1080: OCRB24 at x2, the approved face
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let p = rounds_pick(l.scale, &ink);
        assert_eq!((FONTS[p.font], p.scale), ("OCRB24_A", 2.0));
        for (w, h) in [(1024.0, 768.0), (1280.0, 1024.0), (1920.0, 1080.0), (800.0, 600.0), (1280.0, 720.0), (2560.0, 1440.0), (3840.0, 2160.0)] {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            let p = rounds_pick(l.scale, &ink);
            let ink_px = ink(p.font) * p.scale;
            let g = l.weapon_grid(60.0, true);
            // Only a stepped-down face is held under 3x; the role's own pick is the approved one
            assert!(p.scale < 3.0 || p == pick_for(Role::C, l.scale), "{w}x{h}: {p:?}");
            assert!((g.b0 - g.div) * l.scale - ink_px >= ROUNDS_CLEAR * l.scale - 0.5, "{w}x{h}: ink {ink_px} px, clearance {}", (g.b0 - g.div) * l.scale - ink_px);
            let drawn = FONT_CAP[p.font] as f32 * p.scale;
            assert!(drawn >= 0.9 * CAP_C * l.scale || (w, h) == (1024.0, 768.0) || (w, h) == (1280.0, 1024.0), "{w}x{h}: draws {drawn} of {}", CAP_C * l.scale);
            if (w, h) != (1024.0, 768.0) && (w, h) != (1280.0, 1024.0) {
                assert_eq!(p, pick_for(Role::C, l.scale), "{w}x{h} keeps the role's own pick");
            }
        }
    }

    #[test]
    fn the_rounds_group_keeps_six_units_from_the_strip_even_when_it_is_wide() {
        for (w, h) in [(1024.0, 768.0), (1280.0, 1024.0), (1920.0, 1080.0), (800.0, 600.0)] {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            let g = l.weapon_grid(60.0, true);
            let strip_right = l.left() + PAD + 14.0;
            let (lo, hi) = (strip_right + STRIP_CLEAR, g.gun_right - PAD);
            for group in [40.0, hi - lo, hi - lo + 30.0] {
                let x = (g.gx - group / 2.0).min(hi - group).max(lo);
                assert!(x - strip_right >= STRIP_CLEAR - 1e-3, "{w}x{h} group {group}");
            }
        }
    }

    #[test]
    fn the_bottom_centre_slot_holds_the_action_or_the_context_icon_never_both() {
        assert_eq!(bottom_centre_slot(true, true), Slot::Action);
        assert_eq!(bottom_centre_slot(true, false), Slot::Action);
        assert_eq!(bottom_centre_slot(false, true), Slot::Context);
        assert_eq!(bottom_centre_slot(false, false), Slot::Empty);
    }

    #[test]
    fn the_action_box_stands_where_the_context_box_does_and_is_a_wider_shorter_block() {
        use crate::action_bar::{ACT_H, ACT_MIN_W, modern_geometry};
        let layout = ModernLayout::new(1920.0, 1080.0, 1.0, DEFAULT_MAX_ASPECT);
        let boxes = layout.panel_boxes(60.0, 60.0, false, 0);
        let act = modern_geometry(layout.centre(), 100.0);
        assert_eq!((boxes.context[0] + boxes.context[2]) / 2.0, (act.boxed[0] + act.boxed[2]) / 2.0);
        assert_eq!(boxes.context[3], act.boxed[3], "both flush to the bottom");
        assert!(act.boxed[2] - act.boxed[0] >= ACT_MIN_W && act.boxed[3] - act.boxed[1] == ACT_H);
    }
}
