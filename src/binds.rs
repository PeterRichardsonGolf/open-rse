//! Key names, held actions, and which actions are held.

macro_rules! inputs {
    ($($v:ident => $n:expr,)*) => {
        /// A key or mouse button, named by its position, not by the character it types. The
        /// declaration order is the order of bindlist and the saved config.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum Input { $($v,)* }

        impl Input {
            pub const ALL: &'static [Input] = &[$(Input::$v,)*];
            pub const COUNT: usize = Input::ALL.len();

            pub fn name(self) -> &'static str {
                match self { $(Input::$v => $n,)* }
            }
        }
    };
}

inputs! {
    A => "A", B => "B", C => "C", D => "D", E => "E", F => "F", G => "G", H => "H", I => "I",
    J => "J", K => "K", L => "L", M => "M", N => "N", O => "O", P => "P", Q => "Q", R => "R",
    S => "S", T => "T", U => "U", V => "V", W => "W", X => "X", Y => "Y", Z => "Z",
    Num0 => "0", Num1 => "1", Num2 => "2", Num3 => "3", Num4 => "4",
    Num5 => "5", Num6 => "6", Num7 => "7", Num8 => "8", Num9 => "9",
    Minus => "MINUS", Equals => "EQUALS", LeftBracket => "LEFTBRACKET", RightBracket => "RIGHTBRACKET",
    Backslash => "BACKSLASH", Semicolon => "SEMICOLON", Apostrophe => "APOSTROPHE", Comma => "COMMA",
    Period => "PERIOD", Slash => "SLASH", Grave => "GRAVE",
    Space => "SPACE", Enter => "ENTER", Tab => "TAB", Backspace => "BACKSPACE", Escape => "ESCAPE",
    Insert => "INSERT", Delete => "DELETE", Home => "HOME", End => "END", PageUp => "PAGEUP", PageDown => "PAGEDOWN",
    UpArrow => "UPARROW", DownArrow => "DOWNARROW", LeftArrow => "LEFTARROW", RightArrow => "RIGHTARROW",
    LeftShift => "LEFTSHIFT", RightShift => "RIGHTSHIFT", LeftCtrl => "LEFTCTRL", RightCtrl => "RIGHTCTRL",
    LeftAlt => "LEFTALT", RightAlt => "RIGHTALT", LeftSuper => "LEFTSUPER", RightSuper => "RIGHTSUPER",
    Menu => "MENU", CapsLock => "CAPSLOCK", NumLock => "NUMLOCK", ScrollLock => "SCROLLLOCK",
    PrintScreen => "PRINTSCREEN", Pause => "PAUSE", World1 => "WORLD1", World2 => "WORLD2",
    F1 => "F1", F2 => "F2", F3 => "F3", F4 => "F4", F5 => "F5", F6 => "F6", F7 => "F7",
    F8 => "F8", F9 => "F9", F10 => "F10", F11 => "F11", F12 => "F12", F13 => "F13",
    F14 => "F14", F15 => "F15", F16 => "F16", F17 => "F17", F18 => "F18", F19 => "F19",
    F20 => "F20", F21 => "F21", F22 => "F22", F23 => "F23", F24 => "F24", F25 => "F25",
    Kp0 => "KP0", Kp1 => "KP1", Kp2 => "KP2", Kp3 => "KP3", Kp4 => "KP4",
    Kp5 => "KP5", Kp6 => "KP6", Kp7 => "KP7", Kp8 => "KP8", Kp9 => "KP9",
    KpEnter => "KPENTER", KpPlus => "KPPLUS", KpMinus => "KPMINUS", KpStar => "KPSTAR", KpSlash => "KPSLASH", KpPeriod => "KPPERIOD",
    KpEquals => "KPEQUALS",
    Mouse1 => "MOUSE1", Mouse2 => "MOUSE2", Mouse3 => "MOUSE3", Mouse4 => "MOUSE4",
    Mouse5 => "MOUSE5", Mouse6 => "MOUSE6", Mouse7 => "MOUSE7", Mouse8 => "MOUSE8",
    WheelUp => "MWHEELUP", WheelDown => "MWHEELDOWN",
    // A Steam Controller's buttons (see pad.rs), by their printed labels. The left stick pushed
    // past a threshold is a key per direction.
    PadA => "PAD_A", PadB => "PAD_B", PadX => "PAD_X", PadY => "PAD_Y",
    PadView => "PAD_VIEW", PadMenu => "PAD_MENU", PadLb => "PAD_LB", PadRb => "PAD_RB",
    PadL3 => "PAD_L3", PadR3 => "PAD_R3",
    PadDUp => "PAD_DUP", PadDDown => "PAD_DDOWN", PadDLeft => "PAD_DLEFT", PadDRight => "PAD_DRIGHT",
    PadLGrip1 => "PAD_LGRIP1", PadRGrip1 => "PAD_RGRIP1", PadLGrip2 => "PAD_LGRIP2", PadRGrip2 => "PAD_RGRIP2",
    PadLt => "PAD_LT", PadRt => "PAD_RT", PadLPad => "PAD_LPAD", PadRPad => "PAD_RPAD", PadMisc => "PAD_MISC",
    PadLUp => "PAD_LUP", PadLDown => "PAD_LDOWN", PadLLeft => "PAD_LLEFT", PadLRight => "PAD_LRIGHT",
    // Held by the pad as toggles: a stick click while aiming leans that way until the next one
    PadLeanL => "PAD_LEANL", PadLeanR => "PAD_LEANR",
    // Both shoulder buttons pressed together: the mapper presses it in place of the two (see pad.rs)
    PadLbRb => "PAD_LBRB",
    // X held for half a second: the mapper presses it in place of PAD_X, which then waits to
    // see a tap (see pad.rs)
    PadXHold => "PAD_XHOLD",
    // The same for Y and for each d-pad button: the plain input is its tap, these its hold
    PadYHold => "PAD_YHOLD",
    PadDUpHold => "PAD_DUPHOLD", PadDDownHold => "PAD_DDOWNHOLD", PadDLeftHold => "PAD_DLEFTHOLD", PadDRightHold => "PAD_DRIGHTHOLD",
    // What a tap, a double tap and a hold of the pad's left shoulder button and of the mouse's
    // forward side button are, once the gesture has been told from the press (see gesture.rs)
    PadLbTap => "PAD_LBTAP", PadLbDouble => "PAD_LBDOUBLE", PadLbHold => "PAD_LBHOLD",
    Mouse5Tap => "MOUSE5TAP", Mouse5Double => "MOUSE5DOUBLE", Mouse5Hold => "MOUSE5HOLD",
}

