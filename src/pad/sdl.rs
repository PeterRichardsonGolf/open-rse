//! The SDL3 reader: opens the Steam Controller through SDL's HIDAPI driver and reads one
//! [`PadState`] per frame. Steam Input is not used.
//!
//! This layer holds no mapping logic; it only converts SDL's values to [`PadState`].


use sdl3::gamepad::{Axis, Button, Gamepad};
use sdl3_sys::gamepad as sys;
use sdl3_sys::sensor::SDL_SENSOR_GYRO;

use super::detect::{GamepadType, Kind, PlayStationModel, classify, gamepad_type, preferred, touch_slots};
use super::trackpad::Touch;
use super::{Btn, PadState};

pub struct SdlPad {
    // Keeps SDL initialised for the pad's lifetime.
    _sdl: sdl3::Sdl,
    pad: Gamepad,
    pub name: String,
    pub kind: Kind,
    pub has_gyro: bool,
    pub touchpads: u16,
    /// The pad's family, for the pictures its prompts show
    family: GamepadType,
    /// Which PlayStation pad it is (None for any other), where its buttons' names differ
    ps_model: Option<PlayStationModel>,
    /// SDL buttons to ours, the face buttons resolved by their printed label.
    buttons: Vec<(Button, Btn)>,
    /// The same by SDL's raw button number, for button events.
    raw: Vec<(i32, Btn)>,
    id: sdl3_sys::joystick::SDL_JoystickID,
    /// Report times (seconds, SDL's clock) seen since the last [`SdlPad::take_reports`], with
    /// whether each is a sensor update (a heartbeat).
    reports: Vec<(f64, bool)>,
    /// The pad's own keyboard/mouse ("lizard mode") held away from the desktop and the game
    /// while we read it; released with the pad.
    pub lizard: super::lizard::LizardGrab,
}

/// SDL's raw numbers for [`BUTTONS`], in the same order.
const RAW: [sys::SDL_GamepadButton; 20] = [
    sys::SDL_GAMEPAD_BUTTON_SOUTH,
    sys::SDL_GAMEPAD_BUTTON_EAST,
    sys::SDL_GAMEPAD_BUTTON_WEST,
    sys::SDL_GAMEPAD_BUTTON_NORTH,
    sys::SDL_GAMEPAD_BUTTON_BACK,
    sys::SDL_GAMEPAD_BUTTON_START,
    sys::SDL_GAMEPAD_BUTTON_LEFT_SHOULDER,
    sys::SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER,
    sys::SDL_GAMEPAD_BUTTON_LEFT_STICK,
    sys::SDL_GAMEPAD_BUTTON_RIGHT_STICK,
    sys::SDL_GAMEPAD_BUTTON_DPAD_UP,
    sys::SDL_GAMEPAD_BUTTON_DPAD_DOWN,
    sys::SDL_GAMEPAD_BUTTON_DPAD_LEFT,
    sys::SDL_GAMEPAD_BUTTON_DPAD_RIGHT,
    sys::SDL_GAMEPAD_BUTTON_LEFT_PADDLE1,
    sys::SDL_GAMEPAD_BUTTON_RIGHT_PADDLE1,
    sys::SDL_GAMEPAD_BUTTON_LEFT_PADDLE2,
    sys::SDL_GAMEPAD_BUTTON_RIGHT_PADDLE2,
    sys::SDL_GAMEPAD_BUTTON_TOUCHPAD,
    sys::SDL_GAMEPAD_BUTTON_MISC1,
];

/// Our face button for the label SDL reports at a position (A, B, X, Y), else the position.
fn face(raw: *mut sys::SDL_Gamepad, pos: sys::SDL_GamepadButton, fallback: Btn) -> Btn {
    // SAFETY: `raw` is a live gamepad handle.
    let label = unsafe { sys::SDL_GetGamepadButtonLabel(raw, pos) };
    match label {
        sys::SDL_GAMEPAD_BUTTON_LABEL_A => Btn::South,
        sys::SDL_GAMEPAD_BUTTON_LABEL_B => Btn::East,
        sys::SDL_GAMEPAD_BUTTON_LABEL_X => Btn::West,
        sys::SDL_GAMEPAD_BUTTON_LABEL_Y => Btn::North,
        _ => fallback,
    }
}

