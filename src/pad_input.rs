//! The game pad in the client (a Steam Controller, an Xbox pad, a DualSense): reads it once a
//! frame and hands its presses and view turns to the input routing (see input.rs). Built without the `pad` feature, or with no
//! pad plugged in, it does nothing.

use rogue_reborn::pad::pointer::{Ev, Frame, Pointer};
use rogue_reborn::pad::{Mapper, MapperCfg, PadOut, PadState};
use rogue_reborn::shell::pointer::PointerMenu;

#[cfg(feature = "pad")]
use rogue_reborn::pad::sdl::SdlPad;

/// How often to look for a pad when none is open, in seconds
#[cfg(feature = "pad")]
const RETRY_SECS: f32 = 3.0;

#[derive(Default)]
pub struct PadInput {
    enabled: bool,
    #[cfg(feature = "pad")]
    reader: Option<SdlPad>,
    /// A controller has been in use, or a split screen's window has looked for its own and not found it
    #[cfg(feature = "pad")]
    had: bool,
    // Seconds until the next look for a pad
    #[cfg(feature = "pad")]
    retry: f32,
    // Whether the advice about a pad this user cannot open has been printed
    #[cfg(feature = "pad")]
    advised: bool,
    mapper: Mapper,
    // The right stick's pointer, the menu it is over (none: play) and what it has done since last taken
    pointer: Pointer,
    menu: Option<PointerMenu>,
    events: Vec<Ev>,
    // The pad as read by the last `poll`, for a user that wants the stick values themselves
    state: Option<PadState>,
    last: Option<std::time::Instant>,
    // Whether the open pad's left stick has been read centred once (`pad::settle_stick`)
    #[cfg(feature = "pad")]
    settled: bool,
    // Whether the stick's reading before it was centred has been printed for this pad
    #[cfg(feature = "pad")]
    noted: bool,
}

impl PadInput {
    /// Reads a pad when one is plugged in. `RR_PAD_GYRO` (off, always, zoomed) sets the gyro;
    /// zoomed aims with it while +walk is held.
    pub fn on() -> PadInput {
        let mut cfg = MapperCfg::default();
        if let Some(mode) = std::env::var("RR_PAD_GYRO").ok().and_then(|v| rogue_reborn::pad::gyro::GyroMode::parse(&v)) {
            cfg.gyro.mode = mode;
        }
        PadInput { enabled: true, mapper: Mapper::new(cfg), ..PadInput::default() }
    }

    /// The same for the menus, where every button is plain: a d-pad press moves the focus at
    /// once, and no button waits to see whether it is a tap or a hold
    pub fn on_menus() -> PadInput {
        let mut pad = PadInput::on();
        pad.mapper.cfg.timed = false;
        pad
    }

    /// Modern handling: the aim blend the stick's slowing is eased in with (none: it is whole at the press)
    pub fn set_aim_ease(&mut self, blend: Option<f32>) {
        self.mapper.aim_ease = blend;
    }

    /// Whether a door is ahead for the d-pad's taps (`Mapper::door`)
    pub fn set_door(&mut self, ahead: Option<usize>) {
        self.mapper.door = ahead;
    }

    /// What the pad did since the last call. `aiming`: +walk is held.
    pub fn poll(&mut self, aiming: bool) -> Vec<PadOut> {
        if !self.enabled {
            return Vec::new();
        }
        // A hitch is not a long turn
        let now = std::time::Instant::now();
        let dt = self.last.replace(now).map_or(0.0, |t| (now - t).as_secs_f32().min(0.1));
        #[cfg(feature = "pad")]
        {
            if self.reader.is_none() {
                self.retry -= dt;
                if self.retry > 0.0 {
                    return Vec::new();
                }
                self.retry = RETRY_SECS;
                self.open();
            }
            let Some(reader) = self.reader.as_mut() else { return Vec::new() };
            match reader.poll() {
                Some(mut state) => {
                    let (was, read) = (self.settled, (state.lx, state.ly));
                    rogue_reborn::pad::settle_stick(&mut state, &mut self.settled, self.mapper.cfg.move_dead_zone);
                    if !self.settled && !self.noted {
                        self.noted = true;
                        eprintln!("[pad] the left stick reads ({:.2}, {:.2}) before it was centred: not taken until it is", read.0, read.1);
                    }
                    if !was && self.settled && self.noted {
                        eprintln!("[pad] the left stick is centred");
                    }
                    return self.frame(state, dt, aiming);
                }
                None => {
                    eprintln!("[pad] the pad is gone");
                    self.reader = None;
                    self.state = None;
                    self.mouse_moved();
                    return self.mapper.release_all();
                }
            }
        }
        #[cfg(not(feature = "pad"))]
        {
            let _ = (dt, aiming);
            Vec::new()
        }
    }

