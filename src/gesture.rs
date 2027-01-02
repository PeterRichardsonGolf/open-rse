//! One button, three gestures: a tap, a double tap, and a hold.
//!
//! The pad's left shoulder button and the mouse's forward side button both carry them, so both
//! go through [`Tapper`], which takes the button's edges and the time (seconds) and says what
//! the presses amount to. A tap is only known once no second press comes, so it fires
//! [`WINDOW`] after the release. A second press inside the window is a double tap, at once, and
//! the tap is dropped. A press that lasts [`HOLD`] is a hold, which is not a tap.
//!
//! The gestures reach the bindings as inputs of their own (`PAD_LBTAP`, `MOUSE5HOLD` and the
//! rest), so what they do is bound like any key.

use crate::binds::Input;

/// How long a press lasts before it is a hold
pub const HOLD: f64 = 0.25;
/// How long after a release a second press still makes a double tap
pub const WINDOW: f64 = 0.25;

/// What a button's presses amounted to
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// A short press and no second one
    Tap,
    /// Two short presses, one inside the window of the other
    Double,
    /// The press has lasted `HOLD`
    HoldStart,
    /// The held press is over
    HoldEnd,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Idle,
    /// Down since `at`; `held` once it has become a hold
    Down { at: f64, held: bool },
    /// The second press of a double tap, down: it ends with its release and does nothing more
    Second,
    /// A short press let go at `since`, which a second press may still make a double tap
    Waiting { since: f64 },
}

#[derive(Debug, Default)]
pub struct Tapper {
    state: State,
}

impl Tapper {
    /// Whether no press is being read: the button is up and no tap is waiting
    pub fn idle(&self) -> bool {
        self.state == State::Idle
    }

    /// Forgets the press being read, as when the keys go to the console: no gesture comes of it
    pub fn reset(&mut self) {
        self.state = State::Idle;
    }

    /// The press is taken for something else, a second button with it: no gesture comes of it. Whether it had become a hold
    pub fn taken(&mut self) -> bool {
        matches!(std::mem::take(&mut self.state), State::Down { held: true, .. })
    }

    /// The button went down or up at `t`
    pub fn edge(&mut self, down: bool, t: f64) -> Vec<Gesture> {
        let mut out = Vec::new();
        self.state = match (self.state, down) {
            (State::Idle, true) => State::Down { at: t, held: false },
            (State::Waiting { since }, true) if t - since < WINDOW => {
                out.push(Gesture::Double);
                State::Second
            }
            // A press after the window is a new first one. A tap that is due has not been taken
            // by a tick yet: it comes first.
            (State::Waiting { .. }, true) => {
                out.push(Gesture::Tap);
                State::Down { at: t, held: false }
            }
            (State::Down { held: true, .. }, false) => {
                out.push(Gesture::HoldEnd);
                State::Idle
            }
            (State::Down { at, .. }, false) if t - at >= HOLD => {
                out.extend([Gesture::HoldStart, Gesture::HoldEnd]);
                State::Idle
            }
            (State::Down { .. }, false) => State::Waiting { since: t },
            (State::Second, false) => State::Idle,
            // A repeat of what is already so
            (state, _) => state,
        };
        out
    }

    /// Time has come to `t`: a press that has lasted `HOLD` becomes a hold, and a tap whose window
    /// has passed fires
    pub fn tick(&mut self, t: f64) -> Vec<Gesture> {
        let mut out = Vec::new();
        match self.state {
            State::Down { at, held: false } if t - at >= HOLD => {
                out.push(Gesture::HoldStart);
                self.state = State::Down { at, held: true };
            }
            State::Waiting { since } if t - since >= WINDOW => {
                out.push(Gesture::Tap);
                self.state = State::Idle;
            }
            _ => {}
        }
        out
    }
}

/// The buttons that carry the gestures
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The pad's left shoulder button
    PadLb,
    /// The mouse's forward side button
    Mouse5,
}

impl Source {
    pub const ALL: [Source; 2] = [Source::PadLb, Source::Mouse5];