const BUTTONS: [(Button, Btn); 20] = [
    (Button::South, Btn::South),
    (Button::East, Btn::East),
    (Button::West, Btn::West),
    (Button::North, Btn::North),
    (Button::Back, Btn::Back),
    (Button::Start, Btn::Start),
    (Button::LeftShoulder, Btn::LShoulder),
    (Button::RightShoulder, Btn::RShoulder),
    (Button::LeftStick, Btn::LStick),
    (Button::RightStick, Btn::RStick),
    (Button::DPadUp, Btn::DUp),
    (Button::DPadDown, Btn::DDown),
    (Button::DPadLeft, Btn::DLeft),
    (Button::DPadRight, Btn::DRight),
    (Button::LeftPaddle1, Btn::LGrip1),
    (Button::RightPaddle1, Btn::RGrip1),
    (Button::LeftPaddle2, Btn::LGrip2),
    (Button::RightPaddle2, Btn::RGrip2),
    // A DualSense's touchpad pressed in is the right trackpad's click; its mute button (an Xbox
    // pad's share button) is the `...` button
    (Button::Touchpad, Btn::RPadClick),
    (Button::Misc1, Btn::Misc),
];

fn axis(pad: &Gamepad, a: Axis) -> f32 {
    (f32::from(pad.axis(a)) / 32767.0).clamp(-1.0, 1.0)
}

/// The family SDL reports for a pad
fn sdl_family(t: sdl3::gamepad::GamepadType) -> GamepadType {
    use sdl3::gamepad::GamepadType as T;
    match t {
        T::Xbox360 | T::XboxOne => GamepadType::Xbox,
        T::PS3 | T::PS4 | T::PS5 => GamepadType::PlayStation,
        T::NintendoSwitchPro | T::NintendoSwitchJoyconLeft | T::NintendoSwitchJoyconRight | T::NintendoSwitchJoyconPair => GamepadType::Switch,
        T::Unknown | T::Standard => GamepadType::Other,
    }
}

/// Which PlayStation pad SDL reports, None for any other
fn sdl_ps_model(t: sdl3::gamepad::GamepadType) -> Option<PlayStationModel> {
    use sdl3::gamepad::GamepadType as T;
    match t {
        T::PS3 => Some(PlayStationModel::Ps3),
        T::PS4 => Some(PlayStationModel::Ps4),
        T::PS5 => Some(PlayStationModel::Ps5),
        _ => None,
    }
}

impl SdlPad {
    /// The pad's family: Valve's pads by their USB ids, any other by the type SDL gives it
    pub fn gamepad_type(&self) -> GamepadType {
        self.family
    }

    /// Which PlayStation pad it is (None for any other)
    pub fn ps_model(&self) -> Option<PlayStationModel> {
        if self.family == GamepadType::PlayStation { self.ps_model } else { None }
    }