impl Input {
    /// A pad's button (or a gesture of one), not a key or the mouse
    pub fn is_pad(self) -> bool {
        self.name().starts_with("PAD_")
    }

    /// A mouse button, the wheel, or a gesture of the forward side button
    pub fn is_mouse(self) -> bool {
        use Input::*;
        matches!(self, Mouse1 | Mouse2 | Mouse3 | Mouse4 | Mouse5 | Mouse6 | Mouse7 | Mouse8 | WheelUp | WheelDown | Mouse5Tap | Mouse5Double | Mouse5Hold)
    }

    /// The left stick pushed past its threshold one way (a pad's stick read as keys)
    pub fn is_stick(self) -> bool {
        matches!(self, Input::PadLUp | Input::PadLDown | Input::PadLLeft | Input::PadLRight)
    }

    pub fn from_name(name: &str) -> Option<Input> {
        Input::ALL.iter().copied().find(|i| i.name().eq_ignore_ascii_case(name))
    }

    pub fn is_wheel(self) -> bool {
        matches!(self, Input::WheelUp | Input::WheelDown)
    }

    /// The keys that chat and the console use for typing. WORLD1 and WORLD2 type characters
    /// on non-US keyboards.
    pub fn types_text(self) -> bool {
        (Input::A..=Input::Grave).contains(&self) || (Input::Kp0..=Input::KpEquals).contains(&self)
            || matches!(self, Input::Space | Input::Enter | Input::Backspace | Input::World1 | Input::World2)
    }

