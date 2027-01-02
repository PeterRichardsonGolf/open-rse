//! The keys a test card names. A card's text may say `{key:squad hold}`, and the game fills in
//! the key that is bound to that command now, or when a pad is in use, the pad's button with the
//! name printed on it. A literal key name in a card is a lint error: it says what the default
//! bindings had when it was written, not what the player has.

use crate::binds::{DEFAULT_BINDS, Input};
use crate::command::tokenize;
use crate::console::is_bindable;

/// What a card line's lint takes a key's name to be wide, since the line is written with the
/// command in its place
pub const KEY_WIDTH: usize = 11;

/// A card line cut into its plain text and its keys
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// The command whose key goes here
    Key(String),
}

/// The text and the `{key:command}` placeholders of a line
pub fn pieces(text: &str) -> Result<Vec<Piece>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        if start > 0 {
            out.push(Piece::Text(rest[..start].to_string()));
        }
        let after = &rest[start + 1..];
        let end = after.find('}').ok_or("a { is not closed by a }")?;
        let command = after[..end].strip_prefix("key:").ok_or_else(|| format!("{{{}}} is not a placeholder: write {{key:command}}", &after[..end]))?;
        out.push(Piece::Key(command.trim().to_string()));
        rest = &after[end + 1..];
    }
    if rest.contains('}') {
        return Err("a } is not opened by a {".to_string());
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest.to_string()));
    }
    Ok(out)
}

/// The line with each placeholder filled by what `name` says for its command
pub fn resolve(text: &str, name: &dyn Fn(&str) -> String) -> String {
    match pieces(text) {
        Ok(pieces) => pieces.iter().map(|p| match p {
            Piece::Text(t) => t.clone(),
            Piece::Key(c) => name(c),
        }).collect(),
        // A line that is wrong is shown as it is written, and the lint says what is wrong
        Err(_) => text.to_string(),
    }
}

/// The plain text of a line, and how wide it is with each key taking `KEY_WIDTH`
pub fn plain_and_width(text: &str) -> (String, usize) {
    match pieces(text) {
        Ok(pieces) => {
            let plain: String = pieces.iter().map(|p| if let Piece::Text(t) = p { t.as_str() } else { "" }).collect();
            let keys = pieces.iter().filter(|p| matches!(p, Piece::Key(_))).count();
            let width = plain.chars().count() + keys * KEY_WIDTH;
            (plain, width)
        }
        Err(_) => (text.to_string(), text.chars().count()),
    }
}

/// The keys and buttons the default bindings give a command
pub fn default_inputs(command: &str) -> Vec<Input> {
    let want = command.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
    DEFAULT_BINDS.iter().filter_map(|line| {
        let t = tokenize(line).ok()?;
        match &t[..] {
            [bind, key, target] if bind == "bind" && target.to_ascii_lowercase() == want => Input::from_name(key),
            _ => None,
        }
    }).collect()
}

/// What is wrong with the keys a card line names, one line each: a placeholder that is not
/// formed, a command no key can run or the default bindings leave unbound, or a key written out
pub fn lint_line(text: &str) -> Vec<String> {
    let mut bad = Vec::new();
    match pieces(text) {
        Err(e) => bad.push(e),
        Ok(pieces) => {
            for p in &pieces {
                match p {
                    Piece::Key(c) if !is_bindable(c) => bad.push(format!("{{key:{c}}} is not a command a key can be bound to")),
                    Piece::Key(c) if default_inputs(c).is_empty() => bad.push(format!("no key is bound to {c} by default, so the card would name nothing")),
                    Piece::Key(_) => {}
                    Piece::Text(t) => {
                        for word in t.split(|c: char| !c.is_ascii_alphanumeric()) {
                            if literal_key(word) {
                                bad.push(format!("the key name {word} is written out: use {{key:command}}, so it follows the player's bindings"));
                            }
                        }
                    }
                }
            }
        }
    }
    bad
}

/// Whether a word is a key's name in capitals, such as F or TAB (not a number, or the English
/// words A and I)
fn literal_key(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_uppercase())
        && word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && !["A", "I"].contains(&word)
        && Input::from_name(word).is_some()
}

/// Which pad's printing the card names buttons by
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadLabels {
    Steam,
    Xbox,
    PlayStation,
}

impl PadLabels {
    /// `steam`, `xbox` or `playstation`
    pub fn parse(s: &str) -> Option<PadLabels> {
        match s {
            "steam" => Some(PadLabels::Steam),
            "xbox" => Some(PadLabels::Xbox),
            "playstation" => Some(PadLabels::PlayStation),
            _ => None,
        }
    }
}