    /// Opens a pad: a real Steam Controller if one is plugged in, else any other pad SDL knows
    /// (an Xbox pad, a DualSense), else Steam Input's virtual pad. `Ok(None)`: no pad.
    pub fn open() -> Result<Option<Self>, String> {
        // Set before init. Without it the pad stops reporting when the game window loses
        // focus, which on a laptop happens when another window is raised.
        sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
        // SDL otherwise turns SIGINT and SIGTERM into a quit event, which nothing here reads,
        // so the game could no longer be stopped by a signal
        sdl3::hint::set("SDL_NO_SIGNAL_HANDLERS", "1");
        let sdl = sdl3::init().map_err(|e| e.to_string())?;
        let sub = sdl.gamepad().map_err(|e| e.to_string())?;
        let ids = sub.gamepads().map_err(|e| e.to_string())?;
        let kinds: Vec<Kind> = ids.iter().map(|&id| {
            let valve = sub.vendor_for_id(id).zip(sub.product_for_id(id)).and_then(|(v, p)| classify(v, p));
            valve.unwrap_or(match sub.type_for_id(id) {
                sdl3::gamepad::GamepadType::Xbox360 | sdl3::gamepad::GamepadType::XboxOne => Kind::Xbox,
                sdl3::gamepad::GamepadType::PS5 => Kind::DualSense,
                _ => Kind::Gamepad,
            })
        }).collect();
        if let Some(i) = preferred(&kinds) {
            let (id, kind) = (ids[i], kinds[i]);
            let pad = sub.open(id).map_err(|e| e.to_string())?;
            let raw = pad.raw();
            // SAFETY: `raw` is the live handle `pad` owns. A gyro that will not switch on is
            // treated as none.
            let has_gyro = unsafe {
                sys::SDL_GamepadHasSensor(raw, SDL_SENSOR_GYRO) && sys::SDL_SetGamepadSensorEnabled(raw, SDL_SENSOR_GYRO, true)
            };
            let touchpads = pad.touchpads_count();
            let family = gamepad_type(pad.vendor_id().unwrap_or(0), pad.product_id().unwrap_or(0), sdl_family(pad.r#type()));
            let ps_model = sdl_ps_model(pad.r#type());
            let mut buttons = BUTTONS.to_vec();
            for (i, (pos, fallback)) in [
                (sys::SDL_GAMEPAD_BUTTON_SOUTH, Btn::South),
                (sys::SDL_GAMEPAD_BUTTON_EAST, Btn::East),
                (sys::SDL_GAMEPAD_BUTTON_WEST, Btn::West),
                (sys::SDL_GAMEPAD_BUTTON_NORTH, Btn::North),
            ]
            .into_iter()
            .enumerate()
            {
                buttons[i].1 = face(raw, pos, fallback);
            }
            let raw_map = RAW.iter().zip(&buttons).map(|(r, b)| (r.0, b.1)).collect();
            // SAFETY: `raw` is live.
            let pad_id = unsafe { sys::SDL_GetGamepadID(raw) };
            eprintln!(
                "[pad] face buttons (south, east, west, north) are {:?}",
                buttons[..4].iter().map(|b| b.1).collect::<Vec<_>>()
            );
            // Only a Steam Controller has a keyboard-and-mouse mode of its own to hold off
            let lizard = if kind.is_steam_controller() { super::lizard::LizardGrab::grab() } else { Default::default() };
            if kind.is_steam_controller() {
                eprintln!(
                    "[pad] lizard mode held off: {} input device(s) of the pad grabbed",
                    lizard.len()
                );
            }
            return Ok(Some(Self {
                lizard,
                name: pad.name().unwrap_or_default(),
                _sdl: sdl,
                pad,
                kind,
                has_gyro,
                touchpads,
                family,
                ps_model,
                buttons,
                raw: raw_map,
                id: pad_id,
                reports: Vec::new(),
            }));
        }
        Ok(None)
    }

    /// The raw joystick buttons (not the gamepad mapping): how many there are and which are
    /// down. For finding out what the pad reports beyond the standard buttons, such as a
    /// trackpad click; the probe example prints it.
    /// Raw joystick button `i` is down.
    fn raw_button(&self, i: i32) -> bool {
        // SAFETY: the gamepad handle is live; the joystick it returns is owned by SDL.
        unsafe {
            let joy = sys::SDL_GetGamepadJoystick(self.pad.raw());
            !joy.is_null() && sdl3_sys::joystick::SDL_GetJoystickButton(joy, i)
        }
    }

    /// Plays a haptic pulse as a short rumble: motor strengths 0..=65535, `ms` long. Whether the
    /// 2026 Steam Controller's driver honours it is unchecked on hardware; false when SDL
    /// refuses.
    pub fn rumble(&self, low: u16, high: u16, ms: u32) -> bool {
        // SAFETY: the gamepad handle is live; SDL copies the arguments.
        unsafe { sys::SDL_RumbleGamepad(self.pad.raw(), low, high, ms) }
    }

    pub fn raw_joystick_buttons(&self) -> (i32, Vec<i32>) {
        // SAFETY: the gamepad handle is live; the joystick it returns is owned by SDL and is
        // only used for these reads.
        unsafe {
            let joy = sys::SDL_GetGamepadJoystick(self.pad.raw());
            if joy.is_null() {
                return (0, Vec::new());
            }
            let n = sdl3_sys::joystick::SDL_GetNumJoystickButtons(joy);
            (n, (0..n).filter(|&i| sdl3_sys::joystick::SDL_GetJoystickButton(joy, i)).collect())
        }
    }

    fn touch(&self, touchpad: Option<u16>) -> Touch {
        let Some(touchpad) = touchpad.filter(|&t| t < self.touchpads) else {
            return Touch::default();
        };
        let (mut down, mut x, mut y, mut pressure) = (false, 0.0_f32, 0.0_f32, 0.0_f32);
        // SAFETY: the handle is live and the out pointers are valid locals.
        let ok = unsafe {
            sys::SDL_GetGamepadTouchpadFinger(
                self.pad.raw(),
                i32::from(touchpad),
                0,
                &mut down,
                &mut x,
                &mut y,
                &mut pressure,
            )
        };
        Touch {
            down: ok && down,
            x,
            y,
        }
    }

    /// Reads the pad now. `None` once it is unplugged.
    pub fn poll(&mut self) -> Option<PadState> {
        // SAFETY: plain SDL call; the gamepad subsystem is initialised for our lifetime.
        unsafe { sys::SDL_UpdateGamepads() };
        if !self.pad.connected() {
            return None;
        }
        let mut buttons = 0;
        for &(sdl, ours) in &self.buttons {
            if self.pad.button(sdl) {
                buttons |= ours.bit();
            }
        }
        // The trackpad clicks and the `...` button come only as raw joystick buttons (this reader
        // opens Steam Controllers only, see `detect::classify`).
        // Raw joystick buttons only mean these on a Steam Controller
        for i in Btn::RAW.into_iter().filter(|_| self.kind.is_steam_controller()) {
            if self.raw_button(i)
                && let Some(b) = Btn::from_raw(i)
            {
                buttons |= b.bit();
            }
        }
        let edges = self.button_edges();
        // SAFETY: plain SDL call.
        let now = unsafe { sdl3_sys::timer::SDL_GetTicksNS() } as f64 / 1e9;
        let gyro = if self.has_gyro {
            let mut d = [0.0_f32; 3];
            // SAFETY: the handle is live and `d` has the three floats a gyro reports.
            let ok = unsafe {
                sys::SDL_GetGamepadSensorData(self.pad.raw(), SDL_SENSOR_GYRO, d.as_mut_ptr(), 3)
            };
            ok.then_some(d)
        } else {
            None
        };
        Some(PadState {
            lx: axis(&self.pad, Axis::LeftX),
            ly: axis(&self.pad, Axis::LeftY),
            rx: axis(&self.pad, Axis::RightX),
            ry: axis(&self.pad, Axis::RightY),
            lt: axis(&self.pad, Axis::TriggerLeft).max(0.0),
            rt: axis(&self.pad, Axis::TriggerRight).max(0.0),
            buttons,
            left_pad: self.touch(touch_slots(self.touchpads).0),
            right_pad: self.touch(touch_slots(self.touchpads).1),
            gyro,
            edges,
            now,
        })
    }

    /// The reports (event times, heartbeat or not) since the last call.
    pub fn take_reports(&mut self) -> Vec<(f64, bool)> {
        std::mem::take(&mut self.reports)
    }

    /// This pad's button presses and releases since the last poll, with SDL's event times, so
    /// taps and holds are timed by the hand and not by the frame rate.
    fn button_edges(&mut self) -> Vec<(Btn, bool, f64)> {
        use sdl3_sys::events as ev;
        // SAFETY: plain SDL call; queues pending device events.
        unsafe { ev::SDL_PumpEvents() };
        let mut out = Vec::new();
        // Two ranges: axis and button events, then touchpad and sensor events. The device
        // events between them (added, removed, remapped) stay queued for whoever wants them.
        let ranges: [(u32, u32); 2] = [
            (ev::SDL_EVENT_GAMEPAD_AXIS_MOTION.into(), ev::SDL_EVENT_GAMEPAD_BUTTON_UP.into()),
            (ev::SDL_EVENT_GAMEPAD_TOUCHPAD_DOWN.into(), ev::SDL_EVENT_GAMEPAD_SENSOR_UPDATE.into()),
        ];
        let mut range = 0;
        while range < ranges.len() {
            let mut e = std::mem::MaybeUninit::<ev::SDL_Event>::zeroed();
            let (lo, hi) = ranges[range];
            // SAFETY: one event slot; SDL writes it when it returns 1.
            let n = unsafe { ev::SDL_PeepEvents(e.as_mut_ptr(), 1, ev::SDL_GETEVENT, lo, hi) };
            if n <= 0 {
                range += 1;
                continue;
            }
            // SAFETY: a gamepad event was returned, and every event starts with `common`.
            let (kind, stamp) = unsafe {
                let e = e.assume_init_ref();
                (e.common.r#type, e.common.timestamp as f64 / 1e9)
            };
            if kind == u32::from(ev::SDL_EVENT_GAMEPAD_BUTTON_DOWN)
                || kind == u32::from(ev::SDL_EVENT_GAMEPAD_BUTTON_UP)
            {
                // SAFETY: a gamepad button event, so `gbutton` is the active field.
                let b = unsafe { e.assume_init().gbutton };
                if b.which != self.id {
                    continue;
                }
                self.reports.push((stamp, false));
                if let Some(&(_, ours)) = self.raw.iter().find(|(r, _)| *r == i32::from(b.button)) {
                    out.push((ours, b.down, stamp));
                }
            } else {
                // SAFETY: axis, touchpad and sensor events all start `{type, reserved, timestamp,
                // which}`; the sensor event is the one that carries a heartbeat.
                let (which, heart) = unsafe {
                    let e = e.assume_init_ref();
                    if kind == u32::from(ev::SDL_EVENT_GAMEPAD_SENSOR_UPDATE) {
                        (e.gsensor.which, true)
                    } else if kind == u32::from(ev::SDL_EVENT_GAMEPAD_AXIS_MOTION) {
                        (e.gaxis.which, false)
                    } else {
                        (e.gtouchpad.which, false)
                    }
                };
                if which == self.id {
                    self.reports.push((stamp, heart));
                }
            }
        }
        // SDL also queues joystick-level events (axis, hat, button) and an "update complete"
        // per update, for every pad. Nobody reads them, so without this they fill SDL's queue
        // (65 535 events, a few minutes of play) and SDL then drops new events, the gyro
        // heartbeats and button presses with them. The device events stay queued as above.
        // SAFETY: plain SDL calls; they only drop queued events of these types.
        unsafe {
            ev::SDL_FlushEvents(
                ev::SDL_EVENT_JOYSTICK_AXIS_MOTION.into(),
                ev::SDL_EVENT_JOYSTICK_BUTTON_UP.into(),
            );
            ev::SDL_FlushEvents(
                ev::SDL_EVENT_JOYSTICK_BATTERY_UPDATED.into(),
                ev::SDL_EVENT_JOYSTICK_UPDATE_COMPLETE.into(),
            );
            ev::SDL_FlushEvents(
                ev::SDL_EVENT_GAMEPAD_UPDATE_COMPLETE.into(),
                ev::SDL_EVENT_GAMEPAD_STEAM_HANDLE_UPDATED.into(),
            );
        }
        out
    }
}