    /// Why ESCAPE and GRAVE cannot be bound
    pub fn reserved(self) -> Option<&'static str> {
        match self {
            Input::Escape => Some("ESCAPE is reserved: it quits the game, or closes the console"),
            Input::Grave => Some("GRAVE is reserved: it opens and closes the console"),
            _ => None,
        }
    }
}

/// An action that lasts while its key is held
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Action {
    Forward,
    Back,
    MoveLeft,
    MoveRight,
    PeekLeft,
    PeekRight,
    Attack,
    Walk,
    Speed,
    TurnLeft,
    TurnRight,
    LookUp,
    LookDown,
    CenterView,
}

impl Action {
    pub const COUNT: usize = Action::ALL.len();
    pub const ALL: [Action; 14] = [Action::Forward, Action::Back, Action::MoveLeft, Action::MoveRight, Action::PeekLeft, Action::PeekRight, Action::Attack, Action::Walk, Action::Speed, Action::TurnLeft, Action::TurnRight, Action::LookUp, Action::LookDown, Action::CenterView];

    pub fn name(self) -> &'static str {
        match self {
            Action::Forward => "+forward",
            Action::Back => "+back",
            Action::MoveLeft => "+moveleft",
            Action::MoveRight => "+moveright",
            Action::PeekLeft => "+peekleft",
            Action::PeekRight => "+peekright",
            Action::Attack => "+attack",
            Action::Walk => "+walk",
            Action::Speed => "+speed",
            Action::TurnLeft => "+turnleft",
            Action::TurnRight => "+turnright",
            Action::LookUp => "+lookup",
            Action::LookDown => "+lookdown",
            Action::CenterView => "+centerview",
        }
    }

    pub fn from_name(name: &str) -> Option<Action> {
        Action::ALL.iter().copied().find(|a| a.name().eq_ignore_ascii_case(name))
    }
}

/// The planning map's keys: what each is for, by the word a `planbind` line uses, and its key in the
/// original's key map
pub const PLAN_KEYS: [(&str, Input); 14] = [
    ("turnleft", Input::Q), ("turnright", Input::E), ("forward", Input::W), ("back", Input::S), ("left", Input::A), ("right", Input::D),
    ("zoomin", Input::RightBracket), ("zoomout", Input::LeftBracket), ("up", Input::UpArrow), ("down", Input::DownArrow),
    ("tiltup", Input::Equals), ("tiltdown", Input::Minus), ("view3d", Input::V), ("delete", Input::Delete),
];