/// A pad button by the name printed on it: the face buttons of a PlayStation pad are cross,
/// circle, square and triangle, and its shoulder buttons L1 and R1.
///
/// ours: the Steam labels follow the Xbox face letters (A B X Y) and VIEW / MENU; the grips are
/// L4 L5 R4 R5 (the upper grip is 4), the trackpads pressed in are LEFT PAD / RIGHT PAD, and the
/// `...` button is `...`. They are what the pad has printed on it; if one is wrong it is one row.
pub fn pad_label(input: Input, labels: PadLabels) -> String {
    if labels == PadLabels::Steam {
        let own = match input {
            Input::PadLGrip1 => Some("L4"),
            Input::PadLGrip2 => Some("L5"),
            Input::PadRGrip1 => Some("R4"),
            Input::PadRGrip2 => Some("R5"),
            _ => None,
        };
        if let Some(own) = own {
            return own.to_string();
        }
    }
    let (xbox, ps) = match input {
        Input::PadA => ("A", "CROSS"),
        Input::PadB => ("B", "CIRCLE"),
        Input::PadX => ("X", "SQUARE"),
        Input::PadY => ("Y", "TRIANGLE"),
        Input::PadView => ("VIEW", "CREATE"),
        Input::PadMenu => ("MENU", "OPTIONS"),
        Input::PadLb => ("LB", "L1"),
        Input::PadRb => ("RB", "R1"),
        Input::PadLt => ("LT", "L2"),
        Input::PadRt => ("RT", "R2"),
        Input::PadL3 => ("L3", "L3"),
        Input::PadR3 => ("R3", "R3"),
        Input::PadDUp => ("DPAD UP", "DPAD UP"),
        Input::PadDDown => ("DPAD DOWN", "DPAD DOWN"),
        Input::PadDLeft => ("DPAD LEFT", "DPAD LEFT"),
        Input::PadDRight => ("DPAD RIGHT", "DPAD RIGHT"),
        Input::PadLUp => ("STICK UP", "STICK UP"),
        Input::PadLDown => ("STICK DOWN", "STICK DOWN"),
        Input::PadLLeft => ("STICK LEFT", "STICK LEFT"),
        Input::PadLRight => ("STICK RIGHT", "STICK RIGHT"),
        Input::PadLGrip1 | Input::PadLGrip2 => ("LEFT GRIP", "LEFT GRIP"),
        Input::PadRGrip1 | Input::PadRGrip2 => ("RIGHT GRIP", "RIGHT GRIP"),
        Input::PadXHold => ("HOLD X", "HOLD SQUARE"),
        Input::PadYHold => ("HOLD Y", "HOLD TRI"),
        Input::PadDUpHold => ("HOLD UP", "HOLD UP"),
        Input::PadDDownHold => ("HOLD DOWN", "HOLD DOWN"),
        Input::PadDLeftHold => ("HOLD LEFT", "HOLD LEFT"),
        Input::PadDRightHold => ("HOLD RIGHT", "HOLD RIGHT"),
        Input::PadLbTap => ("TAP LB", "TAP L1"),
        Input::PadLbDouble => ("DOUBLE LB", "DOUBLE L1"),
        Input::PadLbHold => ("HOLD LB", "HOLD L1"),
        Input::PadLbRb => ("LB and RB", "L1 and R1"),
        Input::PadLeanL => ("L3", "L3"),
        Input::PadLeanR => ("R3", "R3"),
        Input::PadLPad => ("LEFT PAD", "LEFT PAD"),
        Input::PadRPad => ("RIGHT PAD", "RIGHT PAD"),
        Input::PadMisc => ("...", "..."),
        other => return other.name().trim_start_matches("PAD_").replace('_', " "),
    };
    (if labels == PadLabels::PlayStation { ps } else { xbox }).to_string()
}

/// The name of the key to show for a command bound to `inputs`: the pad's button when a pad is in
/// use (`pad` is `Some`), else the keyboard's key. A pad with the
/// command on none of its buttons gets the keyboard's key, and a command on no key gets `UNBOUND`.
pub fn label(inputs: &[Input], pad: Option<PadLabels>) -> String {
    let is_pad = |i: &&Input| i.is_pad();
    let on_pad = inputs.iter().find(is_pad);
    let on_keys = inputs.iter().find(|i| !is_pad(i));
    match (pad, on_pad, on_keys) {
        (Some(ps), Some(i), _) => pad_label(*i, ps),
        (_, _, Some(i)) => i.name().to_string(),
        (None, Some(i), None) => pad_label(*i, PadLabels::Xbox),
        (Some(ps), None, None) => inputs.first().map_or_else(|| "UNBOUND".to_string(), |i| pad_label(*i, ps)),
        (None, None, None) => "UNBOUND".to_string(),
    }
}

