//! Controller support (the Steam Controller, Xbox pads, the DualSense): the pad's buttons become bindable inputs (`PAD_A`, `PAD_RT`
//! and the others in binds.rs), and its right stick, right trackpad and gyro turn the view.
//!
//! Everything except [`sdl`] is arithmetic with no device access, so it is tested without
//! hardware. [`Mapper`] turns one frame of [`PadState`] into [`PadOut`]s. The SDL reader is
//! built with the `pad` feature.

pub mod detect;
pub mod gyro;
pub mod lizard;
pub mod math;
pub mod pointer;
pub mod steam;
pub mod trackpad;

#[cfg(feature = "pad")]
pub mod sdl;

use crate::binds::Input;
use gyro::{GyroCfg, gyro_counts};
use math::{Hysteresis, push_steps, radial_dead_zone, shape_stick};
use trackpad::{AimCfg, AimPad, Touch};

/// A digital input on the pad. Triggers are analog; the mapper thresholds them into
/// `LTrigger` and `RTrigger`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    /// The face buttons by their printed label (A, B, X, Y); the SDL reader maps each
    /// position to its label, so they follow what is on the pad.
    South,
    East,
    West,
    North,
    Back,
    Start,
    LShoulder,
    RShoulder,
    LStick,
    RStick,
    DUp,
    DDown,
    DLeft,
    DRight,
    /// The grips under the pad: SDL's paddles 1 (upper) and 2 (lower) per side.
    LGrip1,
    RGrip1,
    LGrip2,
    RGrip2,
    LTrigger,
    RTrigger,
    /// The trackpads pressed in, and the `...` button: raw joystick buttons only.
    LPadClick,
    RPadClick,
    Misc,
}

impl Btn {
    pub const fn bit(self) -> u32 {
        1 << self as u32
    }

    pub const ALL: [Btn; 23] = [
        Btn::South,
        Btn::East,
        Btn::West,
        Btn::North,
        Btn::Back,
        Btn::Start,
        Btn::LShoulder,
        Btn::RShoulder,
        Btn::LStick,
        Btn::RStick,
        Btn::DUp,
        Btn::DDown,
        Btn::DLeft,
        Btn::DRight,
        Btn::LGrip1,
        Btn::RGrip1,
        Btn::LGrip2,
        Btn::RGrip2,
        Btn::LTrigger,
        Btn::RTrigger,
        Btn::LPadClick,
        Btn::RPadClick,
        Btn::Misc,
    ];

    /// The raw joystick buttons read besides the gamepad mapping.
    pub const RAW: [i32; 3] = [17, 16, 11];

    pub const fn from_raw(i: i32) -> Option<Btn> {
        match i {
            17 => Some(Btn::LPadClick),
            16 => Some(Btn::RPadClick),
            11 => Some(Btn::Misc),
            _ => None,
        }
    }

    /// The input this button is bound as
    pub const fn input(self) -> Input {
        match self {
            Btn::South => Input::PadA,
            Btn::East => Input::PadB,
            Btn::West => Input::PadX,
            Btn::North => Input::PadY,
            Btn::Back => Input::PadView,
            Btn::Start => Input::PadMenu,
            Btn::LShoulder => Input::PadLb,
            Btn::RShoulder => Input::PadRb,
            Btn::LStick => Input::PadL3,
            Btn::RStick => Input::PadR3,
            Btn::DUp => Input::PadDUp,
            Btn::DDown => Input::PadDDown,
            Btn::DLeft => Input::PadDLeft,
            Btn::DRight => Input::PadDRight,
            Btn::LGrip1 => Input::PadLGrip1,
            Btn::RGrip1 => Input::PadRGrip1,
            Btn::LGrip2 => Input::PadLGrip2,
            Btn::RGrip2 => Input::PadRGrip2,
            Btn::LTrigger => Input::PadLt,
            Btn::RTrigger => Input::PadRt,
            Btn::LPadClick => Input::PadLPad,
            Btn::RPadClick => Input::PadRPad,
            Btn::Misc => Input::PadMisc,
        }
    }
}

/// A snapshot of the pad. Stick axes are -1..=1 with y growing downward (SDL's convention);
/// triggers are 0..=1; touches are 0..=1 across each pad.
#[derive(Debug, Clone, Default)]
pub struct PadState {
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    pub lt: f32,
    pub rt: f32,
    /// Bitset of [`Btn::bit`] for the digital buttons.
    pub buttons: u32,
    pub left_pad: Touch,
    pub right_pad: Touch,
    /// Gyro rates (x, y, z) in rad/s, if the pad has a gyro.
    pub gyro: Option<[f32; 3]>,
    /// Button changes since the last snapshot with their times (seconds), in order, as the
    /// reader's events report them, so a press and release within one frame is not lost.
    pub edges: Vec<(Btn, bool, f64)>,
    /// The reader's clock (seconds).
    pub now: f64,
}

/// What a frame of the pad does
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PadOut {
    /// A bindable input went down or up
    Key(Input, bool),
    /// The view turns, in cursor units as the mouse's (right and down are positive)
    Look(f32, f32),
    /// The d-pad's tap at a door: a notch open (1) or shut (-1) (`Mapper::door`)
    Door(i8, usize),
}

/// Tuning
#[derive(Debug, Clone, Copy)]
pub struct MapperCfg {
    /// Left stick: dead zone, then a direction is held past `move_on` and let go under `move_off`
    pub move_dead_zone: f32,
    pub move_on: f32,
    pub move_off: f32,
    /// How the push on the left stick, past its dead zone, becomes a walk's share: the response
    /// curve's exponent (see `Mapper::walk_push`)
    pub walk_exponent: f32,
    /// Right stick: dead zone, response exponent, and cursor units per second at full deflection
    pub look_dead_zone: f32,
    pub look_exponent: f32,
    pub look_per_sec: f32,
    /// How much slower the look is while aiming (+walk held)
    pub aim_look_scale: f32,
    pub trigger_on: f32,
    pub trigger_off: f32,
    /// X, Y and the d-pad tap to one thing and hold for another, so a press is told when the
    /// button is let go. Off in the menus, where every button is plain.
    pub timed: bool,
    pub aim: AimCfg,
    pub gyro: GyroCfg,
}

