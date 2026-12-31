//! The test run's card, drawn over the frame in its own face (Fira Sans, `card_font`), in mixed
//! case, with the pads' buttons pictured (Kenney's Input Prompts) and the game checks marked with
//! icons (Kenney's UI Pack), both CC0. All three are addon files read at run time from
//! `addons/testcard` (test-runs/README.md says where they come from): without the pictures the
//! buttons are named in key caps and the checks marked in words. It is a tester's overlay, not the
//! game's UI: it never takes the look of the original's menus or of the modern HUD.
//!
//! The card is laid out in window pixels from its design's measures at 1080 lines, scaled by the
//! window's height, the HUD's size and the card's own size setting, so its text is drawn at the
//! window's own size and never scaled up. It is drawn after a picture is taken, so that no
//! screenshot, dump or mark has it.

use std::cell::RefCell;
use std::collections::HashMap;

use rogue_reborn::binds::Input;
use rogue_reborn::card_font::{self, Face, Weight};
use rogue_reborn::hud_layout::HudLayout;
use rogue_reborn::hud_modern::CardClearance;
use rogue_reborn::testrun::{Card, CardLine, Corner, Span, Tone};
use rogue_reborn::testrun_keys::{self, PadLabels};
use crate::opengl::*;

/// The card's sizes (the `testrun_card_size` setting): 100% unless the tester asks for larger
///
/// ours: 100, 125 and 150%, the design's offer; 100% is the owner's default.
pub const SIZES: [f32; 3] = [1.0, 1.25, 1.5];
pub const SIZE_NAMES: [&str; 3] = ["100%", "125%", "150%"];

/// The card's scale for a choice of `SIZES`
pub fn size(choice: usize) -> f32 {
    SIZES.get(choice).copied().unwrap_or(1.0)
}

/// The design's measures, in pixels at 1080 lines
///
/// ours: the approved design's tokens (the card's design, its type and layout tables): a 460 px
/// card with 16 px sides and 12 px top and bottom, a 19 px title, 16 px check lines, 13 px meta,
/// game-check and hint lines, 14 px controls with 22 px button pictures.
mod m {
    pub const WIDTH: f32 = 460.0;
    pub const PAD_X: f32 = 16.0;
    pub const PAD_Y: f32 = 12.0;
    pub const RADIUS: f32 = 6.0;
    pub const TITLE: f32 = 19.0;
    pub const TITLE_LH: f32 = 24.0;
    pub const META: f32 = 13.0;
    pub const META_LH: f32 = 20.0;
    pub const META_GAP: f32 = 8.0;
    pub const CHECK: f32 = 16.0;
    pub const CHECK_LH: f32 = 21.0;
    pub const CHECK_GAP: f32 = 3.0;
    pub const BULLET_IN: f32 = 14.0;
    pub const AUTO: f32 = 13.0;
    pub const AUTO_LH: f32 = 19.0;
    pub const AUTO_GAP: f32 = 16.0;
    pub const ICON: f32 = 11.0;
    pub const LABEL: f32 = 13.0;
    pub const LABEL_LH: f32 = 20.0;
    pub const STATUS: f32 = 15.0;
    pub const STATUS_LH: f32 = 24.0;
    pub const CTRL: f32 = 14.0;
    pub const CTRL_LH: f32 = 28.0;
    pub const GLYPH: f32 = 22.0;
    pub const HINT: f32 = 13.0;
    pub const HINT_LH: f32 = 24.0;
    pub const HINT_GLYPH: f32 = 20.0;
    pub const TAG: f32 = 16.0;
    pub const TAG_ROW: f32 = 28.0;
    pub const TICK: f32 = 12.0;
    pub const CHIP: f32 = 13.0;
    pub const CHIP_H: f32 = 20.0;
    pub const CHIP_PAD: f32 = 6.0;
    pub const CHIP_R: f32 = 4.0;
    pub const NUMBER_W: f32 = 22.0;
    pub const BADGE: f32 = 12.0;
    pub const BADGE_H: f32 = 18.0;
    pub const BADGE_PAD: f32 = 7.0;
    pub const BADGE_GAP: f32 = 6.0;
    pub const FIELD: f32 = 15.0;
    pub const FIELD_H: f32 = 36.0;
    pub const PICK: f32 = 15.0;
    pub const PICK_LH: f32 = 24.0;
    pub const KEY_ROW: f32 = 30.0;
    pub const KEY_H: f32 = 26.0;
    pub const DIVIDER_ABOVE: f32 = 6.0;
    pub const DIVIDER_BELOW: f32 = 8.0;
    /// The modern HUD's margin, and the original HUD's: how far the card stands from the sides,
    /// and from the top and bottom (in that HUD's 640x480 units), below the debug text at the top
    /// right, the kill feed at the top left, and above the status at the bottom left
    pub const SIDE: f32 = 10.0;
    pub const TOP_RIGHT: f32 = 104.0;
    pub const TOP_LEFT: f32 = 130.0;
    pub const BOTTOM_LEFT: f32 = 130.0;
    pub const BOTTOM_RIGHT: f32 = 12.0;
}

/// The design's colours, RGBA
///
/// ours: the approved design's colour tokens, each measured for contrast on a white and a black
/// scene behind the panel.
mod c {
    const fn hex(v: u32, a: f32) -> [f32; 4] {
        [((v >> 16) & 255) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0, a]
    }
    pub const BG: [f32; 4] = hex(0x0D1015, 0.86);
    pub const OUTER: [f32; 4] = [0.0, 0.0, 0.0, 0.45];
    pub const HI: [f32; 4] = hex(0xFFFFFF, 1.0);
    pub const TEXT: [f32; 4] = hex(0xE9ECF1, 1.0);
    pub const MUTED: [f32; 4] = hex(0xA8B1BD, 1.0);
    pub const DIM: [f32; 4] = hex(0x96A0AE, 1.0);
    pub const PASS: [f32; 4] = hex(0x6EDB8F, 1.0);
    pub const FAIL: [f32; 4] = hex(0xFF6B6B, 1.0);
    pub const FAIL_TEXT: [f32; 4] = hex(0xFFB0B0, 1.0);
    pub const ACCENT: [f32; 4] = hex(0xFFC857, 1.0);
    pub const NEW: [f32; 4] = hex(0x63C5FF, 1.0);
    pub const CHANGED: [f32; 4] = hex(0xFFB454, 1.0);
    pub const RECHECK: [f32; 4] = hex(0xC3A6FF, 1.0);
    pub const CHIP_BG: [f32; 4] = hex(0x2A303A, 1.0);
    pub const CHIP_EDGE: [f32; 4] = hex(0x586273, 1.0);
    pub const ON_ACCENT: [f32; 4] = hex(0x14161A, 1.0);
    pub const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
    /// How much white the idle border, the dividers, the focus row and the note's field have
    pub const BORDER: f32 = 0.12;
    pub const DIVIDER: f32 = 0.10;
    pub const FOCUS: f32 = 0.10;
    pub const FOCUS_EDGE: f32 = 0.35;
    pub const FIELD: f32 = 0.055;
    pub const FIELD_EDGE: f32 = 0.18;
    /// A badge's pill and its edge, of its colour
    pub const PILL: f32 = 0.16;
    pub const PILL_EDGE: f32 = 0.47;
}

/// A colour at `a` laid over the panel's own colour first, so that a fill never lets the scene
/// through the panel
fn over(color: [f32; 4], a: f32) -> [f32; 4] {
    let mix = |i: usize| color[i] * a + c::BG[i] * (1.0 - a);
    [mix(0), mix(1), mix(2), c::BG[3]]
}

/// The icons the game checks and the tags are marked with
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Tick,
    Cross,
    Ring,
}

/// What the card draws, in pixels from its top left, y down
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A rounded box: its rectangle (left, top, width, height), its corners' radius, its fill (none
    /// for an outline only), and its edge's colour and width
    Box { r: [f32; 4], radius: f32, fill: Option<[f32; 4]>, edge: Option<([f32; 4], f32)> },
    /// A run of text, its left edge at `x` and its middle at `mid`
    Text { x: f32, mid: f32, weight: Weight, px: f32, color: [f32; 4], text: String },
    /// A pad button's picture, `px` square, its left edge at `x` and its middle at `mid`
    Glyph { x: f32, mid: f32, px: f32, file: &'static str },
    Icon { x: f32, mid: f32, px: f32, icon: Icon, color: [f32; 4] },
}