    pub fn of(input: Input) -> Option<Source> {
        match input {
            Input::PadLb => Some(Source::PadLb),
            Input::Mouse5 => Some(Source::Mouse5),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// The input a gesture of this button is bound as
    pub fn input(self, gesture: Gesture) -> Input {
        match (self, gesture) {
            (Source::PadLb, Gesture::Tap) => Input::PadLbTap,
            (Source::PadLb, Gesture::Double) => Input::PadLbDouble,
            (Source::PadLb, Gesture::HoldStart | Gesture::HoldEnd) => Input::PadLbHold,
            (Source::Mouse5, Gesture::Tap) => Input::Mouse5Tap,
            (Source::Mouse5, Gesture::Double) => Input::Mouse5Double,
            (Source::Mouse5, Gesture::HoldStart | Gesture::HoldEnd) => Input::Mouse5Hold,
        }
    }
}

/// How a squad order came about, for the telemetry
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapKind {
    Single,
    Double,
}

impl TapKind {
    pub fn name(self) -> &'static str {
        match self {
            TapKind::Single => "single",
            TapKind::Double => "double",
        }
    }
}

/// The gesture state of every source, with the clock they read and where the view pointed at the
/// first press of each
#[derive(Debug, Default)]
pub struct Gestures {
    tappers: [Tapper; 2],
    aim: [(f32, f32); 2],
    /// Game seconds, which the frame advances
    pub clock: f64,
    /// While a gesture's input is being pressed: how, and where the view pointed at the press (yaw
    /// and pitch in degrees), for the order that comes of it
    pub firing: Option<(TapKind, (f32, f32))>,
}

impl Gestures {
    /// The source's button went down or up with the view at `look`. What its presses amounted to
    /// comes back, with the view as it was at the press.
    pub fn edge(&mut self, source: Source, down: bool, look: (f32, f32)) -> Vec<(Gesture, (f32, f32))> {
        let k = source.index();
        if down && self.tappers[k].idle() {
            self.aim[k] = look;
        }
        let aim = self.aim[k];
        let now = self.clock;
        self.tappers[k].edge(down, now).into_iter().map(|g| (g, aim)).collect()
    }

    /// The source's press is taken for something else (see `Tapper::taken`). What ends with it
    pub fn taken(&mut self, source: Source) -> Option<(Gesture, (f32, f32))> {
        let k = source.index();
        self.tappers[k].taken().then_some((Gesture::HoldEnd, self.aim[k]))
    }

    /// What has come due, with the view as it was at the press that began it
    pub fn tick(&mut self) -> Vec<(Source, Gesture, (f32, f32))> {
        let now = self.clock;
        let mut out = Vec::new();
        for source in Source::ALL {
            let k = source.index();
            out.extend(self.tappers[k].tick(now).into_iter().map(|g| (source, g, self.aim[k])));
        }
        out
    }