impl Default for MapperCfg {
    fn default() -> Self {
        MapperCfg {
            move_dead_zone: 0.15,
            move_on: 0.40,
            move_off: 0.30,
            walk_exponent: 1.5,
            look_dead_zone: 0.10,
            look_exponent: 2.0,
            look_per_sec: 1250.0,
            aim_look_scale: 0.5,
            trigger_on: 0.50,
            trigger_off: 0.35,
            timed: true,
            aim: AimCfg::default(),
            gyro: GyroCfg { mode: gyro::GyroMode::Off, ..GyroCfg::default() },
        }
    }
}

/// One frame of pad state in, inputs and view turns out
#[derive(Debug, Default)]
pub struct Mapper {
    pub cfg: MapperCfg,
    /// Bitset of the buttons down as last reported
    held: u32,
    /// The left stick's directions: up, down, left, right
    stick: [Hysteresis; 4],
    /// How far the left stick is pushed, in the sim's steps, while a direction is held
    push: u8,
    triggers: [Hysteresis; 2],
    aim_pad: AimPad,
    /// Modern handling: the aim blend (0 to 1) the stick's slowing while aiming is eased in with (`fov::eased_scale`), in place
    /// of its whole at the press; none keeps the whole at the press
    pub aim_ease: Option<f32>,
    /// A door is ahead for the hand (the setting `fluid_doors`): the d-pad's up and down, read as they go down, tap as
    /// `PadOut::Door`
    pub door: Option<usize>,
    /// Which of the timed presses now down found a door ahead as they went down
    at_door: [Option<usize>; TIMED.len()],
    /// The lean a stick click made while aiming: -1 left, 0 none, 1 right
    lean: i8,
    /// Stick clicks down now that were taken as a lean, not as their own buttons
    as_lean: u32,
    /// Shoulder buttons down now that were taken as the two together, not as their own
    as_pair: u32,
    /// RB is down for this long and not pressed yet: LB may come with it (`PAIR_SECONDS`)
    rb_waits: Option<f32>,
    /// Buttons (triggers and stick clicks too) held through a hand-off: their release was given
    /// then, and they are let go before they count again
    stale: u32,
    /// The buttons that tap to one thing and hold for another (see `TIMED`): how each is held
    timed: [XHold; TIMED.len()],
}

/// How long X and Y are held for a hold, in seconds
pub const HOLD_SECONDS: f32 = 0.5;
/// How long RB waits for LB before it is pressed as itself: two fingers never land in the same frame
pub const PAIR_SECONDS: f32 = 0.06;
/// How long a d-pad button is held for a hold, in seconds
pub const DPAD_HOLD_SECONDS: f32 = 0.4;

/// The buttons that tap to one thing and hold for another, with the input a hold is and how long
/// it takes. Such a button is its own on a tap, so it is not pressed until it is let go, and a
/// hold is the hold's input instead, pressed when the time is up and not again until the button
/// has been let go. (In the menus every button is plain: see `MapperCfg::timed`.)
const TIMED: [(Btn, Input, f32); 6] = [
    (Btn::West, Input::PadXHold, HOLD_SECONDS),
    (Btn::North, Input::PadYHold, HOLD_SECONDS),
    (Btn::DUp, Input::PadDUpHold, DPAD_HOLD_SECONDS),
    (Btn::DDown, Input::PadDDownHold, DPAD_HOLD_SECONDS),
    (Btn::DLeft, Input::PadDLeftHold, DPAD_HOLD_SECONDS),
    (Btn::DRight, Input::PadDRightHold, DPAD_HOLD_SECONDS),
];

/// How a button of `TIMED` is being held
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum XHold {
    #[default]
    Up,
    /// Down for this long, and not yet a hold
    Waiting(f32),
    /// Down, and taken as a hold
    Held,
}

/// A pad just opened may report its left stick pushed before it has been touched (a stale or
/// resting reading), which would hold a direction and walk the menus' focus to an end. Until the
/// stick has once been read inside its dead zone, its push is taken as none. `settled` starts
/// false for each newly opened pad.
pub fn settle_stick(s: &mut PadState, settled: &mut bool, dead_zone: f32) {
    if !*settled {
        if radial_dead_zone(s.lx, s.ly, dead_zone) == (0.0, 0.0) {
            *settled = true;
        } else {
            s.lx = 0.0;
            s.ly = 0.0;
        }
    }
}

const STICK: [Input; 4] = [Input::PadLUp, Input::PadLDown, Input::PadLLeft, Input::PadLRight];

impl Mapper {
    pub fn new(cfg: MapperCfg) -> Mapper {
        Mapper { cfg, aim_pad: AimPad::new(cfg.aim), ..Mapper::default() }
    }