/// The card laid out: its size in pixels, and what to draw
pub struct Laid {
    pub w: f32,
    pub h: f32,
    pub ops: Vec<Op>,
}

/// How large the card is drawn in a window `win_h` pixels high: pixels to a design pixel
pub fn scale(win_h: f32, hud_scale: f32, card_size: f32) -> f32 {
    win_h.max(1.0) / 1080.0 * hud_scale * card_size
}

/// The picture of a pad's button, in the pad's own printing: its file in `addons/testcard/prompts`, and
/// what follows it in words where the picture alone is not enough (a system button's name, the
/// d-pad's way)
fn glyph(input: Input, pad: PadLabels, pictures: bool) -> Option<(&'static str, String)> {
    use PadLabels::*;
    let file = match (pad, input) {
        (Steam, Input::PadA) => "steam_button_a.png",
        (Steam, Input::PadB) => "steam_button_b.png",
        (Steam, Input::PadX) => "steam_button_x.png",
        (Steam, Input::PadY) => "steam_button_y.png",
        (Steam, Input::PadView) => "controller_button_view.png",
        (Steam, Input::PadMenu) => "controller_button_options.png",
        (Steam, Input::PadDUp | Input::PadDDown) => "steam_dpad_vertical.png",
        (Steam, Input::PadDLeft | Input::PadDRight) => "steam_dpad.png",
        (Steam, Input::PadLb) => "steam_lb.png",
        (Steam, Input::PadRb) => "steam_rb.png",
        (Xbox, Input::PadA) => "xbox_button_a.png",
        (Xbox, Input::PadB) => "xbox_button_b.png",
        (Xbox, Input::PadX) => "xbox_button_x.png",
        (Xbox, Input::PadY) => "xbox_button_y.png",
        (Xbox, Input::PadView) => "xbox_button_view.png",
        (Xbox, Input::PadMenu) => "xbox_button_menu.png",
        (Xbox, Input::PadDUp | Input::PadDDown) => "xbox_dpad_vertical.png",
        (Xbox, Input::PadDLeft | Input::PadDRight) => "xbox_dpad.png",
        (Xbox, Input::PadLb) => "xbox_lb.png",
        (Xbox, Input::PadRb) => "xbox_rb.png",
        (PlayStation, Input::PadA) => "playstation_button_cross.png",
        (PlayStation, Input::PadB) => "playstation_button_circle.png",
        (PlayStation, Input::PadX) => "playstation_button_square.png",
        (PlayStation, Input::PadY) => "playstation_button_triangle.png",
        (PlayStation, Input::PadView) => "playstation5_button_create.png",
        (PlayStation, Input::PadMenu) => "playstation5_button_options.png",
        (PlayStation, Input::PadDUp | Input::PadDDown) => "playstation_dpad_vertical.png",
        (PlayStation, Input::PadDLeft | Input::PadDRight) => "playstation_dpad.png",
        (PlayStation, Input::PadLb) => "playstation_trigger_l1.png",
        (PlayStation, Input::PadRb) => "playstation_trigger_r1.png",
        _ => return None,
    };
    if !pictures {
        return None;
    }
    let after = match input {
        Input::PadView | Input::PadMenu => format!(" {}", testrun_keys::pad_name(input, pad)),
        Input::PadDUp => "\u{2191}".to_string(),
        Input::PadDDown => "\u{2193}".to_string(),
        Input::PadDLeft => "\u{2190}".to_string(),
        Input::PadDRight => "\u{2192}".to_string(),
        _ => String::new(),
    };
    Some((file, after))
}

/// The style a run of a line is set in
#[derive(Clone, Copy)]
struct Style<'a> {
    face: &'a Face,
    /// The buttons are pictured (else named in key caps)
    pictures: bool,
    weight: Weight,
    px: f32,
    color: [f32; 4],
    /// A button picture's size
    glyph: f32,
    s: f32,
    pad: PadLabels,
}

/// A piece of a line, as it is measured and set
#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Word(String),
    Space(usize),
    Key(String),
    Pad(Input),
}

fn pieces(line: &CardLine) -> Vec<Piece> {
    let spans = if line.spans.is_empty() { vec![Span::Text(line.text.clone())] } else { line.spans.clone() };
    let mut out = Vec::new();
    for span in spans {
        match span {
            Span::Key(k) => out.push(Piece::Key(k)),
            Span::Pad(i) => out.push(Piece::Pad(i)),
            Span::Text(t) => {
                let mut word = String::new();
                for ch in t.chars() {
                    if ch == ' ' {
                        if !word.is_empty() {
                            out.push(Piece::Word(std::mem::take(&mut word)));
                        }
                        match out.last_mut() {
                            Some(Piece::Space(n)) => *n += 1,
                            _ => out.push(Piece::Space(1)),
                        }
                    } else {
                        word.push(ch);
                    }
                }
                if !word.is_empty() {
                    out.push(Piece::Word(word));
                }
            }
        }
    }
    out
}

fn chip_px(st: &Style<'_>) -> f32 {
    (m::CHIP * st.s).round()
}

fn piece_width(p: &Piece, st: &Style<'_>) -> f32 {
    match p {
        Piece::Word(w) => st.face.width(st.weight, st.px, w),
        Piece::Space(n) => st.face.width(st.weight, st.px, " ") * *n as f32,
        Piece::Key(k) => st.face.width(Weight::Medium, chip_px(st), k) + 2.0 * m::CHIP_PAD * st.s,
        Piece::Pad(i) => match glyph(*i, st.pad, st.pictures) {
            Some((_, after)) => st.glyph + st.face.width(st.weight, st.px, &after),
            None => piece_width(&Piece::Key(testrun_keys::pad_name(*i, st.pad)), st),
        },
    }
}

#[cfg(test)]
fn run_width(run: &[Piece], st: &Style<'_>) -> f32 {
    run.iter().map(|p| piece_width(p, st)).sum()
}

