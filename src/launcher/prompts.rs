//! The prompts' button pictures: Kenney's input prompts (CC0), kept beside rr in
//! `addons/prompts/kenney/<set>/{Default,Double}/` and read as they are first shown. The set follows the device used
//! last and the pad's family, or the player's choice. A pad set with no picture for an action shows nothing (a pad
//! screen never shows a key); a missing folder or file shows the text keycap instead.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, Color32, Pos2, Rect};

use super::draw::Ink;
use super::focus::Action;
use super::input::{binding, key_text};
use super::pad::Device;
use super::tokens::{LINE, ON_ACCENT, RAISED, TEXT};
pub use crate::pad::detect::{GamepadType, PlayStationModel};

/// A prompt's picture is drawn this tall, in units, for a face button
const PROMPT_H: f32 = 28.0;
/// A face button fills this much of the Default canvas, in pixels
const FACE: f32 = 48.0;
/// The Default canvas's width, in pixels (Double's is twice it)
const CANVAS: f32 = 64.0;
/// The Double pictures are used from this unit up
const DOUBLE_FROM: f32 = 1.5;
/// The text keycap: its height and least width, its text's margin, its corners, in units, and its text's listed size
pub(super) const KEYCAP_H: f32 = 24.0;
const KEYCAP_PAD: f32 = 12.0;
const KEYCAP_RADIUS: f32 = 4.0;
const KEYCAP_TEXT: u32 = 10;
/// The room between the two key pictures of one keys' prompt (Shift R), in units (prompts-sets.png [M]: Z C)
const PAIR_GAP: f32 = 4.0;

/// A set of pictures: one of Kenney's folders
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Set {
    Xbox,
    /// A PS5 pad (and a PlayStation pad of no known model)
    PlayStation,
    /// A PS4 pad: Share and Options
    PlayStation4,
    /// A PS3 pad: Select and Start
    PlayStation3,
    Steam,
    SteamDeck,
    Switch,
    Keys,
}

/// The set for a PlayStation pad's model, where its buttons' names and pictures differ; other sets as `set_for` gives
pub fn set_for_model(choice: Choice, device: Device, pad: Option<GamepadType>, model: Option<PlayStationModel>) -> Set {
    match (set_for(choice, device, pad), model) {
        (Set::PlayStation, Some(PlayStationModel::Ps4)) => Set::PlayStation4,
        (Set::PlayStation, Some(PlayStationModel::Ps3)) => Set::PlayStation3,
        (set, _) => set,
    }
}

/// The player's choice of set (OPTIONS > CONTROLS)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Auto,
    Xbox,
    PlayStation,
    Keys,
}

/// The set the prompts show
pub fn set_for(choice: Choice, device: Device, pad: Option<GamepadType>) -> Set {
    match choice {
        Choice::Xbox => Set::Xbox,
        Choice::PlayStation => Set::PlayStation,
        Choice::Keys => Set::Keys,
        Choice::Auto if device == Device::Keys => Set::Keys,
        Choice::Auto => match pad {
            Some(GamepadType::PlayStation) => Set::PlayStation,
            Some(GamepadType::Switch) => Set::Switch,
            Some(GamepadType::SteamVirtual | GamepadType::SteamController) => Set::Steam,
            Some(GamepadType::SteamDeck) => Set::SteamDeck,
            Some(GamepadType::Xbox | GamepadType::Other) | None => Set::Xbox,
        },
    }
}

/// A pad's control, as the pictures name them
#[derive(Clone, Copy)]
enum Ctl {
    A,
    B,
    X,
    Y,
    Lb,
    Rb,
    Lt,
    Rt,
    Start,
    Back,
    RStick,
    L3,
    R3,
    DPad,
}

/// The pad control an action is on: A and X held show A and X
fn ctl(act: Action) -> Option<Ctl> {
    Some(match act {
        Action::Confirm | Action::Menu => Ctl::A,
        Action::Back => Ctl::B,
        Action::X | Action::GiveAll => Ctl::X,
        Action::Y => Ctl::Y,
        Action::LB => Ctl::Lb,
        Action::RB => Ctl::Rb,
        Action::LT => Ctl::Lt,
        Action::RT => Ctl::Rt,
        Action::Start => Ctl::Start,
        Action::Auto => Ctl::Back,
        Action::Scroll(_) | Action::Turn(_) => Ctl::RStick,
        Action::L3 => Ctl::L3,
        Action::R3 => Ctl::R3,
        Action::Move(_) => Ctl::DPad,
        Action::Help | Action::Watch | Action::Find | Action::Options | Action::Remove => return None,
    })
}

/// An action's button in words as a set's prompts show it: the key on the keyboard, the PlayStation's shapes by name,
/// else the label the pads print (A, B, X, Y)
pub fn word(set: Set, act: Action) -> String {
    if set == Set::Keys {
        let (k, m) = binding(act).keys[0];
        return key_text(k, m);
    }
    if matches!(set, Set::PlayStation | Set::PlayStation4 | Set::PlayStation3) {
        let shape = match act {
            Action::Confirm => Some("Cross"),
            Action::Back => Some("Circle"),
            Action::X => Some("Square"),
            Action::Y => Some("Triangle"),
            _ => None,
        };
        if let Some(w) = shape {
            return w.to_string();
        }
    }
    binding(act).label.to_string()
}