/// The default bindings, as console lines
pub const DEFAULT_BINDS: &[&str] = &[
    // As the Black Ops key map has them (its keymap.kmp), for every action the game
    // has here: moving, peeking, running, crouching, use, fire, aim, reload, the weapons and the
    // team's orders
    "bind W +forward",
    "bind S +back",
    "bind A +moveleft",
    "bind D +moveright",
    "bind Q +peekleft",
    "bind E +peekright",
    "bind MOUSE1 +attack",
    "bind MOUSE2 +walk",
    "bind LEFTSHIFT +speed",
    "bind C togglecrouch",
    "bind SPACE use",
    "bind BACKSPACE use",
    "bind R reload",
    "bind B firemode",
    // The original's five keys for weapons and items: primary, secondary, the two items, and (on N, below) the next.
    // The commands `gun`, `grenade` and `item` have the pad's buttons
    "bind 1 primary",
    "bind 2 secondary",
    "bind 3 item1",
    "bind 4 item2",
    // The original's Center View: the view level while held
    "bind KP5 +centerview",
    // Night vision (the original's Toggle Night Vision); a tap of the aim button is the original's Toggle Sniper Mode
    "bind 5 nightvision",
    // The strip's pages: G the teams' maps, U the orders page. Setting off the charges has no key in
    // the original's map, so it stays a command of ours, on O
    "bind G \"actionbar maps\"",
    "bind U \"actionbar orders\"",
    "bind O detonate",
    // The map: T shows it on the whole screen, or puts it back (the original's Toggle Map Fullscreen); the
    // brackets zoom every map window in and out (Map Zoom In, Map Zoom Out); Backslash has each map window
    // watch the next member of its team (Watch Next Member in Map). On the pad, holding the d-pad down
    // opens and closes it
    "bind T map",
    "bind RIGHTBRACKET \"map zoomin\"",
    "bind LEFTBRACKET \"map zoomout\"",
    "bind BACKSLASH \"map watchnext\"",
    "bind F1 view",
    // The original's Toggle Auto Aim
    "bind F4 autoaim",
    // The over-the-shoulder camera (the setting cam3p_modern): P swaps the shoulder it sits over, and so does
    // a click of the pad's right stick
    "bind P \"toggle cam3p_left\"",
    // The wheel steps the zoom, as in the shooters that zoom with it: up one step in, down one step out
    "bind MWHEELUP \"zoom in\"",
    "bind MWHEELDOWN \"zoom out\"",
    // The 3D view's size steps (Expand and Shrink Cinema Window) on = and -
    "bind EQUALS \"viewsize bigger\"",
    "bind MINUS \"viewsize smaller\"",
    // STATUS DISPLAY on the original's 6, the reticle on its F3, and the game stopped on the Pause
    // key. The `speed` commands have no key until the player gives them one
    "bind 6 status",
    "bind F3 reticle",
    "bind PAUSE pause",
    "bind F \"squad hold\"",
    // The team's commands, on the keys of the original's map: Page Up and Page Down change the team,
    // F holds it (above), Z and V change its mode and speed, 7 asks for its status, J K L M give the
    // go codes, / is the original's observer mode (Toggle Follow Mode in its key map), . is our
    // team's follow-or-run-plan switch (a key the original leaves free), H and Y are hold control
    // and sniper control, and the NumPad's
    // 1 2 3 7 8 9 are the room orders, which go where the player looks. Regroup is the pad's down
    // button, and `squad fallin` anywhere.
    "bind PAGEUP \"team prev\"",
    "bind PAGEDOWN \"team next\"",
    "bind Z \"team roe\"",
    "bind V \"team speed\"",
    "bind 7 \"team status\"",
    "bind J \"gocode a\"",
    "bind K \"gocode b\"",
    "bind L \"gocode c\"",
    "bind M \"gocode d\"",
    "bind SLASH \"team observe\"",
    "bind PERIOD \"team follow\"",
    "bind H \"team holdcontrol\"",
    "bind Y \"team snipercontrol\"",
    "bind KP1 \"team flash\"",
    "bind KP2 \"team frag\"",
    "bind KP3 \"team breach\"",
    "bind KP7 \"team snipe\"",
    // Not in the original: a Snipe post taken where the leader stands (the `snipe_anywhere` setting), on the NumPad's minus
    "bind KPMINUS \"team snipehere\"",
    "bind KP8 \"team cover\"",
    "bind KP9 \"team defend\"",
    // Not in the original: the team searches (the rooms joined by open doorways) on 4, carefully on
    // 6, and stops on 0; the NumPad keys the original's map leaves free
    "bind KP4 \"team search\"",
    "bind KP6 \"team searchcareful\"",
    "bind KP0 \"team searchstop\"",
    // Not in the original: every team searches, sharing the level between them, on the NumPad's plus,
    // which no binding uses (`team searchstop all` stops them; `team search red` sends one team)
    "bind KPPLUS \"team search all\"",
    // The original's Select Next Weapon/Item. Skipping a waypoint (`team skip`) has the pad's d-pad right
    "bind N nextitem",
    // Not in the original: send the team to where the player looks
    "bind X \"squad go\"",
    // Not in the original, whose map has the team keys (Page Up, Page Down) for stage 2: take over the next
    // living member of the team
    "bind TAB \"squad next\"",
    // Development, on keys the game's own map leaves free
    "bind F2 dump",
    // The same mark from the pad: the `...` button (an Xbox pad's share button, a DualSense's mute)
    "bind PAD_MISC dump",
    "bind F5 freefly",
    "bind F6 restart",
    "bind F7 clip",
    "bind F8 mark",
    "bind F9 cull",
    "bind F10 \"toggle r_textured\"",
    "bind F11 \"toggle r_collisions\"",
    // A Steam Controller: the left stick moves; the right stick, right trackpad and gyro look
    "bind PAD_LUP +forward",
    "bind PAD_LDOWN +back",
    "bind PAD_LLEFT +moveleft",
    "bind PAD_LRIGHT +moveright",
    "bind PAD_RT +attack",
    "bind PAD_LT +walk",
    "bind PAD_L3 +speed",
    // LB is the smart command: a tap, or on a teammate a select; a double tap falls the team in; a
    // hold is the command list's (see gesture.rs). Peeking is the lean toggle, LT + a stick click.
    "bind PAD_LBTAP \"squad smart\"",
    "bind PAD_LBDOUBLE \"squad fallin\"",
    "bind PAD_A use",
    "bind PAD_B togglecrouch",
    "bind PAD_X reload",
    "bind PAD_XHOLD firemode",
    // Guns and equipment: Y takes out the gun, or with it out the other gun; held, it takes out
    // the next gadget (a second hold puts it away); RB takes out the grenade, or the next kind
    "bind PAD_Y gun",
    "bind PAD_YHOLD item",
    "bind PAD_RB grenade",
    "bind PAD_RGRIP1 grenade",
    "bind PAD_VIEW view",
    "bind PAD_R3 \"toggle cam3p_left\"",
    // The d-pad, one job for a tap and another for a hold. Up: the team's rules of engagement,
    // and night vision. Down: team hold, and the full map (fall in is LB's double tap). Left: sniper control,
    // and the previous team. Right: skip the waypoint, and the next team.
    "bind PAD_DUP \"team roe\"",
    "bind PAD_DUPHOLD nightvision",
    "bind PAD_DDOWN \"squad hold\"",
    "bind PAD_DDOWNHOLD map",
    "bind PAD_DLEFT \"team snipercontrol\"",
    "bind PAD_DLEFTHOLD \"team prev\"",
    "bind PAD_DRIGHT \"team skip\"",
    "bind PAD_DRIGHTHOLD \"team next\"",
    // The lower grips take over the next living teammate
    "bind PAD_LGRIP2 \"squad next\"",
    // Search, until the command list has a row for it: the upper left grip (it is stopped by a fall
    // in, LB's double tap, or a hold, the d-pad's down)
    "bind PAD_LGRIP1 \"team search\"",
    // Every team searches, on every pad: LB and RB together, as on a couch
    "bind PAD_LBRB \"team search all\"",
    "bind PAD_RGRIP2 \"squad next\"",
    // The mouse's forward side button has the same gestures as LB
    "bind MOUSE5TAP \"squad smart\"",
    "bind MOUSE5DOUBLE \"squad fallin\"",
    "bind PAD_LEANL +peekleft",
    "bind PAD_LEANR +peekright",
];