/// The pieces broken into lines no wider than `max`, at their spaces (a word wider than a line
/// stands alone on it)
fn flow(all: &[Piece], st: &Style<'_>, max: f32) -> Vec<Vec<Piece>> {
    let mut lines: Vec<Vec<Piece>> = Vec::new();
    let mut line: Vec<Piece> = Vec::new();
    let mut w = 0.0;
    let mut space: Option<Piece> = None;
    for p in all {
        if let Piece::Space(_) = p {
            if !line.is_empty() {
                space = Some(p.clone());
            }
            continue;
        }
        let pw = piece_width(p, st);
        let sw = space.as_ref().map_or(0.0, |s| piece_width(s, st));
        if !line.is_empty() && w + sw + pw > max {
            lines.push(std::mem::take(&mut line));
            w = 0.0;
        } else if let Some(s) = space.take() {
            line.push(s);
            w += sw;
        }
        space = None;
        line.push(p.clone());
        w += pw;
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// `text` cut to `max` pixels wide with an ellipsis, if it is wider
fn fit(face: &Face, text: &str, weight: Weight, px: f32, max: f32) -> String {
    if face.width(weight, px, text) <= max {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() && face.width(weight, px, &format!("{}\u{2026}", chars.iter().collect::<String>().trim_end())) > max {
        chars.pop();
    }
    format!("{}\u{2026}", chars.iter().collect::<String>().trim_end())
}

/// The end of `text` that fits in `max` pixels
fn tail(face: &Face, text: &str, weight: Weight, px: f32, max: f32) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut from = 0;
    while from < chars.len() && face.width(weight, px, &chars[from..].iter().collect::<String>()) > max {
        from += 1;
    }
    chars[from..].iter().collect()
}

/// Sets a run on a line, its left edge at `x` and its middle at `mid`
fn set(ops: &mut Vec<Op>, run: &[Piece], st: &Style<'_>, mut x: f32, mid: f32) -> f32 {
    for p in run {
        match p {
            Piece::Word(w) => {
                ops.push(Op::Text { x, mid, weight: st.weight, px: st.px, color: st.color, text: w.clone() });
            }
            Piece::Space(_) => {}
            Piece::Key(k) => chip(ops, k, st, x, mid),
            Piece::Pad(i) => match glyph(*i, st.pad, st.pictures) {
                Some((file, after)) => {
                    ops.push(Op::Glyph { x, mid, px: st.glyph, file });
                    if !after.is_empty() {
                        ops.push(Op::Text { x: x + st.glyph, mid, weight: st.weight, px: st.px, color: st.color, text: after });
                    }
                }
                None => chip(ops, &testrun_keys::pad_name(*i, st.pad), st, x, mid),
            },
        }
        x += piece_width(p, st);
    }
    x
}

/// A key's cap: a small rounded box with its name
fn chip(ops: &mut Vec<Op>, name: &str, st: &Style<'_>, x: f32, mid: f32) {
    let w = piece_width(&Piece::Key(name.to_string()), st);
    let h = m::CHIP_H * st.s;
    ops.push(Op::Box { r: [x, mid - h / 2.0, w, h], radius: m::CHIP_R * st.s, fill: Some(over(c::CHIP_BG, 1.0)), edge: Some((over(c::CHIP_EDGE, 1.0), st.s.max(1.0))) });
    ops.push(Op::Text { x: x + m::CHIP_PAD * st.s, mid, weight: Weight::Medium, px: chip_px(st), color: c::HI, text: name.to_string() });
}

/// The colour a tone is set in at a line's right
fn right_color(tone: Tone) -> [f32; 4] {
    match tone {
        Tone::New => c::NEW,
        Tone::Changed | Tone::Warn => c::CHANGED,
        Tone::Recheck => c::RECHECK,
        Tone::CountHi => c::ACCENT,
        Tone::CountBad => c::FAIL,
        Tone::Status => c::TEXT,
        _ => c::MUTED,
    }
}

fn is_badge(tone: Tone) -> bool {
    matches!(tone, Tone::New | Tone::Changed | Tone::Recheck | Tone::Judge)
}

/// The things at a line's right, set from its right edge leftwards; where they begin
#[allow(clippy::too_many_arguments)]
fn set_right(ops: &mut Vec<Op>, right: &[(String, Tone)], s: f32, face: &Face, weight: Weight, px: f32, edge: f32, mid: f32) -> f32 {
    let mut x = edge;
    for (text, tone) in right.iter().rev() {
        let color = right_color(*tone);
        if is_badge(*tone) {
            let bpx = (m::BADGE * s).round();
            let w = face.width(Weight::SemiBold, bpx, text) + 2.0 * m::BADGE_PAD * s;
            let h = m::BADGE_H * s;
            x -= w;
            ops.push(Op::Box { r: [x, mid - h / 2.0, w, h], radius: h / 2.0, fill: Some(over(color, c::PILL)), edge: Some((over(color, c::PILL_EDGE), s.max(1.0))) });
            ops.push(Op::Text { x: x + m::BADGE_PAD * s, mid, weight: Weight::SemiBold, px: bpx, color, text: text.clone() });
        } else {
            let w = face.width(weight, px, text);
            x -= w;
            ops.push(Op::Text { x, mid, weight, px, color, text: text.clone() });
        }
        x -= m::BADGE_GAP * s;
    }
    x
}

fn divider(ops: &mut Vec<Op>, s: f32, left: f32, width: f32, y: &mut f32) {
    *y += m::DIVIDER_ABOVE * s;
    ops.push(Op::Box { r: [left, y.round(), width, s.round().max(1.0)], radius: 0.0, fill: Some(over(c::WHITE, c::DIVIDER)), edge: None });
    *y += m::DIVIDER_BELOW * s;
}

/// What the card is drawn with: its face, and whether the buttons' pictures are there
pub struct Look<'a> {
    pub face: &'a Face,
    pub pictures: bool,
}

impl Look<'static> {
    /// The face and pictures found beside the game
    pub fn here() -> Look<'static> {
        Look { face: card_font::face(), pictures: pictures_here() }
    }
}

/// Lays the card out at `s` pixels to a design pixel, with the face and pictures found here
pub fn lay_out(card: &Card, s: f32) -> Laid {
    lay_out_with(card, s, &Look::here())
}

