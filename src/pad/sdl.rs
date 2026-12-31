//! The SDL3 reader: opens the Steam Controller through SDL's HIDAPI driver and reads one
//! [`PadState`] per frame. Steam Input is not used.
//!
//! This layer holds no mapping logic; it only converts SDL's values to [`PadState`].


use sdl3::gamepad::{Axis, Button, Gamepad};
use sdl3_sys::gamepad as sys;
use sdl3_sys::sensor::SDL_SENSOR_GYRO;

use super::detect::{GamepadType, Kind, PlayStationModel, classify, gamepad_type, for_players, pad_ids, is_pad, preferred, rebind, touch_slots, Listed, PadId};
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
    /// This window's lock on the pad (`open_id`)
    claim: Option<std::fs::File>,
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

/// What a pad's reader wants to know of one of SDL's events
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ev {
    /// SDL's raw button number, whether it went down, and when
    Button(u8, bool, f64),
    /// A report's time, and whether it is a sensor update (a heartbeat)
    Report(f64, bool),
}

/// The events of each open pad, by SDL's instance id. SDL has one queue for all pads: whichever pad is read first
/// empties it, and the others find theirs here
#[derive(Default)]
struct Inbox(std::collections::HashMap<u32, Vec<Ev>>);

impl Inbox {
    fn open(&mut self, id: u32) {
        self.0.entry(id).or_default();
    }

    fn close(&mut self, id: u32) {
        self.0.remove(&id);
    }

    /// Keep an event, if someone has its pad open
    fn put(&mut self, id: u32, ev: Ev) {
        if let Some(events) = self.0.get_mut(&id) {
            events.push(ev);
        }
    }

    fn take(&mut self, id: u32) -> Vec<Ev> {
        self.0.get_mut(&id).map(std::mem::take).unwrap_or_default()
    }
}

thread_local! {
    static INBOX: std::cell::RefCell<Inbox> = std::cell::RefCell::default();
}

/// What a pad is, by its USB ids or else the family SDL reports
fn kind_of(sub: &sdl3::GamepadSubsystem, id: sdl3::joystick::JoystickId) -> Kind {
    let valve = sub.vendor_for_id(id).zip(sub.product_for_id(id)).and_then(|(v, p)| classify(v, p));
    valve.unwrap_or(match sub.type_for_id(id) {
        sdl3::gamepad::GamepadType::Xbox360 | sdl3::gamepad::GamepadType::XboxOne => Kind::Xbox,
        sdl3::gamepad::GamepadType::PS5 => Kind::DualSense,
        _ => Kind::Gamepad,
    })
}

thread_local! {
    /// SDL with its pad support, kept from the first look for a pad to the thread's end
    static KEPT: std::cell::RefCell<Option<(sdl3::Sdl, sdl3::GamepadSubsystem)>> = const { std::cell::RefCell::new(None) };
}

/// SDL with its pad support, up to date on what is plugged in. Only the first call starts it: a
/// start holds the frame up for two frames' time, and with no pad this is asked every few seconds.
fn started() -> Result<(sdl3::Sdl, sdl3::GamepadSubsystem), String> {
    KEPT.with_borrow_mut(|kept| {
        if let Some((sdl, sub)) = kept {
            // SAFETY: plain SDL call; the gamepad subsystem is kept running by `kept`.
            unsafe { sys::SDL_UpdateGamepads() };
            return Ok((sdl.clone(), sub.clone()));
        }
        let sdl = sdl3::init().map_err(|e| e.to_string())?;
        let sub = sdl.gamepad().map_err(|e| e.to_string())?;
        #[cfg(test)]
        STARTS.with(|n| n.set(n.get() + 1));
        *kept = Some((sdl.clone(), sub.clone()));
        Ok((sdl, sub))
    })
}

