//! The modern HUD: where its panels go and what they say.
//!
//! The layout is a virtual 600 units high, scaled by the window's height; the HUD's size setting
//! scales the units again, so the window is 600 / size units high. Each panel holds to a
//! corner of the window (the bottom centre one to the middle of the bottom edge) at every size, so
//! on a wide window the panels sit at the real corners and nothing is stretched sideways. The facts the
//! panels show are gathered here from the sim; `hud_modern.rs` in the game's own folder draws them.

use std::path::Path;

use crate::plan::{RoeMode, RoeSpeed};
use crate::sim::squad::{Order, Squad};
use crate::sim::squad::team::TeamLine;
use crate::sim::{PLAYER_HP, PlayerState, Sim};
use crate::team_view::TeamView;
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

/// The choices of the `sensor_panel` setting: our round heartbeat-sensor screen follows the HUD
/// (shown with the modern one only), or is always shown, or never
pub const SENSOR_PANEL_NAMES: [&str; 3] = ["auto", "on", "off"];

/// Whether our round heartbeat-sensor screen is drawn, from the `sensor_panel` choice and the
/// `hud_style` one (both as their lists' indices)
pub fn sensor_panel_shown(setting: usize, hud_style: usize) -> bool {
    match setting {
        0 => HudStyle::from_index(hud_style) == HudStyle::Modern,
        1 => true,
        _ => false,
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
/// The HUD's size setting's range (`hud_scale`): its slider's 20 steps are 0.05 each, the default
/// (1) is the fifth. At the least the words are still the smallest font at its own pixels on a
/// 1280x720 window; at the most every block still fits a 16:9 window, and a 4:3 one.
pub const HUD_SIZES: (f32, f32) = (0.75, 1.75);
/// One step of that slider
pub const HUD_SIZE_STEP: f32 = 0.05;
/// The range `hud_max_aspect` takes: from 16:9 (narrower only pulls the blocks off the
/// edges of a common screen) to wider than any screen, which is the window's real corners
pub const MAX_ASPECT_RANGE: (f32, f32) = (DEFAULT_MAX_ASPECT, 6.0);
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

/// The mission box's rows: the mission's lines as pairs, the target's last, so the rows above it
/// never move when it comes and goes
pub fn mission_rows(lines: &[String]) -> Vec<(String, String)> {
    let (target, mut rows): (Vec<_>, Vec<_>) = mission_pairs(lines).into_iter().partition(|(k, _)| k == "TARGET");
    rows.extend(target);
    rows
}

/// `text` broken into lines at most `room` wide by `width`, at whole words, at most `most` lines; the
/// last is cut at a word when the rest does not fit (a word wider than the room stands alone)
pub fn wrap_words(text: &str, width: &dyn Fn(&str) -> f32, room: f32, most: usize) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut lines: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() && lines.len() < most {
        if lines.len() + 1 == most {
            lines.push(cut_to_words(&words[i..].join(" "), width, room));
            break;
        }
        let mut n = 1;
        while i + n < words.len() && width(&words[i..i + n + 1].join(" ")) <= room {
            n += 1;
        }
        lines.push(words[i..i + n].join(" "));
        i += n;
    }
    lines
}

/// The messages as the top centre shows them, `room` wide by `width`: each cut at a word, but one of `whole` broken into lines
pub fn fit_messages(lines: &[(String, f32)], whole: &[String], width: &dyn Fn(&str) -> f32, room: f32) -> Vec<(String, f32)> {
    lines.iter().flat_map(|(t, a)| {
        let out = if whole.contains(t) { wrap_words(t, width, room, STATUS_MAX) } else { vec![cut_to_words(t, width, room)] };
        out.into_iter().map(move |l| (l, *a))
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
    /// The HUD's size setting it was made with (1: the design's size)
    pub size: f32,
    /// No panel is narrower than this, in units (0: the design's width alone)
    pub panel_least: f32,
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
        ModernLayout { scale: h / VIRTUAL_HEIGHT * hud_scale, width: w, height: h, max_aspect, size: hud_scale, panel_least: 0.0 }
    }

    /// The layout of a view `w` by `h` pixels inside this layout's window, its units as large: what stands in the view (the
    /// waypoint over the classic HUD's) is placed in it from the view's own top left and round its own middle
    pub fn within(&self, w: f32, h: f32) -> ModernLayout {
        let (w, h) = (w.max(1.0), h.max(1.0));
        ModernLayout { width: w, height: h, size: VIRTUAL_HEIGHT * self.scale / h, ..*self }
    }

    /// All that is under the layout's bottom edge: what a marker's words keep out of in a view with something below it
    pub fn under(&self) -> [f32; 4] {
        [f32::MIN, self.bottom(), f32::MAX, f32::MAX]
    }

    /// The layout with every panel wide enough for any team's rules of engagement, so that the panels of a split screen's
    /// views are all as wide whatever their teams do. `width` is a font's width of a text in its own pixels.
    /// par+: splitscreen
    pub fn with_room_for_any_roe(self, width: &dyn Fn(usize, &str) -> f32) -> ModernLayout {
        let modes = [RoeMode::Engage, RoeMode::SilentEngage, RoeMode::Recon, RoeMode::Escort];
        let speeds = [RoeSpeed::Blitz, RoeSpeed::Normal, RoeSpeed::Cautious];
        let lines = modes.iter().flat_map(|&m| speeds.iter().map(move |&s| roe_line(roe_text(Some(m)), speed_text(Some(s)))));
        let widest = lines.map(|t| text_width(&t, line_role(Line::Class), self.scale, width)).fold(0.0, f32::max);
        ModernLayout { panel_least: DOT_IN + widest + PAD, ..self }
    }

    /// How wide the operator's box must hold his name line for the rules of engagement, `roe_w` units wide, to end inside it too
    pub fn name_or_roe(name_w: f32, roe_w: f32) -> f32 {
        name_w.max(roe_w + DOT_IN - NAME_IN)
    }

    /// The window's width in units
    pub fn units_wide(&self) -> f32 {
        self.width / self.scale
    }

    pub fn units_high(&self) -> f32 {
        self.height / self.scale
    }

    /// The window's bottom edge in units from its top: 600 at the design's size, 600 / size at
    /// any other (exactly 600 at size 1, so the default HUD is placed as it always was)
    pub fn bottom(&self) -> f32 {
        VIRTUAL_HEIGHT / self.size
    }

    /// How far the bottom edge is below the design's 600: what every block held to the bottom
    /// (or to the middle, by half) moves by, so that it keeps its place on the window at every size
    pub fn bottom_shift(&self) -> f32 {
        self.bottom() - VIRTUAL_HEIGHT
    }

    /// The bottom row's two baselines (the design's `B0` and `B1`) on this window
    pub fn b0(&self) -> f32 {
        B0 + self.bottom_shift()
    }

    pub fn b1(&self) -> f32 {
        B1 + self.bottom_shift()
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
        let (b0, b1) = (self.b0(), self.b1());
        let icon_top = b1 - CAP_L - GAP - ICON_BOX[1];
        match panel {
            Panel::Operator => [l + MARGIN, MARGIN, 2.0 * COLUMN_HALF, T2 - MARGIN],
            Panel::Team => [r - MARGIN - 2.0 * COLUMN_HALF, MARGIN, 2.0 * COLUMN_HALF, T2 - MARGIN],
            Panel::Weapon => [l + MARGIN, icon_top, self.weapon_width(), b0 - icon_top],
            Panel::Grenade => {
                let top = b1 - CAP_L - GAP - CHIP_ICON[1];
                [self.chip_x(ICON_BOX[0], l + MARGIN + self.weapon_width()), top, CHIP_BLOCK_W, b0 - top]
            }
            Panel::Stance => [self.centre() - STANCE / 2.0, b0 - STANCE, STANCE, STANCE],
            // Three lines of status, a hostage line and the objective, from the text column
            Panel::Mission => [l + TEXT_IN, T3 - CAP_L, OBJECTIVE_W, 4.0 * PITCH + CAP_L],
        }
    }

    /// The block of other team number `k` (0 the lowest), in units: from its name's top to its
    /// state's baseline
    pub fn other_team(&self, k: usize) -> [f32; 4] {
        let top = self.b1() - CAP_L - TEAM_PITCH * k as f32;
        [self.right() - MARGIN - 2.0 * COLUMN_HALF, top, 2.0 * COLUMN_HALF, self.b0() - TEAM_PITCH * k as f32 - top]
    }

    /// The caption's centre line under the crosshair, in units from the window's top: as far under
    /// the window's middle as the design's is under 300
    pub fn caption_y(&self) -> f32 {
        CAPTION_Y + self.bottom_shift() / 2.0
    }

    /// A rectangle in units as one in pixels
    pub fn pixels(&self, r: [f32; 4]) -> [f32; 4] {
        r.map(|v| v * self.scale)
    }

    /// How far below the top the kill feed starts, in units, to stand clear of the panels at the
    /// top
    pub fn clear_of_top(&self) -> f32 {
        let r = self.rect(Panel::Mission);
        (r[1] + r[3]).max(self.mission_grid(0.0, MISSION_ROWS, OBJECTIVE_LINES).boxed[3]) + 6.0
    }

    /// Where the test run's card must stand clear of the HUD, in units from the window's top left:
    /// its left and right limits, the lowest its top may be at the top right (below the readout,
    /// whose bottom `readout` is, when it is shown) and top left (below `mission_lines` of status and the objective),
    /// and the highest its bottom may be at the bottom right (above `others` other teams) and
    /// bottom left (above the weapon's picture)
    pub fn card_clearance(&self, others: usize, readout: Option<f32>, mission_lines: usize) -> CardClearance {
        let below = readout.unwrap_or(T2);
        CardClearance {
            left: self.left() + MARGIN,
            right: self.right() - MARGIN,
            top_right: below + 8.0,
            top_left: (T3 + PITCH * mission_lines as f32).max(self.mission_grid(0.0, mission_lines, 1).boxed[3]) + 8.0,
            bottom_right: if others == 0 { self.b0() } else { self.b1() - TEAM_PITCH * (others as f32 - 1.0) - CAP_L - 8.0 },
            bottom_left: self.b1() - CAP_L - GAP - ICON_BOX[1] - 8.0,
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

impl Health {
    /// From health, the wounds taken, whether they are down and, if so, alive
    pub fn of(hp: f32, wounds: u8, down: bool, incapacitated: bool) -> Health {
        if down || hp <= 0.0 {
            if incapacitated { Health::Incapacitated } else { Health::Dead }
        } else if wounds > 0 || hp < PLAYER_HP {
            Health::Wounded
        } else {
            Health::Healthy
        }
    }

    pub fn of_player(p: &PlayerState) -> Health {
        Health::of(p.hp, p.wounds, p.respawn_at.is_some(), p.incapacitated)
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

/// The rules of engagement and the speed as one line
fn roe_line(roe: &str, speed: &str) -> String {
    if speed.is_empty() { roe.to_string() } else { format!("{roe} {speed}") }
}

/// The team's speed as the planner names it (blank for a view with no team)
pub fn speed_text(speed: Option<RoeSpeed>) -> &'static str {
    speed.map_or("", crate::sim::squad::team::speed_name)
}

/// The key of the strip's words for a team whose plan is done
const PLAN_COMPLETE: &str = "TEAM_ACTION_PLANCOMPLETE";

/// What a team's box says it is doing: the go code word at a post or wait, the string table's text for
/// a finished plan (a team the player holds says HOLDING first), else the squad's caption
pub fn state_word(l: &TeamLine) -> String {
    if let Some(w) = held_word(l).or_else(|| posted_word(l)) {
        return w;
    }
    if l.caption.is_some_and(|(key, _)| key == PLAN_COMPLETE) && l.action == "WAITING" {
        if let Some(words) = crate::levels::game_text(PLAN_COMPLETE) {
            return words.to_uppercase();
        }
    }
    l.action.clone()
}

#[cfg(test)]
fn other_teams(lines: &[TeamLine], healths: &[(u32, Vec<Health>)]) -> Vec<TeamBlock> {
    lines.iter().filter(|l| !l.player).map(|l| TeamBlock {
        number: l.number,
        name: team_name(l.number as usize),
        members: healths.iter().find(|(n, _)| *n == l.number).map(|(_, h)| h.clone()).unwrap_or_default(),
        state: state_word(l),
        flash: false,
    }).collect()
}

/// Sets each block's flash by the classic strip's own rule (`strip::Flashes`): on for a second after
/// a member of the team changes how they are. `flashes` is kept from frame to frame.
pub fn flash_blocks(blocks: &mut [TeamBlock], flashes: &mut crate::strip::Flashes, now: f32) {
    let mut teams: [Option<crate::strip::TeamFacts>; 4] = Default::default();
    for b in blocks.iter() {
        if let Some(slot) = teams.get_mut(b.number as usize) {
            let states: Vec<u8> = b.members.iter().map(|&h| crate::strip::light_frame(h)).collect();
            *slot = Some(crate::strip::TeamFacts { flash: false, states, title_key: String::new(), action_key: None, suffix_key: None, tail: None, lights: Vec::new() });
        }
    }
    flashes.update(now, &mut teams);
    for b in blocks.iter_mut() {
        b.flash = teams.get(b.number as usize).and_then(Option::as_ref).is_some_and(|t| t.flash);
    }
}

/// The word of a team's caption with the letter of the go code it waits for, as the classic strip
/// shows it: COVERING-D, WAIT-D. None when its caption names no go code.
fn coded_word(line: &TeamLine) -> Option<String> {
    let (key, code) = line.caption?;
    let word = key.strip_prefix("TEAM_ACTION_")?;
    match (word.strip_prefix("WAITFOR"), code) {
        (Some(letter), _) => Some(format!("WAIT-{letter}")),
        (None, Some(c)) => ["A", "B", "C", "D"].get(c as usize).map(|letter| format!("{word}-{letter}")),
        (None, None) => None,
    }
}

/// `coded_word` for a team that is at that step now (one held, or still on its way, says so instead)
fn posted_word(line: &TeamLine) -> Option<String> {
    coded_word(line).filter(|w| w.split('-').next() == line.action.split('-').next())
}

/// A meeting point, time or quiet of a team that is at that step now (one held says so instead)
fn held_word(line: &TeamLine) -> Option<String> {
    line.hold.clone().filter(|_| line.step != "hold" && line.step != "out")
}

/// The go code the view's own team waits for, with its word: the player leads the team to its
/// waits in person, so its next step counts too. None while the team is held.
pub fn own_code(lines: &[TeamLine]) -> Option<String> {
    lines.iter().find(|l| l.player).filter(|l| l.step != "hold" && l.step != "out").and_then(|l| l.hold.clone().or_else(|| coded_word(l)))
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
    /// A member's health changed in the last second
    pub flash: bool,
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
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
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
    /// The view team's speed, beside the rules of engagement (blank with no team)
    pub speed: &'static str,
    pub team: Vec<Health>,
    pub order: String,
    /// Whether the snipers are on hold fire (sniper control off, the strip's own fact), which the order box says in a line
    pub snipers_hold: bool,
    pub others: Vec<TeamBlock>,
    pub in_hand: Carried,
    /// The grenade, small beside the panel, while a gun is in hand
    pub grenade: Option<Carried>,
    /// The operative's four slots in the strip's order, for the weapon box's kit column
    pub kit: [Option<KitCell>; 4],
    pub posture: Posture,
    /// The objective to do now, in capitals, which the mission block shows as a line of its own
    pub objective: Option<String>,
    /// The team's number, which sets the player's own boxes' colour
    pub own_team: u32,
    /// Draw the coloured boxes (`hud_panels`)
    pub panels: bool,
    /// The messages at the top centre, the newest last, each with its alpha (it fades at its end)
    pub status: Vec<(String, f32)>,
    /// Those of the messages that are shown whole (`StatusStack::whole`)
    pub status_whole: Vec<String>,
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
    // The name in its file's own case, as the boxes write names
    let label = p.gear.items.get(p.gear.current).map(|i| i.def.title())?;
    Some(Carried { name: label, icon: Some(IconKey::Grenade(p.gear.def().name.clone())), count: p.grenades_left.to_string(), ..Carried::default() })
}

impl Facts {
    /// The rules of engagement and the speed, as the one line of the box that holds the ROE word
    pub fn roe_line(&self) -> String {
        roe_line(self.roe, self.speed)
    }

    /// Whether the weapon box has its kit column: any slot holds something
    pub fn kit_shown(&self) -> bool {
        self.kit.iter().any(Option::is_some)
    }

    /// What the panels show for the player in slot `me`, their team `team` (slots) and its squad
    pub fn gather(sim: &Sim, me: usize, team: &[usize], squad: Option<&Squad>, default_gun: Option<&Weapon>) -> Facts {
        // The team the view is of: the player's own, or the team of the man watched
        let view = squad.map(|s| TeamView::of(sim, s, me));
        Facts::of_view(sim, me, team, view.as_ref(), default_gun)
    }

    /// `gather`, from what is told of the teams
    pub fn of_view(sim: &Sim, me: usize, team: &[usize], view: Option<&TeamView>, default_gun: Option<&Weapon>) -> Facts {
        let p = &sim.players[me];
        let operator = view.and_then(|v| v.operator.clone()).unwrap_or_else(|| "You".to_string());
        let gadget = sim.gadgets.loadout_of(me).and_then(|l| l.in_hand());
        let in_hand = if let Some(i) = gadget {
            // A gadget out: its name and picture, and how many of it for what is used up
            let spent = matches!(i.def.kind, crate::equipment::ItemKind::Charge(_));
            Carried { name: i.def.title(&crate::weapon::texts()), icon: Some(IconKey::Item(i.def.name.clone())), count: if spent { i.left.to_string() } else { String::new() }, ..Carried::default() }
        } else if p.equipped_grenade {
            grenade_of(p).unwrap_or(Carried { name: "Grenade".to_string(), icon: Some(IconKey::Grenade(p.gear.def().name.clone())), count: p.grenades_left.to_string(), ..Carried::default() })
        } else {
            let gun = p.arms.weapon().or(default_gun);
            let (name, icon, size) = gun.map_or((String::new(), None, 1), |w| (w.display_name(), Some(IconKey::Gun(w.file.clone())), w.magazine.max(1)));
            let reloading = p.reload_until.is_some();
            Carried {
                name, icon, count: p.ammo.to_string(), mags: Some(format!("x {}", p.spare_mags.unwrap_or_else(|| p.reserve.div_ceil(size)))),
                mode: sim.gun_mode(me).map(|m| m.name()), reloading, low: !reloading && p.ammo < LOW_AMMO,
            }
        };
        Facts {
            operator,
            health: Health::of_player(p),
            roe: roe_text(view.and_then(|v| v.mode)),
            speed: speed_text(view.and_then(|v| v.speed)),
            // The teammates, not the player: the player has the dot at the top left
            team: team.iter().filter(|&&s| s != me).map(|&s| Health::of_player(&sim.players[s])).collect(),
            order: view.map_or("HOLDING".to_string(), |v| v.order.clone()),
            snipers_hold: view.is_some_and(|v| v.snipers_hold),
            others: view.map_or_else(Vec::new, |v| v.others.iter().map(|t| TeamBlock {
                number: t.number,
                name: team_name(t.number as usize),
                members: t.men.iter().filter_map(|&k| sim.players.get(k)).map(Health::of_player).collect(),
                state: t.state.clone(),
                flash: false,
            }).collect()),
            grenade: if p.equipped_grenade || gadget.is_some() { None } else { grenade_of(p) },
            kit: crate::strip::kit_cells(sim, me, default_gun),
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
            own_team: view.map_or(0, |v| v.number),
            panels: true,
            status: Vec::new(),
            status_whole: Vec::new(),
            caption: None,
            waypoint: None,
            context: None,
            action: None,
        }
    }
}

/// The file of the picture the inventory shows of an item, from its own file (`.wpn` or `.eq`): the
/// first picture named there
pub fn inventory_picture(text: &str) -> Option<String> {
    crate::strip::pictures_in(text).0.map(|stem| format!("{stem}.rsb"))
}

/// The inventory picture of the item whose simulation name is `name`, among the `.eq` files in
/// `kit`
pub fn grenade_picture(kit: &Path, name: &str) -> Option<String> {
    crate::gamedata::files(kit).into_iter()
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("eq")))
        .find_map(|p| {
            let text = String::from_utf8_lossy(&crate::gamedata::read(&p).ok()?).to_string();
            let sim_name = text.lines().filter_map(|l| l.split('"').nth(1)).next()?.to_string();
            if sim_name.eq_ignore_ascii_case(name) { inventory_picture(&text) } else { None }
        })
}

// ---- The panels, the waypoint and the status lines (PLAN-waypoints.md, v6). Every value is a
// named constant, grouped as the plan's section 3: STOCK (from the stock game), CHOSEN (a chosen
// override of a stock value), MEASURED (from the reference shots), ours.

/// MEASURED: the stock box is 156 units wide in its 800x600 space. In the reference shots it stays
/// about 374 pixels wide while its height follows the window: 208 units at 1080 lines (16:9), 156 at
/// 1440. So a box is 374.4 pixels wide, no wider than the stock's width grown with the window's shape
/// up to 16:9, and no narrower than the stock's
pub const PANEL_W43: f32 = 156.0;
pub const PANEL_W_MAX_ASPECT: f32 = 16.0 / 9.0;
pub const PANEL_PX: f32 = 374.4;
/// MEASURED: the radius of a box's corner that stands free of the window's edges (10 pixels at 1080
/// lines); a corner on an edge is square
pub const BOX_CORNER: f32 = 5.5;
/// The points of a quarter round, each corner's
pub const CORNER_STEPS: usize = 8;

/// Which corners of a box `r` (pixels: x0, y0, x1, y1) stand free of the edges of the area the boxes
/// are set in, `area` (pixels, the same order): top-left, top-right, bottom-right, bottom-left. A
/// corner on an edge (within half a pixel) is not.
pub fn free_corners(r: [f32; 4], area: [f32; 4]) -> [bool; 4] {
    let (left, top, right, bottom) = (r[0] <= area[0] + 0.5, r[1] <= area[1] + 0.5, r[2] >= area[2] - 0.5, r[3] >= area[3] - 0.5);
    [!(left || top), !(right || top), !(right || bottom), !(left || bottom)]
}

/// The outline of a box `r` (pixels) with each corner rounded by its radius in `radii` (top-left,
/// top-right, bottom-right, bottom-left; 0 is square), clockwise from the top-left corner. Every
/// corner gives `CORNER_STEPS + 1` points, so two outlines of one box pair up point for point.
pub fn rounded_outline(r: [f32; 4], radii: [f32; 4]) -> Vec<[f32; 2]> {
    let half = ((r[2] - r[0]).min(r[3] - r[1]) / 2.0).max(0.0);
    // Each corner's centre, and the angle its quarter starts at (y grows down)
    let corners = [(r[0], r[1], 1.0, 1.0, 180.0f32), (r[2], r[1], -1.0, 1.0, 270.0), (r[2], r[3], -1.0, -1.0, 0.0), (r[0], r[3], 1.0, -1.0, 90.0)];
    let mut out = Vec::with_capacity(4 * (CORNER_STEPS + 1));
    for (k, (x, y, sx, sy, start)) in corners.into_iter().enumerate() {
        let rad = radii[k].clamp(0.0, half);
        let (cx, cy) = (x + sx * rad, y + sy * rad);
        for i in 0..=CORNER_STEPS {
            let a = (start + 90.0 * i as f32 / CORNER_STEPS as f32).to_radians();
            out.push([cx + rad * a.cos(), cy + rad * a.sin()]);
        }
    }
    out
}

/// MEASURED: the top boxes, the weapon box, the other teams' boxes and their pitch
pub const TOP_H: f32 = 40.5;
pub const WEAPON_H: f32 = 81.0;
pub const TEAM_H: f32 = 41.0;
pub const TEAM_BOX_PITCH: f32 = 41.5;
/// The gap between two stacked boxes (the other teams'), which the mission box keeps under the
/// operator box
pub const BOX_GAP: f32 = TEAM_BOX_PITCH - TEAM_H;
/// The mission box at its tallest: TERRORISTS, SURRENDERED, HOSTAGES, TIME, KILLS and TARGET, and the objective
/// on at most two lines
pub const MISSION_ROWS: usize = 6;
pub const OBJECTIVE_LINES: usize = 2;
/// Box edge to ink in the top and weapon boxes; in the other teams' boxes
pub const PAD: f32 = 8.0;
pub const TEAM_PAD: f32 = 5.0;
/// STOCK: baseline to baseline of the two lines of a top box
pub const LINE_P: f32 = 15.0;
/// The words in boxes (role P: OCRB24 x1 at 1080) and the waypoint's distance (role S)
pub const CAP_P: f32 = 17.0 / 1.8;
pub const CAP_S: f32 = 8.0 / 1.8;
/// Extra advance between the letters of role P (none: the box names are set tight, like the
/// reference) and of the caption, in units (whole font pixels, none beside a space)
pub const P_TRACK: f32 = 0.0;
pub const CAP_TRACK: f32 = 1.6;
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
/// The mission box's rows: baseline to baseline
pub const MISSION_PITCH: f32 = 17.0;
/// The kit column in the weapon box: the gap between its cells, how far the light cell of the slot in
/// hand shows (alpha out of 255), and the padding of an icon inside its cell
pub const KIT_GAP: f32 = 1.0;
pub const KIT_ALPHA_IN_HAND: u8 = 255;
pub const KIT_ALPHA_OTHER: u8 = 110;
pub const KIT_ICON_PAD: f32 = 2.0;
/// The count's right edge in from its cell's edge, and the least clear space between the icon and the count
pub const KIT_COUNT_EDGE: f32 = 3.0;
pub const KIT_COUNT_GAP: f32 = 4.0;
/// The game's icon of a slot with nothing in it
pub const EMPTY_SLOT_ICON: &str = "act_inv_empty";
/// MEASURED: status lines at the top centre: first baseline and pitch. CHOSEN: the most lines, and
/// how long a line takes to fade out at its end, in seconds
pub const STATUS_B1: f32 = 33.6;
pub const STATUS_PITCH: f32 = 19.0;
pub const STATUS_MAX: usize = 3;
pub const STATUS_FADE: f32 = 0.3;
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
/// The waypoint's distance: its role (the small label's), the text colour's alpha out of 255, the
/// alpha of the dark 1-pixel outline under it, and how far its capitals stand clear of the marker's
/// ring, in units
pub const WP_DIST_ROLE: Role = Role::L;
pub const WP_DIST_ALPHA: u8 = 217;
pub const WP_DIST_OUTLINE_ALPHA: u8 = 160;
pub const WP_DIST_GAP: f32 = 2.0;

/// Where the top of the distance's capitals is under a marker's middle, for a marker `size` units
/// across (its outer edge, ring included)
pub fn dist_top(size: f32) -> f32 {
    size / 2.0 + WP_DIST_GAP
}
/// The action word's gap above the ring
pub const WP_ACTION_GAP: f32 = 4.0;
/// STOCK: the ellipse the arrows ride, as a part of the anchor area's width and of the window's
/// height (600 at the default size)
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

/// Whole font pixels of extra advance for a tracking of `track` units at `s` pixels to a unit with
/// the font at `scale`
pub fn track_px(track: f32, s: f32, scale: f32) -> usize {
    (track * s / scale).round().max(0.0) as usize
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
    let extra = (track_px(role.track(), s, p.scale) * track_gaps(text)) as f32;
    ((own + extra) * p.scale).round() / s
}

/// The lines of words the boxes and the bare text both say
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// The operator's name and the line under it (rules of engagement)
    Name,
    Class,
    /// The team's order, and each other team's name and state
    Order,
    TeamName,
    TeamState,
}

impl Line {
    pub const ALL: [Line; 5] = [Line::Name, Line::Class, Line::Order, Line::TeamName, Line::TeamState];
}

/// The one table of which role says which line: boxes on and boxes off read it alike, so a line has
/// the same font and tracking in both
pub fn line_role(_line: Line) -> Role {
    Role::P
}

/// How wide `text` draws in the tracked pick `p` at `s` pixels to a unit, in units
pub fn tracked_width(p: FontPick, text: &str, s: f32, width: &dyn Fn(usize, &str) -> f32) -> f32 {
    let extra = (track_px(P_TRACK, s, p.scale) * track_gaps(text)) as f32;
    ((width(p.font, text) + extra) * p.scale).round() / s
}

/// A tracked line that must fit `room` units: its pick if it fits, else the next smaller whole-size
/// pick, else the last whole word that fits at that pick
pub fn fit_tracked(text: &str, s: f32, room: f32, width: &dyn Fn(usize, &str) -> f32) -> (FontPick, String) {
    let first = pick_for(Role::P, s);
    if tracked_width(first, text, s, width) <= room {
        return (first, text.to_string());
    }
    let next = (1..=4u32).flat_map(|m| (0..FONTS.len()).map(move |font| FontPick { font, scale: m as f32 }))
        .filter(|p| p.cap_px() < first.cap_px() && p.cap_px() >= MIN_CAP * s)
        .max_by(|a, b| a.cap_px().total_cmp(&b.cap_px()));
    let Some(next) = next else { return (first, cut_to_words(text, &|t| tracked_width(first, t, s, width), room)) };
    if tracked_width(next, text, s, width) <= room {
        return (next, text.to_string());
    }
    (next, cut_to_words(text, &|t| tracked_width(next, t, s, width), room))
}

/// A name for a box that is not to grow: whole when `fits`, else with the first name's initial. None when that does not fit either
/// par+: splitscreen
pub fn name_in_box(name: &str, fits: &dyn Fn(&str) -> bool) -> Option<String> {
    let short = || {
        let (first, last) = name.trim().split_once(' ')?;
        Some(format!("{}. {}", first.chars().next()?, last.trim_start()))
    };
    if fits(name) { Some(name.to_string()) } else { short().filter(|s| fits(s)) }
}

/// The operator's name for a box that keeps its width, `room` wide: whole or with the first name's initial, else a size down
/// par+: splitscreen
pub fn boxed_name(name: &str, s: f32, room: f32, width: &dyn Fn(usize, &str) -> f32) -> (FontPick, String) {
    let first = pick_for(Role::P, s);
    let kept = name_in_box(name, &|t| tracked_width(first, t, s, width) <= room);
    fit_tracked(kept.as_deref().unwrap_or(name), s, room, width)
}

/// Where the team box's order word and its dots row stand, as baselines and middles in units from
/// the box's top: with dots the row, a gap and the word are one block centred in the box, the dots
/// above the word; without, the word's capitals are centred
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrderGrid {
    /// The dots row's middle
    pub dots: Option<f32>,
    pub base: f32,
}

pub fn order_grid(dots: bool) -> OrderGrid {
    if dots {
        let top = (TOP_H - (DOT_P + GAP + CAP_P)) / 2.0;
        OrderGrid { dots: Some(top + DOT_P / 2.0), base: top + DOT_P + GAP + CAP_P }
    } else {
        OrderGrid { dots: None, base: (TOP_H + CAP_P) / 2.0 }
    }
}

/// The weight of the boxes' thin line, in pixels, at `scale` pixels to a unit: a unit is 1.8 of the
/// design's pixels, and the line is one design pixel
pub fn line_weight(scale: f32) -> f32 {
    (scale / 1.8).round().max(1.0)
}

/// The sniper line's extra row under the order line, in units: one line's pitch
pub const SNIPER_ROW: f32 = LINE_P;

/// What the order box says while the snipers hold fire; with free fire, the default, it says nothing
pub const SNIPERS_HOLD_TEXT: &str = "SNIPERS: HOLD FIRE";

/// The sniper line's baseline: one line under the order line
pub fn sniper_base(dots: bool) -> f32 {
    order_grid(dots).base + SNIPER_ROW
}

impl PanelBoxes {
    /// The order box takes the sniper line: it grows downward by a row, no other box moves
    pub fn add_sniper_row(&mut self) {
        self.team[3] += SNIPER_ROW;
    }
}

/// How wide, as a part of the order box, the strip map's own shape is at the small map's height (`hud_map`)
pub const SMALL_MAP_SHARE: f32 = 2.0 / 3.0;

impl ModernLayout {
    /// The small map over the gun box `gun` (corners, units): as wide as the gun box, a box gap over it, and as tall as
    /// the strip map's own shape at two thirds of the order box's width `order_w`. It is lower where it would reach
    /// `above`, the bottom of what stands over it (the mission box at its tallest). Returns left, top, width, height.
    pub fn small_map(&self, gun: [f32; 4], order_w: f32, above: f32) -> [f32; 4] {
        let [_, _, mw, mh] = crate::strip::part_rect(crate::strip::Part::Map);
        let foot = gun[1] - BOX_GAP;
        let h = (order_w * SMALL_MAP_SHARE * mh / mw).min(foot - BOX_GAP - above).max(0.0);
        [gun[0], foot - h, gun[2] - gun[0], h]
    }

    /// `small_map` among the panels' boxes
    pub fn small_map_in(&self, b: &PanelBoxes) -> [f32; 4] {
        self.small_map(b.weapon, b.team[2] - b.team[0], b.mission[3])
    }
}

/// The rows of the full readout that always show: rate, limit or average, and the next two (par+: hud_dev)
pub const READOUT_ROWS_KEPT: usize = 4;

/// The frame rate readout's box (corners, units), its text's left and right edges and its rows' baselines
#[derive(Clone, Debug, PartialEq)]
pub struct ReadoutBox {
    pub boxed: [f32; 4],
    pub left: f32,
    pub right: f32,
    pub bases: Vec<f32>,
}

impl ModernLayout {
    /// The readout's place under `below` (the order box's or its SNIPERS row's bottom) for a mode of
    /// `rows` rows, with `others` other teams' boxes at the bottom right
    pub fn readout_box(&self, mode: crate::perf_panel::Mode, rows: usize, panels: bool, below: f32, others: usize) -> ReadoutBox {
        use crate::perf_panel::Mode;
        let (mut n, pitch) = match mode {
            Mode::Off => (0, PITCH),
            Mode::Fps => (1, PITCH),
            Mode::Compact => (2, MISSION_PITCH),
            Mode::Full => (rows, PITCH),
        };
        let top = below + BOX_GAP;
        let first = top + PAD + CAP_L;
        let bottom = |n: usize| first + n.saturating_sub(1) as f32 * pitch + PAD;
        // Full leaves rows out from the end to stay a gap above the highest other team's box, but not the first four
        if mode == Mode::Full && others > 0 {
            let highest = if panels { self.bottom() - (others - 1) as f32 * TEAM_BOX_PITCH - TEAM_H } else { self.other_team(others - 1)[1] };
            while n > READOUT_ROWS_KEPT && bottom(n) > highest - BOX_GAP {
                n -= 1;
            }
        }
        let bases = (0..n).map(|i| first + i as f32 * pitch).collect();
        ReadoutBox { boxed: [self.right() - self.panel_w(), top, self.units_wide(), bottom(n)], left: self.right() - self.panel_w() + PAD, right: self.right() - PAD, bases }
    }
}

/// The bare top left's mission rows: the baseline of each by its label, and the objective's. The
/// kills row goes one line pitch under the class line (the name block's third line); the others
/// start a group under it, as they did, and the objective is where it was.
#[derive(Clone, Debug, PartialEq)]
pub struct FramelessRows {
    pub bases: Vec<f32>,
    pub objective: f32,
}

pub fn frameless_rows(labels: &[&str]) -> FramelessRows {
    let kills = labels.iter().any(|l| *l == "KILLS");
    let mut next = T3 + if kills { PITCH } else { 0.0 };
    let bases = labels.iter().map(|l| {
        if *l == "KILLS" {
            T2 + PITCH
        } else {
            let b = next;
            next += PITCH;
            b
        }
    }).collect();
    FramelessRows { bases, objective: T3 + labels.len() as f32 * PITCH }
}

/// What is in hand is counted as pieces ("x 3": a grenade, a charge) rather than as rounds: it has a
/// count and no magazines
pub fn counts_in_pieces(c: &Carried) -> bool {
    c.mags.is_none() && !c.count.is_empty()
}

/// The role of the magazines ("x 5") and of a count of pieces
pub const PIECES_ROLE: Role = Role::M;

pub fn pieces_text(c: &Carried) -> String {
    format!("x {}", c.count)
}

/// The fire mode's bullets the gun in hand shows (the same in both styles): its mode, for a gun with magazines
pub fn fire_bullets(c: &Carried) -> Option<&'static str> {
    c.mags.as_ref().and(c.mode)
}

/// The word beside the count row: SAFETY on the safety, LOW (and true) when the magazine is low, else the fire mode's
/// name when the bullets' art is not there to show it; none while reloading
pub fn mode_word(c: &Carried, has_bullets: bool) -> Option<(&'static str, bool)> {
    if c.reloading || c.mags.is_none() {
        None
    } else if c.mode == Some("SAFETY") {
        // A gun on the safety says so before its magazine is called low: the trigger does nothing
        Some(("SAFETY", false))
    } else if c.low {
        Some(("LOW", true))
    } else if has_bullets {
        None
    } else {
        c.mode.map(|m| (m, false))
    }
}

/// One slot of the kit column: whose icon it is, whether it is the one in hand, and how many there are
#[derive(Clone, Debug, PartialEq)]
pub struct KitCell {
    pub key: IconKey,
    pub selected: bool,
    pub count: Option<String>,
}

/// Which art a kit cell draws: the slot's own icon, or the empty slot's
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KitArt {
    Slot(IconKey),
    Empty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellLook {
    pub art: KitArt,
    /// The slot in hand: a light cell, the icon drawn dark on it
    pub in_hand: bool,
}

/// Where a kit cell's icon and count go, in units
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KitCellLayout {
    /// The icon's middle x and the box it is fitted into (at its own aspect)
    pub icon_cx: f32,
    pub icon_box: [f32; 2],
    /// The count's right edge, when there is one
    pub count_right: Option<f32>,
}

/// A cell `r` (corners) with a count `count_w` wide, or none: the count is right-aligned `KIT_COUNT_EDGE`
/// in from the cell's edge; the icon is centred in the room left of it, `KIT_COUNT_GAP` clear of it
/// at the least, as tall as the cell less two pads at most. Without a count the icon is centred in the cell.
pub fn kit_cell_layout(r: [f32; 4], count_w: Option<f32>) -> KitCellLayout {
    let h = r[3] - r[1] - 2.0 * KIT_ICON_PAD;
    let left = r[0] + KIT_ICON_PAD;
    match count_w {
        Some(w) => {
            let right = r[2] - KIT_COUNT_EDGE;
            let end = right - w - KIT_COUNT_GAP;
            KitCellLayout { icon_cx: (left + end) / 2.0, icon_box: [(end - left).max(1.0), h], count_right: Some(right) }
        }
        None => KitCellLayout { icon_cx: (r[0] + r[2]) / 2.0, icon_box: [r[2] - r[0] - 2.0 * KIT_ICON_PAD, h], count_right: None },
    }
}

/// The alpha an icon of the kit column draws at: the slot in hand at full, the others dimmed
pub fn kit_alpha(in_hand: bool) -> u8 {
    if in_hand { KIT_ALPHA_IN_HAND } else { KIT_ALPHA_OTHER }
}

pub fn kit_look(cell: &Option<KitCell>) -> CellLook {
    match cell {
        Some(c) => CellLook { art: KitArt::Slot(c.key.clone()), in_hand: c.selected },
        None => CellLook { art: KitArt::Empty, in_hand: false },
    }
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
    /// The mission box under the operator box, at its tallest until the lines it holds are known
    pub mission: [f32; 4],
}

/// The mission box under the operator box: its corners, the text's left and right edges, the rows'
/// baselines and the objective's, in units
#[derive(Clone, Debug, PartialEq)]
pub struct MissionGrid {
    pub boxed: [f32; 4],
    pub left: f32,
    pub right: f32,
    pub rows: Vec<f32>,
    pub objective: Vec<f32>,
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
    /// With a kit: the four slots' cells, corners [x0, y0, x1, y1], from the top
    pub cells: Option<[[f32; 4]; 4]>,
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

    /// A panel's width: `PANEL_PX` pixels, between the stock's 156 units and that grown with the
    /// window's shape up to 16:9
    pub fn panel_w(&self) -> f32 {
        let grown = PANEL_W43 * self.aspect().min(PANEL_W_MAX_ASPECT) / (4.0 / 3.0);
        grown.min(PANEL_PX / self.scale).max(grown.min(PANEL_W43)).max(self.panel_least)
    }

    /// How wide the operator's name may be: the operator box widens for it, but not past the
    /// anchor area's centre line
    pub fn name_room(&self) -> f32 {
        self.centre() - self.name_x() - PAD
    }

    /// How wide the name may be in an operator box that keeps the panels' width
    pub fn name_room_in_panel(&self) -> f32 {
        self.left() + self.panel_w() - self.name_x() - PAD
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
        let bottom = self.bottom();
        let top = bottom - WEAPON_H;
        let line = right - NADE_W;
        let gun_right = if item { line } else { right };
        let cell_h = (WEAPON_H - 2.0 * TEAM_PAD - 3.0 * KIT_GAP) / 4.0;
        let cells = item.then(|| std::array::from_fn(|k| {
            let y = top + TEAM_PAD + k as f32 * (cell_h + KIT_GAP);
            [line + KIT_GAP, y, right - KIT_GAP, y + cell_h]
        }));
        WeaponGrid {
            boxed: [0.0, top, right, bottom],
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
            cells,
        }
    }

    /// Every box. `name_w` is the operator's full name's width, `gun_name_w` the gun's, `item`
    /// whether a grenade or gadget is carried, `others` how many other teams there are.
    pub fn panel_boxes(&self, name_w: f32, gun_name_w: f32, item: bool, others: usize) -> PanelBoxes {
        let (l, r, pw, wide) = (self.left(), self.right(), self.panel_w(), self.units_wide());
        let op_right = (l + pw).max(self.name_x() + name_w + PAD);
        let bottom = self.bottom();
        let others = (0..others).map(|k| {
            let y1 = bottom - k as f32 * TEAM_BOX_PITCH;
            [r - pw, y1 - TEAM_H, wide, y1]
        }).collect();
        let c = self.centre();
        PanelBoxes {
            operator: [0.0, 0.0, op_right, TOP_H],
            team: [r - pw, 0.0, wide, TOP_H],
            weapon: self.weapon_grid(gun_name_w, item).boxed,
            others,
            context: [c - STANCE_PANEL / 2.0, bottom - STANCE_PANEL, c + STANCE_PANEL / 2.0, bottom],
            mission: self.mission_grid(op_right, MISSION_ROWS, OBJECTIVE_LINES).boxed,
        }
    }

    /// The mission box for `rows` rows and an objective of `objective` lines, under the operator box
    /// that ends at `op_right`: as wide as it, the stock gap under it, the text on its pads (the
    /// rows' labels and the objective from the left, the values against the right), the rows 17
    /// apart, the objective a pad further under them
    pub fn mission_grid(&self, op_right: f32, rows: usize, objective: usize) -> MissionGrid {
        let top = TOP_H + BOX_GAP;
        let first = top + PAD + CAP_L;
        let row_bases: Vec<f32> = (0..rows).map(|i| first + i as f32 * MISSION_PITCH).collect();
        // The objective: a row's step and a pad under the last row, its lines a pitch apart
        let start = row_bases.last().map_or(first, |b| b + MISSION_PITCH + PAD);
        let obj_bases: Vec<f32> = (0..objective).map(|j| start + j as f32 * PITCH).collect();
        let bottom = obj_bases.last().or(row_bases.last()).map_or(top, |b| b + PAD);
        MissionGrid { boxed: [0.0, top, op_right, bottom], left: self.left() + PAD, right: op_right - PAD, rows: row_bases, objective: obj_bases }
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
                v.push(b.mission);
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
        [x - half, top, x + half, y + dist_top(size) + WP_DIST_ROLE.cap()]
    }

    /// Where the waypoint goes and what it is: the rules of the plan's section 4. `word_w` is the
    /// widest of its words in units; `was_kept` whether the dot was kept out last frame (the leave
    /// distance is a little more, so the dot does not flicker).
    pub fn waypoint_place(&self, f: &WaypointFacts, word_w: f32, blocks: &[[f32; 4]], was_kept: bool) -> Place {
        let [right, up, depth] = f.view;
        // The crosshair, at the window's middle
        let high = self.bottom();
        let (cx, cy) = (self.units_wide() / 2.0, high / 2.0);
        let action = f.action.is_some();
        // A point ahead and inside the horizontal view is a dot, if its box clears the blocks
        if depth > 1.0 {
            let angle = right.hypot(up).atan2(depth);
            let (nx, ny) = (right / depth / (f.half_tan * f.aspect), up / depth / f.half_tan);
            let (x, y) = (cx + nx * self.units_wide() / 2.0, cy - ny * high / 2.0);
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
        let (rx, ry) = (OVAL_RX * (self.right() - self.left()), OVAL_RY * high);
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

    /// The extra advance between its letters, in units
    pub fn track(self) -> f32 {
        match self {
            Role::P => P_TRACK,
            Role::Cap => CAP_TRACK,
            _ => 0.0,
        }
    }
}

/// What a message at the top centre is, for which gives way when there are too many
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusKind {
    /// What the game says to the player (a door, an action, their own kill or death, a hostage lost)
    #[default]
    Said,
    /// A fall from the kill feed
    Fall,
    /// A chat line
    Chat,
    /// A mission's text, shown whole on as many lines as it takes
    Text,
}

/// Two pushes of the same words this close together are one event said twice (the player's own
/// line and the kill feed's for the same fall), in seconds
pub const SAME_EVENT: f32 = 0.5;
/// How many messages the stack keeps, shown or waiting for room
const STATUS_KEEP: usize = 12;

#[derive(Clone, Debug, PartialEq)]
struct StatusLine {
    text: String,
    kind: StatusKind,
    /// When it was first said, and when it ends
    said: f32,
    until: f32,
    /// The ends of every push merged into it: pushed again with one of them, it is the same message
    ends: Vec<f32>,
}

/// The messages stacked at the top centre: the newest at the bottom, at most `STATUS_MAX` shown,
/// each until its own time, fading over its last `STATUS_FADE` seconds. It is the modern HUD's one
/// place for messages: what the game says to the player, the kill feed's falls and the chat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusStack {
    lines: Vec<StatusLine>,
    /// A message that stays while it is true (the round's banner, the mission's end), the newest
    live: Option<String>,
}

impl StatusStack {
    /// What the game says to the player, until `until`, said at `now` (see `push_kind`)
    pub fn push(&mut self, text: &str, until: f32, now: f32) {
        self.push_kind(text, until, now, StatusKind::Said);
    }

    /// A message of `kind` that stays until `until`, said at `now`. The same message pushed again
    /// (each frame while it is said) is not added again. The same words said within `SAME_EVENT`
    /// of a line are the same event on another channel: one line, to the later of the two ends.
    /// Anything else is a line of its own, even with the same words.
    pub fn push_kind(&mut self, text: &str, until: f32, now: f32, kind: StatusKind) {
        if text.is_empty() {
            return;
        }
        let same = |l: &StatusLine| l.text.eq_ignore_ascii_case(text);
        if self.lines.iter().any(|l| same(l) && l.ends.contains(&until)) {
            return;
        }
        if let Some(l) = self.lines.iter_mut().find(|l| same(l) && (now - l.said).abs() <= SAME_EVENT) {
            l.until = l.until.max(until);
            l.ends.push(until);
            return;
        }
        self.lines.push(StatusLine { text: text.to_string(), kind, said: now, until, ends: vec![until] });
        if self.lines.len() > STATUS_KEEP {
            self.lines.remove(0);
        }
    }

    /// The texts among the messages that are shown whole (`StatusKind::Text`)
    pub fn whole(&self) -> Vec<String> {
        self.lines.iter().filter(|l| l.kind == StatusKind::Text).map(|l| l.text.clone()).collect()
    }

    /// The message that stays while it is true, or none
    pub fn set_live(&mut self, text: Option<String>) {
        self.live = text.filter(|t| !t.is_empty());
    }

    /// The lines to show at `now`, the oldest first, each with its alpha: those not past their time
    /// (fading over their last `STATUS_FADE` seconds), then the live one. With more than
    /// `STATUS_MAX`, the oldest chat line waits first (a fall is never kept out by chat), then the
    /// oldest line; one kept out shows when there is room, if its time has not run out.
    pub fn shown(&mut self, now: f32) -> Vec<(String, f32)> {
        self.lines.retain(|l| l.until > now);
        let mut keep: Vec<&StatusLine> = self.lines.iter().collect();
        let room = STATUS_MAX - usize::from(self.live.is_some());
        while keep.len() > room {
            let out = keep.iter().position(|l| l.kind == StatusKind::Chat).unwrap_or(0);
            keep.remove(out);
        }
        let mut out: Vec<(String, f32)> = keep.iter().map(|l| (l.text.clone(), ((l.until - now) / STATUS_FADE).min(1.0))).collect();
        out.extend(self.live.clone().map(|t| (t, 1.0)));
        out
    }

    /// The lines to show at `now`, the oldest first (see `shown`)
    pub fn lines(&mut self, now: f32) -> Vec<String> {
        self.shown(now).into_iter().map(|(t, _)| t).collect()
    }
}

/// Whether the player's own message joins the stack while a team order's word shows under the
/// crosshair: `order` is the message that order set and its end. That message is not said twice
/// (the word says it); any other, before or after it, is.
pub fn says_beside_order(said: &str, said_until: f32, order: Option<(&str, f32)>) -> bool {
    !order.is_some_and(|(t, until)| t == said && (until - said_until).abs() < 1e-3)
}

/// How wide a message at the top centre may be, in units: centred on the area, as far as the
/// nearer of the operator box and the team box less a gap, or (without boxes) the side columns.
/// A wider line is cut at a word.
pub fn status_room(layout: &ModernLayout, boxes: Option<&PanelBoxes>) -> f32 {
    let c = layout.centre();
    match boxes {
        Some(b) => 2.0 * ((c - b.operator[2]).min(b.team[0] - c) - CHIP_GAP),
        None => layout.right() - layout.left() - 2.0 * (MARGIN + 2.0 * COLUMN_HALF + CHIP_GAP),
    }
}

/// What of the modern HUD is drawn: all of it for the player's own view, and only the messages at
/// the top centre while watching another or looking about after a death, so the falls and the chat
/// of a server's game still show
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModernParts {
    Whole,
    MessagesOnly,
}

/// `own`: the view is the player's own body's; `watching`: the player watches another
pub fn modern_parts(own: bool, watching: bool) -> ModernParts {
    if own && !watching { ModernParts::Whole } else { ModernParts::MessagesOnly }
}

/// The words that keep their capitals in a sentence: the go codes and the team's name
const PROPER: [&str; 5] = ["ALPHA", "BRAVO", "CHARLIE", "DELTA", "RAINBOW"];

/// A message in the game's sentence case: "DOOR OPENING" is "Door opening"; a word that is a proper
/// name (the go codes, RAINBOW) keeps its capitals, and so does any word that has lower-case letters (a name)
pub fn sentence_case(text: &str) -> String {
    let mut first = true;
    let words: Vec<String> = text.split(' ').map(|w| {
        let bare = w.trim_matches(|c: char| !c.is_alphanumeric());
        // A word that already has lower-case letters is a name or was written so: it stays
        let out = if PROPER.contains(&bare) || w.chars().any(char::is_lowercase) {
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
    fn the_sniper_line_says_only_hold_fire() {
        assert_eq!(SNIPERS_HOLD_TEXT, "SNIPERS: HOLD FIRE");
    }

    #[test]
    fn the_sniper_line_follows_the_strips_sniper_control_in_play_and_while_observing() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        sim.add_player(crate::demo::player_spawns(1)[0]).unwrap();
        assert!(!Facts::gather(&sim, 0, &[0], None, None).snipers_hold, "no squad, no line");
        let mut squad = Squad::new(None);
        squad.enlist(&mut sim, 0, &[[0.0, 0.0, 0.0]], 1);
        let strip = |sq: &Squad, sim: &Sim| crate::strip::StripFacts::gather(sim, 0, &[0, 1], Some(sq), None).sniper_control;
        let line = |sq: &Squad, sim: &Sim| Facts::gather(sim, 0, &[0, 1], Some(sq), None).snipers_hold;
        assert!(line(&squad, &sim), "on hold at the mission's start: the line");
        assert_eq!(line(&squad, &sim), !strip(&squad, &sim));
        squad.command(&mut sim, 0, crate::sim::squad::Command::TeamSniperControl);
        assert!(!line(&squad, &sim), "snipers cleared: no line");
        assert_eq!(line(&squad, &sim), !strip(&squad, &sim), "after the toggle");
        assert_eq!(squad.observe(&mut sim, 0), Some(0));
        assert_eq!(line(&squad, &sim), !strip(&squad, &sim), "observing");
    }

    #[test]
    fn the_order_box_only_grows_downward_for_the_sniper_line() {
        for (w, h) in WINDOWS {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            let plain = l.panel_boxes(100.0, 80.0, false, 3);
            let mut grown = plain.clone();
            grown.add_sniper_row();
            assert_eq!(grown.team[..3], plain.team[..3], "{w}x{h}: top and sides stay");
            assert!((grown.team[3] - (plain.team[3] + SNIPER_ROW)).abs() < 1e-4);
            assert_eq!(PanelBoxes { team: plain.team, ..grown.clone() }, plain, "{w}x{h}: no other box moves");
            // The line stands one line under the order line, inside the grown box
            for dots in [true, false] {
                let base = sniper_base(dots);
                assert!((base - (order_grid(dots).base + LINE_P)).abs() < 1e-4);
                assert!(base < grown.team[3], "{w}x{h}: inside the box");
            }
        }
    }

    #[test]
    fn the_small_map_sits_on_the_gun_box_left_aligned_and_clear_of_the_others() {
        for (w, h) in WINDOWS.into_iter().chain(SIZE_WINDOWS) {
            for size in hud_sizes() {
                let l = ModernLayout::new(w, h, size, DEFAULT_MAX_ASPECT);
                let ctx = format!("{w}x{h} size {size}");
                let b = l.panel_boxes(100.0, 80.0, false, 3);
                let m = l.small_map_in(&b);
                let corners = [m[0], m[1], m[0] + m[2], m[1] + m[3]];
                assert!((corners[0] - b.weapon[0]).abs() < 1e-3, "{ctx}: left-aligned with the gun box");
                assert!((corners[3] - (b.weapon[1] - BOX_GAP)).abs() < 1e-3, "{ctx}: directly over it");
                assert!((corners[2] - b.weapon[2]).abs() < 1e-3, "{ctx}: as wide as the gun box");
                let full = (b.team[2] - b.team[0]) * 2.0 / 3.0 * 113.0 / 155.0;
                assert!(m[3] <= full + 1e-3, "{ctx}");
                if size == 1.0 {
                    assert!((m[3] - full).abs() < 1e-3, "{ctx}: its full height");
                }
                assert!(m[3] > full / 2.0, "{ctx}: still a map, {}", m[3] / full);
                let all = [("operator", b.operator), ("mission", b.mission), ("order", b.team), ("weapon", b.weapon), ("context", b.context)];
                for (name, o) in all.into_iter().chain(b.others.iter().map(|o| ("another team", *o))) {
                    assert!(!meet(corners, o), "{ctx}: map over {name}");
                }
            }
        }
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
        let c = l.card_clearance(3, None, 3);
        assert!((c.left - (l.left() + MARGIN)).abs() < 1e-3 && (c.right - (l.right() - MARGIN)).abs() < 1e-3);
        assert!((c.top_right - (T2 + 8.0)).abs() < 1e-3, "8 units below the order line");
        assert!((c.bottom_right - (l.other_team(2)[1] - 8.0)).abs() < 1e-3, "8 units above the top of the stack");
        assert!(c.bottom_left < l.rect(Panel::Weapon)[1], "above the picture row");
        assert!(c.top_left > l.rect(Panel::Mission)[1], "below the mission lines");
        // The dev readout pushes the top right down, a line at a time
        assert!((l.card_clearance(0, Some(100.0), 0).top_right - 108.0).abs() < 1e-3);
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
        assert_eq!(Health::of(100.0, 0, false, false), Health::Healthy);
        assert_eq!(Health::of(70.0, 1, false, false), Health::Wounded);
        assert_eq!(Health::of(100.0, 1, false, false), Health::Wounded);
        assert_eq!(Health::of(10.0, 3, false, false), Health::Wounded, "how low his health is does not matter");
        assert_eq!(Health::of(0.0, 3, true, true), Health::Incapacitated);
        assert_eq!(Health::of(0.0, 3, true, false), Health::Dead);
        assert_eq!(Health::of(100.0, 0, true, false), Health::Dead);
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
    fn a_team_at_a_post_or_a_wait_shows_its_go_codes_letter() {
        use crate::plan::RoeSpeed;
        let line = |player: bool, step: &str, action: &str, caption: Option<(&'static str, Option<u8>)>| TeamLine {
            number: 1, player, up: 2, total: 2, step: step.into(), action: action.into(), caption, hold: None,
            mode: RoeMode::Engage, speed: RoeSpeed::Normal, left: 1, at: None,
        };
        let other = |step: &str, action: &str, caption| other_teams(&[line(false, step, action, caption)], &[])[0].state.clone();
        assert_eq!(other("cover", "COVERING", Some(("TEAM_ACTION_COVERING", Some(3)))), "COVERING-D");
        assert_eq!(other("snipe", "SNIPING", Some(("TEAM_ACTION_SNIPING", Some(0)))), "SNIPING-A");
        assert_eq!(other("defend", "DEFENDING", Some(("TEAM_ACTION_DEFENDING", None))), "DEFENDING", "a post with no code");
        assert_eq!(other("wait", "WAIT-D", Some(("TEAM_ACTION_WAITFORD", None))), "WAIT-D");
        assert_eq!(other("hold", "HOLDING", Some(("TEAM_ACTION_COVERING", Some(3)))), "HOLDING", "held by the player");
        // The view's own team, which has its word in the order box
        let own = |step: &str, action: &str, caption| own_code(&[line(true, step, action, caption)]);
        assert_eq!(own("wait", "WAIT-D", Some(("TEAM_ACTION_WAITFORD", None))).as_deref(), Some("WAIT-D"));
        assert_eq!(own("follow", "ASSAULTING", Some(("TEAM_ACTION_WAITFORB", None))).as_deref(), Some("WAIT-B"), "the player leads it to its wait");
        assert_eq!(own("cover", "COVERING", Some(("TEAM_ACTION_COVERING", Some(2)))).as_deref(), Some("COVERING-C"));
        assert_eq!(own("hold", "HOLDING", Some(("TEAM_ACTION_WAITFORD", None))), None);
        assert_eq!(own("move", "ASSAULTING", Some(("TEAM_ACTION_ASSAULTING", None))), None);
    }

    fn test_line(number: u32, player: bool, step: &str, action: &str, caption: Option<(&'static str, Option<u8>)>) -> TeamLine {
        TeamLine {
            number, player, up: 2, total: 2, step: step.into(), action: action.into(), caption, hold: None,
            mode: RoeMode::Engage, speed: crate::plan::RoeSpeed::Normal, left: 1, at: None,
        }
    }

    #[test]
    fn the_speed_word_is_the_planners_and_blank_with_no_team() {
        use crate::plan::RoeSpeed;
        assert_eq!(speed_text(Some(RoeSpeed::Blitz)), "BLITZ");
        assert_eq!(speed_text(Some(RoeSpeed::Normal)), "NORMAL");
        assert_eq!(speed_text(Some(RoeSpeed::Cautious)), "CAUTIOUS");
        assert_eq!(speed_text(None), "");
    }

    #[test]
    fn the_view_teams_speed_follows_the_squads() {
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
        let first = Facts::gather(&sim, 0, &[0], Some(&squad), None).speed;
        assert_eq!(first, speed_text(Some(squad.viewed(0).speed())));
        squad.command(&mut sim, 0, Command::TeamSpeed);
        let f = Facts::gather(&sim, 0, &[0], Some(&squad), None);
        assert_eq!(f.speed, speed_text(Some(squad.viewed(0).speed())));
        assert_ne!(f.speed, first, "the speed command moved it");
        assert_eq!(Facts::gather(&sim, 0, &[0], None, None).speed, "");
    }

    #[test]
    fn another_teams_members_show_their_own_health() {
        let lines = [test_line(0, true, "follow", "ASSAULTING", None), test_line(1, false, "move", "ASSAULTING", None)];
        let healths = vec![(1, vec![Health::Healthy, Health::Wounded, Health::Incapacitated, Health::Dead])];
        let blocks = other_teams(&lines, &healths);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].members, vec![Health::Healthy, Health::Wounded, Health::Incapacitated, Health::Dead]);
        // A team the squad lists no members for has none
        assert!(other_teams(&lines, &[])[0].members.is_empty());
    }

    #[test]
    fn a_team_box_flashes_for_a_second_after_a_member_changes() {
        let lines = [test_line(1, false, "move", "ASSAULTING", None)];
        let mut flashes = crate::strip::Flashes::default();
        let mut blocks = other_teams(&lines, &[(1, vec![Health::Healthy, Health::Healthy])]);
        flash_blocks(&mut blocks, &mut flashes, 10.0);
        assert!(!blocks[0].flash, "first sight is no change");
        let mut blocks = other_teams(&lines, &[(1, vec![Health::Healthy, Health::Wounded])]);
        flash_blocks(&mut blocks, &mut flashes, 10.5);
        assert!(blocks[0].flash, "a member's health changed");
        let mut blocks = other_teams(&lines, &[(1, vec![Health::Healthy, Health::Wounded])]);
        flash_blocks(&mut blocks, &mut flashes, 11.4);
        assert!(blocks[0].flash, "still within the second");
        flash_blocks(&mut blocks, &mut flashes, 11.6);
        assert!(!blocks[0].flash, "off after the second");
    }

    #[test]
    fn plan_complete_shows_the_games_words_unless_the_team_is_held() {
        let key = Some(("TEAM_ACTION_PLANCOMPLETE", None));
        let words = crate::levels::game_text("TEAM_ACTION_PLANCOMPLETE");
        let state = |step: &str, action: &str, caption| other_teams(&[test_line(1, false, step, action, caption)], &[])[0].state.clone();
        if let Some(words) = words {
            assert_eq!(state("waiting", "WAITING", key), words.to_uppercase());
        }
        assert_eq!(state("hold", "HOLDING", key), "HOLDING", "the player's hold comes first");
        assert_eq!(state("waiting", "WAITING", None), "WAITING", "no plan-complete caption: as before");
        assert_eq!(state("move", "ASSAULTING", Some(("TEAM_ACTION_ASSAULTING", None))), "ASSAULTING");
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

    #[test]
    fn a_picture_a_mods_gun_names_as_a_bmp_is_its_rsb() {
        let wpn = "ST_EQP_MP5SD6\r\n\"pw_mp5sd6_inv.bmp\"\r\n\"act_inv_assault.bmp\"\r\n30\r\n";
        assert_eq!(inventory_picture(wpn).as_deref(), Some("pw_mp5sd6_inv.rsb"));
        let named = "\"AKS74U\"\r\n\"LWM_ak74su_inv.BMP\"\r\n\"act_inv_assault.rsb\"\r\n30\r\n";
        assert_eq!(inventory_picture(named).as_deref(), Some("LWM_ak74su_inv.rsb"), "not the slot icon after it");
        assert_eq!(crate::strip::pictures_in(wpn), (Some("pw_mp5sd6_inv".to_string()), Some("act_inv_assault".to_string())));
        assert_eq!(crate::strip::pictures_in(named), (Some("LWM_ak74su_inv".to_string()), Some("act_inv_assault".to_string())));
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
        // The caption's 1.6 units at 1080 (1.8 px/u) is 3 pixels at x1, 2 at x2 (1.92 -> 2) in font pixels
        assert_eq!(track_px(CAP_TRACK, 1.8, 1.0), 3);
        assert_eq!(track_px(CAP_TRACK, 2.4, 2.0), 2);
        // The box names are set tight: role P adds nothing, the caption does
        assert_eq!(track_px(Role::P.track(), 1.8, 1.0), 0);
        let p = pick_for(Role::P, 1.8);
        assert!((text_width("ABCD", Role::P, 1.8, &w5) - (w5(p.font, "ABCD") * p.scale).round() / 1.8).abs() < 1e-4);
        let c = pick_for(Role::Cap, 1.8);
        let want = ((w5(c.font, "ABCD") + (track_px(CAP_TRACK, 1.8, c.scale) * 3) as f32) * c.scale).round() / 1.8;
        assert!((text_width("ABCD", Role::Cap, 1.8, &w5) - want).abs() < 1e-4);
        let want = ((w5(0, "ABCD") + (track_px(Role::P.track(), 1.8, p.scale) * 3) as f32) * p.scale).round() / 1.8;
        assert!((text_width("ABCD", Role::P, 1.8, &w5) - want).abs() < 1e-4);
    }

    #[test]
    fn a_box_rounds_only_the_corners_off_the_window_edges() {
        // The weapon box in the bottom-left corner: only its top-right corner is free
        assert_eq!(free_corners([0.0, 900.0, 374.0, 1080.0], [0.0, 0.0, 1920.0, 1080.0]), [false, true, false, false]);
        // The operator box in the top-left: only its bottom-right
        assert_eq!(free_corners([0.0, 0.0, 374.0, 73.0], [0.0, 0.0, 1920.0, 1080.0]), [false, false, true, false]);
        // A team box stacked on the right: both left corners
        assert_eq!(free_corners([1546.0, 100.0, 1920.0, 174.0], [0.0, 0.0, 1920.0, 1080.0]), [true, false, false, true]);
        // In a wide window the boxes stand on the anchor area's edges, which count as the window's
        assert_eq!(free_corners([200.0, 900.0, 574.0, 1080.0], [200.0, 0.0, 2360.0, 1080.0]), [false, true, false, false]);
    }

    #[test]
    fn a_rounded_outline_keeps_its_box_and_pairs_up() {
        let r = [0.0, 900.0, 374.0, 1080.0];
        let o = rounded_outline(r, [0.0, 10.0, 0.0, 0.0]);
        assert_eq!(o.len(), 4 * (CORNER_STEPS + 1));
        assert!(o.iter().all(|p| p[0] >= -1e-3 && p[0] <= 374.0 + 1e-3 && p[1] >= 900.0 - 1e-3 && p[1] <= 1080.0 + 1e-3));
        // The square corners are the box's own corners; the round one runs from 10 px left of the
        // corner along the top to 10 px down the right side
        assert!(o[..=CORNER_STEPS].iter().all(|p| p[0].abs() < 1e-3 && (p[1] - 900.0).abs() < 1e-3));
        let tr = &o[CORNER_STEPS + 1..2 * (CORNER_STEPS + 1)];
        assert!((tr[0][0] - 364.0).abs() < 1e-3 && (tr[0][1] - 900.0).abs() < 1e-3, "{:?}", tr[0]);
        assert!((tr[CORNER_STEPS][0] - 374.0).abs() < 1e-3 && (tr[CORNER_STEPS][1] - 910.0).abs() < 1e-3, "{:?}", tr[CORNER_STEPS]);
        // An inset outline of the same box has as many points
        assert_eq!(rounded_outline([1.0, 901.0, 373.0, 1079.0], [0.0, 9.0, 0.0, 0.0]).len(), o.len());
        // A radius never passes half the box's short side
        let tiny = rounded_outline([0.0, 0.0, 6.0, 6.0], [10.0; 4]);
        assert!(tiny.iter().all(|p| p[0] >= -1e-3 && p[0] <= 6.0 + 1e-3));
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
        // 2560x1440: the same 374 pixels, so the stock's 156 units
        let l = layout(2560.0, 1440.0, DEFAULT_MAX_ASPECT);
        assert!((l.panel_w() - 156.0).abs() < 1e-3 && (l.panel_w() * l.scale - 374.4).abs() < 0.5);
        // 4K: never narrower than the stock's 156 units
        assert!((layout(3840.0, 2160.0, DEFAULT_MAX_ASPECT).panel_w() - 156.0).abs() < 1e-3);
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
    fn a_missions_text_is_shown_whole_on_more_lines_and_other_messages_are_cut() {
        let width = |t: &str| t.chars().count() as f32;
        let mut s = StatusStack::default();
        s.push_kind("one two three four five", 9.0, 0.0, StatusKind::Text);
        s.push_kind("six seven eight nine ten", 9.0, 0.0, StatusKind::Said);
        assert_eq!(s.whole(), ["one two three four five"]);
        let shown = s.shown(1.0);
        let out: Vec<String> = fit_messages(&shown, &s.whole(), &width, 10.0).into_iter().map(|(t, _)| t).collect();
        assert_eq!(out, ["one two", "three four", "five", "six seven"]);
    }

    #[test]
    fn the_status_lines_stack_at_the_top_centre_newest_last_at_most_three() {
        let mut s = StatusStack::default();
        for (i, t) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            s.push(t, 10.0 + i as f32, i as f32);
        }
        assert_eq!(s.lines(0.0), vec!["c", "d", "e"], "three, the newest last");
        // Each has its own life
        assert_eq!(s.lines(12.5), vec!["d", "e"]);
        // The same message with the same end is not stacked twice
        let mut s = StatusStack::default();
        s.push("A hostage has died", 5.0, 0.0);
        s.push("A hostage has died", 5.0, 0.0);
        assert_eq!(s.lines(0.0).len(), 1);
        assert_eq!(sentence_case("DOOR OPENING"), "Door opening");
        assert_eq!(sentence_case("GO CODE: ALPHA"), "Go code: ALPHA");
        assert_eq!(sentence_case("A hostage was killed by RAINBOW"), "A hostage was killed by RAINBOW");
        assert_eq!(sentence_case("MISSION FAILED"), "Mission failed");
        // A live message sits at the bottom and goes when it is cleared; the three still hold
        let mut s = StatusStack::default();
        for t in ["a", "b", "c", "d"] {
            s.push(t, 99.0, 0.0);
        }
        s.set_live(Some("Mission failed".to_string()));
        assert_eq!(s.lines(0.0), vec!["c", "d", "Mission failed"]);
        s.set_live(None);
        assert_eq!(s.lines(0.0), vec!["b", "c", "d"]);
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

    #[test]
    fn the_mission_box_hangs_under_the_operator_box_on_its_two_edges() {
        for (w, h) in WINDOWS {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            let op = l.panel_boxes(l_name(&l, "Santiago Arnavisca"), 60.0, true, 0).operator;
            let g = l.mission_grid(op[2], 4, 1);
            // The operator box's width, the stock gap under it (as between the other teams' boxes)
            assert_eq!([g.boxed[0], g.boxed[2]], [op[0], op[2]], "{w}x{h}");
            assert!((g.boxed[1] - (op[3] + TEAM_BOX_PITCH - TEAM_H)).abs() < 1e-4);
            // The text's two edges: the box's own pads, where the operator box's figure and name end
            assert!((g.left - (l.left() + PAD)).abs() < 1e-4 && (g.right - (op[2] - PAD)).abs() < 1e-4);
            // Rows 17 apart from a pad under the box's top, the objective a row and a pad further, a pad under it
            assert!((g.rows[0] - (g.boxed[1] + PAD + CAP_L)).abs() < 1e-4);
            assert!(g.rows.windows(2).all(|r| (r[1] - r[0] - MISSION_PITCH).abs() < 1e-4) && g.rows.len() == 4);
            assert!((g.objective[0] - (g.rows[3] + MISSION_PITCH + PAD)).abs() < 1e-4 && g.objective.len() == 1);
            assert!((g.boxed[3] - (g.objective[0] + PAD)).abs() < 1e-4);
        }
        // No objective: the box ends a pad under the last row
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let g = l.mission_grid(208.0, 3, 0);
        assert!(g.objective.is_empty() && (g.boxed[3] - (g.rows[2] + PAD)).abs() < 1e-4);
        // At 1080: the box's inner edges are 14 and 360 pixels in
        let g = l.mission_grid(208.0, 3, 1);
        assert_eq!([(g.left * l.scale).round(), (g.right * l.scale).round()], [14.0, 360.0]);
    }

    #[test]
    fn the_mission_box_never_meets_another_box() {
        for (w, h) in WINDOWS {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            let b = l.panel_boxes(l_name(&l, "Kazimiera Rakuzanka"), 60.0, true, 3);
            // The tallest the box gets: every row and a two-line objective; the default box is that one
            let g = l.mission_grid(b.operator[2], MISSION_ROWS, OBJECTIVE_LINES);
            assert_eq!(b.mission, g.boxed);
            for (n, o) in [("team", b.team), ("weapon", b.weapon), ("context", b.context)].into_iter().chain(b.others.iter().map(|o| ("other", *o))) {
                assert!(!meet(g.boxed, o), "the mission box meets {n} at {w}x{h}");
            }
            // The kill feed's start (the lag meter's) and the test card's top left stand under it
            assert!(l.clear_of_top() >= g.boxed[3], "{w}x{h}");
            assert!(l.card_clearance(0, None, 4).top_left >= l.mission_grid(b.operator[2], 4, 1).boxed[3], "{w}x{h}");
        }
    }

    #[test]
    fn the_target_row_goes_last_so_the_rows_above_it_never_move() {
        let lines: Vec<String> = ["TERRORISTS: 19/20", "TIME: 2:23", "TARGET: 80", "KILLS: 0"].map(String::from).to_vec();
        let rows = mission_rows(&lines);
        let labels: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(labels, ["TERRORISTS", "TIME", "KILLS", "TARGET"]);
        assert_eq!(rows[3].1, "80");
        // Without a target the others keep their places
        let lines: Vec<String> = ["TERRORISTS: 19/20", "TIME: 2:23", "KILLS: 0"].map(String::from).to_vec();
        assert_eq!(mission_rows(&lines)[..3], rows[..3]);
    }

    #[test]
    fn the_objective_wraps_at_the_box_in_its_own_size_at_most_two_lines() {
        // Six units a letter
        let w = |t: &str| t.chars().count() as f32 * 6.0;
        assert_eq!(wrap_words("NEUTRALIZE ALL TERRORISTS", &w, 200.0, 2), vec!["NEUTRALIZE ALL TERRORISTS"]);
        assert_eq!(wrap_words("NEUTRALIZE ALL TERRORISTS", &w, 140.0, 2), vec!["NEUTRALIZE ALL", "TERRORISTS"]);
        // Past two lines the second is cut at a whole word
        let long = "SECURE THE BUILDING AND RESCUE ALL OF THE HOSTAGES ALIVE";
        let lines = wrap_words(long, &w, 140.0, 2);
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| w(l) <= 140.0), "{lines:?}");
        assert_eq!(lines[0], "SECURE THE BUILDING AND");
        // A word wider than the room stands alone
        assert_eq!(wrap_words("ANTIDISESTABLISHMENTARIANISM X", &w, 60.0, 2), vec!["ANTIDISESTABLISHMENTARIANISM", "X"]);
        assert!(wrap_words("", &w, 60.0, 2).is_empty());
    }

    #[test]
    fn one_event_said_on_two_channels_is_one_line_to_the_later_end() {
        // The player's own line (2.5 s) and the kill feed's (6 s) for the same friendly fire, the same frame
        let mut s = StatusStack::default();
        s.push("Friendly fire: Daniel Bogart down", 12.5, 10.0);
        s.push_kind("FRIENDLY FIRE: DANIEL BOGART DOWN", 16.0, 10.0, StatusKind::Fall);
        assert_eq!(s.lines(10.0), vec!["Friendly fire: Daniel Bogart down"]);
        // Said again every frame while it lasts: still one line, to 16 s
        for f in 1..60 {
            s.push("Friendly fire: Daniel Bogart down", 12.5, 10.0 + f as f32 / 30.0);
        }
        assert_eq!(s.lines(12.0).len(), 1);
        assert_eq!(s.lines(15.0).len(), 1, "it stays to the feed's end");
        assert!(s.lines(16.0).is_empty());
        // Within half a second it is the same event; words that differ are two messages
        s.push("Friendly fire", 30.0, 20.0);
        s.push_kind("Friendly fire", 30.0 + 0.4, 20.4, StatusKind::Fall);
        s.push("Friendly fire: Daniel Bogart down", 30.0, 20.0);
        assert_eq!(s.lines(21.0).len(), 2);
    }

    #[test]
    fn two_real_events_with_the_same_words_each_show() {
        // The same name falls twice, three seconds apart
        let mut s = StatusStack::default();
        s.push_kind("A terrorist shot Bob", 16.0, 10.0, StatusKind::Fall);
        s.push_kind("A terrorist shot Bob", 19.0, 13.0, StatusKind::Fall);
        assert_eq!(s.lines(13.0), vec!["A terrorist shot Bob", "A terrorist shot Bob"]);
        // Two kills of the player's 1.2 s apart (each said while it lasts)
        let mut s = StatusStack::default();
        for f in 0..30 {
            s.push("KILLED", 11.2, 10.0 + f as f32 / 30.0);
        }
        s.push("KILLED", 12.4, 11.1);
        assert_eq!(s.lines(11.1), vec!["KILLED", "KILLED"]);
    }

    #[test]
    fn a_fall_is_never_kept_out_by_newer_chat_and_the_oldest_chat_waits_first() {
        let mut s = StatusStack::default();
        s.push_kind("A terrorist shot Bob", 16.0, 10.0, StatusKind::Fall);
        s.push_kind("Bob: cover me", 18.0, 10.2, StatusKind::Chat);
        s.push_kind("Ann: moving", 18.3, 10.3, StatusKind::Chat);
        s.push_kind("Eve: on it", 18.4, 10.4, StatusKind::Chat);
        // Three show: the fall and the two newest chat lines; the oldest chat waits
        assert_eq!(s.lines(10.5), vec!["A terrorist shot Bob", "Ann: moving", "Eve: on it"]);
        // More falls: chat waits before any fall does
        s.push_kind("A terrorist shot Ann", 16.6, 10.6, StatusKind::Fall);
        s.push_kind("A terrorist shot Eve", 16.7, 10.7, StatusKind::Fall);
        assert_eq!(s.lines(10.8), vec!["A terrorist shot Bob", "A terrorist shot Ann", "A terrorist shot Eve"]);
        // With nothing but falls, the oldest goes first
        s.push_kind("A terrorist shot Cy", 17.0, 11.0, StatusKind::Fall);
        assert_eq!(s.lines(11.0), vec!["A terrorist shot Ann", "A terrorist shot Eve", "A terrorist shot Cy"]);
        // Chat lines that waited show when the falls end, while their time lasts (the oldest still waits)
        assert_eq!(s.lines(16.8), vec!["Ann: moving", "Eve: on it", "A terrorist shot Cy"]);
    }

    #[test]
    fn a_message_fades_over_its_last_moment() {
        let mut s = StatusStack::default();
        s.push("Door opening", 10.0, 0.0);
        s.set_live(Some("Mission failed".to_string()));
        let at = |s: &mut StatusStack, now: f32| s.shown(now).iter().map(|(_, a)| *a).collect::<Vec<f32>>();
        assert_eq!(at(&mut s, 5.0), vec![1.0, 1.0]);
        assert_eq!(at(&mut s, 10.0 - STATUS_FADE), vec![1.0, 1.0]);
        let half = at(&mut s, 10.0 - STATUS_FADE / 2.0);
        assert!((half[0] - 0.5).abs() < 1e-3 && half[1] == 1.0, "{half:?}");
        assert_eq!(s.shown(10.0), vec![("Mission failed".to_string(), 1.0)], "gone at its end; the live one never fades");
    }

    #[test]
    fn the_players_own_message_is_left_out_only_when_it_is_the_orders() {
        // The order at 10 s set "All hold" to 11.6 s
        let order = Some(("All hold", 11.6));
        assert!(!says_beside_order("All hold", 11.6, order), "the order's own message: the word says it");
        assert!(says_beside_order("Friendly fire: Daniel Bogart down", 13.0, order), "a fall said after the order");
        assert!(says_beside_order("KILLED", 11.4, order), "a short message that ends before the order's");
        assert!(says_beside_order("Door opening", 4.0, None));
    }

    #[test]
    fn every_message_is_fitted_between_the_top_boxes_at_4_3() {
        // P is about 7.4 units a letter at 1080
        let w = |t: &str| t.chars().count() as f32 * 7.4;
        for (wide, high) in [(1440.0, 1080.0), (1024.0, 768.0), (1280.0, 1024.0), (1920.0, 1080.0)] {
            let l = layout(wide, high, DEFAULT_MAX_ASPECT);
            let b = l.panel_boxes(19.0 * 8.0, 60.0, true, 0);
            let room = status_room(&l, Some(&b));
            assert!(room > 150.0, "{wide}x{high}: {room}");
            let chat = format!("Raithat: {}", "hold the stairs and wait for the flash ".repeat(3));
            let line = cut_to_words(&chat, &w, room);
            assert!(w(&line) <= room && line.len() < chat.len(), "{wide}x{high}: {line}");
            // Centred, the cut line stays clear of both boxes
            let block = l.status_block(STATUS_MAX, w(&line)).unwrap();
            assert!(!meet(block, b.operator) && !meet(block, b.team), "{wide}x{high}");
            // Without boxes, it stays inside the side columns
            let bare = status_room(&l, None);
            assert!(bare > 150.0 && bare < l.right() - l.left() - 2.0 * 2.0 * COLUMN_HALF, "{wide}x{high}");
        }
    }

    #[test]
    fn the_messages_still_show_for_a_player_who_is_dead_or_watching() {
        assert_eq!(modern_parts(true, false), ModernParts::Whole);
        assert_eq!(modern_parts(true, true), ModernParts::MessagesOnly, "watching a teammate");
        assert_eq!(modern_parts(false, false), ModernParts::MessagesOnly, "a free look after death");
        assert_eq!(modern_parts(false, true), ModernParts::MessagesOnly);
    }

    #[test]
    fn the_mission_box_holds_at_small_and_large_hud_scales() {
        for scale in [0.5, 0.75, 1.5, 2.0] {
            for (w, h) in WINDOWS {
                let l = ModernLayout::new(w, h, scale, DEFAULT_MAX_ASPECT);
                let b = l.panel_boxes(19.0 * 8.0, 60.0, true, 3);
                let g = l.mission_grid(b.operator[2], MISSION_ROWS, OBJECTIVE_LINES);
                for (n, o) in [("team", b.team), ("weapon", b.weapon), ("context", b.context)].into_iter().chain(b.others.iter().map(|o| ("other", *o))) {
                    assert!(!meet(g.boxed, o), "the mission box meets {n} at {w}x{h} scale {scale}");
                }
                assert!(g.left > g.boxed[0] && g.right < g.boxed[2] && g.boxed[3] < l.units_high(), "{w}x{h} scale {scale}");
            }
        }
    }

    // ---- the HUD's size (`hud_scale`)

    /// The HUD SIZE slider's 21 notches, evenly over the setting's range
    fn hud_sizes() -> Vec<f32> {
        (0..=20).map(|n| HUD_SIZES.0 + (HUD_SIZES.1 - HUD_SIZES.0) * n as f32 / 20.0).collect()
    }

    /// The windows the sizes are checked at: 16:9 small to large, 21:9, and 4:3 and 5:4
    const SIZE_WINDOWS: [(f32, f32); 6] = [(1280.0, 720.0), (1920.0, 1080.0), (2560.0, 1080.0), (3840.0, 2160.0), (1024.0, 768.0), (1280.0, 1024.0)];

    #[test]
    fn the_size_slider_steps_evenly_over_a_range_the_default_is_a_notch_of() {
        let sizes = hud_sizes();
        let step = sizes[1] - sizes[0];
        assert!((step - 0.05).abs() < 1e-6, "a notch is 5% of the default size: {step}");
        assert!(sizes.iter().any(|&v| (v - 1.0).abs() < 1e-6), "the default is on a notch: {sizes:?}");
        // The panels grow by the same pixels each notch: the weapon box's height at 1080
        let heights: Vec<f32> = sizes.iter().map(|&k| WEAPON_H * ModernLayout::new(1920.0, 1080.0, k, DEFAULT_MAX_ASPECT).scale).collect();
        for d in heights.windows(2).map(|p| p[1] - p[0]) {
            assert!((d - heights[1] + heights[0]).abs() < 1e-3, "{heights:?}");
        }
    }

    #[test]
    fn every_box_holds_to_its_corner_inside_the_window_at_every_hud_size() {
        for aspect in [DEFAULT_MAX_ASPECT, 0.0] {
            for (w, h) in SIZE_WINDOWS {
                for size in hud_sizes() {
                    let l = ModernLayout::new(w, h, size, aspect);
                    let ctx = format!("{w}x{h} size {size} aspect {aspect}");
                    let px = |u: f32| u * l.scale;
                    let near = |a: f32, b: f32| (a - b).abs() < 0.5;
                    let b = l.panel_boxes(l_name(&l, "Kazimiera Rakuzanka"), 60.0, true, 3);
                    let mut all = vec![("operator", b.operator), ("team", b.team), ("weapon", b.weapon), ("context", b.context), ("mission", b.mission)];
                    all.extend(b.others.iter().map(|o| ("other", *o)));
                    for (n, r) in &all {
                        assert!(px(r[0]) > -0.5 && px(r[1]) > -0.5 && px(r[2]) < w + 0.5 && px(r[3]) < h + 0.5, "{n} {r:?} is off the window at {ctx}");
                    }
                    for (i, (an, a)) in all.iter().enumerate() {
                        for (bn, c) in &all[i + 1..] {
                            assert!(!meet(*a, *c), "{an} {a:?} meets {bn} {c:?} at {ctx}");
                        }
                    }
                    // Each box on its own corner of the window, in pixels
                    assert!(near(px(b.operator[0]), 0.0) && near(px(b.operator[1]), 0.0), "operator top left at {ctx}");
                    assert!(near(px(b.team[2]), w) && near(px(b.team[1]), 0.0), "team top right at {ctx}");
                    assert!(near(px(b.weapon[0]), 0.0) && near(px(b.weapon[3]), h), "weapon bottom left at {ctx}: {}", px(b.weapon[3]));
                    assert!(near(px(b.others[0][2]), w) && near(px(b.others[0][3]), h), "other teams bottom right at {ctx}: {}", px(b.others[0][3]));
                    assert!(near(px(b.context[3]), h) && near(px(b.context[0] + b.context[2]) / 2.0, px(l.centre())), "context bottom centre at {ctx}");
                    let act = crate::action_bar::modern_geometry_at(l.centre(), l.bottom(), 100.0);
                    assert!(near(px(act.boxed[3]), h) && act.boxed[1] >= b.weapon[1].min(b.others[0][1]) - 1e-3, "action box flush to the bottom at {ctx}");
                    // The boxes are the HUD's size: their units at its pixels to a unit
                    assert!(near(px(b.weapon[3] - b.weapon[1]), WEAPON_H * l.scale) && near(px(b.team[3]), TOP_H * l.scale), "{ctx}");
                }
            }
        }
    }

    #[test]
    fn the_bare_blocks_keep_their_margin_from_every_edge_at_every_hud_size() {
        for aspect in [DEFAULT_MAX_ASPECT, 0.0] {
            for (w, h) in SIZE_WINDOWS {
                for size in hud_sizes() {
                    let l = ModernLayout::new(w, h, size, aspect);
                    let ctx = format!("{w}x{h} size {size} aspect {aspect}");
                    let (m, px) = (MARGIN * l.scale, |u: f32| u * l.scale);
                    let near = |a: f32, b: f32| (a - b).abs() < 0.5;
                    let mut all: Vec<(String, [f32; 4])> = PANELS.iter().map(|&p| (format!("{p:?}"), l.rect(p))).collect();
                    all.extend((0..3).map(|k| (format!("other {k}"), l.other_team(k))));
                    for (n, [x, y, bw, bh]) in &all {
                        assert!(px(*x) > px(l.left()) + m - 0.5 && px(x + bw) < px(l.right()) - m + 0.5 && px(*y) > m - 0.5 && px(y + bh) < h - m + 0.5, "{n} is outside the margin at {ctx}");
                    }
                    for (i, (an, a)) in all.iter().enumerate() {
                        for (bn, c) in &all[i + 1..] {
                            assert!(!meet([a[0], a[1], a[0] + a[2], a[1] + a[3]], [c[0], c[1], c[0] + c[2], c[1] + c[3]]), "{an} meets {bn} at {ctx}");
                        }
                    }
                    let (wp, tm, st, o) = (l.rect(Panel::Weapon), l.rect(Panel::Team), l.rect(Panel::Stance), l.other_team(0));
                    assert!(near(px(wp[0]), px(l.left()) + m) && near(px(wp[1] + wp[3]), h - m), "bottom left at {ctx}: {}", px(wp[1] + wp[3]));
                    assert!(near(px(tm[0] + tm[2]), px(l.right()) - m) && near(px(tm[1]), m), "top right at {ctx}");
                    assert!(near(px(o[0] + o[2]), px(l.right()) - m) && near(px(o[1] + o[3]), h - m), "bottom right at {ctx}");
                    assert!(near(px(st[1] + st[3]), h - m), "bottom centre at {ctx}");
                }
            }
        }
    }

    #[test]
    fn a_waypoint_in_a_view_above_the_classic_strip_holds_to_the_views_own_middle() {
        for size in [0.5, 0.85, 1.0, 1.5] {
            let window = ModernLayout::new(1920.0, 1080.0, size, 1.78);
            // The view of the classic HUD: the strip has the window's last 122 rows
            let l = window.within(1920.0, 958.0);
            assert_eq!(l.scale, window.scale, "words and marker as large as in the whole window");
            // A point right on the crosshair is at the view's middle, not the window's
            match l.waypoint_place(&wp([0.0, 0.0, 1000.0]), 30.0, &[], false) {
                Place::Dot { x, y, .. } => assert!((x * l.scale - 960.0).abs() < 0.1 && (y * l.scale - 479.0).abs() < 0.1, "size {size}: at ({}, {})", x * l.scale, y * l.scale),
                p => panic!("size {size}: {p:?}"),
            }
            // One behind and below: its arrow and words stay in the view
            match l.waypoint_place(&wp([0.0, -900.0, -300.0]), 30.0, &[l.under()], false) {
                Place::Arrow { x, y, .. } => assert!(l.marker_box(x, y, WP_ARROW_SIZE, 30.0, false)[3] * l.scale <= 958.0, "size {size}"),
                p => panic!("size {size}: {p:?}"),
            }
        }
    }

    #[test]
    fn the_waypoint_and_the_caption_hold_to_the_crosshair_at_every_hud_size() {
        for (w, h) in SIZE_WINDOWS {
            for size in hud_sizes() {
                let l = ModernLayout::new(w, h, size, DEFAULT_MAX_ASPECT);
                let ctx = format!("{w}x{h} size {size}");
                // A point ahead and above projects where the 3D view puts it, in pixels
                let f = WaypointFacts { aspect: w / h, ..wp([0.0, 60.0, 600.0]) };
                match l.waypoint_place(&f, 30.0, &[], false) {
                    Place::Dot { x, y, .. } => {
                        let want = h / 2.0 - 60.0 / 600.0 / f.half_tan * h / 2.0;
                        assert!((x * l.scale - w / 2.0).abs() < 0.5 && (y * l.scale - want).abs() < 0.5, "dot at {} {} for {want} at {ctx}", x * l.scale, y * l.scale);
                    }
                    other => panic!("{other:?} at {ctx}"),
                }
                // Straight up behind: the arrow at the top of the ellipse, 0.45 of the window's height over the middle
                match l.waypoint_place(&wp([0.0, 900.0, -300.0]), 30.0, &[], false) {
                    Place::Arrow { y, .. } => assert!((y * l.scale - (h / 2.0 - OVAL_RY * h)).abs() < 0.5, "arrow at {} at {ctx}", y * l.scale),
                    other => panic!("{other:?} at {ctx}"),
                }
                // The caption stands as far under the crosshair as the HUD's size makes it
                assert!((l.caption_y() * l.scale - h / 2.0 - (CAPTION_Y - VIRTUAL_HEIGHT / 2.0) * l.scale).abs() < 0.5, "caption at {ctx}");
            }
        }
    }

    #[test]
    fn the_text_fits_its_box_at_every_hud_size() {
        let dir = std::path::Path::new("data/font");
        if !dir.is_dir() {
            return;
        }
        let fonts: Vec<crate::ui::font::Font> = FONTS.iter().map(|n| crate::ui::font::Font::read(dir, n).unwrap()).collect();
        let width = |i: usize, t: &str| fonts[i].width(t);
        for (w, h) in SIZE_WINDOWS {
            for size in hud_sizes() {
                let l = ModernLayout::new(w, h, size, DEFAULT_MAX_ASPECT);
                let s = l.scale;
                let ctx = format!("{w}x{h} size {size}");
                let tw = |role: Role, t: &str| text_width(t, role, s, &width);
                let cap = |role: Role| pick_for(role, s).cap_px() / s;
                let b = l.panel_boxes(tw(Role::P, "Kazimiera Rakuzanka"), tw(Role::P, "MP5/10 SD"), true, 3);
                // The operator box: the name within it, its two lines between its top and bottom
                assert!(l.name_x() + tw(Role::P, "Kazimiera Rakuzanka") <= b.operator[2] - PAD + 1e-3, "{ctx}");
                assert!(T1P - cap(Role::P) > b.operator[1] && T2P < b.operator[3], "{ctx}");
                // The team boxes' words between their pads
                for t in ["FOLLOWING", "STACKING", "HOLDING", "GREEN TEAM", "ASSAULTING", "INFILTRATING", "OUT OF ACTION"] {
                    assert!(tw(Role::P, t) <= l.panel_w() - 2.0 * PAD, "{t} is {} of {} at {ctx}", tw(Role::P, t), l.panel_w() - 2.0 * PAD);
                }
                // The mission rows: label, a group, the value, inside the box's pads, and the first
                // row's capitals under the box's top
                let g = l.mission_grid(b.operator[2], MISSION_ROWS, OBJECTIVE_LINES);
                for (k, v) in [("TERRORISTS", "100/120"), ("SURRENDERED", "120"), ("HOSTAGES", "2/3  LOST: 1"), ("TIME", "12:34"), ("KILLS", "40"), ("TARGET", "100")] {
                    assert!(tw(Role::L, k) + GROUP + tw(Role::L, v) <= g.right - g.left, "{k} {v} at {ctx}");
                }
                assert!(g.rows[0] - cap(Role::L) > g.boxed[1], "{ctx}");
                // The weapon box: the rounds group in its section, clear of the strip
                let grid = l.weapon_grid(tw(Role::P, "MP5/10 SD"), true);
                let rp = rounds_pick(s, &|i| digit_ink(&fonts[i]));
                let group = (width(rp.font, "30") * rp.scale).round() / s + 4.0 + tw(Role::M, "x 5");
                assert!(group <= (grid.gun_right - PAD) - (l.left() + PAD + STRIP[0] + STRIP_CLEAR), "rounds {group} at {ctx}");
            }
        }
    }

    /// Every row Full can have at once
    fn every_fact() -> crate::perf_panel::Facts {
        use crate::perf_panel::{Facts, Rooms, Sample};
        Facts {
            sample: Some(Sample { fps: 1000.0, avg_ms: 41.0, slowest_ms: 41.0, held_ms: 41.0, draw_ms: 41.0 }), steady: false, cap: Some(59.9), floor: None,
            online: Some(("CONNECTING", 16)), rooms: Some(Rooms { current: vec!["12".into(), "14".into()], drawn: None }), clock: Some(("RECORDING", "62:05".into())),
        }
    }

    #[test]
    fn the_readouts_box_has_the_order_boxs_edges_and_stands_a_box_gap_under_what_is_above_it() {
        use crate::perf_panel::Mode;
        for aspect in [DEFAULT_MAX_ASPECT, 0.0] {
            for (w, h) in SIZE_WINDOWS {
                for size in hud_sizes() {
                    let l = ModernLayout::new(w, h, size, aspect);
                    let ctx = format!("{w}x{h} size {size} aspect {aspect}");
                    let mut b = l.panel_boxes(0.0, 0.0, false, 0);
                    let order = b.team[3];
                    b.add_sniper_row();
                    for below in [order, b.team[3]] {
                        let r = l.readout_box(Mode::Compact, 2, true, below, 0);
                        assert_eq!((r.boxed[0], r.boxed[2]), (b.team[0], b.team[2]), "{ctx}");
                        assert_eq!(r.boxed[1], below + BOX_GAP, "{ctx}");
                        assert_eq!((r.left, r.right), (l.right() - l.panel_w() + PAD, l.right() - PAD), "{ctx}");
                        let first = below + BOX_GAP + PAD + CAP_L;
                        assert_eq!(r.bases, [first, first + MISSION_PITCH], "{ctx}");
                        assert!((r.boxed[3] - r.boxed[1] - (2.0 * PAD + CAP_L + MISSION_PITCH)).abs() < 1e-3, "{ctx}");
                        let full = l.readout_box(Mode::Full, 5, true, below, 0);
                        assert_eq!(full.bases, std::array::from_fn::<f32, 5, _>(|i| first + i as f32 * PITCH), "{ctx}");
                        assert_eq!(l.readout_box(Mode::Fps, 1, true, below, 0).bases, [first], "{ctx}");
                    }
                    assert!(l.readout_box(Mode::Off, 0, true, order, 0).bases.is_empty());
                }
            }
        }
    }

    #[test]
    fn the_readout_ends_above_the_other_teams_boxes_and_full_drops_rows_from_the_end() {
        use crate::perf_panel::{lines, Mode};
        let all = lines(Mode::Full, &every_fact()).len();
        assert_eq!(all, 11);
        for (w, h) in SIZE_WINDOWS.into_iter().chain([(3440.0, 1440.0), (1680.0, 1050.0)]) {
            for size in hud_sizes() {
                let l = ModernLayout::new(w, h, size, DEFAULT_MAX_ASPECT);
                let ctx = format!("{w}x{h} size {size}");
                for panels in [true, false] {
                    let mut b = l.panel_boxes(0.0, 0.0, false, 3);
                    // With panels off the order line's block is the bare one
                    if !panels {
                        let r = l.rect(Panel::Team);
                        b.team = [r[0], r[1], r[0] + r[2], r[1] + r[3]];
                    }
                    b.add_sniper_row();
                    let top = if panels { b.others[2][1] } else { l.other_team(2)[1] };
                    let compact = l.readout_box(Mode::Compact, 2, panels, b.team[3], 3);
                    if l.left() == 0.0 {
                        assert!(compact.boxed[3] <= top - BOX_GAP, "compact {panels} {ctx}");
                    }
                    assert!(compact.bases[1] < top, "compact's text {panels} {ctx}");
                    let sniper = l.readout_box(Mode::Full, 11, panels, b.team[3], 3);
                    assert_eq!(sniper.bases.len(), 11, "all rows with the sniper row, {ctx}");
                    for rows in [9, 11] {
                        let full = l.readout_box(Mode::Full, rows, panels, b.team[3], 3);
                        assert!(full.bases.len() >= 4, "{ctx}");
                        assert!(full.boxed[3] <= top - BOX_GAP || full.bases.len() == 4, "{ctx}");
                        // No more dropped than must be
                        if full.bases.len() < rows {
                            assert!(full.boxed[3] + PITCH > top - BOX_GAP, "{ctx}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_readouts_texts_fit_between_the_pads_at_every_hud_size_with_the_games_fonts() {
        use crate::perf_panel::{lines, pieces, Facts, Mode, Sample};
        let dir = std::path::Path::new("data/font");
        if !dir.is_dir() {
            return;
        }
        let fonts: Vec<crate::ui::font::Font> = FONTS.iter().map(|n| crate::ui::font::Font::read(dir, n).unwrap()).collect();
        let tight = Facts { sample: Some(Sample { fps: 1000.0, avg_ms: 41.0, slowest_ms: 41.0, held_ms: 41.0, draw_ms: 41.0 }), ..every_fact() };
        for (w, h) in SIZE_WINDOWS {
            for size in hud_sizes() {
                let l = ModernLayout::new(w, h, size, DEFAULT_MAX_ASPECT);
                let p = pick_for(Role::L, l.scale);
                let width = |t: &str| fonts[p.font].width(t) * p.scale / l.scale;
                let ctx = format!("{w}x{h} size {size}");
                for mode in [Mode::Fps, Mode::Compact, Mode::Full] {
                    let rows = lines(mode, &tight);
                    let r = l.readout_box(mode, rows.len(), true, TOP_H, 0);
                    let drawn = pieces(&rows, r.left, r.right, GROUP, GROUP, &width);
                    for (row, line) in rows.iter().enumerate() {
                        let mut spans: Vec<(f32, f32, &str)> = drawn.iter().filter(|d| d.row == row).map(|d| (d.x, d.x + width(&d.text), d.text.as_str())).collect();
                        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
                        assert!(spans.first().is_some_and(|s| s.0 >= r.left - 1e-3) && spans.last().is_some_and(|s| s.1 <= r.right + 1e-3), "{mode:?} {line:?} {ctx}: {spans:?} in {} to {}", r.left, r.right);
                        assert!(spans.windows(2).all(|s| s[0].1 <= s[1].0 + 1e-3), "{mode:?} {line:?} overlaps at {ctx}: {spans:?}");
                        // Only the floor's NONE (a level with no floors) may be cut, on the narrowest panel
                        let said: String = spans.iter().map(|s| s.2).collect();
                        let may_be_cut = line.value == "NONE" && line.label == "PLANNING FLOOR" && l.panel_w() < PANEL_W43;
                        assert!(may_be_cut || !said.contains(".."), "{said} at {ctx}");
                    }
                }
            }
        }
    }

    // ---- polish, round 2

    #[test]
    fn boxes_on_and_off_use_one_role_and_tracking_per_line() {
        // One table maps each line to its role; the boxed and the bare drawing both read it
        for line in Line::ALL {
            assert_eq!(line_role(line), Role::P, "{line:?}");
            assert!(line_role(line).tracked());
        }
        for s in [1.0, 1.2, 1.8, 2.4, 3.6] {
            let name = pick_for(line_role(Line::Name), s);
            for line in Line::ALL {
                assert_eq!(pick_for(line_role(line), s), name, "{line:?} at {s}");
                assert_eq!(track_px(Role::P.track(), s, pick_for(line_role(line), s).scale), track_px(Role::P.track(), s, name.scale));
            }
        }
    }

    #[test]
    fn the_order_word_is_centred_in_its_box_with_or_without_dots() {
        // No dots: the word's capitals are centred in the box
        let g = order_grid(false);
        assert!(g.dots.is_none());
        assert!(((g.base - CAP_P / 2.0) - TOP_H / 2.0).abs() <= 0.5, "{g:?}");
        // Dots: the dots row, a gap and the word are one block, centred, the dots above the word
        let g = order_grid(true);
        let dots = g.dots.unwrap();
        let (top, bottom) = (dots - DOT_P / 2.0, g.base);
        assert!(((top + bottom) / 2.0 - TOP_H / 2.0).abs() <= 0.5, "{g:?}");
        assert!(dots + DOT_P / 2.0 < g.base - CAP_P, "the dots stand above the word");
        assert!((g.base - CAP_P - (dots + DOT_P / 2.0) - GAP).abs() < 1e-3);
    }

    #[test]
    fn the_mission_block_rows_are_17_apart_and_the_objective_clears_the_bottom() {
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        for (rows, obj) in [(5, 2), (3, 1), (4, 2)] {
            let g = l.mission_grid(208.0, rows, obj);
            assert!(g.rows.windows(2).all(|r| (r[1] - r[0] - 17.0).abs() < 1e-4), "{:?}", g.rows);
            // A pad of space between the last row's baseline and the objective's capitals, more than the rows have
            let gap = g.objective[0] - CAP_L - g.rows[rows - 1];
            assert!(gap >= PAD + (17.0 - CAP_L) - 1e-3, "{gap}");
            // The objective's last baseline and the box's bottom edge: a pad
            assert!((g.boxed[3] - (g.objective[obj - 1] + PAD)).abs() < 1e-4);
        }
    }

    /// A font's width that grows with the font: 0.9 of its capital height a letter
    fn wide_by_font(font: usize, t: &str) -> f32 {
        t.chars().count() as f32 * FONT_CAP[font] as f32 * 0.9
    }

    #[test]
    fn a_long_name_steps_down_a_size_then_cuts_at_a_word() {
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0)] {
            let l = layout(w, h, DEFAULT_MAX_ASPECT);
            let name = "Santiago Arnavisca";
            // The room is as far as the box may widen: the centre line
            let room = l.name_room();
            assert!((l.name_x() + room + PAD - l.centre()).abs() < 1e-3);
            let first = pick_for(Role::P, l.scale);
            // The name keeps its pick and the operator box widens for it, under the old rule
            let (p, shown) = fit_tracked(name, l.scale, room, &wide_by_font);
            assert_eq!((p, shown.as_str()), (first, name), "{w}x{h}: keeps its size");
            let name_w = tracked_width(p, &shown, l.scale, &wide_by_font);
            assert!(name_w > l.panel_w() - NAME_IN - PAD, "{w}x{h}: wider than the stock box's room");
            let b = l.panel_boxes(name_w, 0.0, false, 0);
            assert!(b.operator[2] > l.left() + l.panel_w() && (b.operator[2] - (l.name_x() + name_w + PAD)).abs() < 1e-3, "{w}x{h}: the box widens");
            assert!(b.operator[2] <= l.centre() + 1e-3, "{w}x{h}: not past the centre line");
            // A room a little short of the name at its pick: the next smaller pick, the whole name
            let at_first = tracked_width(first, name, l.scale, &wide_by_font);
            let (p, shown) = fit_tracked(name, l.scale, at_first - 2.0, &wide_by_font);
            assert!(p.cap_px() < first.cap_px(), "{w}x{h}: stepped down");
            assert_eq!(shown, name);
            // A room too short even for that: the last whole word that fits, at the smaller pick
            let (p, shown) = fit_tracked(name, l.scale, tracked_width(p, "Santiago", l.scale, &wide_by_font) + 1.0, &wide_by_font);
            assert_eq!(shown, "Santiago", "{w}x{h}");
            assert!(p.cap_px() < first.cap_px());
            // A name that fits keeps its pick
            let (p, shown) = fit_tracked("Ed Price", l.scale, room, &wide_by_font);
            assert_eq!((p, shown.as_str()), (first, "Ed Price"));
        }
    }

    #[test]
    fn boxes_off_kills_sits_one_pitch_under_the_class() {
        let rows = frameless_rows(&["TERRORISTS", "HOSTAGES", "TIME", "KILLS", "TARGET"]);
        // The name's line, the class line one pitch under it, the kills one pitch under that: no group gap
        assert!((rows.bases[3] - (T2 + (T2 - T1))).abs() < 1e-4, "{:?}", rows.bases);
        // The other rows keep their pitch under it, in order, and the objective follows the last
        assert!(rows.bases[0] > rows.bases[3]);
        assert!(rows.bases[0..3].windows(2).all(|r| (r[1] - r[0] - PITCH).abs() < 1e-4) && (rows.bases[4] - rows.bases[2] - PITCH).abs() < 1e-4);
        assert!((rows.objective - (T3 + 5.0 * PITCH)).abs() < 1e-4);
        // Kills alone sits there too; without kills the rows start where they always did
        assert!((frameless_rows(&["KILLS"]).bases[0] - (T2 + PITCH)).abs() < 1e-4);
        assert_eq!(frameless_rows(&["TIME", "TARGET"]).bases, vec![T3, T3 + PITCH]);
    }

    #[test]
    fn the_waypoint_distance_is_at_the_small_label_size() {
        assert_eq!(WP_DIST_ROLE, Role::L);
        assert_eq!((WP_DIST_ALPHA, WP_DIST_OUTLINE_ALPHA), (217, 160));
        // The text clears the dot's ring by 2 units, and an arrow's too
        assert!((dist_top(WP_SIZE) - (WP_SIZE / 2.0 + 2.0)).abs() < 1e-4);
        assert!((dist_top(WP_ARROW_SIZE) - (WP_ARROW_SIZE / 2.0 + 2.0)).abs() < 1e-4);
        // The marker's box ends under the text
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let b = l.marker_box(500.0, 300.0, WP_SIZE, 10.0, false);
        assert!((b[3] - (300.0 + dist_top(WP_SIZE) + CAP_L)).abs() < 1e-4);
    }

    #[test]
    fn a_grenade_in_hand_shows_its_count_at_the_magazine_size() {
        let nade = Carried { name: "FLASHBANG".into(), icon: Some(IconKey::Grenade("FlashBang".into())), count: "3".into(), ..Carried::default() };
        assert!(counts_in_pieces(&nade));
        assert_eq!(pieces_text(&nade), "x 3");
        // The gun's magazines are said in the same role
        assert_eq!(PIECES_ROLE, Role::M);
        let gun = Carried { name: "MP5".into(), count: "30".into(), mags: Some("x 5".into()), mode: Some("AUTO"), ..Carried::default() };
        assert!(!counts_in_pieces(&gun));
        // A gadget with no count says nothing
        assert!(!counts_in_pieces(&Carried { name: "BINOCULARS".into(), ..Carried::default() }));
    }

    #[test]
    fn the_fire_mode_shows_the_same_way_with_boxes_on_and_off() {
        let gun = |low: bool, reloading: bool| Carried { name: "MP5".into(), count: "30".into(), mags: Some("x 5".into()), mode: Some("AUTO"), low, reloading, ..Carried::default() };
        // With the bullets' art: bullets only, never the word, in both styles (both read these)
        assert_eq!(fire_bullets(&gun(false, false)), Some("AUTO"));
        assert_eq!(mode_word(&gun(false, false), true), None);
        // Without the art, the word stands in
        assert_eq!(mode_word(&gun(false, false), false), Some(("AUTO", false)));
        // Low says LOW beside the bullets; reloading says no mode word
        assert_eq!(mode_word(&gun(true, false), true), Some(("LOW", true)));
        assert_eq!(mode_word(&gun(false, true), false), None);
        // A grenade has no bullets
        assert_eq!(fire_bullets(&Carried { name: "FLASHBANG".into(), count: "3".into(), ..Carried::default() }), None);
    }

    #[test]
    fn a_gun_on_the_safety_says_so_even_when_its_magazine_is_low() {
        let safe = |low: bool, reloading: bool| Carried { name: "MP5".into(), count: "2".into(), mags: Some("x 5".into()), mode: Some("SAFETY"), low, reloading, ..Carried::default() };
        assert_eq!(mode_word(&safe(true, false), false), Some(("SAFETY", false)));
        assert_eq!(mode_word(&safe(false, false), false), Some(("SAFETY", false)));
        assert_eq!(mode_word(&safe(true, true), false), None);
        // Beside its picture too
        assert_eq!(mode_word(&safe(false, false), true), Some(("SAFETY", false)));
        assert_eq!(mode_word(&safe(true, false), true), Some(("SAFETY", false)));
    }

    #[test]
    fn the_kit_column_shows_four_slots_in_the_strip_order() {
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let g = l.weapon_grid(60.0, true);
        let cells = g.cells.unwrap();
        // Cell height: the box's height less two pads and three gaps, over four
        let h = (WEAPON_H - 2.0 * TEAM_PAD - 3.0 * KIT_GAP) / 4.0;
        for (k, c) in cells.iter().enumerate() {
            assert!(((c[3] - c[1]) - h).abs() < 1e-4, "{c:?}");
            if k > 0 {
                assert!((c[1] - cells[k - 1][3] - KIT_GAP).abs() < 1e-4, "a unit between cells");
            }
            // Inside the column, right of the thin line
            assert!(c[0] > g.line_x.unwrap() && c[2] < g.boxed[2] && c[1] >= g.boxed[1] + TEAM_PAD - 1e-4 && c[3] <= g.boxed[3] - TEAM_PAD + 1e-4);
        }
        assert!((cells[0][1] - (g.boxed[1] + TEAM_PAD)).abs() < 1e-4 && (cells[3][3] - (g.boxed[3] - TEAM_PAD)).abs() < 1e-4);
        // Without a kit there is no column
        assert!(l.weapon_grid(60.0, false).cells.is_none());
    }

    #[test]
    fn the_slot_in_hand_is_full_white_and_the_others_dimmed() {
        let cell = |selected| Some(KitCell { key: IconKey::Gun("pw_mp5".into()), selected, count: None });
        let held = kit_look(&cell(true));
        assert!(held.in_hand);
        assert_eq!((kit_alpha(true), kit_alpha(false)), (255, 110));
        let other = kit_look(&cell(false));
        assert!(!other.in_hand);
        assert_eq!(held.art, other.art, "the same icon, at another alpha");
    }

    #[test]
    fn a_kit_count_keeps_four_units_from_its_icon_even_with_two_digits() {
        let l = layout(1920.0, 1080.0, DEFAULT_MAX_ASPECT);
        let r = l.weapon_grid(60.0, true).cells.unwrap()[2];
        for w in [7.0, 14.0] {
            let a = kit_cell_layout(r, Some(w));
            let (icon_right, count_left) = (a.icon_cx + a.icon_box[0] / 2.0, a.count_right.unwrap() - w);
            assert!(count_left - icon_right >= KIT_COUNT_GAP - 1e-3, "{w}: {}", count_left - icon_right);
            assert!((a.count_right.unwrap() - (r[2] - 3.0)).abs() < 1e-4);
            assert!(a.icon_cx - a.icon_box[0] / 2.0 >= r[0] && a.icon_box[1] <= r[3] - r[1] - 4.0 + 1e-3);
        }
        // No count: the icon is centred across the whole cell
        let a = kit_cell_layout(r, None);
        assert!((a.icon_cx - (r[0] + r[2]) / 2.0).abs() < 1e-4 && a.count_right.is_none());
    }

    #[test]
    fn an_empty_slot_uses_the_empty_icon() {
        let look = kit_look(&None);
        assert_eq!(look.art, KitArt::Empty);
        assert!(!look.in_hand);
        assert_eq!(EMPTY_SLOT_ICON, "act_inv_empty");
    }

    #[test]
    fn a_name_too_long_for_a_box_that_keeps_its_width_gives_its_first_names_initial() {
        let at_most = |n: usize| move |t: &str| t.chars().count() <= n;
        assert_eq!(name_in_box("Ed Price", &at_most(14)).as_deref(), Some("Ed Price"));
        assert_eq!(name_in_box("Santiago Arnavisca", &at_most(14)).as_deref(), Some("S. Arnavisca"));
        assert_eq!(name_in_box("Santiago Arnavisca", &at_most(8)), None);
        assert_eq!(name_in_box("Arnavisca", &at_most(4)), None);
    }

    // A name of one word has no initial to give: it goes a size down before it widens the box
    #[test]
    fn a_name_of_one_word_goes_a_size_down_in_a_box_that_keeps_its_width() {
        let width = |_: usize, t: &str| t.chars().count() as f32 * 8.0;
        for s in [1.0, 1.5, 2.0] {
            let whole = tracked_width(pick_for(Role::P, s), "Arnavisca", s, &width);
            let (pick, shown) = boxed_name("Arnavisca", s, whole - 1.0, &width);
            assert_eq!((pick, shown.as_str()), (fit_tracked("Arnavisca", s, whole - 1.0, &width).0, "Arnavisca"), "{s}");
            assert_eq!(boxed_name("Arnavisca", s, whole, &width), (pick_for(Role::P, s), "Arnavisca".to_string()), "{s}");
        }
        let short = tracked_width(pick_for(Role::P, 1.0), "S. Arnavisca", 1.0, &width);
        assert_eq!(boxed_name("Santiago Arnavisca", 1.0, short, &width), (pick_for(Role::P, 1.0), "S. Arnavisca".to_string()));
    }

    #[test]
    fn the_rules_of_engagement_end_inside_the_operator_box() {
        let dir = std::path::Path::new("data/font");
        if !dir.exists() {
            return;
        }
        let fonts: Vec<crate::ui::font::Font> = FONTS.iter().map(|n| crate::ui::font::Font::read(dir, n).unwrap()).collect();
        let width = |i: usize, t: &str| fonts[i].width(t);
        let line = |l: &ModernLayout, t: &str| text_width(t, line_role(Line::Class), l.scale, &width);
        // A split screen's views: no line is wider than the panels, which are all as wide
        for (w, h, size) in [(3840, 1080, 1.5), (1920, 1080, 1.5), (1920, 540, 1.5), (3840, 2160, 1.1)] {
            let l = ModernLayout::new(w as f32, h as f32, size, 6.0).with_room_for_any_roe(&width);
            for t in ["INFILTRATE NORMAL", "INFILTRATE CAUTIOUS", "ASSAULT NORMAL"] {
                assert!(l.left() + DOT_IN + line(&l, t) + PAD <= l.left() + l.panel_w() + 0.01, "{t} at {w}x{h}");
            }
            let b = l.panel_boxes(0.0, 0.0, false, 1);
            assert!((b.team[2] - b.team[0] - (b.others[0][2] - b.others[0][0])).abs() < 0.01);
            assert!((b.operator[2] - b.weapon[2]).abs() < 0.01, "{w}x{h}");
        }
        // One view alone: the box widens for the line in it, as it does for a long name
        let l = ModernLayout::new(1280.0, 1024.0, 1.0, DEFAULT_MAX_ASPECT);
        let roe = line(&l, "INFILTRATE CAUTIOUS");
        let b = l.panel_boxes(ModernLayout::name_or_roe(10.0, roe), 0.0, false, 0);
        assert!(b.operator[2] + 0.01 >= l.left() + DOT_IN + roe + PAD);
        assert_eq!(ModernLayout::name_or_roe(500.0, roe), 500.0);
    }

    #[test]
    fn a_name_in_the_panels_room_leaves_the_operator_box_as_wide_as_the_panels() {
        for (w, h) in [(3840, 1080), (1920, 1080), (1920, 2160)] {
            let l = ModernLayout::new(w as f32, h as f32, 1.0, 6.0);
            let b = l.panel_boxes(l.name_room_in_panel(), 0.0, false, 0);
            assert!((b.operator[2] - l.left() - l.panel_w()).abs() < 0.01, "{w}x{h}: {:?}", b.operator);
        }
    }
}