/// Lays the card out at `s` pixels to a design pixel, with `look`'s face and pictures
pub fn lay_out_with(card: &Card, s: f32, look: &Look) -> Laid {
    let face = look.face;
    let px = |v: f32| (v * s).round();
    let w = (m::WIDTH * s).round();
    let left = m::PAD_X * s;
    let inner = w - 2.0 * left;
    let right = left + inner;
    let pad = card.pad.unwrap_or(PadLabels::Xbox);
    let style = |weight: Weight, size: f32, color: [f32; 4], glyph: f32| Style { face, pictures: look.pictures, weight, px: px(size), color, glyph: px(glyph), s, pad };
    let mut ops: Vec<Op> = Vec::new();
    let mut y = (m::PAD_Y + 2.0) * s;
    let lines = &card.lines;
    // The note's field has a caret only where something can be typed into it: from the keyboard, or
    // on the pad's on-screen keyboard
    let typing = card.pad.is_none() || lines.iter().any(|l| matches!(l.tone, Tone::Keys { .. }));
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        match line.tone {
            Tone::Title => {
                let st = style(Weight::SemiBold, m::TITLE, c::HI, m::HINT_GLYPH);
                let mut rows = flow(&pieces(line), &st, inner);
                if rows.len() > 2 {
                    rows.truncate(2);
                    let text: String = rows[1].iter().map(|p| match p {
                        Piece::Word(w) => w.clone(),
                        Piece::Space(_) => " ".to_string(),
                        Piece::Key(k) => k.clone(),
                        Piece::Pad(i) => testrun_keys::pad_name(*i, pad),
                    }).collect::<String>() + " \u{2026}";
                    rows[1] = vec![Piece::Word(fit(face, &text, st.weight, st.px, inner))];
                }
                for row in rows {
                    set(&mut ops, &row, &st, left, y + m::TITLE_LH * s / 2.0);
                    y += m::TITLE_LH * s;
                }
            }
            Tone::Head => {
                let mid = y + m::META_LH * s / 2.0;
                let st = style(Weight::Medium, m::META, c::MUTED, m::HINT_GLYPH);
                let start = set_right(&mut ops, &line.right, s, face, Weight::Medium, st.px, right, mid);
                // The feature gives way to the badges; its place and level do not
                let room = start - left - if line.right.is_empty() { 0.0 } else { 4.0 * s };
                // The middle dots stand apart, as the design sets them
                let spaced = line.text.replace(" \u{b7} ", "  \u{b7}  ");
                let text = match spaced.split_once("  \u{b7}  ") {
                    Some((what, rest)) => {
                        let rest = format!("  \u{b7}  {rest}");
                        let wrest = face.width(st.weight, st.px, &rest);
                        format!("{}{rest}", fit(face, what, st.weight, st.px, (room - wrest).max(0.0)))
                    }
                    None => fit(face, &spaced, st.weight, st.px, room),
                };
                ops.push(Op::Text { x: left, mid, weight: st.weight, px: st.px, color: st.color, text });
                y += (m::META_LH + m::META_GAP) * s;
            }
            Tone::Check | Tone::Plain => {
                let indent = if line.tone == Tone::Check { m::BULLET_IN * s } else { 0.0 };
                let st = style(Weight::Regular, m::CHECK, c::TEXT, m::HINT_GLYPH);
                for (n, row) in flow(&pieces(line), &st, inner - indent).iter().enumerate() {
                    let mid = y + m::CHECK_LH * s / 2.0;
                    if n == 0 && line.tone == Tone::Check {
                        ops.push(Op::Text { x: left + 2.0 * s, mid, weight: Weight::Regular, px: st.px, color: c::DIM, text: "\u{2022}".to_string() });
                    }
                    set(&mut ops, row, &st, left + indent, mid);
                    y += m::CHECK_LH * s;
                }
                y += m::CHECK_GAP * s;
            }
            Tone::Status | Tone::Warn => {
                let color = if line.tone == Tone::Warn { c::CHANGED } else { c::NEW };
                let st = style(Weight::Medium, m::STATUS, color, m::HINT_GLYPH);
                let mid0 = y + m::STATUS_LH * s / 2.0;
                let start = set_right(&mut ops, &line.right, s, face, Weight::Medium, st.px, right, mid0);
                for row in flow(&pieces(line), &st, start - left) {
                    set(&mut ops, &row, &st, left, y + m::STATUS_LH * s / 2.0);
                    y += m::STATUS_LH * s;
                }
            }
            Tone::Section => {
                let mid = y + m::LABEL_LH * s / 2.0;
                let st = style(Weight::Medium, m::LABEL, c::MUTED, m::HINT_GLYPH);
                set_right(&mut ops, &line.right, s, face, Weight::Medium, st.px, right, mid);
                ops.push(Op::Text { x: left, mid, weight: st.weight, px: st.px, color: st.color, text: line.text.clone() });
                y += m::LABEL_LH * s;
            }
            Tone::Good | Tone::Bad | Tone::Pending => {
                // The game checks together: in two columns when every line fits its column whole
                let mut group = Vec::new();
                while i < lines.len() && matches!(lines[i].tone, Tone::Good | Tone::Bad | Tone::Pending) {
                    group.push(&lines[i]);
                    i += 1;
                }
                i -= 1;
                let apx = px(m::AUTO);
                let ind = m::BULLET_IN * s + 5.0 * s;
                let wid = |ls: &[&CardLine]| ls.iter().map(|l| face.width(Weight::Regular, apx, &l.text)).fold(0.0, f32::max) + ind;
                let half = group.len().div_ceil(2);
                let gap = m::AUTO_GAP * s;
                let two = group.len() >= 3 && wid(&group[..half]) + gap + wid(&group[half..]) <= inner;
                let (rows, cols) = if two { (half, [0.0, wid(&group[..half]) + gap]) } else { (group.len(), [0.0, 0.0]) };
                for (n, l) in group.iter().enumerate() {
                    let (icon, icolor, color) = match l.tone {
                        Tone::Good => (Icon::Tick, c::PASS, c::TEXT),
                        Tone::Bad => (Icon::Cross, c::FAIL, c::FAIL_TEXT),
                        _ => (Icon::Ring, c::DIM, c::MUTED),
                    };
                    let x = left + cols[n / rows];
                    let mid = y + ((n % rows) as f32 + 0.5) * m::AUTO_LH * s;
                    let room = if two { cols[1] - gap - ind } else { inner - ind };
                    if look.pictures {
                        ops.push(Op::Icon { x: x + s, mid, px: px(m::ICON), icon, color: icolor });
                    } else {
                        ops.push(Op::Text { x, mid, weight: Weight::SemiBold, px: apx, color: icolor, text: icon_word(icon).to_string() });
                    }
                    ops.push(Op::Text { x: x + ind, mid, weight: Weight::Regular, px: apx, color, text: fit(face, &l.text, Weight::Regular, apx, room) });
                }
                y += rows as f32 * m::AUTO_LH * s + 2.0 * s;
            }
            Tone::Control | Tone::Hint => {
                let (st, lh) = if line.tone == Tone::Control {
                    (style(Weight::Medium, m::CTRL, c::TEXT, m::GLYPH), m::CTRL_LH)
                } else {
                    (style(Weight::Regular, m::HINT, c::MUTED, m::HINT_GLYPH), m::HINT_LH)
                };
                // One row in the design's face; a wider fallback face wraps it
                for row in flow(&pieces(line), &st, inner) {
                    set(&mut ops, &row, &st, left, y + lh * s / 2.0);
                    y += lh * s;
                }
            }
            Tone::Tag { ticked, cursor } => {
                let rh = m::TAG_ROW * s;
                let mid = y + rh / 2.0;
                if cursor {
                    ops.push(Op::Box { r: [left - 6.0 * s, y + s, inner + 12.0 * s, rh - 2.0 * s], radius: m::CHIP_R * s, fill: Some(over(c::WHITE, c::FOCUS)), edge: Some((over(c::WHITE, c::FOCUS_EDGE), s.max(1.0))) });
                }
                let number = match line.spans.first() {
                    Some(Span::Key(k)) => k.clone(),
                    _ => String::new(),
                };
                let (cw, chh) = (m::NUMBER_W * s, m::CHIP_H * s);
                let npx = px(m::CHIP);
                let (fill, edge, ncolor) = if ticked { (c::ACCENT, None, c::ON_ACCENT) } else { (over(c::CHIP_BG, 1.0), Some((over(c::CHIP_EDGE, 1.0), s.max(1.0))), c::MUTED) };
                ops.push(Op::Box { r: [left, mid - chh / 2.0, cw, chh], radius: m::CHIP_R * s, fill: Some(fill), edge });
                let nw = face.width(Weight::SemiBold, npx, &number);
                ops.push(Op::Text { x: left + (cw - nw) / 2.0, mid, weight: Weight::SemiBold, px: npx, color: ncolor, text: number });
                let (weight, color) = if ticked { (Weight::Medium, c::HI) } else { (Weight::Regular, c::TEXT) };
                ops.push(Op::Text { x: left + cw + 10.0 * s, mid, weight, px: px(m::TAG), color, text: line.text.clone() });
                if ticked {
                    let t = px(m::TICK);
                    if look.pictures {
                        ops.push(Op::Icon { x: right - t, mid, px: t, icon: Icon::Tick, color: c::ACCENT });
                    } else {
                        let word = icon_word(Icon::Tick);
                        let tw = face.width(Weight::SemiBold, t, word);
                        ops.push(Op::Text { x: right - tw, mid, weight: Weight::SemiBold, px: t, color: c::ACCENT, text: word.to_string() });
                    }
                }
                y += rh;
            }
            Tone::Field => {
                let h = m::FIELD_H * s;
                ops.push(Op::Box { r: [left - 2.0 * s, y, inner + 2.0 * s, h], radius: m::CHIP_R * s, fill: Some(over(c::WHITE, c::FIELD)), edge: Some((over(c::WHITE, c::FIELD_EDGE), s.max(1.0))) });
                let fpx = px(m::FIELD);
                let mid = y + h / 2.0;
                let x = left + 8.0 * s;
                if line.text.is_empty() {
                    ops.push(Op::Text { x, mid, weight: Weight::Regular, px: fpx, color: c::DIM, text: "Note (optional)".to_string() });
                    if typing {
                        ops.push(Op::Box { r: [x - 2.0 * s, mid - 9.0 * s, (1.5 * s).max(1.0), 18.0 * s], radius: 0.0, fill: Some(c::ACCENT), edge: None });
                    }
                } else {
                    let shown = tail(face, &line.text, Weight::Regular, fpx, inner - 20.0 * s);
                    let tw = face.width(Weight::Regular, fpx, &shown);
                    ops.push(Op::Text { x, mid, weight: Weight::Regular, px: fpx, color: c::TEXT, text: shown });
                    if typing {
                        ops.push(Op::Box { r: [x + tw + 2.0 * s, mid - 9.0 * s, (1.5 * s).max(1.0), 18.0 * s], radius: 0.0, fill: Some(c::ACCENT), edge: None });
                    }
                }
                y += h;
            }
            Tone::Keys { cursor } => {
                let keys: Vec<String> = line.spans.iter().filter_map(|sp| if let Span::Key(k) = sp { Some(k.clone()) } else { None }).collect();
                let n = keys.len().max(1) as f32;
                let cell = inner / n;
                let h = m::KEY_H * s;
                let mid = y + m::KEY_ROW * s / 2.0;
                let kpx = px(m::CHIP);
                for (k, key) in keys.iter().enumerate() {
                    let x = left + k as f32 * cell;
                    let on = cursor == Some(k);
                    let (fill, edge, color) = if on { (c::ACCENT, None, c::ON_ACCENT) } else { (over(c::CHIP_BG, 1.0), Some((over(c::CHIP_EDGE, 1.0), s.max(1.0))), c::HI) };
                    ops.push(Op::Box { r: [x + 2.0 * s, mid - h / 2.0, cell - 4.0 * s, h], radius: m::CHIP_R * s, fill: Some(fill), edge });
                    let tw = face.width(Weight::Medium, kpx, key);
                    ops.push(Op::Text { x: x + (cell - tw) / 2.0, mid, weight: Weight::Medium, px: kpx, color, text: key.clone() });
                }
                y += m::KEY_ROW * s;
            }
            Tone::Pick { chosen } => {
                let rh = m::PICK_LH * s;
                let mid = y + rh / 2.0;
                if chosen {
                    ops.push(Op::Box { r: [left - 6.0 * s, y + s, inner + 12.0 * s, rh - 2.0 * s], radius: m::CHIP_R * s, fill: Some(over(c::WHITE, c::FOCUS)), edge: Some((over(c::WHITE, c::FOCUS_EDGE), s.max(1.0))) });
                }
                let (weight, color) = if chosen { (Weight::Medium, c::HI) } else { (Weight::Regular, c::TEXT) };
                let ppx = px(m::PICK);
                ops.push(Op::Text { x: left, mid, weight, px: ppx, color, text: fit(face, &line.text, weight, ppx, inner) });
                y += rh;
            }
            Tone::Divider => divider(&mut ops, s, left, inner, &mut y),
            // The right-hand tones stand only at a line's right
            Tone::New | Tone::Changed | Tone::Recheck | Tone::Judge | Tone::Count | Tone::CountHi | Tone::CountBad => {}
        }
        i += 1;
    }
    let h = (y + (m::PAD_Y - 4.0) * s).round();
    // The panel under all of it: a dark line round it for white scenes, its fill, its border
    let mut panel = vec![
        Op::Box { r: [-s.max(1.0), -s.max(1.0), w + 2.0 * s.max(1.0), h + 2.0 * s.max(1.0)], radius: m::RADIUS * s + s.max(1.0), fill: None, edge: Some((c::OUTER, s.max(1.0))) },
        Op::Box { r: [0.0, 0.0, w, h], radius: m::RADIUS * s, fill: Some(c::BG), edge: None },
    ];
    let border = if card.armed { (c::ACCENT, (2.0 * s).round().max(2.0)) } else { (over(c::WHITE, c::BORDER), s.max(1.0)) };
    panel.push(Op::Box { r: [0.0, 0.0, w, h], radius: m::RADIUS * s, fill: None, edge: Some(border) });
    panel.extend(ops);
    Laid { w, h, ops: panel }
}

