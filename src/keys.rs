//! Maps glfw keys and mouse buttons to the console's key names.

use glfw::{Key, Modifiers, MouseButton};
use rogue_reborn::binds::Input;

pub fn key_input(key: Key) -> Option<Input> {
    Some(match key {
        Key::A => Input::A,
        Key::B => Input::B,
        Key::C => Input::C,
        Key::D => Input::D,
        Key::E => Input::E,
        Key::F => Input::F,
        Key::G => Input::G,
        Key::H => Input::H,
        Key::I => Input::I,
        Key::J => Input::J,
        Key::K => Input::K,
        Key::L => Input::L,
        Key::M => Input::M,
        Key::N => Input::N,
        Key::O => Input::O,
        Key::P => Input::P,
        Key::Q => Input::Q,
        Key::R => Input::R,
        Key::S => Input::S,
        Key::T => Input::T,
        Key::U => Input::U,
        Key::V => Input::V,
        Key::W => Input::W,
        Key::X => Input::X,
        Key::Y => Input::Y,
        Key::Z => Input::Z,
        Key::Num0 => Input::Num0,
        Key::Num1 => Input::Num1,
        Key::Num2 => Input::Num2,
        Key::Num3 => Input::Num3,
        Key::Num4 => Input::Num4,
        Key::Num5 => Input::Num5,
        Key::Num6 => Input::Num6,
        Key::Num7 => Input::Num7,
        Key::Num8 => Input::Num8,
        Key::Num9 => Input::Num9,
        Key::Minus => Input::Minus,
        Key::Equal => Input::Equals,
        Key::LeftBracket => Input::LeftBracket,
        Key::RightBracket => Input::RightBracket,
        Key::Backslash => Input::Backslash,
        Key::Semicolon => Input::Semicolon,
        Key::Apostrophe => Input::Apostrophe,
        Key::Comma => Input::Comma,
        Key::Period => Input::Period,
        Key::Slash => Input::Slash,
        Key::GraveAccent => Input::Grave,
        Key::Space => Input::Space,
        Key::Enter => Input::Enter,
        Key::Tab => Input::Tab,
        Key::Backspace => Input::Backspace,
        Key::Escape => Input::Escape,
        Key::Insert => Input::Insert,
        Key::Delete => Input::Delete,
        Key::Home => Input::Home,
        Key::End => Input::End,
        Key::PageUp => Input::PageUp,
        Key::PageDown => Input::PageDown,
        Key::Up => Input::UpArrow,
        Key::Down => Input::DownArrow,
        Key::Left => Input::LeftArrow,
        Key::Right => Input::RightArrow,
        Key::LeftShift => Input::LeftShift,
        Key::RightShift => Input::RightShift,
        Key::LeftControl => Input::LeftCtrl,
        Key::RightControl => Input::RightCtrl,
        Key::LeftAlt => Input::LeftAlt,
        Key::RightAlt => Input::RightAlt,
        Key::LeftSuper => Input::LeftSuper,
        Key::RightSuper => Input::RightSuper,
        Key::Menu => Input::Menu,
        Key::CapsLock => Input::CapsLock,
        Key::NumLock => Input::NumLock,
        Key::ScrollLock => Input::ScrollLock,
        Key::PrintScreen => Input::PrintScreen,
        Key::Pause => Input::Pause,
        Key::World1 => Input::World1,
        Key::World2 => Input::World2,
        Key::F1 => Input::F1,
        Key::F2 => Input::F2,
        Key::F3 => Input::F3,
        Key::F4 => Input::F4,
        Key::F5 => Input::F5,
        Key::F6 => Input::F6,
        Key::F7 => Input::F7,
        Key::F8 => Input::F8,
        Key::F9 => Input::F9,
        Key::F10 => Input::F10,
        Key::F11 => Input::F11,
        Key::F12 => Input::F12,
        Key::F13 => Input::F13,
        Key::F14 => Input::F14,
        Key::F15 => Input::F15,
        Key::F16 => Input::F16,
        Key::F17 => Input::F17,
        Key::F18 => Input::F18,
        Key::F19 => Input::F19,
        Key::F20 => Input::F20,
        Key::F21 => Input::F21,
        Key::F22 => Input::F22,
        Key::F23 => Input::F23,
        Key::F24 => Input::F24,
        Key::F25 => Input::F25,
        Key::Kp0 => Input::Kp0,
        Key::Kp1 => Input::Kp1,
        Key::Kp2 => Input::Kp2,
        Key::Kp3 => Input::Kp3,
        Key::Kp4 => Input::Kp4,
        Key::Kp5 => Input::Kp5,
        Key::Kp6 => Input::Kp6,
        Key::Kp7 => Input::Kp7,
        Key::Kp8 => Input::Kp8,
        Key::Kp9 => Input::Kp9,
        Key::KpEnter => Input::KpEnter,
        Key::KpAdd => Input::KpPlus,
        Key::KpSubtract => Input::KpMinus,
        Key::KpMultiply => Input::KpStar,
        Key::KpDivide => Input::KpSlash,
        Key::KpDecimal => Input::KpPeriod,
        Key::KpEqual => Input::KpEquals,
        Key::Unknown => return None,
    })
}