/// The picture of an action in a set (the file's stem), None when the set has none
pub fn file(set: Set, act: Action) -> Option<&'static str> {
    if set == Set::Keys {
        return Some(match act {
            Action::Confirm => "keyboard_enter",
            Action::Back => "keyboard_escape",
            Action::X => "keyboard_r",
            Action::Y => "keyboard_t",
            Action::LB => "keyboard_q",
            Action::RB => "keyboard_e",
            Action::LT => "keyboard_z",
            Action::RT => "keyboard_c",
            Action::Start => "keyboard_f",
            Action::Auto => "keyboard_g",
            Action::Scroll(_) => "mouse_scroll",
            Action::L3 => "keyboard_f9",
            Action::R3 => "keyboard_f5",
            Action::Move(_) => "keyboard_arrows",
            Action::Find => "keyboard_slash_forward",
            Action::Help => "keyboard_f1",
            Action::Watch => "keyboard_v",
            Action::Menu => "keyboard_m",
            Action::Options => "keyboard_o",
            Action::Remove => "keyboard_delete",
            // Shift+R and A / D: two keys, shown on a keycap
            Action::GiveAll => return None,
            Action::Turn(by) if by < 0 => "keyboard_a",
            Action::Turn(_) => "keyboard_d",
        });
    }
    let c = ctl(act)?;
    // A PS4 and a PS3 pad name and draw their Start and Back as their own
    match (set, c) {
        (Set::PlayStation4, Ctl::Start) => return Some("playstation4_button_options"),
        (Set::PlayStation4, Ctl::Back) => return Some("playstation4_button_share"),
        (Set::PlayStation3, Ctl::Start) => return Some("playstation3_button_start"),
        (Set::PlayStation3, Ctl::Back) => return Some("playstation3_button_select"),
        _ => {}
    }
    let table: [&'static str; 14] = match set {
        Set::Xbox => [
            "xbox_button_a", "xbox_button_b", "xbox_button_x", "xbox_button_y", "xbox_lb", "xbox_rb", "xbox_lt", "xbox_rt",
            "xbox_button_menu", "xbox_button_view", "xbox_stick_r", "xbox_ls", "xbox_rs", "xbox_dpad",
        ],
        Set::PlayStation | Set::PlayStation4 | Set::PlayStation3 => [
            "playstation_button_cross", "playstation_button_circle", "playstation_button_square", "playstation_button_triangle",
            "playstation_trigger_l1", "playstation_trigger_r1", "playstation_trigger_l2", "playstation_trigger_r2",
            "playstation5_button_options", "playstation5_button_create", "playstation_stick_r", "playstation_button_l3",
            "playstation_button_r3", "playstation_dpad",
        ],
        // The Steam Controller's right pad has no picture of its click: R3 shows nothing
        Set::Steam => [
            "steam_button_a", "steam_button_b", "steam_button_x", "steam_button_y", "steam_lb", "steam_rb", "steam_lt", "steam_rt",
            "steam_button_start_icon", "steam_button_back_icon", "steam_button_rp", "steam_stick_l_press", "", "steam_dpad",
        ],
        Set::SteamDeck => [
            "steamdeck_button_a", "steamdeck_button_b", "steamdeck_button_x", "steamdeck_button_y", "steamdeck_button_l1",
            "steamdeck_button_r1", "steamdeck_button_l2", "steamdeck_button_r2", "steamdeck_button_options", "steamdeck_button_view",
            "steamdeck_stick_r", "steamdeck_stick_l_press", "steamdeck_stick_r_press", "steamdeck_dpad",
        ],
        // The pad reads the face buttons by their printed letters, so A is the Switch's A
        Set::Switch => [
            "switch_button_a", "switch_button_b", "switch_button_x", "switch_button_y", "switch_button_l", "switch_button_r",
            "switch_button_zl", "switch_button_zr", "switch_button_plus", "switch_button_minus", "switch_stick_r",
            "switch_stick_l_press", "switch_stick_r_press", "switch_dpad",
        ],
        Set::Keys => unreachable!(),
    };
    Some(table[c as usize]).filter(|f| !f.is_empty())
}

/// A picture read: its texture (cropped to its ink) and the width of the canvas it was cut from, in pixels
#[derive(Clone)]
struct Picture {
    tex: egui::TextureHandle,
    canvas: f32,
}

/// The pictures read so far, by set, file and size
pub struct Glyphs {
    root: PathBuf,
    read: HashMap<(Set, &'static str, bool, bool), Option<Picture>>,
}

impl Glyphs {
    /// The pictures under `addons/prompts/kenney`
    pub fn new(addons: &Path) -> Glyphs {
        Glyphs { root: addons.join("prompts").join("kenney"), read: HashMap::new() }
    }

    /// The sets a picture was asked of
    #[cfg(test)]
    pub fn sets_read(&self) -> Vec<Set> {
        self.read.keys().map(|k| k.0).collect()
    }

    /// The folder the pictures are read from
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// An action's picture in a set, cropped to its ink: the `Double` one when `double`
    pub fn texture(&mut self, ctx: &egui::Context, set: Set, act: Action, double: bool) -> Option<egui::TextureHandle> {
        let name = file(set, act)?;
        self.picture(ctx, set, name, double, false).map(|p| p.tex)
    }