/// A pad's button as the card names it, in mixed case: the pad's own printing for its face and
/// system buttons (the Steam Controller's Menu is printed Options, a DualSense's View is Create),
/// and the rest in words (`D-pad up`, `Left grip`)
pub fn pad_name(input: Input, labels: PadLabels) -> String {
    use PadLabels::*;
    let own = match (input, labels) {
        (Input::PadView, PlayStation) => Some("Create"),
        (Input::PadView, _) => Some("View"),
        (Input::PadMenu, Xbox) => Some("Menu"),
        (Input::PadMenu, _) => Some("Options"),
        _ => None,
    };
    match own {
        Some(name) => name.to_string(),
        None => sentence_case(&pad_label(input, labels)),
    }
}

/// The pad's button whose printed name (`pad_label`) is `name`, if one is
pub fn pad_input(name: &str, labels: PadLabels) -> Option<Input> {
    Input::ALL.iter().copied().find(|i| i.is_pad() && pad_label(*i, labels) == name)
}

/// A key's name as the card shows it, in mixed case (`NumPad 7`, `Right Ctrl`, `Del`); a key that
/// is one letter or digit, or a function key, keeps its cap's name. A pad's printed name that is
/// passed in (a pad command with no pad in use) is put in words too.
pub fn key_name(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("KP") {
        let what = match rest {
            "ENTER" => "Enter",
            "PLUS" => "+",
            "MINUS" => "-",
            "STAR" => "*",
            "SLASH" => "/",
            "PERIOD" => ".",
            "EQUALS" => "=",
            digit => digit,
        };
        return format!("NumPad {what}");
    }
    let own = match name {
        "LEFTCTRL" => "Left Ctrl",
        "RIGHTCTRL" => "Right Ctrl",
        "LEFTSHIFT" => "Left Shift",
        "RIGHTSHIFT" => "Right Shift",
        "LEFTALT" => "Left Alt",
        "RIGHTALT" => "Right Alt",
        "LEFTSUPER" => "Left Super",
        "RIGHTSUPER" => "Right Super",
        "UPARROW" => "Up",
        "DOWNARROW" => "Down",
        "LEFTARROW" => "Left",
        "RIGHTARROW" => "Right",
        "PAGEUP" => "Page Up",
        "PAGEDOWN" => "Page Down",
        "DELETE" => "Del",
        "ESCAPE" => "Esc",
        "CAPSLOCK" => "Caps Lock",
        "NUMLOCK" => "Num Lock",
        "SCROLLLOCK" => "Scroll Lock",
        "PRINTSCREEN" => "Print Screen",
        "MWHEELUP" => "Wheel up",
        "MWHEELDOWN" => "Wheel down",
        "MINUS" => "-",
        "EQUALS" => "=",
        "LEFTBRACKET" => "[",
        "RIGHTBRACKET" => "]",
        "BACKSLASH" => "\\",
        "SEMICOLON" => ";",
        "APOSTROPHE" => "'",
        "COMMA" => ",",
        "PERIOD" => ".",
        "SLASH" => "/",
        "GRAVE" => "`",
        _ => "",
    };
    if !own.is_empty() {
        return own.to_string();
    }
    if let Some(n) = name.strip_prefix("MOUSE5") {
        return format!("Mouse 5 {}", n.to_ascii_lowercase());
    }
    if let Some(n) = name.strip_prefix("MOUSE") {
        return format!("Mouse {n}");
    }
    let function_key = name.len() <= 3 && name.starts_with('F') && name[1..].chars().all(|c| c.is_ascii_digit()) && name.len() > 1;
    if name.chars().count() == 1 || function_key {
        return name.to_string();
    }
    sentence_case(name)
}

/// Words in capitals as a sentence: the first word capitalised, the rest in small letters, except
/// a button's own printing (one letter, a shoulder's `LB`, `RT`, or a name with a digit, `L3`)
fn sentence_case(text: &str) -> String {
    text.split(' ').enumerate().map(|(n, word)| {
        if word == "DPAD" {
            return if n == 0 { "D-pad" } else { "d-pad" }.to_string();
        }
        let printed = word.chars().count() <= 1 || ["LB", "RB", "LT", "RT", "..."].contains(&word) || (word.len() <= 3 && word.chars().any(|c| c.is_ascii_digit()));
        if printed {
            return word.to_string();
        }
        let lower = word.to_ascii_lowercase();
        if n == 0 {
            let mut c = lower.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        } else {
            lower
        }
    }).collect::<Vec<_>>().join(" ")
}