/// Where the modern HUD's blocks are, for the card to stand clear of them: its clearances in the
/// modern units, and that layout's pixels to a unit
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clear {
    pub clearance: CardClearance,
    pub modern_scale: f32,
}

/// The card's top left in window pixels (y down) for a card `w` by `h` pixels. With the modern
/// HUD's `clear`, it holds to that HUD's margins and stands clear of its blocks; with the
/// original's, to that HUD's place for it. It stays in the window.
pub fn place(layout: &HudLayout, corner: Corner, w: f32, h: f32, clear: Option<&Clear>) -> [f32; 2] {
    let (win_w, win_h) = (layout.left * 2.0 + layout.width, layout.height);
    let [x, y] = match clear {
        Some(Clear { clearance: c, modern_scale: k }) => match corner {
            Corner::TopRight => [c.right * k - w, c.top_right * k],
            Corner::TopLeft => [c.left * k, c.top_left * k],
            Corner::BottomLeft => [c.left * k, c.bottom_left * k - h],
            Corner::BottomRight => [c.right * k - w, c.bottom_right * k - h],
        },
        None => {
            let u = layout.scale;
            let (l, r) = (layout.left + m::SIDE * u, layout.left + layout.width - m::SIDE * u);
            match corner {
                Corner::TopRight => [r - w, m::TOP_RIGHT * u],
                Corner::TopLeft => [l, m::TOP_LEFT * u],
                Corner::BottomLeft => [l, win_h - m::BOTTOM_LEFT * u - h],
                Corner::BottomRight => [r - w, win_h - m::BOTTOM_RIGHT * u - h],
            }
        }
    };
    [x.min(win_w - w).max(0.0).round(), y.min(win_h - h).max(0.0).round()]
}

/// Draws the card over the window's frame, with the HUD's size and the card's own
pub fn draw_card_over(window: &glfw::Window, hud_scale: f32, card_size: f32, card: &Card, clear: Option<&Clear>) {
    let (w, h) = window.get_framebuffer_size();
    let layout = HudLayout::new(w as f32, h as f32, hud_scale);
    let laid = lay_out(card, scale(h as f32, hud_scale, card_size));
    let at = place(&layout, card.corner, laid.w, laid.h, clear);
    draw(w, h, at, &laid);
}

// ---------------------------------------------------------------------------------------------
// Drawing

/// The card's pictures are in its addon folder (`card_font::addon_dir`): `prompts/` (Kenney Input
/// Prompts) and `icons/` (Kenney UI Pack)

fn icon_file(icon: Icon) -> &'static str {
    match icon {
        Icon::Tick => "icons/icon_checkmark.png",
        Icon::Cross => "icons/icon_cross.png",
        Icon::Ring => "icons/icon_outline_circle.png",
    }
}

/// A game check's mark in words, where the icons are not there
fn icon_word(icon: Icon) -> &'static str {
    match icon {
        Icon::Tick => "OK",
        Icon::Cross => "NO",
        Icon::Ring => "..",
    }
}

/// Whether the card's pictures are there (looked at once)
fn pictures_here() -> bool {
    static HERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HERE.get_or_init(|| {
        let dir = card_font::addon_dir();
        let here = dir.join("prompts/steam_button_a.png").exists() && dir.join(icon_file(Icon::Tick)).exists();
        if !here {
            eprintln!("no {}/prompts and icons: the test card names the buttons in words", card_font::ADDON);
        }
        here
    })
}

fn read_picture(file: &str) -> Option<Vec<u8>> {
    std::fs::read(card_font::addon_dir().join(file)).ok()
}

/// A PNG as RGBA: its width, height and pixels
fn decode(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut dec = png_reader::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png_reader::Transformations::EXPAND);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let rgba = match info.color_type {
        png_reader::ColorType::Rgba => buf[..w * h * 4].to_vec(),
        png_reader::ColorType::Rgb => buf.chunks_exact(3).take(w * h).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png_reader::ColorType::GrayscaleAlpha => buf.chunks_exact(2).take(w * h).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png_reader::ColorType::Grayscale => buf.iter().take(w * h).flat_map(|&g| [g, g, g, 255]).collect(),
        _ => return None,
    };
    Some((w, h, rgba))
}

/// A picture resized to `size` pixels square by averaging (each colour weighted by its alpha, so
/// that the clear pixels' colour does not bleed into the edge); `mask` keeps only the alpha, white
fn resized(w: usize, h: usize, rgba: &[u8], size: usize, mask: bool) -> Vec<u8> {
    let size = size.max(1);
    let mut out = vec![0u8; size * size * 4];
    for oy in 0..size {
        for ox in 0..size {
            let (x0, x1) = (ox as f32 * w as f32 / size as f32, (ox + 1) as f32 * w as f32 / size as f32);
            let (y0, y1) = (oy as f32 * h as f32 / size as f32, (oy + 1) as f32 * h as f32 / size as f32);
            let mut acc = [0.0f32; 4];
            let mut area = 0.0;
            for sy in y0.floor() as usize..(y1.ceil() as usize).min(h) {
                for sx in x0.floor() as usize..(x1.ceil() as usize).min(w) {
                    let cover = ((sx as f32 + 1.0).min(x1) - (sx as f32).max(x0)).max(0.0) * ((sy as f32 + 1.0).min(y1) - (sy as f32).max(y0)).max(0.0);
                    let p = &rgba[(sy * w + sx) * 4..][..4];
                    let a = p[3] as f32 / 255.0 * cover;
                    for k in 0..3 {
                        acc[k] += p[k] as f32 * a;
                    }
                    acc[3] += a;
                    area += cover;
                }
            }
            let o = &mut out[(oy * size + ox) * 4..][..4];
            let alpha = if area > 0.0 { acc[3] / area } else { 0.0 };
            for k in 0..3 {
                o[k] = if mask { 255 } else if acc[3] > 0.0 { (acc[k] / acc[3]).round() as u8 } else { 0 };
            }
            o[3] = (alpha * 255.0).round() as u8;
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Tex {
    id: u32,
    w: f32,
    h: f32,
    /// How far down the texture a text's baseline is
    baseline: f32,
}

#[derive(Default)]
struct Art {
    text: HashMap<(Weight, u32, String), Tex>,
    pictures: HashMap<(String, u32), Option<Tex>>,
}

thread_local! {
    static ART: RefCell<Art> = RefCell::new(Art::default());
}

/// ours: the most runs of text kept as textures before they are all let go; a card has about
/// sixty, and a countdown makes a new one a second.
const TEXT_KEPT: usize = 600;

fn upload(w: usize, h: usize, rgba: &[u8]) -> Option<u32> {
    let id = upload_rgba_to_gl(w as u32, h as u32, rgba)?;
    unsafe {
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as i32);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as i32);
    }
    Some(id)
}

fn text_tex(art: &mut Art, weight: Weight, px: f32, text: &str) -> Option<Tex> {
    let key = (weight, px.to_bits(), text.to_string());
    if let Some(t) = art.text.get(&key) {
        return Some(*t);
    }
    if art.text.len() >= TEXT_KEPT {
        for t in art.text.values() {
            unsafe { glDeleteTextures(1, &t.id) };
        }
        art.text.clear();
    }
    let r = card_font::face().raster(weight, px, text)?;
    let rgba: Vec<u8> = r.a.iter().flat_map(|&a| [255, 255, 255, a]).collect();
    let tex = Tex { id: upload(r.w, r.h, &rgba)?, w: r.w as f32, h: r.h as f32, baseline: r.baseline };
    art.text.insert(key, tex);
    Some(tex)
}

fn picture_tex(art: &mut Art, name: &str, size: f32, mask: bool) -> Option<Tex> {
    let n = size.round().max(1.0) as u32;
    *art.pictures.entry((name.to_string(), n)).or_insert_with(|| {
        let (w, h, rgba) = read_picture(name).as_deref().and_then(decode).or_else(|| {
            eprintln!("the card's picture {name} would not read");
            None
        })?;
        let px = resized(w, h, &rgba, n as usize, mask);
        Some(Tex { id: upload(n as usize, n as usize, &px)?, w: n as f32, h: n as f32, baseline: 0.0 })
    })
}

/// A run in the HUD's dot capitals, its baseline at `baseline` (the face's last fallback)
fn caps(text: &str, x: f32, baseline: f32, px: f32, color: [f32; 4]) {
    unsafe {
        glColor4f(color[0], color[1], color[2], color[3]);
        glPushMatrix();
        // The dot glyphs are drawn y up from their foot
        glTranslatef(x, baseline, 0.0);
        glScalef(1.0, -1.0, 1.0);
        for (k, ch) in card_font::face().shown(text).chars().enumerate() {
            crate::hud::draw_glyph(ch.to_ascii_uppercase(), k as f32 * px * 0.8, 0.0, px);
        }
        glPopMatrix();
    }
}

fn quad(tex: Tex, x: f32, y: f32, color: [f32; 4]) {
    unsafe {
        glEnable(GL_TEXTURE_2D);
        glBindTexture(GL_TEXTURE_2D, tex.id);
        glColor4f(color[0], color[1], color[2], color[3]);
        glBegin(GL_QUADS);
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            glTexCoord2f(u, v);
            glVertex3f(x + u * tex.w, y + v * tex.h, 0.0);
        }
        glEnd();
        glDisable(GL_TEXTURE_2D);
    }
}