    /// A picture by its file, read once; `solid` keeps only its shape, in white, for drawing in another colour
    fn picture(&mut self, ctx: &egui::Context, set: Set, name: &'static str, double: bool, solid: bool) -> Option<Picture> {
        let key = (set, name, double, solid);
        if let Some(p) = self.read.get(&key) {
            return p.clone();
        }
        let path = self.root.join(folder(set)).join(if double { "Double" } else { "Default" }).join(format!("{name}.png"));
        let p = read_rgba(&path).and_then(|(w, h, mut px)| {
            if solid {
                for c in px.chunks_exact_mut(4) {
                    c[..3].fill(255);
                }
            }
            let (x0, y0, cw, ch) = ink_box(w, h, &px)?;
            let mut cut = Vec::with_capacity(cw * ch * 4);
            for y in y0..y0 + ch {
                cut.extend_from_slice(&px[(y * w + x0) * 4..(y * w + x0 + cw) * 4]);
            }
            let img = egui::ColorImage::from_rgba_unmultiplied([cw, ch], &cut);
            let tex = ctx.load_texture(format!("prompt:{set:?}:{name}:{double}:{solid}"), img, egui::TextureOptions::LINEAR);
            Some(Picture { tex, canvas: w as f32 })
        });
        self.read.insert(key, p.clone());
        p
    }
}

/// A PNG as RGBA: width, height, pixels. None when it is missing or not read
fn read_rgba(path: &Path) -> Option<(usize, usize, Vec<u8>)> {
    let file = std::fs::File::open(path).ok()?;
    let mut dec = png_reader::Decoder::new(std::io::BufReader::new(file));
    dec.set_transformations(png_reader::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let n = w * h;
    let px = match info.color_type {
        png_reader::ColorType::Rgba => buf[..n * 4].to_vec(),
        png_reader::ColorType::Rgb => buf.chunks_exact(3).take(n).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png_reader::ColorType::GrayscaleAlpha => buf.chunks_exact(2).take(n).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png_reader::ColorType::Grayscale => buf.iter().take(n).flat_map(|&g| [g, g, g, 255]).collect(),
        png_reader::ColorType::Indexed => return None,
    };
    Some((w, h, px))
}

/// The box round a picture's ink (its pixels that are not clear): x, y, width, height. None when it is all clear
fn ink_box(w: usize, h: usize, px: &[u8]) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if px[(y * w + x) * 4 + 3] != 0 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    (x1 > x0).then(|| (x0, y0, x1 - x0, y1 - y0))
}

/// Draws an action's prompt at `at` (its top left): the picture, else a keycap with the key's name (the keys' set)
/// or `label` (a pad's word). A pad set with no picture for it draws nothing. On an ACCENT button (`on_accent`) the
/// picture is drawn in ON_ACCENT. Returns the width used
pub fn draw(ink: &Ink, g: &mut Glyphs, set: Set, at: Pos2, act: Action, label: &str, on_accent: bool) -> f32 {
    prompt(ink, g, set, at, act, label, on_accent, true)
}

/// The picture of left and right on a set's directional pad or arrow keys
fn sides_file(set: Set) -> &'static str {
    match set {
        Set::Xbox => "xbox_dpad_horizontal",
        Set::PlayStation | Set::PlayStation4 | Set::PlayStation3 => "playstation_dpad_horizontal",
        Set::Steam => "steam_dpad_horizontal",
        Set::SteamDeck => "steamdeck_dpad_horizontal",
        Set::Switch => "switch_dpad_horizontal",
        Set::Keys => "keyboard_arrows_horizontal",
    }
}

/// A prompt to be read from a couch: a face button `high` units tall, its left end and middle at `at`. Left and right for
/// `Action::Move`. Returns the width used; only measured without `paint`
#[allow(clippy::too_many_arguments)]
pub fn tall(ink: &Ink, g: &mut Glyphs, set: Set, at: Pos2, act: Action, high: f32, on_accent: bool, paint: bool) -> f32 {
    let name = if matches!(act, Action::Move(_)) { Some(sides_file(set)) } else { file(set, act) };
    let Some(name) = name else { return 0.0 };
    match g.picture(&ink.cx.ctx, set, name, ink.cx.u * high / PROMPT_H >= DOUBLE_FROM, on_accent) {
        Some(pic) => place_high(ink, &pic, at, high, on_accent, paint),
        None => keycap(ink, Pos2::new(at.x, at.y - KEYCAP_H * ink.cx.u / 2.0), &word(set, act), paint),
    }
}

/// The width `draw` uses for the same prompt, without drawing it
pub fn width(ink: &Ink, g: &mut Glyphs, set: Set, act: Action, label: &str) -> f32 {
    prompt(ink, g, set, Pos2::ZERO, act, label, false, false)
}

/// An action's words as a prompt shows them: a pad button held says so after its words ("All teams (hold)")
pub fn held_words(set: Set, act: Action, words: &str) -> String {
    if held(set, act) { format!("{words} {HOLD_NOTE}") } else { words.to_string() }
}

/// The two key pictures of a keys' prompt that is two keys at once (Shift+R)
fn key_pair(act: Action) -> Option<[&'static str; 2]> {
    match act {
        Action::GiveAll => Some(["keyboard_shift", "keyboard_r"]),
        _ => None,
    }
}