/// A set of keys and mouse buttons that is set over the built-in bindings, by `bindpreset NAME`
pub struct Preset {
    pub name: &'static str,
    pub about: &'static str,
    /// Console lines, run after the built-in bindings are put back
    pub lines: &'static [&'static str],
}

/// The presets. The built-in bindings are the original's own key map and stay the default; a preset
/// only moves keys.
pub const PRESETS: &[Preset] = &[
    Preset { name: "original", about: "the built-in bindings: the original's key map", lines: &[] },
    Preset { name: "tactical", about: "the keys and mouse buttons of an earlier squad shooter's default layout: WASD, the arrow's run, right mouse runs and Shift aims, R holds the team, Z reloads, F cycles the rules of engagement, T is sniper control, N skips the waypoint, Page Up and Page Down the next and previous team, 6 the full-screen map", lines: TACTICAL },
];

/// What each key does there, for each action the layout has that this game has too; the keys the
/// layout has for what this game has not (the map, voice chat, posture steps past crouching, the
/// door wheel) are left to what they were or freed, and what was on a key the layout uses is moved
/// to one it leaves empty
const TACTICAL: &[&str] = &[
    // Moving: the arrow key is forward as well
    "bind UPARROW +forward",
    // Right mouse is run, and Shift (the layout's zoom) is aim
    "bind MOUSE2 +speed",
    "bind LEFTSHIFT +walk",
    // Reload is Z, and R holds the team, as the layout's toggle team hold
    "bind Z reload",
    "bind R \"squad hold\"",
    // F is the rules of engagement, T sniper control; Page Up is the next team, Page Down the previous
    "bind F \"team roe\"",
    "bind T \"team snipercontrol\"",
    "bind PAGEUP \"team next\"",
    "bind PAGEDOWN \"team prev\"",
    // The layout's 7 picks an operative to play and 8 is the team status; End is the next member
    "bind 7 \"squad next\"",
    "bind 8 \"team status\"",
    "bind END \"squad next\"",
    // The layout steps the posture down on X; this game has crouch and stand
    "bind X togglecrouch",
    // N skips the waypoint (the built-in bindings have the next weapon or item here)
    "bind N \"team skip\"",
    // Keys the layout gives to what this game has not (the game stats, the map, voice chat and
    // messages, all teams hold) go quiet, and what was on them moves to keys the layout leaves empty.
    // G is the layout's map key, so the strip's maps page has no key here; O still sets off the charges.
    // T stays sniper control, so the full-screen map moves to 6, which the layout leaves empty
    "unbind TAB",
    "unbind G",
    "unbind H",
    "unbind Y",
    "unbind V",
    "bind INSERT detonate",
    "bind I \"team speed\"",
    "bind P \"team holdcontrol\"",
    "bind KP5 \"squad go\"",
    "bind 6 map",
];

