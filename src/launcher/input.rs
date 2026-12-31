//! The launcher's one input map: each action with its pad button, its keys and the pad label its prompts
//! use. The keyboard reader, the prompts' key names and the pad's buttons all read this table, so a prompt
//! can only show a key that works.

use eframe::egui;
use egui::Key;

use super::focus::{Action, Dir};
use super::pad::Device;
use crate::pad::Btn;

/// The modifier a key of the table needs
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mods {
    None,
    Shift,
}

/// One action of the map
#[derive(Debug)]
pub struct Binding {
    pub act: Action,
    /// The pad button pressed for it (None: no button, or a button held, which the pad reader times)
    pub pad: Option<Btn>,
    /// Its keys, the first the one the prompts show
    pub keys: &'static [(Key, Mods)],
    /// What a prompt calls it on the pad
    pub label: &'static str,
}

const fn bind(act: Action, pad: Option<Btn>, keys: &'static [(Key, Mods)], label: &'static str) -> Binding {
    Binding { act, pad, keys, label }
}

const N: Mods = Mods::None;

/// The map (6.3 of the launcher flow): the pad buttons, the keys and the prompts' labels of every action
pub const BINDINGS: &[Binding] = &[
    bind(Action::Confirm, Some(Btn::South), &[(Key::Enter, N)], "A"),
    bind(Action::Back, Some(Btn::East), &[(Key::Escape, N)], "B"),
    bind(Action::X, Some(Btn::West), &[(Key::R, N)], "X"),
    bind(Action::Y, Some(Btn::North), &[(Key::T, N)], "Y"),
    bind(Action::LB, Some(Btn::LShoulder), &[(Key::Q, N)], "LB"),
    bind(Action::RB, Some(Btn::RShoulder), &[(Key::E, N)], "RB"),
    bind(Action::LT, Some(Btn::LTrigger), &[(Key::Z, N)], "LT"),
    bind(Action::RT, Some(Btn::RTrigger), &[(Key::C, N)], "RT"),
    bind(Action::Auto, Some(Btn::Back), &[(Key::G, N)], "View"),
    bind(Action::Watch, None, &[(Key::V, N)], "V"),
    // "/" with or without Shift: some layouts type it with Shift
    bind(Action::Find, None, &[(Key::Slash, N), (Key::Slash, Mods::Shift)], "/"),
    bind(Action::Start, Some(Btn::Start), &[(Key::F, N)], "Start"),
    bind(Action::R3, Some(Btn::RStick), &[(Key::F5, N)], "R3"),
    bind(Action::L3, Some(Btn::LStick), &[(Key::F9, N)], "L3"),
    bind(Action::Help, None, &[(Key::F1, N)], "F1"),
    bind(Action::GiveAll, None, &[(Key::R, Mods::Shift)], "Hold X"),
    bind(Action::Menu, None, &[(Key::M, N)], "Hold A"),
    bind(Action::Options, None, &[(Key::O, N)], "O"),
    bind(Action::Turn(-1), None, &[(Key::A, N)], "RS Left"),
    bind(Action::Turn(1), None, &[(Key::D, N)], "RS Right"),
    // On the pad the item menu (A held) reaches it
    bind(Action::Remove, None, &[(Key::Delete, N), (Key::Backspace, N)], "Delete"),
    bind(Action::Move(Dir::Up), Some(Btn::DUp), &[(Key::ArrowUp, N)], "Up"),
    bind(Action::Move(Dir::Down), Some(Btn::DDown), &[(Key::ArrowDown, N)], "Down"),
    bind(Action::Move(Dir::Left), Some(Btn::DLeft), &[(Key::ArrowLeft, N)], "Left"),
    bind(Action::Move(Dir::Right), Some(Btn::DRight), &[(Key::ArrowRight, N)], "Right"),
    bind(Action::Scroll(-1.0), None, &[(Key::PageUp, N)], "RS Up"),
    bind(Action::Scroll(1.0), None, &[(Key::PageDown, N)], "RS Down"),
];