    /// One frame of the pad as read: the pointer takes what is its own, the rest are inputs and looks
    #[cfg(any(feature = "pad", test))]
    fn frame(&mut self, mut state: PadState, dt: f32, aiming: bool) -> Vec<PadOut> {
        let menu = self.menu.as_ref().map(|m| Frame { dt, screen: m.screen, origin: m.origin, areas: &m.areas });
        self.events.extend(self.pointer.step(&mut state, menu.as_ref()));
        let out = self.mapper.update(&state, dt, aiming);
        self.state = Some(state);
        out
    }

    /// The menu the pad is over, for its pointer (none: there is none)
    pub fn set_menu(&mut self, menu: Option<PointerMenu>) {
        self.menu = menu;
    }

    /// What the pointer has done since the last call
    pub fn take_pointer(&mut self) -> Vec<Ev> {
        std::mem::take(&mut self.events)
    }

    /// The mouse moved (or the pad went): the pointer gives way
    pub fn mouse_moved(&mut self) {
        self.events.extend(self.pointer.mouse_moved());
    }

    /// The pad as the last `poll` read it; none with no pad open
    pub fn state(&self) -> Option<&PadState> {
        self.state.as_ref()
    }

    /// Whether a stick of a pad turns the view up and down
    pub fn turns_pitch(&self) -> bool {
        self.state.is_some() && self.mapper.cfg.look_per_sec > 0.0
    }

    /// The pad tuning in use
    pub fn cfg(&self) -> &MapperCfg {
        &self.mapper.cfg
    }

    /// Whether the controller that was in use is gone
    pub fn lost(&self) -> bool {
        #[cfg(feature = "pad")]
        {
            self.had && self.reader.is_none()
        }
        #[cfg(not(feature = "pad"))]
        {
            false
        }
    }

    /// How far the left stick is pushed (see `Mapper::walk_push`)
    pub fn walk_push(&self) -> u8 {
        self.mapper.walk_push()
    }

    /// The player runs: a lean a stick click toggled goes, and the key-ups come back
    pub fn drop_lean(&mut self) -> Vec<PadOut> {
        self.mapper.drop_lean()
    }

    #[cfg(feature = "pad")]
    fn open(&mut self) {
        let found = match crate::split::window() {
            Some((pad, claims)) => SdlPad::open_id(pad, claims),
            None => SdlPad::open(),
        };
        match found {
            Ok(Some(pad)) => {
                eprintln!("[pad] {} ({}), gyro: {}, trackpads: {}", pad.name, pad.kind.label(), pad.has_gyro, pad.touchpads);
                self.reader = Some(pad);
                self.had = true;
                self.settled = false;
                self.noted = false;
            }
            Ok(None) => {
                self.had |= crate::split::window().is_some();
                if !self.advised {
                    self.advised = true;
                    if let Some(advice) = rogue_reborn::pad::detect::advice(&rogue_reborn::pad::detect::detect()) {
                        eprintln!("[pad] {advice}");
                    }
                }
            }
            Err(e) => {
                eprintln!("[pad] SDL could not look for a pad: {e}. The pad is off.");
                self.enabled = false;
            }
        }
    }