/// A line of hints, each button with what it does (`A pass  B fail`): the pad's button names when
/// a pad is in use, else the keyboard's key names
pub fn hint(pairs: &[(Input, &str)], pad: Option<PadLabels>) -> String {
    let one = |(i, what): &(Input, &str)| match pad {
        Some(p) => format!("{} {what}", pad_label(*i, p)),
        None => format!("{} {what}", i.name()),
    };
    pairs.iter().map(one).collect::<Vec<_>>().join("  ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_cut_into_text_and_keys() {
        assert_eq!(pieces("Press {key:squad hold} again").unwrap(), [Piece::Text("Press ".into()), Piece::Key("squad hold".into()), Piece::Text(" again".into())]);
        assert_eq!(pieces("no keys").unwrap(), [Piece::Text("no keys".into())]);
        assert_eq!(pieces("{key:use}").unwrap(), [Piece::Key("use".into())]);
        for bad in ["a { b", "a } b", "{kay:use}", "{use}"] {
            assert!(pieces(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_key_is_filled_from_what_the_caller_says() {
        let name = |c: &str| if c == "squad hold" { "F".to_string() } else { "?".to_string() };
        assert_eq!(resolve("You see Team holds. {key:squad hold} again: they move out", &name), "You see Team holds. F again: they move out");
        assert_eq!(resolve("{key:use} and {key:squad hold}", &name), "? and F");
        assert_eq!(resolve("a { broken", &name), "a { broken");
        assert_eq!(plain_and_width("Press {key:squad hold} now"), ("Press  now".to_string(), 10 + KEY_WIDTH));
    }

    #[test]
    fn the_default_bindings_say_what_a_command_is_bound_to() {
        assert_eq!(default_inputs("squad hold"), [Input::F, Input::PadDDown]);
        assert_eq!(default_inputs("squad   next"), [Input::Tab, Input::PadLGrip2, Input::PadRGrip2]);
        assert_eq!(default_inputs("use"), [Input::Space, Input::Backspace, Input::PadA]);
        assert_eq!(default_inputs("togglecrouch"), [Input::C, Input::PadB]);
        assert!(default_inputs("squad sideways").is_empty());
    }

    #[test]
    fn the_lint_finds_a_key_written_out_and_a_command_nothing_runs() {
        assert!(lint_line("Press {key:squad hold} again, then {key:use}").is_empty());
        assert!(lint_line("They stay put (hold order)").is_empty());
        assert!(lint_line("Take A look, then I leave in 3 steps").is_empty(), "words and numbers are not keys");
        let bad = lint_line("F (pad d-pad up) again: they move out");
        assert_eq!(bad.len(), 1, "{bad:?}");
        assert!(bad[0].contains("F is written out"), "{bad:?}");
        assert!(lint_line("Press TAB or SPACE").len() == 2);
        assert!(lint_line("{key:fly}")[0].contains("not a command"));
        assert!(lint_line("{key:squad sideways}")[0].contains("not a command"));
        assert!(lint_line("{key:restart}").is_empty());
        // A command that exists but has no key by default
        assert!(lint_line("{key:writeconfig}")[0].contains("no key is bound"));
        assert!(lint_line("a { b")[0].contains("not closed"));
    }

    #[test]
    fn the_pad_has_its_own_labels_and_the_keyboard_its_names() {
        use PadLabels::*;
        assert_eq!(pad_label(Input::PadA, Xbox), "A");
        assert_eq!(pad_label(Input::PadA, PlayStation), "CROSS");
        assert_eq!(pad_label(Input::PadB, PlayStation), "CIRCLE");
        assert_eq!(pad_label(Input::PadDUp, PlayStation), "DPAD UP");
        assert_eq!(pad_label(Input::PadRGrip1, Xbox), "RIGHT GRIP");
        let both = [Input::F, Input::PadDUp];
        assert_eq!(label(&both, None), "F");
        assert_eq!(label(&both, Some(Xbox)), "DPAD UP");
        assert_eq!(label(&[Input::Space, Input::Backspace, Input::PadA], Some(PlayStation)), "CROSS");
        assert_eq!(label(&[Input::Space], Some(PlayStation)), "SPACE", "a pad with the command on no button gets the key");
        assert_eq!(label(&[Input::PadDUp], None), "DPAD UP");
        assert_eq!(label(&[], None), "UNBOUND");
        assert_eq!(label(&[], Some(PlayStation)), "UNBOUND");
    }

    #[test]
    fn the_steam_controller_has_its_own_labels() {
        use PadLabels::*;
        assert_eq!(pad_label(Input::PadLGrip1, Steam), "L4");
        assert_eq!(pad_label(Input::PadLGrip2, Steam), "L5");
        assert_eq!(pad_label(Input::PadRGrip1, Steam), "R4");
        assert_eq!(pad_label(Input::PadRGrip2, Steam), "R5");
        assert_eq!(pad_label(Input::PadA, Steam), "A");
        assert_eq!(pad_label(Input::PadMisc, Steam), "...");
        assert_eq!(pad_label(Input::PadLPad, Steam), "LEFT PAD");
        assert_eq!(pad_label(Input::PadRPad, Steam), "RIGHT PAD");
        assert_eq!(pad_label(Input::PadLGrip1, Xbox), "LEFT GRIP");
    }

    #[test]
    fn each_pad_names_its_face_buttons() {
        use PadLabels::*;
        let names: Vec<_> = [Steam, Xbox, PlayStation].iter().map(|&p| pad_label(Input::PadA, p)).collect();
        assert_eq!(names, ["A", "A", "CROSS"]);
        assert_eq!(PadLabels::parse("steam"), Some(Steam));
        assert_eq!(PadLabels::parse("xbox"), Some(Xbox));
        assert_eq!(PadLabels::parse("playstation"), Some(PlayStation));
        assert_eq!(PadLabels::parse("wii"), None);
    }

    #[test]
    fn a_hint_names_the_pads_buttons_or_the_keys() {
        let pairs = [(Input::PadA, "pass"), (Input::PadB, "fail")];
        assert_eq!(hint(&pairs, Some(PadLabels::PlayStation)), "CROSS pass  CIRCLE fail");
        assert_eq!(hint(&pairs, Some(PadLabels::Steam)), "A pass  B fail");
        assert_eq!(hint(&[(Input::F, "pass"), (Input::G, "fail")], None), "F pass  G fail");
    }

    #[test]
    fn the_card_names_keys_and_buttons_in_mixed_case() {
        use PadLabels::*;
        assert_eq!([key_name("KP7"), key_name("KPPERIOD"), key_name("RIGHTCTRL"), key_name("DELETE"), key_name("SPACE")], ["NumPad 7", "NumPad .", "Right Ctrl", "Del", "Space"]);
        assert_eq!([key_name("F"), key_name("4"), key_name("F11"), key_name("MOUSE1"), key_name("UNBOUND"), key_name("DPAD UP")], ["F", "4", "F11", "Mouse 1", "Unbound", "D-pad up"]);
        assert_eq!([pad_name(Input::PadMenu, Steam), pad_name(Input::PadMenu, Xbox), pad_name(Input::PadMenu, PlayStation)], ["Options", "Menu", "Options"]);
        assert_eq!([pad_name(Input::PadView, Steam), pad_name(Input::PadView, PlayStation)], ["View", "Create"]);
        assert_eq!([pad_name(Input::PadA, PlayStation), pad_name(Input::PadA, Steam), pad_name(Input::PadLb, Xbox), pad_name(Input::PadLb, PlayStation)], ["Cross", "A", "LB", "L1"]);
        assert_eq!([pad_name(Input::PadDUp, Xbox), pad_name(Input::PadXHold, Xbox), pad_name(Input::PadRGrip1, Xbox)], ["D-pad up", "Hold X", "Right grip"]);
        assert_eq!(pad_input("CROSS", PlayStation), Some(Input::PadA));
        assert_eq!(pad_input("DPAD UP", Steam), Some(Input::PadDUp));
        assert_eq!(pad_input("F", Steam), None);
        // No name is all capitals but a button's own two-letter printing
        for &i in Input::ALL.iter() {
            let names = if i.is_pad() { [Steam, Xbox, PlayStation].map(|p| pad_name(i, p)).to_vec() } else { vec![key_name(i.name())] };
            for n in names {
                assert!(n.split(' ').all(|w| w.chars().filter(|c| c.is_ascii_alphabetic()).count() <= 2 || w.chars().any(|c| c.is_ascii_lowercase())), "{i:?}: {n}");
            }
        }
    }

    #[test]
    fn every_pad_label_is_drawn_by_the_cards_font() {
        for &i in Input::ALL.iter().filter(|i| i.is_pad()) {
            for ps in [PadLabels::Steam, PadLabels::Xbox, PadLabels::PlayStation] {
                let l = pad_label(i, ps);
                assert!(l.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '.'), "{i:?}: {l}");
                assert!(l.len() <= KEY_WIDTH, "{i:?}: {l}");
            }
        }
    }
}
