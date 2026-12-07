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

/// A pad button by the name printed on it: the face buttons of a PlayStation pad are cross,
/// circle, square and triangle, and its shoulder buttons L1 and R1
pub fn pad_label(input: Input, playstation: bool) -> String {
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
        Input::PadLeanL => ("L3", "L3"),
        Input::PadLeanR => ("R3", "R3"),
        other => return other.name().trim_start_matches("PAD_").replace('_', " "),
    };
    (if playstation { ps } else { xbox }).to_string()
}

/// The name of the key to show for a command bound to `inputs`: the pad's button when a pad is in
/// use (`pad` is `Some`, true for a PlayStation pad), else the keyboard's key. A pad with the
/// command on none of its buttons gets the keyboard's key, and a command on no key gets `UNBOUND`.
pub fn label(inputs: &[Input], pad: Option<bool>) -> String {
    let is_pad = |i: &&Input| i.is_pad();
    let on_pad = inputs.iter().find(is_pad);
    let on_keys = inputs.iter().find(|i| !is_pad(i));
    match (pad, on_pad, on_keys) {
        (Some(ps), Some(i), _) => pad_label(*i, ps),
        (_, _, Some(i)) => i.name().to_string(),
        (None, Some(i), None) => pad_label(*i, false),
        (Some(ps), None, None) => inputs.first().map_or_else(|| "UNBOUND".to_string(), |i| pad_label(*i, ps)),
        (None, None, None) => "UNBOUND".to_string(),
    }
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
        assert_eq!(pad_label(Input::PadA, false), "A");
        assert_eq!(pad_label(Input::PadA, true), "CROSS");
        assert_eq!(pad_label(Input::PadB, true), "CIRCLE");
        assert_eq!(pad_label(Input::PadDUp, true), "DPAD UP");
        assert_eq!(pad_label(Input::PadRGrip1, false), "RIGHT GRIP");
        let both = [Input::F, Input::PadDUp];
        assert_eq!(label(&both, None), "F");
        assert_eq!(label(&both, Some(false)), "DPAD UP");
        assert_eq!(label(&[Input::Space, Input::Backspace, Input::PadA], Some(true)), "CROSS");
        assert_eq!(label(&[Input::Space], Some(true)), "SPACE", "a pad with the command on no button gets the key");
        assert_eq!(label(&[Input::PadDUp], None), "DPAD UP");
        assert_eq!(label(&[], None), "UNBOUND");
        assert_eq!(label(&[], Some(true)), "UNBOUND");
    }

    #[test]
    fn every_pad_label_is_drawn_by_the_cards_font() {
        for &i in Input::ALL.iter().filter(|i| i.is_pad()) {
            for ps in [false, true] {
                let l = pad_label(i, ps);
                assert!(l.chars().all(|c| c.is_ascii_alphanumeric() || c == ' '), "{i:?}: {l}");
                assert!(l.len() <= KEY_WIDTH, "{i:?}: {l}");
            }
        }
    }
}