/// The outline of a rounded rectangle, inset by `inset`, clockwise from its top left corner
fn contour(r: [f32; 4], radius: f32, inset: f32) -> Vec<[f32; 2]> {
    let [x, y, w, h] = r;
    let rad = (radius - inset).max(0.0).min((w / 2.0 - inset).max(0.0)).min((h / 2.0 - inset).max(0.0));
    let (l, t, rr, b) = (x + inset, y + inset, x + w - inset, y + h - inset);
    let corners = [(l + rad, t + rad, 180.0f32), (rr - rad, t + rad, 270.0), (rr - rad, b - rad, 0.0), (l + rad, b - rad, 90.0)];
    let steps = 6;
    let mut out = Vec::new();
    for (cx, cy, start) in corners {
        for k in 0..=steps {
            let a = (start + 90.0 * k as f32 / steps as f32).to_radians();
            out.push([cx + rad * a.cos(), cy + rad * a.sin()]);
        }
    }
    out
}

fn rounded(r: [f32; 4], radius: f32, fill: Option<[f32; 4]>, edge: Option<([f32; 4], f32)>) {
    unsafe {
        if let Some(f) = fill {
            let outline = contour(r, radius, 0.0);
            glColor4f(f[0], f[1], f[2], f[3]);
            glBegin(GL_TRIANGLE_FAN);
            glVertex3f(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0, 0.0);
            for p in outline.iter().chain(outline.first()) {
                glVertex3f(p[0], p[1], 0.0);
            }
            glEnd();
        }
        if let Some((col, width)) = edge {
            let (outer, inner) = (contour(r, radius, 0.0), contour(r, radius, width));
            glColor4f(col[0], col[1], col[2], col[3]);
            glBegin(GL_TRIANGLE_STRIP);
            for k in 0..=outer.len() {
                let k = k % outer.len();
                glVertex3f(outer[k][0], outer[k][1], 0.0);
                glVertex3f(inner[k][0], inner[k][1], 0.0);
            }
            glEnd();
        }
    }
}