    /// One frame of `dt` seconds. `aiming`: the player holds +walk, which slows the look and
    /// turns on a gyro set to aim only then.
    pub fn update(&mut self, s: &PadState, dt: f32, aiming: bool) -> Vec<PadOut> {
        let c = self.cfg;
        let mut out = Vec::new();

        // The buttons: the reader's presses and releases in order, then the snapshot, which
        // also holds the trackpad clicks and the triggers past their thresholds
        let mut now = s.buttons & !(Btn::LTrigger.bit() | Btn::RTrigger.bit());
        for (i, (v, b)) in [(s.lt, Btn::LTrigger), (s.rt, Btn::RTrigger)].into_iter().enumerate() {
            if self.triggers[i].update(v, c.trigger_on, c.trigger_off) {
                now |= b.bit();
            }
        }
        for &(b, down, _) in &s.edges {
            self.set(b, down, &mut out);
        }
        for b in Btn::ALL {
            self.set(b, now & b.bit() != 0, &mut out);
        }
        // RB alone
        if let Some(t) = self.rb_waits.take() {
            if t + dt >= PAIR_SECONDS {
                out.push(PadOut::Key(Input::PadRb, true));
            } else {
                self.rb_waits = Some(t + dt);
            }
        }
        // A button held long enough is a hold
        for (state, &(_, hold, seconds)) in self.timed.iter_mut().zip(&TIMED) {
            if let XHold::Waiting(t) = *state {
                let t = t + dt;
                if t >= seconds {
                    *state = XHold::Held;
                    out.push(PadOut::Key(hold, true));
                    out.push(PadOut::Key(hold, false));
                } else {
                    *state = XHold::Waiting(t);
                }
            }
        }

        // The left stick: a key per direction
        let (x, y) = radial_dead_zone(s.lx, s.ly, c.move_dead_zone);
        for (i, v) in [-y, y, -x, x].into_iter().enumerate() {
            let was = self.stick[i].down;
            if self.stick[i].update(v, c.move_on, c.move_off) != was {
                out.push(PadOut::Key(STICK[i], !was));
            }
        }

        // How hard it is pushed, for a walk that goes by it
        self.push = if self.stick.iter().any(|h| h.down) { push_steps(x.hypot(y), c.walk_exponent) } else { 0 };

        // The look: the right stick, a finger on the right trackpad (not while it is pressed
        // in, which is a button), and the gyro
        let slowing = match self.aim_ease {
            Some(blend) => crate::fov::eased_scale(c.aim_look_scale, blend),
            None if aiming => c.aim_look_scale,
            None => 1.0,
        };
        let scale = c.look_per_sec * dt * slowing;
        let (sx, sy) = shape_stick(s.rx, s.ry, c.look_dead_zone, c.look_exponent);
        let (px, py) = if self.held & Btn::RPadClick.bit() != 0 {
            self.aim_pad.suppress();
            (0.0, 0.0)
        } else {
            self.aim_pad.update(&s.right_pad, dt)
        };
        let (gx, gy) = s.gyro.map_or((0.0, 0.0), |rate| gyro_counts(&c.gyro, rate, dt, aiming));
        let (dx, dy) = (sx * scale + px + gx, sy * scale + py + gy);
        if dx != 0.0 || dy != 0.0 {
            out.push(PadOut::Look(dx, dy));
        }
        out
    }

    /// How far the left stick is pushed, in whole steps from 1 (the lightest push that moves) to
    /// `STICK_STEPS` (all the way), after the dead zone and the curve; 0 when no direction is held
    pub fn walk_push(&self) -> u8 {
        self.push
    }

    fn set(&mut self, b: Btn, down: bool, out: &mut Vec<PadOut>) {
        if (self.held & b.bit() != 0) == down {
            return;
        }
        self.held ^= b.bit();
        // Held through a hand-off, which gave its release then: nothing until it is let go
        if self.stale & b.bit() != 0 {
            self.stale &= !b.bit();
            return;
        }
        if let Some(n) = TIMED.iter().position(|t| t.0 == b).filter(|_| self.cfg.timed) {
            match (down, self.timed[n]) {
                (true, _) => {
                    self.timed[n] = XHold::Waiting(0.0);
                    self.at_door[n] = self.door.filter(|_| matches!(b, Btn::DUp | Btn::DDown));
                }
                // A tap: pressed and let go together
                (false, XHold::Waiting(_)) => {
                    self.timed[n] = XHold::Up;
                    if let Some(door) = self.at_door[n] {
                        out.push(PadOut::Door(if b == Btn::DUp { 1 } else { -1 }, door));
                    } else {
                        out.push(PadOut::Key(b.input(), true));
                        out.push(PadOut::Key(b.input(), false));
                    }
                }
                (false, _) => self.timed[n] = XHold::Up,
            }
            return;
        }
        if matches!(b, Btn::LShoulder | Btn::RShoulder) && self.pair(b, down, out) {
            return;
        }
        // While aiming (LT held) a stick click is a lean, not its button
        let side = match b {
            Btn::LStick => -1,
            Btn::RStick => 1,
            _ => 0,
        };
        if side != 0 {
            if down && self.triggers[0].down {
                self.as_lean |= b.bit();
                self.toggle_lean(side, out);
                return;
            }
            if !down && self.as_lean & b.bit() != 0 {
                self.as_lean &= !b.bit();
                return;
            }
        }
        out.push(PadOut::Key(b.input(), down));
    }

    /// The shoulder button `b` went down or up. Whether that was taken: by both of them pressed together, which is an input of
    /// its own, or by RB's wait for LB. In the menus each is plain
    fn pair(&mut self, b: Btn, down: bool, out: &mut Vec<PadOut>) -> bool {
        if !down {
            if self.as_pair & b.bit() != 0 {
                self.as_pair &= !b.bit();
                return true;
            }
            // RB let go before its wait was over: a short press
            if b == Btn::RShoulder && self.rb_waits.take().is_some() {
                out.push(PadOut::Key(Input::PadRb, true));
            }
            return false;
        }
        if !self.cfg.timed {
            return false;
        }
        let lb_down = self.held & !self.stale & !self.as_pair & Btn::LShoulder.bit() != 0;
        let both = if b == Btn::RShoulder { lb_down } else { self.rb_waits.take().is_some() };
        if both {
            // LB pressed first has gone down as itself, and goes up as itself
            self.as_pair |= Btn::RShoulder.bit() | b.bit();
            out.push(PadOut::Key(Input::PadLbRb, true));
            out.push(PadOut::Key(Input::PadLbRb, false));
        } else if b == Btn::RShoulder {
            self.rb_waits = Some(0.0);
            return true;
        }
        both
    }