/// Which actions are held. Each key holds at most one action, and scripts hold actions
/// directly. An action is down while any key or script holds it.
pub struct Holds {
    by_input: [Option<Action>; Input::COUNT],
    holders: [u8; Action::COUNT],
    // Script holds, one bit per action
    script: u16,
}

const _: () = assert!(Action::COUNT <= 16, "script holds are bits of a u16");

impl Default for Holds {
    fn default() -> Self {
        Holds { by_input: [None; Input::COUNT], holders: [0; Action::COUNT], script: 0 }
    }
}

impl Holds {
    // A second press of a key that already holds an action is ignored
    pub fn press(&mut self, input: Input, action: Action) {
        let slot = &mut self.by_input[input as usize];
        if slot.is_none() {
            *slot = Some(action);
            self.holders[action as usize] += 1;
        }
    }

    // Ends the action this key started, even if the key was rebound since
    pub fn release(&mut self, input: Input) -> Option<Action> {
        let action = self.by_input[input as usize].take()?;
        self.holders[action as usize] -= 1;
        Some(action)
    }

    pub fn script(&mut self, action: Action, on: bool) {
        let bit = 1 << action as u16;
        self.script = if on { self.script | bit } else { self.script & !bit };
    }

    pub fn down(&self, action: Action) -> bool {
        self.holders[action as usize] > 0 || self.script & (1 << action as u16) != 0
    }

    // Releases every key. Script holds stay.
    pub fn release_inputs(&mut self) {
        self.by_input = [None; Input::COUNT];
        self.holders = [0; Action::COUNT];
    }