/// The actions the key events of a frame make: every press for the moves, first presses only for the rest. A held
/// Ctrl, Alt or Command makes another command of it (Ctrl+F, Ctrl+Backspace); Shift counts only where the map names it
pub fn key_actions(events: &[egui::Event]) -> Vec<Action> {
    let mut out = Vec::new();
    for e in events {
        if let egui::Event::Key { key, pressed: true, repeat, modifiers, .. } = e {
            if modifiers.ctrl || modifiers.alt || modifiers.command {
                continue;
            }
            let mods = if modifiers.shift { Mods::Shift } else { Mods::None };
            let Some(b) = BINDINGS.iter().find(|b| b.keys.contains(&(*key, mods))) else { continue };
            if !*repeat || matches!(b.act, Action::Move(_)) {
                out.push(b.act);
            }
        }
    }
    out
}

/// The map's line of an action (a scroll by its direction)
pub fn binding(act: Action) -> &'static Binding {
    let act = match act {
        Action::Scroll(v) => Action::Scroll(if v < 0.0 { -1.0 } else { 1.0 }),
        Action::Turn(v) => Action::Turn(v.signum()),
        other => other,
    };
    BINDINGS.iter().find(|b| b.act == act).unwrap_or_else(|| panic!("no binding for {act:?}"))
}

/// The action a prompt's pad label stands for
pub fn label_action(label: &str) -> Option<Action> {
    BINDINGS.iter().find(|b| b.label == label).map(|b| b.act)
}

/// What a prompt calls a key
pub fn key_text(k: Key, m: Mods) -> String {
    let name = match k {
        Key::Escape => "Esc",
        Key::Slash => "/",
        Key::PageUp => "PgUp",
        Key::PageDown => "PgDn",
        other => other.name(),
    };
    match m {
        Mods::None => name.to_string(),
        Mods::Shift => format!("Shift+{name}"),
    }
}

/// A prompt's label for the device used last: the pad's label, or the key that does the same. Several labels
/// ("LT RT") give several keys
pub fn key_label(device: Device, label: &str) -> String {
    if device == Device::Pad {
        return label.to_string();
    }
    let one = |l: &str| label_action(l).map(|a| binding(a).keys[0]).map(|(k, m)| key_text(k, m));
    if let Some(keys) = one(label) {
        return keys;
    }
    label.split(' ').map(|l| one(l).unwrap_or_else(|| l.to_string())).collect::<Vec<_>>().join(" ")
}

/// A line of OPTIONS > CONTROLS' key table: what it does, the actions whose pad buttons and keys it shows (from
/// `BINDINGS`, so the table shows only keys that work), and what the mouse does for it ("" where the mouse has no way)
#[derive(Clone, Debug, PartialEq)]
pub struct KeyRow {
    pub words: &'static str,
    pub acts: Vec<Action>,
    pub mouse: &'static str,
}