fn draw(win_w: i32, win_h: i32, at: [f32; 2], laid: &Laid) {
    unsafe {
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        // Window pixels, y down
        ortho_2d(0.0, win_w.max(1) as f32, win_h.max(1) as f32, 0.0);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        glDisable(GL_DEPTH_TEST);
        glDisable(GL_TEXTURE_2D);
        glDisable(GL_CULL_FACE);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glTranslatef(at[0], at[1], 0.0);
    }
    ART.with(|art| {
        let mut art = art.borrow_mut();
        for op in &laid.ops {
            match op {
                Op::Box { r, radius, fill, edge } => rounded(*r, *radius, *fill, *edge),
                Op::Text { x, mid, weight, px, color, text } => {
                    let (ascent, descent) = card_font::face().metrics(*weight, *px);
                    let baseline = mid + (ascent + descent) / 2.0;
                    match text_tex(&mut art, *weight, *px, text) {
                        Some(t) => quad(t, (x - 1.0).round(), (baseline - t.baseline).round(), *color),
                        None => caps(text, *x, baseline, *px, *color),
                    }
                }
                Op::Glyph { x, mid, px, file } => {
                    if let Some(t) = picture_tex(&mut art, &format!("prompts/{file}"), *px, false) {
                        quad(t, x.round(), (mid - t.h / 2.0).round(), c::WHITE);
                    }
                }
                Op::Icon { x, mid, px, icon, color } => {
                    if let Some(t) = picture_tex(&mut art, icon_file(*icon), *px, true) {
                        quad(t, x.round(), (mid - t.h / 2.0).round(), *color);
                    }
                }
            }
        }
    });
    unsafe {
        glColor4f(1.0, 1.0, 1.0, 1.0);
        glDisable(GL_BLEND);
        glLoadIdentity();
        glEnable(GL_DEPTH_TEST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::hud_modern::ModernLayout;
    use rogue_reborn::testrun::{Entry, List, Run};
    use rogue_reborn::testrun_expect::Check;

    const LIST: &str = r#"
id = "testrun"
feature = "Team commands and plan teams"

[[test]]
id = "cl01"
rev = 1
title = "Flashbang at a shut door: opened, then thrown in"
check = ["{key:team flash} at the shut door: FLASHBANG ROOM, a voice", "Your teammate goes beside the door, opens it, throws", "The flashbang goes deep into the room; then he goes in"]
level = "cl01"
steps = ["wait 1"]

[[test]]
id = "two"
rev = 1
title = "A second card"
check = ["It reads"]
level = "rm05"
steps = ["wait 1"]
"#;

    fn run() -> Run {
        let list = List::parse(LIST).unwrap();
        let queue = vec![Entry { list: "testrun".into(), test: "cl01".into() }, Entry { list: "testrun".into(), test: "two".into() }];
        Run::new(vec![list], queue, 0, "b", 0)
    }

    /// The design's full card: three checks and six game checks
    fn full_card(pad: Option<PadLabels>, armed: bool) -> Card {
        let mut r = run();
        r.ready();
        r.set_pad(pad);
        r.armed = armed;
        r.scene.checks = ["team action 0 flashbang within 4", "bang inside 300 within 14", "room door open after 17", "team inside after 17", "no team hurt", "no stuck"]
            .iter().zip([Check::Pass, Check::Pass, Check::Pending, Check::Pending, Check::Pass, Check::Fail]).map(|(t, c)| (t.to_string(), c)).collect();
        r.card(&[]).unwrap()
    }

    #[test]
    fn the_card_is_460_px_wide_at_1080p_and_grows_with_the_window_and_its_size() {
        let card = full_card(None, false);
        assert_eq!(lay_out(&card, scale(1080.0, 1.0, size(0))).w, 460.0);
        assert_eq!(lay_out(&card, scale(2160.0, 1.0, size(0))).w, 920.0);
        assert_eq!(lay_out(&card, scale(1080.0, 1.0, size(1))).w, 575.0);
        assert_eq!(lay_out(&card, scale(1080.0, 1.0, size(2))).w, 690.0);
        // Its text is set at the window's size, not scaled up
        let texts = |s: f32| lay_out(&card, s).ops.iter().filter_map(|o| if let Op::Text { px, .. } = o { Some(*px) } else { None }).fold(0.0, f32::max);
        assert_eq!((texts(1.0), texts(2.0)), (19.0, 38.0), "the title is the largest");
    }

    /// Each face the card may be drawn in, with the pictures and without: the dot capitals, a game
    /// font (two sizes), and the design face where its addon is
    fn looks() -> Vec<(&'static str, Look<'static>)> {
        let caps: &'static Face = Box::leak(Box::new(Face::Caps));
        let game: &'static Face = Box::leak(Box::new(Face::game(vec![card_font::test_game_font([8, 12], 5), card_font::test_game_font([16, 24], 10)]).unwrap()));
        let mut out = vec![("caps", Look { face: caps, pictures: false }), ("game", Look { face: game, pictures: false }), ("game, pictured", Look { face: game, pictures: true })];
        if let Some(f) = Face::fira(&card_font::addon_dir().join("fonts")) {
            out.push(("fira", Look { face: Box::leak(Box::new(f)), pictures: true }));
        }
        out
    }

    /// Every card the run shows: each phase, with each pad and the keyboard
    fn every_card() -> Vec<(String, Card)> {
        let mut out = Vec::new();
        for pad in [None, Some(PadLabels::Steam), Some(PadLabels::Xbox), Some(PadLabels::PlayStation)] {
            for phase in ["setup", "showing", "armed", "fail", "keys", "note", "summary", "picker"] {
                let mut r = run();
                r.set_pad(pad);
                if phase != "setup" {
                    r.ready();
                    r.preview(phase);
                }
                out.push((format!("{phase} {pad:?}"), r.card(&[]).unwrap()));
            }
            out.push((format!("full {pad:?}"), full_card(pad, true)));
        }
        out
    }

    #[test]
    fn the_full_card_measures_as_designed() {
        for (name, look) in looks() {
            let h = lay_out_with(&full_card(Some(PadLabels::Steam), true), 1.0, &look).h;
            // The design: 307 px high with three checks and six game checks. A fallback face wraps
            // more, and still leaves most of the window to the scene
            if name == "fira" {
                assert!((h - 307.0).abs() <= 16.0, "{name}: {h}");
                let mut r = run();
                r.ready();
                let h = lay_out_with(&r.card(&[]).unwrap(), 1.0, &look).h;
                assert!((h - 218.0).abs() <= 24.0, "{name}: {h}");
            } else {
                assert!(h > 250.0 && h < 0.6 * 1080.0, "{name}: {h}");
            }
            // The six game checks: two columns where they fit whole (the design face), else one
            let laid = lay_out_with(&full_card(None, false), 1.0, &look);
            let xs: std::collections::BTreeSet<i32> = laid.ops.iter().filter_map(|o| match o {
                Op::Icon { x, .. } => Some(*x as i32),
                Op::Text { x, text, .. } if ["OK", "NO", ".."].contains(&text.as_str()) => Some(*x as i32),
                _ => None,
            }).collect();
            assert!(xs.len() == if name == "fira" { 2 } else { xs.len().min(2) } && !xs.is_empty(), "{name}: {xs:?}");
        }
    }

    #[test]
    fn every_card_stays_inside_its_panel_in_every_face() {
        let inner = m::WIDTH - 2.0 * m::PAD_X;
        for (name, look) in looks() {
            for (what, card) in every_card() {
                let laid = lay_out_with(&card, 1.0, &look);
                for o in &laid.ops {
                    let (x, w) = match o {
                        Op::Text { x, weight, px, text, .. } => (*x, look.face.width(*weight, *px, text)),
                        Op::Glyph { x, px, .. } | Op::Icon { x, px, .. } => (*x, *px),
                        Op::Box { .. } => continue,
                    };
                    assert!(x >= m::PAD_X - 6.5 && x + w <= m::PAD_X + inner + 6.5, "{name}, {what}: {o:?} runs past the panel");
                }
                if !look.pictures {
                    assert!(!laid.ops.iter().any(|o| matches!(o, Op::Glyph { .. } | Op::Icon { .. })), "{name}, {what}: no pictures to draw");
                }
                // In the design face every row of controls is one line
                if name == "fira" {
                    for l in card.lines.iter().filter(|l| matches!(l.tone, Tone::Control | Tone::Hint)) {
                        let (size, glyph, weight) = if l.tone == Tone::Control { (m::CTRL, m::GLYPH, Weight::Medium) } else { (m::HINT, m::HINT_GLYPH, Weight::Regular) };
                        let st = Style { face: look.face, pictures: true, weight, px: size, color: c::TEXT, glyph, s: 1.0, pad: card.pad.unwrap_or(PadLabels::Xbox) };
                        let w = run_width(&pieces(l), &st);
                        assert!(w <= inner, "{what}: {:?} is {w} px of {inner}", l.text);
                    }
                }
            }
        }
    }

    #[test]
    fn the_buttons_are_pictured_in_each_pads_printing() {
        let caps: &'static Face = Box::leak(Box::new(Face::Caps));
        let files = |pad, pictures| {
            let laid = lay_out_with(&full_card(Some(pad), true), 1.0, &Look { face: caps, pictures });
            laid.ops.iter().filter_map(|o| if let Op::Glyph { file, .. } = o { Some(*file) } else { None }).collect::<Vec<_>>()
        };
        let steam = files(PadLabels::Steam, true);
        assert!(steam.contains(&"steam_button_a.png") && steam.contains(&"controller_button_options.png"), "{steam:?}");
        let ps = files(PadLabels::PlayStation, true);
        assert!(ps.contains(&"playstation_button_cross.png") && ps.contains(&"playstation5_button_create.png"), "{ps:?}");
        // Without the pictures a button is a key cap with its name, and a game check is marked in words
        let laid = lay_out_with(&full_card(Some(PadLabels::Steam), true), 1.0, &Look { face: caps, pictures: false });
        assert!(files(PadLabels::Steam, false).is_empty() && !laid.ops.iter().any(|o| matches!(o, Op::Icon { .. })));
        let texts: Vec<&str> = laid.ops.iter().filter_map(|o| if let Op::Text { text, .. } = o { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"Options") && texts.contains(&"A") && texts.contains(&"OK") && texts.contains(&"NO"), "{texts:?}");
        // The keyboard's keys are caps with their names, pictures or not
        let laid = lay_out_with(&full_card(None, false), 1.0, &Look { face: caps, pictures: true });
        assert!(laid.ops.iter().any(|o| matches!(o, Op::Text { text, .. } if text == "NumPad 1")), "the check's key");
        assert!(!laid.ops.iter().any(|o| matches!(o, Op::Glyph { .. })));
        // Where the addon is, every picture the card can name is in it, and reads
        let dir = card_font::addon_dir();
        if dir.join("prompts").is_dir() {
            for pad in [PadLabels::Steam, PadLabels::Xbox, PadLabels::PlayStation] {
                for i in [Input::PadA, Input::PadB, Input::PadX, Input::PadY, Input::PadView, Input::PadMenu, Input::PadDUp, Input::PadDLeft, Input::PadLb, Input::PadRb] {
                    let (file, _) = glyph(i, pad, true).unwrap();
                    let (w, h, _) = read_picture(&format!("prompts/{file}")).as_deref().and_then(decode).unwrap_or_else(|| panic!("{file}"));
                    assert!(w >= 64 && h >= 64, "{file}");
                }
            }
            for icon in [Icon::Tick, Icon::Cross, Icon::Ring] {
                assert!(read_picture(icon_file(icon)).as_deref().and_then(decode).is_some());
            }
        }
    }

    #[test]
    fn the_notes_caret_shows_only_where_it_can_be_typed_in() {
        let carets = |pad: Option<PadLabels>, phase: &str| {
            let mut r = run();
            r.set_pad(pad);
            r.ready();
            r.preview(phase);
            lay_out(&r.card(&[]).unwrap(), 1.0).ops.iter().filter(|o| matches!(o, Op::Box { fill: Some(f), edge: None, r, .. } if *f == c::ACCENT && r[3] == 18.0)).count()
        };
        assert_eq!((carets(None, "fail"), carets(Some(PadLabels::Steam), "fail"), carets(Some(PadLabels::Steam), "keys")), (1, 0, 1));
    }

    #[test]
    fn the_armed_card_has_an_accent_border() {
        let edge = |armed| lay_out(&full_card(Some(PadLabels::Xbox), armed), 1.0).ops.iter().find_map(|o| match o {
            Op::Box { fill: None, edge: Some((col, w)), r, .. } if r[0] == 0.0 => Some((*col, *w)),
            _ => None,
        }).unwrap();
        assert_eq!(edge(true), (c::ACCENT, 2.0));
        assert_ne!(edge(false).0, c::ACCENT);
    }

    fn sized(corner: Corner, h: f32) -> (Corner, f32, f32) {
        (corner, m::WIDTH * 0.5, h)
    }

    #[test]
    fn the_card_stays_in_the_window_in_every_corner() {
        for (w, h) in [(640.0, 480.0), (1920.0, 1080.0), (3440.0, 1440.0), (1280.0, 1024.0)] {
            let layout = HudLayout::new(w, h, 1.0);
            let s = scale(h, 1.0, 1.0);
            for corner in [Corner::TopRight, Corner::TopLeft, Corner::BottomRight, Corner::BottomLeft] {
                // The tag panel is the tallest card
                let mut r = run();
                r.ready();
                r.preview("fail");
                let laid = lay_out(&r.card(&[]).unwrap(), s);
                let [x, y] = place(&layout, corner, laid.w, laid.h, None);
                assert!(x >= 0.0 && y >= 0.0 && x + laid.w <= w && y + laid.h <= h, "{corner:?} at {w}x{h}: {x} {y} {} {}", laid.w, laid.h);
            }
        }
    }

    #[test]
    fn the_card_holds_to_its_corner_and_grows_down_or_up() {
        let layout = HudLayout::new(1920.0, 1080.0, 1.0);
        let u = 1080.0 / 480.0;
        let (corner, w, h) = sized(Corner::TopRight, 200.0);
        let [x, y] = place(&layout, corner, w, h, None);
        assert_eq!((x + w, y), ((layout.left + layout.width - m::SIDE * u).round(), (m::TOP_RIGHT * u).round()), "below the original HUD's lines at the top right");
        let [_, y2] = place(&layout, corner, w, 400.0, None);
        assert_eq!(y2, y, "the top edge stays put");
        let [_, yb] = place(&layout, Corner::BottomLeft, w, h, None);
        let [_, yb2] = place(&layout, Corner::BottomLeft, w, 400.0, None);
        assert_eq!(yb + h, yb2 + 400.0, "the bottom edge stays put");
    }

    #[test]
    fn in_the_modern_style_the_card_stands_inside_the_margins_and_clear_of_the_blocks() {
        use rogue_reborn::hud_modern::{MARGIN, Panel, T2};
        for (w, h, aspect) in [(1920.0, 1080.0, 16.0 / 9.0), (2560.0, 1080.0, 16.0 / 9.0), (2560.0, 1080.0, 0.0), (3440.0, 1440.0, 0.0), (1280.0, 1024.0, 16.0 / 9.0), (3840.0, 2160.0, 16.0 / 9.0)] {
            let layout = HudLayout::new(w, h, 1.0);
            let modern = ModernLayout::new(w, h, 1.0, aspect);
            let clear = Clear { clearance: modern.card_clearance(3, None, 3), modern_scale: modern.scale };
            let laid = lay_out(&full_card(None, false), scale(h, 1.0, 1.0));
            for corner in [Corner::TopRight, Corner::TopLeft, Corner::BottomRight, Corner::BottomLeft] {
                let [x, y] = place(&layout, corner, laid.w, laid.h, Some(&clear));
                let k = modern.scale;
                let (l, t, r, b) = (x / k, y / k, (x + laid.w) / k, (y + laid.h) / k);
                let ctx = format!("{corner:?} {w}x{h} aspect {aspect}: {l} {t} {r} {b}");
                // The card stands on whole pixels: half a pixel either way
                let e = 0.5 / k + 1e-3;
                assert!(l >= modern.left() + MARGIN - e && r <= modern.right() - MARGIN + e, "inside the margins: {ctx}");
                match corner {
                    Corner::TopRight => assert!(t >= T2 + 8.0 - e, "8 units below the order line: {ctx}"),
                    Corner::TopLeft => assert!(t >= modern.rect(Panel::Mission)[1] + 3.0 * 13.0 - e, "below the mission lines: {ctx}"),
                    Corner::BottomRight => assert!(b <= modern.other_team(2)[1] - 8.0 + e, "8 units above the stack: {ctx}"),
                    Corner::BottomLeft => assert!(b <= modern.rect(Panel::Weapon)[1] - 8.0 + e, "above the picture row: {ctx}"),
                }
            }
        }
    }

    #[test]
    fn the_card_keeps_out_of_the_scene() {
        // At 1920x1080 and 3440x1440, the full card drawn in the design's face (the design face, or the
        // game-font stand-in of the same metrics) covers less than the design's 7% of the window. The
        // fallback faces (the dot capitals, which are bigger) have no such promise. Whatever the face,
        // the card stays out of the middle third, where the scene is judged. The faces are injected, so
        // the result does not depend on which addons or game fonts the machine has.
        for (w, h) in [(1920.0, 1080.0), (3440.0, 1440.0)] {
            let layout = HudLayout::new(w, h, 1.0);
            let modern = ModernLayout::new(w, h, 1.0, 0.0);
            let clear = Clear { clearance: modern.card_clearance(3, None, 3), modern_scale: modern.scale };
            let card = full_card(Some(PadLabels::Steam), true);
            for (name, look) in looks() {
                let laid = lay_out_with(&card, scale(h, 1.0, 1.0), &look);
                if name != "caps" {
                    assert!(laid.w * laid.h / (w * h) < 0.075, "{name} {w}x{h}: {} of the window", laid.w * laid.h / (w * h));
                }
                for clear in [None, Some(&clear)] {
                    for corner in [Corner::TopRight, Corner::TopLeft, Corner::BottomRight, Corner::BottomLeft] {
                        let [x, y] = place(&layout, corner, laid.w, laid.h, clear);
                        let apart = x + laid.w <= w / 3.0 || x >= 2.0 * w / 3.0 || y + laid.h <= h / 3.0 || y >= 2.0 * h / 3.0;
                        assert!(apart, "{name} {corner:?} {w}x{h} modern {}: {x} {y}", clear.is_some());
                    }
                }
                // At the top right of the modern HUD: on its margin, below its top lines
                let [x, y] = place(&layout, Corner::TopRight, laid.w, laid.h, Some(&clear));
                assert!((w - x - laid.w - rogue_reborn::hud_modern::MARGIN * modern.scale).abs() <= 1.0, "{name} {w}x{h}: {x}");
                assert!((y - (rogue_reborn::hud_modern::T2 + 8.0) * modern.scale).abs() <= 1.0, "{name} {w}x{h}: {y}");
            }
        }
    }

    #[test]
    fn long_text_wraps_by_its_width_and_a_title_stops_at_two_lines() {
        let mut r = run();
        r.lists[0].tests[0].title = "A title far longer than the card is wide, that goes on and on past the second line of the card, and on, and on again to a third line".to_string();
        r.lists[0].tests[0].check = vec!["A check line far longer than the card is wide, which wraps under its bullet onto a second line".to_string()];
        r.ready();
        let card = r.card(&[]).unwrap();
        for (name, look) in looks() {
            let laid = lay_out_with(&card, 1.0, &look);
            let inner_right = m::WIDTH - m::PAD_X;
            for o in &laid.ops {
                if let Op::Text { x, px, weight, text, .. } = o {
                    assert!(x + look.face.width(*weight, *px, text) <= inner_right + 0.5, "{name}: {text:?} runs past the card");
                }
            }
            let titles: std::collections::BTreeSet<i32> = laid.ops.iter().filter_map(|o| match o {
                Op::Text { weight: Weight::SemiBold, px, mid, .. } if *px == m::TITLE => Some(*mid as i32),
                _ => None,
            }).collect();
            let texts: Vec<&str> = laid.ops.iter().filter_map(|o| if let Op::Text { text, .. } = o { Some(text.as_str()) } else { None }).collect();
            assert!(titles.len() == 2 && texts.iter().any(|t| t.ends_with('\u{2026}')), "{name}: two lines, the second cut: {texts:?}");
        }
    }
}