    pub fn clear(&mut self) {
        self.release_inputs();
        self.script = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f4_toggles_auto_aim_and_no_pad_button_does() {
        let binds: Vec<&str> = DEFAULT_BINDS.iter().copied().filter(|l| l.ends_with(" autoaim")).collect();
        assert_eq!(binds, ["bind F4 autoaim"]);
    }

    #[test]
    fn names_round_trip_in_any_case() {
        for &i in Input::ALL {
            assert_eq!(Input::from_name(i.name()), Some(i));
            assert_eq!(Input::from_name(&i.name().to_ascii_lowercase()), Some(i));
        }
        assert_eq!(Input::from_name("uparrow"), Some(Input::UpArrow));
        assert_eq!(Input::from_name("nokey"), None);
        assert_eq!(Input::from_name(""), None);
    }

    #[test]
    fn names_are_unique_and_indexes_follow_the_order() {
        let mut names: Vec<_> = Input::ALL.iter().map(|i| i.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Input::COUNT);
        assert!(Input::ALL.iter().enumerate().all(|(n, i)| *i as usize == n));
        assert!(Action::ALL.iter().enumerate().all(|(n, a)| *a as usize == n));
    }

    #[test]
    fn wheels_and_reserved() {
        assert!(Input::WheelUp.is_wheel() && Input::WheelDown.is_wheel());
        assert!(!Input::Mouse1.is_wheel());
        assert!(Input::Escape.reserved().is_some() && Input::Grave.reserved().is_some());
        assert!(Input::A.reserved().is_none());
    }

    #[test]
    fn text_keys() {
        for i in [Input::A, Input::Z, Input::Num0, Input::Grave, Input::Space, Input::Enter, Input::Backspace, Input::Kp0, Input::KpEnter, Input::KpEquals, Input::World1, Input::World2] {
            assert!(i.types_text(), "{i:?}");
        }
        for i in [Input::Tab, Input::Escape, Input::F2, Input::LeftShift, Input::UpArrow, Input::Mouse1, Input::WheelUp] {
            assert!(!i.types_text(), "{i:?}");
        }
    }

    #[test]
    fn action_names() {
        for a in Action::ALL {
            assert_eq!(Action::from_name(a.name()), Some(a));
            assert_eq!(Action::from_name(&a.name().to_ascii_uppercase()), Some(a));
        }
        assert_eq!(Action::from_name("forward"), None);
    }

    #[test]
    fn duplicate_press_and_stray_release() {
        let mut h = Holds::default();
        h.press(Input::W, Action::Forward);
        h.press(Input::W, Action::Back);
        assert!(!h.down(Action::Back));
        assert_eq!(h.release(Input::W), Some(Action::Forward));
        assert!(!h.down(Action::Forward));
        assert_eq!(h.release(Input::W), None);
        assert!(!h.down(Action::Forward));
    }

    #[test]
    fn two_keys_hold_one_action() {
        let mut h = Holds::default();
        h.press(Input::W, Action::Forward);
        h.press(Input::UpArrow, Action::Forward);
        h.release(Input::W);
        assert!(h.down(Action::Forward));
        h.release(Input::UpArrow);
        assert!(!h.down(Action::Forward));
    }

    // The original's turn and look keys, which come with no key
    #[test]
    fn the_turn_and_look_keys_are_actions_with_no_key_bound() {
        for name in ["+turnleft", "+turnright", "+lookup", "+lookdown"] {
            assert!(Action::from_name(name).is_some(), "{name}");
            let bound = |line: &&str| line.split_whitespace().any(|w| w.trim_matches('"') == name);
            assert!(!DEFAULT_BINDS.iter().any(bound) && !PRESETS.iter().flat_map(|p| p.lines).any(bound), "{name}");
        }
    }

    // The original's Center View: held, and on its keypad 5
    #[test]
    fn center_view_is_held_on_the_keypads_5() {
        assert!(Action::from_name("+centerview").is_some());
        assert!(DEFAULT_BINDS.contains(&"bind KP5 +centerview"));
    }

    #[test]
    fn script_holds_beside_keys() {
        let mut h = Holds::default();
        h.script(Action::Forward, true);
        h.script(Action::Attack, true);
        h.press(Input::W, Action::Forward);
        assert!(h.down(Action::Forward) && h.down(Action::Attack));
        h.release_inputs();
        assert!(h.down(Action::Forward));
        h.script(Action::Forward, false);
        assert!(!h.down(Action::Forward) && h.down(Action::Attack));
        h.clear();
        assert!(!h.down(Action::Attack));
        // Releasing W after clear() does nothing
        assert_eq!(h.release(Input::W), None);
    }
}