#[cfg(test)]
thread_local! {
    /// How often this thread started SDL
    static STARTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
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
        let (sdl, sub) = started()?;
        let ids = sub.gamepads().map_err(|e| e.to_string())?;
        let kinds: Vec<Kind> = ids.iter().map(|&id| kind_of(&sub, id)).collect();
        match preferred(&kinds) {
            Some(i) => Self::of(&sdl, &sub, ids[i], kinds[i]).map(Some),
            None => Ok(None),
        }
    }

    /// Opens the player's own pad in his window (`detect::rebind`), and locks it in the folder `claims`, so that no other
    /// window takes it. `Ok(None)`: it is not there
    pub fn open_id(want: &PadId, claims: &std::path::Path) -> Result<Option<Self>, String> {
        let (sdl, sub) = started_for_many()?;
        let ids = sub.gamepads().map_err(|e| e.to_string())?;
        // Opened to read their serial numbers; all but his are closed again
        let mut open: Vec<SdlPad> = ids.into_iter().filter_map(|id| SdlPad::of(&sdl, &sub, id, kind_of(&sub, id)).ok()).collect();
        let listed: Vec<Listed> = open.iter().map(|p| p.listed(&sub)).collect();
        let now: Vec<PadId> = pad_ids(&listed).into_iter().zip(&listed).map(|(id, l)| if is_pad(want, l) { want.clone() } else { id }).collect();
        let mut taken = super::detect::seated_others(claims, want);
        while let Some(i) = rebind(want, &now, &taken) {
            if let Some(lock) = claim(claims, &now[i]) {
                let mut pad = open.swap_remove(i);
                pad.claim = Some(lock);
                return Ok(Some(pad));
            }
            if now[i] == *want {
                return Ok(None);
            }
            taken.push(now[i].clone());
        }
        Ok(None)
    }

    fn listed(&self, sub: &sdl3::GamepadSubsystem) -> Listed {
        Listed { kind: self.kind, path: path_of(sub, self.id.into()), serial: self.pad.serial_number().unwrap_or_default() }
    }

    /// Opens the pad `id`
    fn of(sdl: &sdl3::Sdl, sub: &sdl3::GamepadSubsystem, id: sdl3::joystick::JoystickId, kind: Kind) -> Result<Self, String> {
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
        INBOX.with_borrow_mut(|b| b.open(pad_id.0));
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
        Ok(Self {
            lizard,
            name: pad.name().unwrap_or_default(),
            _sdl: sdl.clone(),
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
            claim: None,
        })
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
            let (which, ours) = if kind == u32::from(ev::SDL_EVENT_GAMEPAD_BUTTON_DOWN)
                || kind == u32::from(ev::SDL_EVENT_GAMEPAD_BUTTON_UP)
            {
                // SAFETY: a gamepad button event, so `gbutton` is the active field.
                let b = unsafe { e.assume_init().gbutton };
                (b.which, Ev::Button(b.button, b.down, stamp))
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
                (which, Ev::Report(stamp, heart))
            };
            INBOX.with_borrow_mut(|b| b.put(which.0, ours));
        }
        for e in INBOX.with_borrow_mut(|b| b.take(self.id.0)) {
            match e {
                Ev::Button(button, down, stamp) => {
                    self.reports.push((stamp, false));
                    if let Some(&(_, ours)) = self.raw.iter().find(|(r, _)| *r == i32::from(button)) {
                        out.push((ours, down, stamp));
                    }
                }
                Ev::Report(stamp, heart) => self.reports.push((stamp, heart)),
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

impl Drop for SdlPad {
    fn drop(&mut self) {
        INBOX.with_borrow_mut(|b| b.close(self.id.0));
    }
}

/// How SDL finds pads when each player has his own. The game's windows mostly have no focus, and on Windows only XInput
/// goes on reporting an Xbox pad then; and a pad must have the same path in every one of our programs
const MANY: [(&str, &str); 6] = [
    ("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1"),
    ("SDL_NO_SIGNAL_HANDLERS", "1"),
    ("SDL_XINPUT_ENABLED", "1"),
    ("SDL_JOYSTICK_WGI", "0"),
    ("SDL_JOYSTICK_RAWINPUT", "0"),
    ("SDL_JOYSTICK_HIDAPI_XBOX", "0"),
];

/// SDL set up for many pads. Drop every [`SdlPad`] of the thread first: SDL starts again, as it reads these words
/// only then
fn started_for_many() -> Result<(sdl3::Sdl, sdl3::GamepadSubsystem), String> {
    thread_local!(static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if !DONE.replace(true) {
        KEPT.with_borrow_mut(|kept| *kept = None);
        for (name, value) in MANY {
            sdl3::hint::set(name, value);
        }
    }
    started()
}

/// SDL's path for a pad, the same in every program that asks (XInput#0, a HID device's path)
fn path_of(sub: &sdl3::GamepadSubsystem, id: sdl3::joystick::JoystickId) -> String {
    sub.path_for_id(id).unwrap_or_else(|_| format!("id{}", u32::from(id)))
}

/// The lock on a pad, held as long as the file is open; none when another program of the game has it
fn claim(claims: &std::path::Path, id: &PadId) -> Option<std::fs::File> {
    let name: String = id.0.bytes().map(|b| format!("{b:02x}")).collect();
    let file = std::fs::File::create(claims.join(format!("pad-{name}.lock"))).ok()?;
    file.try_lock().ok()?;
    Some(file)
}

/// Every pad plugged in, each a player's own
pub struct SdlPads {
    pads: Vec<(PadId, SdlPad)>,
    lost: Vec<PadId>,
    /// SDL's ids of the pads seen at the last look, so that a look costs nothing while they stay the same
    seen: Vec<u32>,
}

impl SdlPads {
    pub fn open_all() -> Result<SdlPads, String> {
        started_for_many()?;
        let mut all = SdlPads { pads: Vec::new(), lost: Vec::new(), seen: Vec::new() };
        all.look()?;
        Ok(all)
    }

    /// Opens what was plugged in since the last look
    fn look(&mut self) -> Result<(), String> {
        let (sdl, sub) = started()?;
        let ids = sub.gamepads().map_err(|e| e.to_string())?;
        let now: Vec<u32> = ids.iter().map(|&id| u32::from(id)).collect();
        if now == self.seen {
            return Ok(());
        }
        self.seen = now;
        let (had, mut open): (Vec<PadId>, Vec<SdlPad>) = std::mem::take(&mut self.pads).into_iter().unzip();
        for id in ids {
            if !open.iter().any(|p| p.id.0 == u32::from(id)) {
                match SdlPad::of(&sdl, &sub, id, kind_of(&sub, id)) {
                    Ok(pad) => open.push(pad),
                    // One pad that will not open keeps no other player out
                    Err(e) => eprintln!("[pad] {} not opened: {e}", path_of(&sub, id)),
                }
            }
        }
        let listed: Vec<Listed> = open.iter().map(|p| p.listed(&sub)).collect();
        let kept = for_players(listed.clone());
        // Those already open, which come first, keep the identity they have
        let ids = pad_ids(&listed).into_iter().enumerate().map(|(i, id)| had.get(i).cloned().unwrap_or(id));
        self.pads = ids.zip(open).zip(&listed).filter(|(_, l)| kept.contains(l)).map(|(p, _)| p).collect();
        Ok(())
    }

    /// Each pad as it is now
    pub fn poll(&mut self) -> Vec<(PadId, PadState)> {
        if let Err(e) = self.look() {
            eprintln!("[pad] {e}");
        }
        let mut out = Vec::new();
        let lost = &mut self.lost;
        self.pads.retain_mut(|(id, pad)| match pad.poll() {
            Some(s) => {
                out.push((id.clone(), s));
                true
            }
            None => {
                lost.push(id.clone());
                false
            }
        });
        out
    }

    /// The family of a pad, and which PlayStation pad it is, for its prompts' pictures
    pub fn prints(&self, id: &PadId) -> Option<(GamepadType, Option<PlayStationModel>)> {
        self.pads.iter().find(|(i, _)| i == id).map(|(_, p)| (p.gamepad_type(), p.ps_model()))
    }

    /// The pads unplugged or switched off since the last call
    pub fn lost(&mut self) -> Vec<PadId> {
        std::mem::take(&mut self.lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every pad's events come out of one queue: reading one pad must not lose another's presses
    #[test]
    fn reading_one_pad_keeps_the_presses_of_the_others() {
        let mut inbox = Inbox::default();
        inbox.open(1);
        inbox.open(2);
        for (id, button) in [(1, 0), (2, 1), (3, 2), (2, 3)] {
            inbox.put(id, Ev::Button(button, true, 0.5));
        }
        assert_eq!(inbox.take(1), [Ev::Button(0, true, 0.5)]);
        assert_eq!(inbox.take(2), [Ev::Button(1, true, 0.5), Ev::Button(3, true, 0.5)]);
        assert_eq!(inbox.take(2), []);
        inbox.open(3);
        assert_eq!(inbox.take(3), [], "a pad nobody has open is not kept");
        inbox.put(1, Ev::Report(1.0, true));
        inbox.close(1);
        inbox.open(1);
        assert_eq!(inbox.take(1), []);
    }

    /// Starting SDL holds a frame up for two frames' time, so with no pad plugged in only the
    /// first look may do it
    #[test]
    fn looking_for_a_pad_again_does_not_start_sdl_again() {
        for _ in 0..3 {
            drop(SdlPad::open().unwrap());
        }
        assert_eq!(STARTS.with(|n| n.get()), 1);
    }
}