/// The key table, in the order 6.3 of the launcher flow lists the actions, then the bound actions it does not list
pub fn key_table() -> Vec<KeyRow> {
    let row = |words, acts: &[Action], mouse| KeyRow { words, acts: acts.to_vec(), mouse };
    vec![
        row("Choose, add, equip, open", &[Action::Confirm], "Click"),
        row("Back, cancel, close", &[Action::Back], "Right click on empty ground"),
        row("Second action: briefing, biography, leader, give", &[Action::X], "Click the button"),
        row("Third action: plan, team, remove, pin", &[Action::Y], "Click the button"),
        row("Previous / next tab or settings group", &[Action::LB, Action::RB], "Click the tab"),
        row("Previous / next filter, game type or man", &[Action::LT, Action::RT], "Click the chip"),
        row("Auto squad", &[Action::Auto], "Click AUTO"),
        row("Watch mode", &[Action::Watch], "Click the toggle"),
        row("Play", &[Action::Start], "Click PLAY"),
        row("Save / load a kit", &[Action::R3, Action::L3], "Drag a kit key onto a man"),
        row("Find a level", &[Action::Find], "Click Find"),
        row("Give to every team", &[Action::GiveAll], ""),
        row("The item's menu", &[Action::Menu], ""),
        row("Take a man off the roster", &[Action::Remove], ""),
        row("Help", &[Action::Help], ""),
        row("Options", &[Action::Options], "Click OPTIONS"),
        row("Move", &[Action::Move(Dir::Up), Action::Move(Dir::Down), Action::Move(Dir::Left), Action::Move(Dir::Right)], "Point"),
        row("Scroll", &[Action::Scroll(-1.0), Action::Scroll(1.0)], "Wheel"),
        row("Turn the uniform, change ammunition", &[Action::Turn(-1), Action::Turn(1)], "Drag the figure"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_table_lists_every_binding_once() {
        let table = key_table();
        for b in BINDINGS {
            let n = table.iter().filter(|r| r.acts.contains(&b.act)).count();
            assert_eq!(n, 1, "{:?} is in {n} rows", b.act);
        }
        for r in &table {
            assert!(!r.acts.is_empty() && !r.words.is_empty());
            assert!(r.acts.iter().all(|a| BINDINGS.iter().any(|b| b.act == *a)), "{} shows a key that is not bound", r.words);
        }
    }
    use crate::pad::PadState;
    use egui::{Event, Key, Modifiers};

    fn press_with(key: Key, m: Mods) -> Event {
        let modifiers = if m == Mods::Shift { Modifiers::SHIFT } else { Modifiers::NONE };
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    fn press(key: Key) -> Event {
        press_with(key, Mods::None)
    }

    /// Every action the screens take, one of each
    const ALL: [Action; 27] = [
        Action::Move(Dir::Up),
        Action::Move(Dir::Down),
        Action::Move(Dir::Left),
        Action::Move(Dir::Right),
        Action::Confirm,
        Action::Back,
        Action::X,
        Action::Y,
        Action::LT,
        Action::RT,
        Action::LB,
        Action::RB,
        Action::R3,
        Action::L3,
        Action::Start,
        Action::Remove,
        Action::Scroll(-1.0),
        Action::Scroll(1.0),
        Action::Auto,
        Action::Watch,
        Action::Find,
        Action::Help,
        Action::GiveAll,
        Action::Menu,
        Action::Options,
        Action::Turn(-1),
        Action::Turn(1),
    ];

    #[test]
    fn every_binding_has_a_working_key_and_a_pad_button_or_none() {
        assert!(!BINDINGS.is_empty());
        for b in BINDINGS {
            assert!(!b.keys.is_empty(), "{:?} has no key", b.act);
            for (k, m) in b.keys {
                assert_eq!(key_actions(&[press_with(*k, *m)]), vec![b.act], "{k:?} {m:?}");
            }
        }
        for a in ALL {
            assert_eq!(binding(a).act, a);
        }
        assert_eq!(key_actions(&[press(Key::Num1)]), vec![], "1 and 3 are gone");
        assert_eq!(key_actions(&[press(Key::Num3)]), vec![]);
        assert_eq!(key_actions(&[press(Key::Z)]), vec![Action::LT]);
        assert_eq!(key_actions(&[press(Key::C)]), vec![Action::RT]);
        assert_eq!(key_actions(&[press(Key::G)]), vec![Action::Auto]);
        assert_eq!(key_actions(&[press(Key::V)]), vec![Action::Watch]);
        assert_eq!(key_actions(&[press(Key::Slash)]), vec![Action::Find]);
        assert_eq!(key_actions(&[press(Key::F1)]), vec![Action::Help]);
        assert_eq!(key_actions(&[press(Key::M)]), vec![Action::Menu]);
        assert_eq!(key_actions(&[press(Key::A)]), vec![Action::Turn(-1)], "A and D turn the shown uniform");
        assert_eq!(key_actions(&[press(Key::D)]), vec![Action::Turn(1)]);
        assert_eq!(key_actions(&[press(Key::O)]), vec![Action::Options]);
        assert_eq!(key_actions(&[press(Key::R)]), vec![Action::X]);
        assert_eq!(key_actions(&[press_with(Key::R, Mods::Shift)]), vec![Action::GiveAll]);
        assert_eq!(key_actions(&[press_with(Key::T, Mods::Shift)]), vec![], "Shift only where the table names it");
        assert_eq!(key_actions(&[press(Key::PageUp)]), vec![Action::Scroll(-1.0)]);
        assert_eq!(key_actions(&[press(Key::PageDown)]), vec![Action::Scroll(1.0)]);
        assert_eq!(binding(Action::Auto).pad, Some(Btn::Back));
        assert_eq!(binding(Action::Start).pad, Some(Btn::Start));
        assert_eq!(binding(Action::GiveAll).pad, None, "a held X, timed by the pad reader");
        assert_eq!(binding(Action::Remove).pad, None, "the item menu reaches it; Back/View is AUTO now");
        assert_eq!(key_actions(&[press_with(Key::Slash, Mods::Shift)]), vec![Action::Find], "a layout that types / with Shift");
    }

    #[test]
    fn every_label_is_unique() {
        for (n, b) in BINDINGS.iter().enumerate() {
            assert!(BINDINGS[n + 1..].iter().all(|o| o.label != b.label), "{} is on two rows", b.label);
        }
    }

    #[test]
    fn each_pad_button_of_the_table_gives_its_action() {
        use super::super::pad::PadNav;
        for b in BINDINGS {
            let Some(btn) = b.pad else { continue };
            let mut nav = PadNav::default();
            let at = |buttons: u32, now: f64| PadState { buttons, now, ..PadState::default() };
            let mut got = nav.step(&at(btn.bit(), 0.0));
            got.extend(nav.step(&at(0, 0.05)));
            assert_eq!(got, vec![b.act], "{btn:?}");
        }
    }

    #[test]
    fn a_prompt_shows_the_tables_key_for_the_keyboard_and_the_button_for_the_pad() {
        for (pad, keys) in [("A", "Enter"), ("B", "Esc"), ("X", "R"), ("Y", "T"), ("LT", "Z"), ("RT", "C"), ("LT RT", "Z C"), ("LB", "Q"), ("RB", "E"), ("R3", "F5"), ("L3", "F9"), ("Start", "F"), ("View", "G"), ("Hold X", "Shift+R"), ("Hold A", "M")] {
            assert_eq!(key_label(Device::Pad, pad), pad);
            assert_eq!(key_label(Device::Keys, pad), keys, "{pad}");
        }
        assert_eq!(key_text(Key::Slash, Mods::None), "/");
        assert_eq!(key_text(Key::Escape, Mods::None), "Esc");
        // Every label's key does what the label stands for
        for b in BINDINGS {
            assert_eq!(label_action(b.label), Some(b.act), "{}", b.label);
            let (k, m) = b.keys[0];
            assert_eq!(key_label(Device::Keys, b.label), key_text(k, m));
        }
    }

    #[test]
    fn a_held_key_repeats_the_moves_only_and_a_modified_key_is_not_a_command() {
        let repeat = |key: Key| Event::Key { key, physical_key: None, pressed: true, repeat: true, modifiers: Modifiers::NONE };
        assert_eq!(key_actions(&[press(Key::Enter), repeat(Key::Enter), repeat(Key::G)]), vec![Action::Confirm]);
        assert_eq!(key_actions(&[repeat(Key::ArrowDown)]), vec![Action::Move(Dir::Down)]);
        let ctrl = |key: Key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL };
        assert!(key_actions(&[ctrl(Key::F), ctrl(Key::Backspace), ctrl(Key::G), ctrl(Key::Slash)]).is_empty());
    }
}