    /// Leans to `side`, or stands up straight when already leaning that way
    fn toggle_lean(&mut self, side: i8, out: &mut Vec<PadOut>) {
        let input = |s: i8| if s < 0 { Input::PadLeanL } else { Input::PadLeanR };
        if self.lean != 0 {
            out.push(PadOut::Key(input(self.lean), false));
        }
        if self.lean == side {
            self.lean = 0;
        } else {
            out.push(PadOut::Key(input(side), true));
            self.lean = side;
        }
    }

    /// Stands up straight if a stick click toggled a lean: the player has started to run. The
    /// lean does not come back by itself; a new click leans again.
    pub fn drop_lean(&mut self) -> Vec<PadOut> {
        let mut out = Vec::new();
        if self.lean != 0 {
            let lean = self.lean;
            self.toggle_lean(lean, &mut out);
        }
        out
    }

    /// Everything held goes up: the pad is gone, or the keys go to the console, the lobby or a
    /// menu. A button the pad still holds is let go before it counts again, so the one that opened
    /// a menu does not press again in it (Start held would open and close the quick menu every
    /// frame); the left stick, a position, counts again at once.
    pub fn release_all(&mut self) -> Vec<PadOut> {
        let mut out = Vec::new();
        let held = self.held & !self.stale;
        // A button still waiting to be a tap is dropped, not pressed
        self.timed = [XHold::Held; TIMED.len()];
        if self.rb_waits.take().is_some() {
            self.as_pair |= Btn::RShoulder.bit();
        }
        // One already let go by an earlier hand-off and still held stays as it is
        let stale = self.stale;
        for b in Btn::ALL.into_iter().filter(|b| stale & b.bit() == 0) {
            self.set(b, false, &mut out);
        }
        // Still down as far as the pad knows, with their releases given
        self.held |= held;
        self.stale |= held;
        self.timed = [XHold::Up; TIMED.len()];
        if self.lean != 0 {
            let lean = self.lean;
            self.toggle_lean(lean, &mut out);
        }
        self.push = 0;
        for (h, input) in self.stick.iter_mut().zip(STICK) {
            if std::mem::take(&mut h.down) {
                out.push(PadOut::Key(input, false));
            }
        }
        self.triggers = Default::default();
        self.aim_pad.suppress();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn keys(out: &[PadOut]) -> Vec<(Input, bool)> {
        out.iter().filter_map(|o| match *o { PadOut::Key(i, d) => Some((i, d)), _ => None }).collect()
    }

    fn look(out: &[PadOut]) -> (f32, f32) {
        out.iter().fold((0.0, 0.0), |a, o| match *o { PadOut::Look(x, y) => (a.0 + x, a.1 + y), _ => a })
    }

    #[test]
    fn a_button_goes_down_once_and_up_once() {
        let mut m = Mapper::new(MapperCfg::default());
        let down = PadState { buttons: Btn::South.bit(), ..PadState::default() };
        assert_eq!(keys(&m.update(&down, DT, false)), [(Input::PadA, true)]);
        assert_eq!(keys(&m.update(&down, DT, false)), []);
        assert_eq!(keys(&m.update(&PadState::default(), DT, false)), [(Input::PadA, false)]);
    }

    #[test]
    fn a_tap_within_one_frame_is_a_press_and_a_release() {
        let mut m = Mapper::new(MapperCfg::default());
        let tap = PadState { edges: vec![(Btn::East, true, 0.001), (Btn::East, false, 0.009)], ..PadState::default() };
        assert_eq!(keys(&m.update(&tap, DT, false)), [(Input::PadB, true), (Input::PadB, false)]);
        assert_eq!(keys(&m.update(&PadState::default(), DT, false)), []);
    }

    #[test]
    fn the_left_stick_holds_a_direction_with_hysteresis() {
        let mut m = Mapper::new(MapperCfg::default());
        let up = |y: f32| PadState { ly: y, ..PadState::default() };
        assert_eq!(keys(&m.update(&up(-0.3), DT, false)), [], "inside the threshold");
        assert_eq!(keys(&m.update(&up(-0.8), DT, false)), [(Input::PadLUp, true)]);
        assert_eq!(keys(&m.update(&up(-0.42), DT, false)), [], "between off and on stays held");
        assert_eq!(keys(&m.update(&up(0.0), DT, false)), [(Input::PadLUp, false)]);
        let diagonal = PadState { lx: 0.7, ly: 0.7, ..PadState::default() };
        assert_eq!(keys(&m.update(&diagonal, DT, false)), [(Input::PadLDown, true), (Input::PadLRight, true)]);
    }

    #[test]
    fn a_newly_opened_pad_s_stick_counts_only_after_it_was_once_centred() {
        let mut m = Mapper::new(MapperCfg::default());
        let dz = MapperCfg::default().move_dead_zone;
        let mut settled = false;
        let mut frame = |y: f32, settled: &mut bool, m: &mut Mapper| {
            let mut s = PadState { ly: y, ..PadState::default() };
            settle_stick(&mut s, settled, dz);
            keys(&m.update(&s, DT, false))
        };
        // Pushed down from the first reading: no direction, however long it lasts
        assert_eq!(frame(1.0, &mut settled, &mut m), []);
        assert_eq!(frame(1.0, &mut settled, &mut m), []);
        assert!(!settled);
        // Once centred, the stick counts as usual
        assert_eq!(frame(0.0, &mut settled, &mut m), []);
        assert!(settled);
        assert_eq!(frame(1.0, &mut settled, &mut m), [(Input::PadLDown, true)]);
        assert_eq!(frame(0.0, &mut settled, &mut m), [(Input::PadLDown, false)]);
    }

    #[test]
    fn a_trigger_is_a_button_past_its_threshold() {
        let mut m = Mapper::new(MapperCfg::default());
        let rt = |v: f32| PadState { rt: v, ..PadState::default() };
        assert_eq!(keys(&m.update(&rt(0.4), DT, false)), []);
        assert_eq!(keys(&m.update(&rt(0.9), DT, false)), [(Input::PadRt, true)]);
        assert_eq!(keys(&m.update(&rt(0.4), DT, false)), [], "above the release threshold");
        assert_eq!(keys(&m.update(&rt(0.1), DT, false)), [(Input::PadRt, false)]);
    }

    #[test]
    fn the_right_stick_looks_and_slows_while_aiming() {
        let mut m = Mapper::new(MapperCfg::default());
        let right = PadState { rx: 1.0, ..PadState::default() };
        let (dx, dy) = look(&m.update(&right, 0.5, false));
        assert!((dx - 625.0).abs() < 1.0 && dy == 0.0, "{dx} {dy}");
        let (dx, _) = look(&m.update(&right, 0.5, true));
        assert!((dx - 312.5).abs() < 1.0, "{dx}");
        assert_eq!(look(&m.update(&PadState { rx: 0.05, ..PadState::default() }, 0.5, false)), (0.0, 0.0), "dead zone");
    }

    #[test]
    fn one_aim_transition_eases_the_sticks_slowing_in_with_the_aim_blend_under_modern_handling_only() {
        let right = PadState { rx: 1.0, ..PadState::default() };
        let dx = |ease: Option<f32>, aiming: bool| {
            let mut m = Mapper::new(MapperCfg::default());
            m.aim_ease = ease;
            look(&m.update(&right, 0.5, aiming)).0
        };
        assert!((dx(None, true) - 312.5).abs() < 1.0, "as it was: whole at the press");
        assert!((dx(Some(0.0), true) - 625.0).abs() < 1.0, "the press itself changes nothing yet");
        assert!((dx(Some(1.0), true) - 312.5).abs() < 1.0, "whole aim: the same slowing");
        let mid = dx(Some(0.5), true);
        assert!(mid > 312.5 && mid < 625.0, "{mid}");
        assert!((dx(Some(1.0), false) - 312.5).abs() < 1.0, "letting go eases out with the blend, not at once");
        assert!((dx(Some(0.0), false) - 625.0).abs() < 1.0);
    }

    #[test]
    fn a_finger_on_the_right_trackpad_looks_unless_pressed_in() {
        let mut m = Mapper::new(MapperCfg::default());
        let at = |x: f32, click: bool| PadState {
            right_pad: Touch { down: true, x, y: 0.5 },
            buttons: if click { Btn::RPadClick.bit() } else { 0 },
            ..PadState::default()
        };
        m.update(&at(0.40, false), DT, false);
        let mut moved = 0.0;
        for i in 1..10 {
            moved += look(&m.update(&at(0.40 + i as f32 * 0.01, false), DT, false)).0;
        }
        assert!(moved > 10.0, "{moved}");
        m.update(&at(0.50, true), DT, false);
        let pressed = look(&m.update(&at(0.60, true), DT, false)).0;
        assert_eq!(pressed, 0.0);
    }

    #[test]
    fn the_gyro_is_off_unless_asked_for() {
        let turn = PadState { gyro: Some([0.0, -1.0, 0.0]), ..PadState::default() };
        let mut m = Mapper::new(MapperCfg::default());
        assert_eq!(look(&m.update(&turn, DT, true)), (0.0, 0.0));
        let mut cfg = MapperCfg::default();
        cfg.gyro.mode = gyro::GyroMode::Always;
        let mut m = Mapper::new(cfg);
        assert!(look(&m.update(&turn, DT, false)).0 > 0.0);
    }

    #[test]
    fn letting_go_releases_everything_held() {
        let mut m = Mapper::new(MapperCfg::default());
        let s = PadState { buttons: Btn::South.bit(), rt: 1.0, ly: -1.0, ..PadState::default() };
        m.update(&s, DT, false);
        let mut up = keys(&m.release_all());
        up.sort();
        let mut want = vec![(Input::PadA, false), (Input::PadRt, false), (Input::PadLUp, false)];
        want.sort();
        assert_eq!(up, want);
        assert_eq!(keys(&m.release_all()), []);
        // The pad still reports them held: the stick, a position, counts again at once; the
        // button and the trigger are let go before they count again
        assert_eq!(keys(&m.update(&s, DT, false)), [(Input::PadLUp, true)]);
        assert_eq!(keys(&m.update(&PadState { ly: -1.0, ..PadState::default() }, DT, false)), []);
        assert_eq!(keys(&m.update(&s, DT, false)), [(Input::PadA, true), (Input::PadRt, true)]);
    }

    #[test]
    fn the_stick_push_tells_a_creep_from_a_full_walk() {
        use crate::sim::movement::STICK_STEPS;
        let mut m = Mapper::new(MapperCfg::default());
        let at = |y: f32| PadState { ly: -y, ..PadState::default() };
        assert_eq!(m.walk_push(), 0);
        // Inside the dead zone, or short of a direction: no push
        m.update(&at(0.1), DT, false);
        assert_eq!(m.walk_push(), 0);
        m.update(&at(0.5), DT, false);
        let light = m.walk_push();
        assert!(light >= 1 && light < STICK_STEPS / 2, "{light}");
        m.update(&at(0.75), DT, false);
        let half = m.walk_push();
        assert!(half > light && half < STICK_STEPS, "{half}");
        m.update(&at(1.0), DT, false);
        assert_eq!(m.walk_push(), STICK_STEPS);
        // Let back to the dead zone, the key is let go and the push with it
        m.update(&at(0.1), DT, false);
        assert_eq!(m.walk_push(), 0);
        // A hand-off lets go of the stick: no push
        m.update(&at(1.0), DT, false);
        m.release_all();
        assert_eq!(m.walk_push(), 0);
    }

    /// The game's quick menu as the pad sees it: Start going down opens it when shut, and closes it
    /// when open (the menu's back); either way the keys change hands and the pad lets go of all
    fn menu_frames(m: &mut Mapper, open: &mut bool, toggles: &mut u32, held: bool, frames: usize) {
        let s = PadState { buttons: if held { Btn::Start.bit() } else { 0 }, ..PadState::default() };
        for _ in 0..frames {
            for (input, down) in keys(&m.update(&s, DT, false)) {
                if input == Input::PadMenu && down {
                    *open = !*open;
                    *toggles += 1;
                    m.release_all();
                }
            }
        }
    }

    #[test]
    fn a_held_start_opens_the_menu_once_and_a_second_press_closes_it() {
        let mut m = Mapper::new(MapperCfg::default());
        let (mut open, mut toggles) = (false, 0);
        // Held for a second: opened once, and nothing more until it is let go
        menu_frames(&mut m, &mut open, &mut toggles, true, 60);
        assert!(open && toggles == 1, "open {open}, toggled {toggles} times");
        menu_frames(&mut m, &mut open, &mut toggles, false, 5);
        assert!(open && toggles == 1);
        // A second press closes it, and holding that one does not open it again
        menu_frames(&mut m, &mut open, &mut toggles, true, 60);
        assert!(!open && toggles == 2, "open {open}, toggled {toggles} times");
        menu_frames(&mut m, &mut open, &mut toggles, false, 5);
        menu_frames(&mut m, &mut open, &mut toggles, true, 1);
        assert!(open && toggles == 3);
    }

    #[test]
    fn a_button_held_through_a_hand_off_is_let_go_before_it_counts_again() {
        // B closing a menu (its back), View, A, a d-pad button, a trigger: none is pressed again
        // for the game while it stays down
        for (b, input) in [(Btn::East, Input::PadB), (Btn::Back, Input::PadView), (Btn::South, Input::PadA), (Btn::Start, Input::PadMenu)] {
            let mut m = Mapper::new(MapperCfg::default());
            let s = PadState { buttons: b.bit(), ..PadState::default() };
            assert_eq!(keys(&m.update(&s, DT, false)), [(input, true)]);
            assert_eq!(keys(&m.release_all()), [(input, false)]);
            for _ in 0..30 {
                assert_eq!(keys(&m.update(&s, DT, false)), [], "{input:?}");
            }
            // Let go: no second release; the next press counts
            assert_eq!(keys(&m.update(&PadState::default(), DT, false)), []);
            assert_eq!(keys(&m.update(&s, DT, false)), [(input, true)]);
        }
        // A press and a release inside one frame after the hand-off is a new press
        let mut m = Mapper::new(MapperCfg::default());
        m.update(&PadState { buttons: Btn::East.bit(), ..PadState::default() }, DT, false);
        m.release_all();
        let again = PadState { edges: vec![(Btn::East, false, 0.001), (Btn::East, true, 0.009)], buttons: Btn::East.bit(), ..PadState::default() };
        assert_eq!(keys(&m.update(&again, DT, false)), [(Input::PadB, true)]);
        // A d-pad button held through it is not a tap when let go, nor a hold
        let mut m = Mapper::new(MapperCfg::default());
        let left = PadState { buttons: Btn::DLeft.bit(), ..PadState::default() };
        m.update(&left, DT, false);
        m.release_all();
        for _ in 0..60 {
            assert_eq!(keys(&m.update(&left, DT, false)), []);
        }
        assert_eq!(keys(&m.update(&PadState::default(), DT, false)), []);
        // The trigger too
        let mut m = Mapper::new(MapperCfg::default());
        let rt = PadState { rt: 1.0, ..PadState::default() };
        m.update(&rt, DT, false);
        m.release_all();
        assert_eq!(keys(&m.update(&rt, DT, false)), []);
        assert_eq!(keys(&m.update(&PadState::default(), DT, false)), []);
        assert_eq!(keys(&m.update(&rt, DT, false)), [(Input::PadRt, true)]);
    }

    // Aiming (LT held), a stick click leans that way and stays leaning; the same click again
    // stands up straight, the other one leans the other way. Not aiming, the clicks are buttons.
    #[test]
    fn a_stick_click_while_aiming_toggles_the_lean() {
        let mut m = Mapper::new(MapperCfg::default());
        let pad = |lt: f32, buttons: u32| PadState { lt, buttons, ..PadState::default() };
        let l3 = Btn::LStick.bit();
        let r3 = Btn::RStick.bit();
        assert_eq!(keys(&m.update(&pad(1.0, 0), DT, true)), [(Input::PadLt, true)]);
        assert_eq!(keys(&m.update(&pad(1.0, l3), DT, true)), [(Input::PadLeanL, true)]);
        assert_eq!(keys(&m.update(&pad(1.0, 0), DT, true)), [], "the lean stays when the click is let go");
        assert_eq!(keys(&m.update(&pad(1.0, r3), DT, true)), [(Input::PadLeanL, false), (Input::PadLeanR, true)]);
        assert_eq!(keys(&m.update(&pad(1.0, 0), DT, true)), []);
        assert_eq!(keys(&m.update(&pad(1.0, r3), DT, true)), [(Input::PadLeanR, false)], "the same side again stands up");
        assert_eq!(keys(&m.update(&pad(1.0, 0), DT, true)), []);
        // Not aiming, L3 is its own button
        assert_eq!(keys(&m.update(&pad(0.0, 0), DT, false)), [(Input::PadLt, false)]);
        assert_eq!(keys(&m.update(&pad(0.0, l3), DT, false)), [(Input::PadL3, true)]);
        assert_eq!(keys(&m.update(&pad(0.0, 0), DT, false)), [(Input::PadL3, false)]);
    }

    // Running stands the player up straight: the toggled lean goes, and stays gone.
    #[test]
    fn running_drops_a_toggled_lean() {
        let mut m = Mapper::new(MapperCfg::default());
        let pad = |lt: f32, buttons: u32| PadState { lt, buttons, ..PadState::default() };
        let l3 = Btn::LStick.bit();
        m.update(&pad(1.0, 0), DT, true);
        assert_eq!(keys(&m.update(&pad(1.0, l3), DT, true)), [(Input::PadLeanL, true)]);
        assert_eq!(keys(&m.drop_lean()), [(Input::PadLeanL, false)]);
        assert_eq!(keys(&m.drop_lean()), [], "nothing left to drop");
        // Still holding the click, or letting it go: the lean does not come back
        assert_eq!(keys(&m.update(&pad(1.0, l3), DT, true)), []);
        assert_eq!(keys(&m.update(&pad(1.0, 0), DT, true)), []);
        // A new click leans again, and the same side again stands up
        assert_eq!(keys(&m.update(&pad(1.0, l3), DT, true)), [(Input::PadLeanL, true)]);
        assert_eq!(keys(&m.update(&pad(1.0, 0), DT, true)), []);
        assert_eq!(keys(&m.update(&pad(1.0, l3), DT, true)), [(Input::PadLeanL, false)]);
    }

    #[test]
    fn running_without_a_lean_does_nothing() {
        let mut m = Mapper::new(MapperCfg::default());
        assert_eq!(keys(&m.drop_lean()), []);
        // A lean that is on is dropped once, and a second drop finds nothing
        let pad = |buttons: u32| PadState { lt: 1.0, buttons, ..PadState::default() };
        m.update(&pad(0), DT, true);
        assert_eq!(keys(&m.update(&pad(Btn::RStick.bit()), DT, true)), [(Input::PadLeanR, true)]);
        assert_eq!(keys(&m.drop_lean()), [(Input::PadLeanR, false)]);
        assert_eq!(keys(&m.drop_lean()), []);
    }

    #[test]
    fn a_lean_is_let_go_with_everything_else() {
        let mut m = Mapper::new(MapperCfg::default());
        m.update(&PadState { lt: 1.0, ..PadState::default() }, DT, true);
        m.update(&PadState { lt: 1.0, buttons: Btn::LStick.bit(), ..PadState::default() }, DT, true);
        assert!(keys(&m.release_all()).contains(&(Input::PadLeanL, false)));
        // A click held through the hand-off is not pressed again as a lean
        let again = keys(&m.update(&PadState { lt: 1.0, buttons: Btn::LStick.bit(), ..PadState::default() }, DT, true));
        assert!(!again.contains(&(Input::PadLeanL, true)), "{again:?}");
    }

    #[test]
    fn x_taps_to_a_press_and_holds_to_its_own_input() {
        let mut m = Mapper::new(MapperCfg::default());
        let x = PadState { buttons: Btn::West.bit(), ..PadState::default() };
        // A tap: nothing while it is down, the press when it is let go
        assert_eq!(keys(&m.update(&x, DT, false)), []);
        assert_eq!(keys(&m.update(&x, DT, false)), []);
        assert_eq!(keys(&m.update(&PadState::default(), DT, false)), [(Input::PadX, true), (Input::PadX, false)]);
        // A hold: the hold's input as the time is up, once, and nothing when X is let go
        let mut held = Vec::new();
        for _ in 0..40 {
            held.extend(keys(&m.update(&x, DT, false)));
        }
        assert_eq!(held, [(Input::PadXHold, true), (Input::PadXHold, false)]);
        assert_eq!(keys(&m.update(&PadState::default(), DT, false)), []);
        // A tap within one frame still counts
        let quick = PadState { edges: vec![(Btn::West, true, 0.001), (Btn::West, false, 0.009)], ..PadState::default() };
        assert_eq!(keys(&m.update(&quick, DT, false)), [(Input::PadX, true), (Input::PadX, false)]);
    }

    // Y and the d-pad tap to their own input and hold for another, as X does: a tap is told when the
    // button is let go, a hold when its time is up (the d-pad's is shorter)
    #[test]
    fn y_and_the_dpad_tap_and_hold_to_their_own_inputs() {
        for (btn, tap, hold, seconds) in [
            (Btn::North, Input::PadY, Input::PadYHold, HOLD_SECONDS),
            (Btn::DUp, Input::PadDUp, Input::PadDUpHold, DPAD_HOLD_SECONDS),
            (Btn::DDown, Input::PadDDown, Input::PadDDownHold, DPAD_HOLD_SECONDS),
            (Btn::DLeft, Input::PadDLeft, Input::PadDLeftHold, DPAD_HOLD_SECONDS),
            (Btn::DRight, Input::PadDRight, Input::PadDRightHold, DPAD_HOLD_SECONDS),
        ] {
            let mut m = Mapper::new(MapperCfg::default());
            let down = PadState { buttons: btn.bit(), ..PadState::default() };
            assert_eq!(keys(&m.update(&down, DT, false)), [], "{btn:?} waits");
            assert_eq!(keys(&m.update(&PadState::default(), DT, false)), [(tap, true), (tap, false)], "{btn:?} tap");
            // Held for most of the time and let go: still a tap
            let mut out = Vec::new();
            for _ in 0..((seconds - 0.1) / DT) as usize {
                out.extend(keys(&m.update(&down, DT, false)));
            }
            out.extend(keys(&m.update(&PadState::default(), DT, false)));
            assert_eq!(out, [(tap, true), (tap, false)], "{btn:?} just short of a hold");
            // Held past it: the hold once, and nothing when it is let go
            let mut out = Vec::new();
            for _ in 0..((seconds + 0.1) / DT) as usize {
                out.extend(keys(&m.update(&down, DT, false)));
            }
            out.extend(keys(&m.update(&PadState::default(), DT, false)));
            assert_eq!(out, [(hold, true), (hold, false)], "{btn:?} hold");
        }
    }

    #[test]
    fn at_a_door_the_dpads_up_and_down_tap_as_notches_and_hold_as_ever() {
        for (btn, notch, tap, hold) in [(Btn::DUp, 1, Input::PadDUp, Input::PadDUpHold), (Btn::DDown, -1, Input::PadDDown, Input::PadDDownHold)] {
            let mut m = Mapper::new(MapperCfg::default());
            let down = PadState { buttons: btn.bit(), ..PadState::default() };
            let up = PadState::default();
            m.door = Some(3);
            // Read as it goes down: the press keeps its meaning though the door is gone when it comes up
            assert!(m.update(&down, DT, false).is_empty());
            m.door = None;
            assert!(matches!(m.update(&up, DT, false)[..], [PadOut::Door(n, 3)] if n == notch), "{btn:?}");
            // Down away from a door, up at one: the button's own
            m.update(&down, DT, false);
            m.door = Some(3);
            assert_eq!(keys(&m.update(&up, DT, false)), [(tap, true), (tap, false)], "{btn:?}");
            // A hold at a door is the hold
            let mut out = Vec::new();
            for _ in 0..((DPAD_HOLD_SECONDS + 0.1) / DT) as usize {
                out.extend(m.update(&down, DT, false));
            }
            out.extend(m.update(&up, DT, false));
            assert_eq!(keys(&out), [(hold, true), (hold, false)], "{btn:?}");
            assert!(!out.iter().any(|o| matches!(o, PadOut::Door(..))));
        }
        // Left and right are never the door's
        let mut m = Mapper::new(MapperCfg::default());
        m.door = Some(3);
        m.update(&PadState { buttons: Btn::DLeft.bit(), ..PadState::default() }, DT, false);
        assert_eq!(keys(&m.update(&PadState::default(), DT, false)), [(Input::PadDLeft, true), (Input::PadDLeft, false)]);
    }

    #[test]
    fn lb_and_rb_pressed_together_are_one_press_of_their_own() {
        let (lb, rb) = (Btn::LShoulder.bit(), Btn::RShoulder.bit());
        let pad = |buttons: u32| PadState { buttons, ..PadState::default() };
        let both = [(Input::PadLbRb, true), (Input::PadLbRb, false)];
        // LB first, however long before: RB is not pressed, and LB goes up as it went down
        let mut m = Mapper::new(MapperCfg::default());
        assert_eq!(keys(&m.update(&pad(lb), DT, false)), [(Input::PadLb, true)]);
        for _ in 0..60 {
            assert_eq!(keys(&m.update(&pad(lb), DT, false)), []);
        }
        assert_eq!(keys(&m.update(&pad(lb | rb), DT, false)), both);
        assert_eq!(keys(&m.update(&pad(lb | rb), 1.0, false)), [], "once, however long they are held");
        assert_eq!(keys(&m.update(&pad(lb), DT, false)), []);
        assert_eq!(keys(&m.update(&pad(0), DT, false)), [(Input::PadLb, false)]);
        // RB a moment first: neither is pressed as itself
        assert_eq!(keys(&m.update(&pad(rb), 0.01, false)), []);
        assert_eq!(keys(&m.update(&pad(lb | rb), 0.01, false)), both);
        assert_eq!(keys(&m.update(&pad(rb), 1.0, false)), []);
        assert_eq!(keys(&m.update(&pad(0), DT, false)), []);
        // RB alone is itself after its short wait, or as it is let go before that
        assert_eq!(keys(&m.update(&pad(rb), 0.01, false)), []);
        assert_eq!(keys(&m.update(&pad(rb), PAIR_SECONDS, false)), [(Input::PadRb, true)]);
        assert_eq!(keys(&m.update(&pad(0), DT, false)), [(Input::PadRb, false)]);
        assert_eq!(keys(&m.update(&pad(rb), 0.01, false)), []);
        assert_eq!(keys(&m.update(&pad(0), 0.01, false)), [(Input::PadRb, true), (Input::PadRb, false)]);
        // Let go for a menu, a waiting RB is dropped, and counts again once it was up
        assert_eq!(keys(&m.update(&pad(rb), 0.01, false)), []);
        assert_eq!(keys(&m.release_all()), []);
        assert_eq!(keys(&m.update(&pad(rb), 1.0, false)), []);
        assert_eq!(keys(&m.update(&pad(0), DT, false)), []);
        m.update(&pad(rb), 0.01, false);
        assert_eq!(keys(&m.update(&pad(rb), PAIR_SECONDS, false)), [(Input::PadRb, true)]);
        // In the menus both are plain
        let mut m = Mapper::new(MapperCfg { timed: false, ..MapperCfg::default() });
        assert_eq!(keys(&m.update(&pad(lb | rb), DT, false)), [(Input::PadLb, true), (Input::PadRb, true)]);
    }

    #[test]
    fn in_the_menus_every_button_is_plain() {
        let mut m = Mapper::new(MapperCfg { timed: false, ..MapperCfg::default() });
        let down = PadState { buttons: Btn::DDown.bit() | Btn::West.bit(), ..PadState::default() };
        assert_eq!(keys(&m.update(&down, DT, false)), [(Input::PadX, true), (Input::PadDDown, true)]);
        assert_eq!(keys(&m.update(&PadState::default(), DT, false)), [(Input::PadX, false), (Input::PadDDown, false)]);
    }

    #[test]
    fn letting_go_drops_a_dpad_press_still_waiting() {
        let mut m = Mapper::new(MapperCfg::default());
        m.update(&PadState { buttons: Btn::DLeft.bit(), ..PadState::default() }, DT, false);
        assert_eq!(keys(&m.release_all()), []);
    }

    #[test]
    fn every_button_has_its_own_input() {
        let mut inputs: Vec<Input> = Btn::ALL.iter().map(|b| b.input()).chain(STICK).collect();
        let n = inputs.len();
        inputs.sort();
        inputs.dedup();
        assert_eq!(inputs.len(), n);
        assert!(Btn::ALL.iter().enumerate().all(|(i, b)| *b as usize == i));
    }
}