    /// How the pad in use prints its buttons: a Steam Controller (or Steam's virtual pad) has its
    /// own, a DualSense names its face buttons cross, circle, and any other pad is an Xbox's
    pub fn labels(&self) -> rogue_reborn::testrun_keys::PadLabels {
        use rogue_reborn::testrun_keys::PadLabels;
        #[cfg(feature = "pad")]
        {
            use rogue_reborn::pad::detect::Kind;
            match self.reader.as_ref().map(|r| r.kind) {
                Some(Kind::DualSense) => PadLabels::PlayStation,
                Some(k) if k.is_steam_controller() || k == Kind::SteamVirtual => PadLabels::Steam,
                _ => PadLabels::Xbox,
            }
        }
        #[cfg(not(feature = "pad"))]
        {
            PadLabels::Xbox
        }
    }

    /// The keys went to a new owner (the console, the lobby): the pad's held inputs are
    /// let go; a button still held counts again only once it is let go and pressed anew
    pub fn let_go(&mut self) {
        self.mapper.release_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::binds::Input;
    use rogue_reborn::pad::pointer::{Click, Ev};
    use rogue_reborn::pad::PadState;
    use rogue_reborn::shell::pointer::PointerMenu;

    fn menu() -> Option<PointerMenu> {
        Some(PointerMenu { screen: [0.0, 0.0, 640.0, 480.0], origin: Some([100.0, 100.0]), areas: Vec::new() })
    }

    // In a menu the stick's pointer takes RT and the right stick from the keys; hidden, or with no menu, they are the
    // pad's inputs as before
    #[test]
    fn a_menus_pointer_takes_the_triggers_from_the_keys() {
        let rt = Input::PadRt;
        let keys = |out: &[PadOut]| out.iter().filter(|o| matches!(o, PadOut::Key(i, _) if *i == rt)).count();
        let state = |rx: f32, trigger: f32| PadState { rx, rt: trigger, ..PadState::default() };
        let mut pad = PadInput::on_menus();
        pad.set_menu(menu());
        assert!(pad.take_pointer().is_empty());
        let out = pad.frame(state(1.0, 0.0), 0.1, false);
        assert!(!out.iter().any(|o| matches!(o, PadOut::Look(..))), "the stick is the pointer's: {out:?}");
        assert!(matches!(pad.take_pointer()[..], [Ev::Move(_)]));
        let out = pad.frame(state(0.0, 1.0), 0.1, false);
        assert_eq!(keys(&out), 0);
        assert_eq!(pad.take_pointer(), [Ev::Button(Click::Left, true)]);
        // The menu goes: the button is let go, and the held trigger is nothing to the game
        pad.set_menu(None);
        let out = pad.frame(state(0.0, 1.0), 0.1, false);
        assert_eq!(keys(&out), 0);
        assert!(matches!(pad.take_pointer()[..], [Ev::Button(Click::Left, false), Ev::Hide(_)]));
        pad.frame(state(0.0, 0.0), 0.1, false);
        assert_eq!(keys(&pad.frame(state(0.0, 1.0), 0.1, false)), 1, "pressed anew it is the game's");
    }

    #[test]
    fn a_mouse_moved_in_a_menu_takes_over_the_pads_pointer() {
        let mut pad = PadInput::on_menus();
        pad.set_menu(menu());
        pad.frame(PadState { rx: 1.0, ..PadState::default() }, 0.1, false);
        pad.take_pointer();
        pad.mouse_moved();
        assert!(matches!(pad.take_pointer()[..], [Ev::Hide(_)]));
    }

    // A pad that is read has a stick that looks up and down, unless its look has no speed
    #[test]
    fn a_pad_that_is_read_turns_the_view_up_and_down() {
        let mut pad = PadInput::default();
        assert!(!pad.turns_pitch(), "no pad");
        pad.frame(PadState::default(), 0.016, false);
        assert!(pad.turns_pitch());
        pad.mapper.cfg.look_per_sec = 0.0;
        assert!(!pad.turns_pitch());
    }
}