    pub fn reset(&mut self) {
        self.tappers.iter_mut().for_each(Tapper::reset);
        self.firing = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Gesture::*;

    fn t() -> Tapper {
        Tapper::default()
    }

    #[test]
    fn a_tap_waits_out_the_window_and_then_fires_once() {
        let mut k = t();
        assert!(k.edge(true, 0.0).is_empty());
        assert!(k.edge(false, 0.1).is_empty());
        assert!(k.tick(0.2).is_empty());
        assert!(k.tick(0.34).is_empty());
        assert_eq!(k.tick(0.36), [Tap]);
        assert!(k.tick(0.5).is_empty());
        assert!(k.idle());
    }

    #[test]
    fn a_press_taken_with_another_button_is_no_gesture() {
        let mut k = t();
        k.edge(true, 0.0);
        assert!(!k.taken());
        assert!(k.edge(false, 0.1).is_empty() && k.tick(1.0).is_empty());
        // One that was a hold by then ends as one
        k.edge(true, 2.0);
        assert_eq!(k.tick(2.3), [HoldStart]);
        assert!(k.taken());
        assert!(k.edge(false, 2.4).is_empty() && k.tick(3.0).is_empty());
    }

    #[test]
    fn a_second_press_inside_the_window_is_a_double_tap_and_drops_the_tap() {
        let mut k = t();
        k.edge(true, 0.0);
        k.edge(false, 0.1);
        assert_eq!(k.edge(true, 0.3), [Double]);
        assert!(k.edge(false, 0.4).is_empty());
        // Nothing follows, however long it waits
        assert!(k.tick(1.0).is_empty());
        assert!(k.idle());
    }

    #[test]
    fn a_second_press_after_the_window_is_a_tap_and_then_a_new_first_press() {
        let mut k = t();
        k.edge(true, 0.0);
        k.edge(false, 0.1);
        // No tick came between: the tap that was due comes first
        assert_eq!(k.edge(true, 0.5), [Tap]);
        k.edge(false, 0.6);
        assert_eq!(k.tick(0.9), [Tap]);
    }

    #[test]
    fn a_press_that_lasts_is_a_hold_and_not_a_tap() {
        let mut k = t();
        k.edge(true, 0.0);
        assert!(k.tick(0.2).is_empty());
        assert_eq!(k.tick(0.25), [HoldStart]);
        assert!(k.tick(0.6).is_empty());
        assert_eq!(k.edge(false, 1.0), [HoldEnd]);
        assert!(k.tick(2.0).is_empty());
        assert!(k.idle());
    }

    #[test]
    fn a_slow_press_let_go_inside_one_poll_is_a_hold_not_a_tap() {
        let mut k = t();
        k.edge(true, 0.0);
        assert_eq!(k.edge(false, 0.3), [HoldStart, HoldEnd]);
        assert!(k.tick(1.0).is_empty());
    }

    #[test]
    fn a_press_and_release_in_the_same_instant_is_still_a_tap() {
        let mut k = t();
        k.edge(true, 5.0);
        k.edge(false, 5.0);
        assert_eq!(k.tick(5.25), [Tap]);
    }

    #[test]
    fn a_reset_drops_the_tap_and_the_press() {
        let mut k = t();
        k.edge(true, 0.0);
        k.edge(false, 0.1);
        k.reset();
        assert!(k.tick(1.0).is_empty());
        k.edge(true, 2.0);
        k.reset();
        assert!(k.tick(3.0).is_empty());
        assert!(k.edge(false, 3.1).is_empty());
    }

    #[test]
    fn a_release_with_no_press_does_nothing() {
        let mut k = t();
        assert!(k.edge(false, 1.0).is_empty());
        assert!(k.idle());
    }

    #[test]
    fn the_view_is_kept_from_the_first_press() {
        let mut g = Gestures::default();
        g.edge(Source::Mouse5, true, (10.0, 1.0));
        g.clock = 0.1;
        g.edge(Source::Mouse5, false, (20.0, 2.0));
        g.clock = 0.4;
        assert_eq!(g.tick(), [(Source::Mouse5, Tap, (10.0, 1.0))]);
        // A double tap: the first press's view too
        g.edge(Source::Mouse5, true, (30.0, 3.0));
        g.clock = 0.45;
        g.edge(Source::Mouse5, false, (30.0, 3.0));
        g.clock = 0.5;
        assert_eq!(g.edge(Source::Mouse5, true, (40.0, 4.0)), [(Double, (30.0, 3.0))]);
    }

    #[test]
    fn the_pad_and_the_mouse_button_have_their_own_gestures() {
        let mut g = Gestures::default();
        g.edge(Source::PadLb, true, (0.0, 0.0));
        g.clock = 0.1;
        g.edge(Source::PadLb, false, (0.0, 0.0));
        g.edge(Source::Mouse5, true, (0.0, 0.0));
        g.clock = 0.4;
        let got = g.tick();
        // The pad's tap, and the mouse button's press, which has lasted past the hold time
        assert_eq!(got, [(Source::PadLb, Tap, (0.0, 0.0)), (Source::Mouse5, HoldStart, (0.0, 0.0))]);
        assert_eq!(Source::of(Input::PadLb), Some(Source::PadLb));
        assert_eq!(Source::of(Input::Mouse5), Some(Source::Mouse5));
        assert_eq!(Source::of(Input::Mouse4), None);
        assert_eq!(Source::Mouse5.input(Tap), Input::Mouse5Tap);
        assert_eq!(Source::PadLb.input(HoldEnd), Input::PadLbHold);
    }
}