/// Whether an action is a pad button held (its prompt says Hold before the button)
fn held(set: Set, act: Action) -> bool {
    set != Set::Keys && matches!(act, Action::Menu | Action::GiveAll)
}

#[allow(clippy::too_many_arguments)]
fn prompt(ink: &Ink, g: &mut Glyphs, set: Set, at: Pos2, act: Action, label: &str, on_accent: bool, paint: bool) -> f32 {
    // While the pad's pointer shows, LT and RT are the mouse's buttons: no prompt claims them for a page's job
    if set != Set::Keys && matches!(act, Action::LT | Action::RT) && super::mouse::shows(&ink.cx.ctx) {
        return 0.0;
    }
    // A held button shows the button's own picture: the words after it say hold (`held_words`, gear-weapons-kit.png
    // "All teams (hold)")
    if set == Set::Keys {
        if let Some(pair) = key_pair(act) {
            if let Some(w) = pictures(ink, g, set, at, &pair, on_accent, paint) {
                return w;
            }
        }
    }
    button(ink, g, set, at, act, label, on_accent, paint)
}

/// Two key pictures side by side (Shift then R); the width used. None when either is missing (the keycap
/// names both keys)
#[allow(clippy::too_many_arguments)]
fn pictures(ink: &Ink, g: &mut Glyphs, set: Set, at: Pos2, names: &[&'static str; 2], on_accent: bool, paint: bool) -> Option<f32> {
    let u = ink.cx.u;
    let pics: Vec<Picture> = names.iter().map(|n| g.picture(&ink.cx.ctx, set, n, u >= DOUBLE_FROM, on_accent)).collect::<Option<_>>()?;
    let mut x = at.x;
    for (i, pic) in pics.iter().enumerate() {
        if i > 0 {
            x += PAIR_GAP * u;
        }
        x += place(ink, pic, Pos2::new(x, at.y), on_accent, paint);
    }
    Some(x - at.x)
}

/// A picture read, drawn at PROMPT_H for FACE of its CANVAS pixels at `at` (the top of the keycap's band); its width
fn place(ink: &Ink, pic: &Picture, at: Pos2, on_accent: bool, paint: bool) -> f32 {
    let u = ink.cx.u;
    place_high(ink, pic, Pos2::new(at.x, at.y + KEYCAP_H * u / 2.0), PROMPT_H, on_accent, paint)
}

/// The same with a face button `high` units tall, its left end and middle at `at`
fn place_high(ink: &Ink, pic: &Picture, at: Pos2, high: f32, on_accent: bool, paint: bool) -> f32 {
    let scale = high * ink.cx.u / FACE * (CANVAS / pic.canvas);
    let size = pic.tex.resolution_vec2() * scale;
    if paint {
        let r = Rect::from_min_size(Pos2::new(at.x, at.y - size.y / 2.0), size);
        let tint = if on_accent { ON_ACCENT } else { Color32::WHITE };
        ink.cx.p.image(pic.tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
    }
    size.x
}

/// One button's picture (or its keycap) at `at`; the width used
#[allow(clippy::too_many_arguments)]
fn button(ink: &Ink, g: &mut Glyphs, set: Set, at: Pos2, act: Action, label: &str, on_accent: bool, paint: bool) -> f32 {
    let u = ink.cx.u;
    let Some(name) = file(set, act) else {
        // A pad set never shows a key; the keys' set shows the key's name
        return if set == Set::Keys { keycap(ink, at, &keycap_text(set, act, label), paint) } else { 0.0 };
    };
    let Some(pic) = g.picture(&ink.cx.ctx, set, name, u >= DOUBLE_FROM, on_accent) else {
        return keycap(ink, at, &keycap_text(set, act, label), paint);
    };
    // The canvas drawn at PROMPT_H for FACE of its CANVAS pixels: a face button is PROMPT_H tall
    place(ink, &pic, at, on_accent, paint)
}

/// The text keycap: a small box with the key's name in it. Returns its width
pub(super) fn keycap(ink: &Ink, at: Pos2, text: &str, paint: bool) -> f32 {
    let u = ink.cx.u;
    let w = (ink.text_w(KEYCAP_TEXT, text) + KEYCAP_PAD * u).max(KEYCAP_H * u);
    if paint {
        let r = Rect::from_min_size(at, egui::vec2(w, KEYCAP_H * u));
        ink.round(r, KEYCAP_RADIUS, RAISED);
        ink.outline(r, 1.0, LINE);
        ink.say_in(KEYCAP_TEXT, r, Align::Center, 0.0, text, TEXT);
    }
    w
}

/// The folder of a set
fn folder(set: Set) -> &'static str {
    match set {
        Set::Xbox => "Xbox Series",
        Set::PlayStation | Set::PlayStation4 | Set::PlayStation3 => "PlayStation Series",
        Set::Steam => "Steam Controller",
        Set::SteamDeck => "Steam Deck",
        Set::Switch => "Nintendo Switch",
        Set::Keys => "Keyboard & Mouse",
    }
}

/// The words after a held button's own: gear-weapons-kit.png [M] "All teams (hold)"
pub const HOLD_NOTE: &str = "(hold)";

/// A pad button's own name in a set, for its keycap when its picture is missing
fn button_name(set: Set, act: Action) -> Option<&'static str> {
    let c = ctl(act)?;
    match (set, c) {
        (Set::PlayStation4, Ctl::Back) => return Some("Share"),
        (Set::PlayStation3, Ctl::Start) => return Some("Start"),
        (Set::PlayStation3, Ctl::Back) => return Some("Select"),
        _ => {}
    }
    // In the order of `Ctl`: A, B, X, Y, LB, RB, LT, RT, Start, Back, the right stick, L3, R3, the d-pad
    let names: [&'static str; 14] = match set {
        Set::Xbox => ["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "Menu", "View", "RS", "LS", "RS", "D-pad"],
        Set::PlayStation | Set::PlayStation4 | Set::PlayStation3 => ["Cross", "Circle", "Square", "Triangle", "L1", "R1", "L2", "R2", "Options", "Create", "R stick", "L3", "R3", "D-pad"],
        Set::Steam => ["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "Start", "Back", "RP", "LS", "RP", "D-pad"],
        Set::SteamDeck => ["A", "B", "X", "Y", "L1", "R1", "L2", "R2", "Options", "View", "R stick", "L3", "R3", "D-pad"],
        Set::Switch => ["A", "B", "X", "Y", "L", "R", "ZL", "ZR", "+", "-", "R stick", "L stick", "R stick", "D-pad"],
        Set::Keys => return None,
    };
    Some(names[c as usize])
}

/// The text a keycap shows for an action with no picture: the key's name (the keys' set) or the pad's word
fn keycap_text(set: Set, act: Action, label: &str) -> String {
    if set == Set::Keys {
        let (k, m) = binding(act).keys[0];
        key_text(k, m)
    } else {
        button_name(set, act).map_or_else(|| label.to_string(), str::to_string)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_buttons_word_is_what_the_pad_prints_or_the_key() {
        use super::{word, Action, Set};
        assert_eq!((word(Set::Xbox, Action::Confirm), word(Set::Xbox, Action::Back)), ("A".to_string(), "B".to_string()));
        assert_eq!((word(Set::PlayStation4, Action::Confirm), word(Set::PlayStation, Action::Back)), ("Cross".to_string(), "Circle".to_string()));
        assert_eq!((word(Set::PlayStation, Action::X), word(Set::PlayStation3, Action::Y)), ("Square".to_string(), "Triangle".to_string()));
        assert_eq!((word(Set::Keys, Action::Confirm), word(Set::Keys, Action::Back), word(Set::Keys, Action::Y)), ("Enter".to_string(), "Esc".to_string(), "T".to_string()));
        assert_eq!(word(Set::Switch, Action::Confirm), "A");
    }

    use super::*;
    use crate::launcher::bitmap_text::Typeface;
    use crate::launcher::draw::Cx;
    use crate::launcher::focus::Dir;
    use crate::launcher::input::{binding, key_text, BINDINGS};

    const PADS: [Set; 7] = [Set::Xbox, Set::PlayStation, Set::PlayStation4, Set::PlayStation3, Set::Steam, Set::SteamDeck, Set::Switch];
    const ALL_SETS: [Set; 8] = [Set::Xbox, Set::PlayStation, Set::PlayStation4, Set::PlayStation3, Set::Steam, Set::SteamDeck, Set::Switch, Set::Keys];

    /// Every action of the map
    fn actions() -> Vec<Action> {
        BINDINGS.iter().map(|b| b.act).collect()
    }

    /// The actions a pad reaches: its buttons, A and X held, and the right stick's scroll
    fn on_the_pad(act: Action) -> bool {
        binding(act).pad.is_some() || matches!(act, Action::Menu | Action::GiveAll | Action::Scroll(_) | Action::Turn(_))
    }

    // While the pad's pointer shows, LT and RT are its buttons: no prompt claims them for a page's job
    #[test]
    fn a_trigger_is_not_prompted_while_the_pointer_shows() {
        with_ink(|ink| {
            let mut g = Glyphs::new(Path::new("addons"));
            let wide = |g: &mut Glyphs, act| width(ink, g, Set::Xbox, act, binding(act).label);
            assert!(wide(&mut g, Action::LT) > 0.0);
            crate::launcher::mouse::showing(&ink.cx.ctx, true);
            assert_eq!((wide(&mut g, Action::LT), wide(&mut g, Action::RT)), (0.0, 0.0));
            assert!(wide(&mut g, Action::Confirm) > 0.0);
            crate::launcher::mouse::showing(&ink.cx.ctx, false);
            assert!(wide(&mut g, Action::RT) > 0.0);
        });
    }

    /// Runs `f` with an Ink in a frame (no game font: egui's own)
    fn with_ink(f: impl FnOnce(&Ink)) {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let face = Typeface::new(crate::datapath::DataPath::plain(dir.path()));
        let mut f = Some(f);
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let ctx = ui.ctx();
            let p = ctx.layer_painter(egui::LayerId::background());
            let cx = Cx { ctx: ctx.clone(), p, u: 1.0, origin: egui::Vec2::ZERO };
            let ink = Ink { cx: &cx, face: &face };
            (f.take().unwrap())(&ink);
        });
    }

    #[test]
    fn the_steam_virtual_pad_takes_the_steam_controller_set() {
        assert_eq!(set_for(Choice::Auto, Device::Pad, Some(GamepadType::SteamVirtual)), Set::Steam);
        assert_eq!(set_for(Choice::Auto, Device::Pad, Some(GamepadType::SteamController)), Set::Steam);
        assert_eq!(set_for(Choice::Auto, Device::Pad, Some(GamepadType::SteamDeck)), Set::SteamDeck);
        assert_eq!(set_for(Choice::Auto, Device::Pad, Some(GamepadType::PlayStation)), Set::PlayStation);
        assert_eq!(set_for(Choice::Auto, Device::Pad, Some(GamepadType::Switch)), Set::Switch);
        assert_eq!(set_for(Choice::Auto, Device::Pad, Some(GamepadType::Xbox)), Set::Xbox);
        assert_eq!(set_for(Choice::Auto, Device::Pad, Some(GamepadType::Other)), Set::Xbox);
        assert_eq!(set_for(Choice::Auto, Device::Pad, None), Set::Xbox);
        assert_eq!(set_for(Choice::Auto, Device::Keys, Some(GamepadType::PlayStation)), Set::Keys);
        assert_eq!(set_for(Choice::Xbox, Device::Keys, None), Set::Xbox);
        assert_eq!(set_for(Choice::PlayStation, Device::Pad, Some(GamepadType::Xbox)), Set::PlayStation);
        assert_eq!(set_for(Choice::Keys, Device::Pad, Some(GamepadType::Xbox)), Set::Keys);
    }

    #[test]
    fn a_pad_set_never_falls_back_to_a_keyboard_picture() {
        for set in [Set::Xbox, Set::PlayStation, Set::Steam] {
            assert!(file(set, Action::Help).map_or(true, |f| !f.starts_with("keyboard_")));
        }
        for set in PADS {
            for act in actions() {
                if let Some(f) = file(set, act) {
                    assert!(!f.starts_with("keyboard_") && !f.starts_with("mouse_"), "{set:?} {act:?} {f}");
                }
            }
            for act in [Action::Help, Action::Watch, Action::Find, Action::Options, Action::Remove] {
                assert_eq!(file(set, act), None, "{set:?} {act:?}: no button on the pad");
            }
        }
    }

    #[test]
    fn every_action_has_a_picture_or_a_fallback_in_every_set() {
        for act in actions() {
            // The keys' set shows every key: its picture, else its name on a keycap
            assert!(file(Set::Keys, act).is_some() || !key_text(binding(act).keys[0].0, binding(act).keys[0].1).is_empty(), "{act:?}");
            for set in PADS {
                // The Steam Controller's table has no picture for the right pad's click
                if set == Set::Steam && act == Action::R3 {
                    assert_eq!(file(set, act), None);
                    continue;
                }
                assert_eq!(file(set, act).is_some(), on_the_pad(act), "{set:?} {act:?}");
            }
        }
        assert_eq!(file(Set::Keys, Action::Help), Some("keyboard_f1"));
        assert_eq!(file(Set::Keys, Action::Watch), Some("keyboard_v"));
        assert_eq!(file(Set::Keys, Action::Find), Some("keyboard_slash_forward"));
        assert_eq!(file(Set::Keys, Action::Auto), Some("keyboard_g"));
        assert_eq!(file(Set::Keys, Action::Confirm), Some("keyboard_enter"));
        assert_eq!(file(Set::Keys, Action::Scroll(1.0)), Some("mouse_scroll"));
        assert_eq!(file(Set::Keys, Action::Move(Dir::Up)), Some("keyboard_arrows"));
        assert_eq!(file(Set::Keys, Action::GiveAll), None, "Shift+R has no one picture: its keycap");
        assert_eq!(file(Set::Xbox, Action::Confirm), Some("xbox_button_a"));
        assert_eq!(file(Set::Xbox, Action::Menu), Some("xbox_button_a"), "the item menu is A held");
        assert_eq!(file(Set::PlayStation, Action::Back), Some("playstation_button_circle"));
        assert_eq!(file(Set::Steam, Action::Scroll(-1.0)), Some("steam_button_rp"));
        assert_eq!(file(Set::SteamDeck, Action::LB), Some("steamdeck_button_l1"));
        assert_eq!(file(Set::Switch, Action::RT), Some("switch_button_zr"));
    }

    #[test]
    fn the_keyboard_pictures_show_the_keys_the_map_binds() {
        for act in actions() {
            let Some(f) = file(Set::Keys, act).and_then(|f| f.strip_prefix("keyboard_")) else { continue };
            if f == "arrows" {
                assert!(matches!(act, Action::Move(_)));
                continue;
            }
            let (k, m) = binding(act).keys[0];
            let name = match key_text(k, m).to_ascii_lowercase().as_str() {
                "esc" => "escape".to_string(),
                "/" => "slash_forward".to_string(),
                other => other.to_string(),
            };
            assert_eq!(f, name, "{act:?}");
        }
    }

    #[test]
    fn every_picture_named_is_in_the_pack() {
        let root = Path::new("addons/prompts/kenney");
        if !root.is_dir() {
            eprintln!("SKIPPED: the prompt pictures are not in addons/prompts/kenney");
            return;
        }
        let g = Glyphs::new(Path::new("addons"));
        for set in ALL_SETS {
            for act in actions() {
                let Some(f) = file(set, act) else { continue };
                for size in ["Default", "Double"] {
                    let p = g.root.join(super::folder(set)).join(size).join(format!("{f}.png"));
                    assert!(p.is_file(), "{}", p.display());
                }
            }
        }
        // A picture is read, cropped to its ink, at both sizes
        let ctx = egui::Context::default();
        let mut g = g;
        let small = g.texture(&ctx, Set::Xbox, Action::Confirm, false).expect("the Default A");
        let big = g.texture(&ctx, Set::Xbox, Action::Confirm, true).expect("the Double A");
        assert!(small.resolution()[0] < 64 && small.resolution()[1] < 64, "cropped: {:?}", small.resolution());
        assert!(big.resolution()[0] > small.resolution()[0]);
        assert!(g.texture(&ctx, Set::Steam, Action::R3, false).is_none(), "no picture named");
    }

    #[test]
    fn the_picture_is_drawn_28u_tall_for_a_face_button() {
        if !Path::new("addons/prompts/kenney").is_dir() {
            eprintln!("SKIPPED: the prompt pictures are not in addons/prompts/kenney");
            return;
        }
        with_ink(|ink| {
            let mut g = Glyphs::new(Path::new("addons"));
            let tex = g.texture(&ink.cx.ctx, Set::Xbox, Action::Confirm, false).unwrap();
            let w = draw(ink, &mut g, Set::Xbox, Pos2::ZERO, Action::Confirm, "A", false);
            // 28u for 48 of the canvas's 64 px: the cropped picture's own width at that scale
            let want = tex.resolution()[0] as f32 * 28.0 / 48.0;
            assert!((w - want).abs() < 0.01, "{w} {want}");
        });
    }

    #[test]
    fn missing_folder_draws_text_keycaps() {
        let dir = tempfile::tempdir().unwrap();
        with_ink(|ink| {
            let mut g = Glyphs::new(dir.path());
            assert!(g.texture(&ink.cx.ctx, Set::Xbox, Action::Confirm, false).is_none());
            // The keycap of today: at least 24u wide
            assert!(draw(ink, &mut g, Set::Xbox, Pos2::ZERO, Action::Confirm, "A", false) >= 24.0);
            assert!(draw(ink, &mut g, Set::Keys, Pos2::ZERO, Action::Confirm, "A", false) >= 24.0);
            assert!(draw(ink, &mut g, Set::Keys, Pos2::ZERO, Action::GiveAll, "Hold X", false) >= 24.0);
            // A pad set with no button for it: nothing, not a key
            assert_eq!(draw(ink, &mut g, Set::Xbox, Pos2::ZERO, Action::Help, "F1", false), 0.0);
            assert_eq!(draw(ink, &mut g, Set::Steam, Pos2::ZERO, Action::R3, "R3", false), 0.0);
        });
        assert_eq!(keycap_text(Set::Keys, Action::Confirm, "A"), "Enter");
        assert_eq!(keycap_text(Set::Keys, Action::GiveAll, "Hold X"), "Shift+R");
        assert_eq!(keycap_text(Set::Xbox, Action::Confirm, "A"), "A");
    }

    #[test]
    fn a_missing_picture_names_the_button_as_its_own_pad_family_does() {
        for (act, name) in [(Action::Confirm, "Cross"), (Action::Back, "Circle"), (Action::X, "Square"), (Action::Y, "Triangle"), (Action::Auto, "Create"), (Action::Start, "Options"), (Action::LB, "L1"), (Action::RT, "R2"), (Action::Menu, "Cross"), (Action::GiveAll, "Square")] {
            assert_eq!(keycap_text(Set::PlayStation, act, binding(act).label), name, "PlayStation {act:?}");
        }
        for (act, name) in [(Action::Confirm, "A"), (Action::Back, "B"), (Action::Auto, "Back"), (Action::Start, "Start"), (Action::Scroll(1.0), "RP")] {
            assert_eq!(keycap_text(Set::Steam, act, binding(act).label), name, "Steam {act:?}");
        }
        for (act, name) in [(Action::Confirm, "A"), (Action::Back, "B"), (Action::Auto, "View"), (Action::Start, "Menu"), (Action::Menu, "A"), (Action::GiveAll, "X")] {
            assert_eq!(keycap_text(Set::Xbox, act, binding(act).label), name, "Xbox {act:?}");
        }
        assert_eq!(keycap_text(Set::Switch, Action::LT, "LT"), "ZL");
        assert_eq!(keycap_text(Set::SteamDeck, Action::Auto, "View"), "View");
    }

    #[test]
    fn a_playstation_pad_keeps_its_models_names_and_pictures() {
        let ps = |m| set_for_model(Choice::Auto, Device::Pad, Some(GamepadType::PlayStation), Some(m));
        assert_eq!(ps(PlayStationModel::Ps4), Set::PlayStation4);
        assert_eq!(ps(PlayStationModel::Ps3), Set::PlayStation3);
        assert_eq!(ps(PlayStationModel::Ps5), Set::PlayStation);
        assert_eq!(set_for_model(Choice::Auto, Device::Pad, Some(GamepadType::PlayStation), None), Set::PlayStation, "no model known: the PS5's");
        assert_eq!(set_for_model(Choice::PlayStation, Device::Keys, None, Some(PlayStationModel::Ps4)), Set::PlayStation4, "the chosen PlayStation set follows the pad's model");
        assert_eq!(set_for_model(Choice::Auto, Device::Keys, Some(GamepadType::PlayStation), Some(PlayStationModel::Ps4)), Set::Keys);
        assert_eq!(keycap_text(Set::PlayStation4, Action::Auto, "View"), "Share");
        assert_eq!(keycap_text(Set::PlayStation, Action::Auto, "View"), "Create");
        assert_eq!(keycap_text(Set::PlayStation3, Action::Auto, "View"), "Select");
        assert_eq!(keycap_text(Set::PlayStation3, Action::Start, "Start"), "Start");
        assert_eq!(keycap_text(Set::PlayStation4, Action::Confirm, "A"), "Cross");
        assert_eq!(file(Set::PlayStation4, Action::Auto), Some("playstation4_button_share"));
        assert_eq!(file(Set::PlayStation4, Action::Start), Some("playstation4_button_options"));
        assert_eq!(file(Set::PlayStation3, Action::Auto), Some("playstation3_button_select"));
        assert_eq!(file(Set::PlayStation3, Action::Start), Some("playstation3_button_start"));
        assert_eq!(file(Set::PlayStation4, Action::Confirm), Some("playstation_button_cross"));
    }

    #[test]
    fn one_missing_file_of_a_set_shows_that_buttons_own_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("prompts/kenney").join(super::folder(Set::PlayStation)).join("Default");
        std::fs::create_dir_all(&folder).unwrap();
        crate::png::write_png(&folder.join("playstation_button_cross.png"), 4, 4, &[255; 48]).unwrap();
        with_ink(|ink| {
            let mut g = Glyphs::new(dir.path());
            assert!(g.texture(&ink.cx.ctx, Set::PlayStation, Action::Confirm, false).is_some(), "Cross is there");
            assert!(g.texture(&ink.cx.ctx, Set::PlayStation, Action::Back, false).is_none(), "Circle is not");
            let circle = keycap(ink, Pos2::ZERO, "Circle", false);
            assert_eq!(draw(ink, &mut g, Set::PlayStation, Pos2::ZERO, Action::Back, "B", false), circle);
            assert_ne!(circle, keycap(ink, Pos2::ZERO, "B", false), "not the Xbox word");
        });
    }

    #[test]
    fn a_held_buttons_prompt_is_its_picture_alone_and_its_words_say_hold() {
        let dir = tempfile::tempdir().unwrap();
        with_ink(|ink| {
            let mut g = Glyphs::new(dir.path());
            for set in PADS {
                assert_eq!(width(ink, &mut g, set, Action::Menu, "Hold A"), width(ink, &mut g, set, Action::Confirm, "A"), "{set:?} Menu");
                assert_eq!(draw(ink, &mut g, set, Pos2::ZERO, Action::Menu, "Hold A", false), width(ink, &mut g, set, Action::Confirm, "A"), "{set:?} drawn");
                assert_eq!(width(ink, &mut g, set, Action::GiveAll, "Hold X"), width(ink, &mut g, set, Action::X, "X"), "{set:?} Give All");
                assert_eq!(held_words(set, Action::GiveAll, "All teams"), "All teams (hold)", "{set:?}");
                assert_eq!(held_words(set, Action::Menu, "Menu"), "Menu (hold)", "{set:?}");
                assert_eq!(held_words(set, Action::X, "Give to team"), "Give to team", "{set:?}");
            }
            // The keys' set has its own keys for them, no hold
            assert_eq!(width(ink, &mut g, Set::Keys, Action::Menu, "Hold A"), keycap(ink, Pos2::ZERO, "M", false));
            assert_eq!(held_words(Set::Keys, Action::GiveAll, "All teams"), "All teams");
        });
    }

    #[test]
    fn the_keys_set_draws_shift_r_and_a_d_as_two_key_pictures() {
        assert_eq!(key_pair(Action::GiveAll), Some(["keyboard_shift", "keyboard_r"]));
        // The prompt asks for both turns (`prompt_actions`), and each is its own key: A D, not A D A D
        assert_eq!((key_pair(Action::Turn(1)), file(Set::Keys, Action::Turn(-1)), file(Set::Keys, Action::Turn(1))), (None, Some("keyboard_a"), Some("keyboard_d")));
        assert_eq!(key_pair(Action::X), None);
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("prompts/kenney").join(super::folder(Set::Keys)).join("Default");
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["keyboard_shift", "keyboard_r", "keyboard_a", "keyboard_d"] {
            crate::png::write_png(&folder.join(format!("{name}.png")), 4, 4, &[255; 48]).unwrap();
        }
        with_ink(|ink| {
            let mut g = Glyphs::new(dir.path());
            let r = width(ink, &mut g, Set::Keys, Action::X, "X");
            let two = width(ink, &mut g, Set::Keys, Action::GiveAll, "Hold X");
            assert!(two > 1.5 * r, "Shift and R, each its picture: {two} against one key's {r}");
            assert!((two - draw(ink, &mut g, Set::Keys, Pos2::ZERO, Action::GiveAll, "Hold X", false)).abs() < 0.01);
            assert!(width(ink, &mut g, Set::Keys, Action::Turn(1), "D") < 1.5 * r, "D alone");
        });
    }
}