/// The key as the game sees it, given the modifiers held. GLFW names the physical key, so the NumPad's 9 and 3
/// are Kp9 and Kp3 whether Num Lock is on or off. With Num Lock off they are the keys' Page Up and Page Down
/// (the way a laptop with no Page keys puts them on the pad), so they act as those. Left alone: with Num Lock
/// on, or any Control held (GLFW cannot tell the sides; the test-run verdict chords use the NumPad).
pub fn key_input_mods(key: Key, mods: Modifiers) -> Option<Input> {
    let input = key_input(key)?;
    if mods.contains(Modifiers::NumLock) || mods.contains(Modifiers::Control) {
        return Some(input);
    }
    Some(match input {
        Input::Kp9 => Input::PageUp,
        Input::Kp3 => Input::PageDown,
        other => other,
    })
}

pub fn button_input(button: MouseButton) -> Input {
    match button {
        MouseButton::Button1 => Input::Mouse1,
        MouseButton::Button2 => Input::Mouse2,
        MouseButton::Button3 => Input::Mouse3,
        MouseButton::Button4 => Input::Mouse4,
        MouseButton::Button5 => Input::Mouse5,
        MouseButton::Button6 => Input::Mouse6,
        MouseButton::Button7 => Input::Mouse7,
        MouseButton::Button8 => Input::Mouse8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_key_is_page_up_and_down_whatever_num_lock_says() {
        // A dedicated key, or Fn+Up and Fn+Down: GLFW says PageUp and PageDown
        for mods in [Modifiers::empty(), Modifiers::NumLock] {
            assert_eq!(key_input_mods(Key::PageUp, mods), Some(Input::PageUp));
            assert_eq!(key_input_mods(Key::PageDown, mods), Some(Input::PageDown));
        }
    }

    #[test]
    fn the_numpad_9_and_3_are_the_page_keys_with_num_lock_off() {
        assert_eq!(key_input_mods(Key::Kp9, Modifiers::empty()), Some(Input::PageUp));
        assert_eq!(key_input_mods(Key::Kp3, Modifiers::empty()), Some(Input::PageDown));
        assert_eq!(key_input_mods(Key::Kp9, Modifiers::Shift), Some(Input::PageUp));
    }

    #[test]
    fn the_numpad_keeps_its_orders_with_num_lock_on() {
        assert_eq!(key_input_mods(Key::Kp9, Modifiers::NumLock), Some(Input::Kp9));
        assert_eq!(key_input_mods(Key::Kp3, Modifiers::NumLock), Some(Input::Kp3));
        for key in [Key::Kp1, Key::Kp2, Key::Kp7, Key::Kp8, Key::Kp5, Key::Kp4] {
            assert_eq!(key_input_mods(key, Modifiers::empty()), key_input(key));
        }
    }

    #[test]
    fn the_verdict_chords_keep_the_numpad_with_num_lock_off() {
        assert_eq!(key_input_mods(Key::Kp9, Modifiers::Control), Some(Input::Kp9));
        assert_eq!(key_input_mods(Key::Kp7, Modifiers::Control | Modifiers::NumLock), Some(Input::Kp7));
    }
}
