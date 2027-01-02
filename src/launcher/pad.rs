//! A controller in the launcher (a Steam Controller, an Xbox pad, a DualSense). The engine's own
//! pad layer (`crate::pad`: the SDL reader `pad::sdl::SdlPad`, built with the `pad` feature, and
//! its `PadState`) reads the device; this turns one frame of that state into the screens'
//! actions (`focus::Action`): the face buttons, the shoulders, the triggers, the d-pad and the
//! left stick (held, it repeats), and the right stick as a scroll. A and X act when let go; held to
//! `HOLD_X` they open the item menu and give to all teams instead.
//!
//! The mapping is plain arithmetic on `PadState`, so it is tested without a device.

use super::focus::{Action, Dir};
use crate::pad::pointer::{Area, Ev, Frame, Pointer};
use crate::pad::{Btn, PadState};

/// A stick or a trigger counts as pressed past `ON` and as let go under `OFF`
const ON: f32 = 0.5;
const OFF: f32 = 0.35;
/// A held direction repeats after the first wait, then at the second interval, in seconds
const FIRST_REPEAT: f64 = 0.4;
const REPEAT: f64 = 0.12;
/// The right stick scrolls past this
const SCROLL_DEAD: f32 = 0.2;
/// X or A held this long, in seconds, gives to all teams or opens the item menu; let go sooner, it is a tap
pub const HOLD_X: f64 = 0.5;

/// The device the player used last: the prompts show its keys
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    /// The keyboard and the mouse (also what a pad becomes under Steam's desktop layout)
    #[default]
    Keys,
    Pad,
}

/// A button that does one thing tapped and another held (A: confirm or the item menu; X: give to the team or to all)
#[derive(Clone, Copy, Debug, Default)]
struct Hold {
    /// When it went down; None when it is up, or was already down when the pad was taken as it is
    since: Option<f64>,
    /// The held action was given: letting go gives nothing
    done: bool,
}

impl Hold {
    /// One frame of the button: the tap on release when let go before `HOLD_X`, the held action once at `HOLD_X`
    fn step(&mut self, down: bool, was: bool, now: f64, tap: Action, held: Action, out: &mut Vec<Action>) {
        if down && !was {
            *self = Hold { since: Some(now), done: false };
        }
        match self.since {
            Some(t) if down && !self.done && now - t >= HOLD_X => {
                self.done = true;
                out.push(held);
            }
            // Let go: what it was is how long it was held, even when the frame that saw it go up came late
            Some(t) if !down => {
                if !self.done {
                    out.push(if now - t >= HOLD_X { held } else { tap });
                }
                *self = Hold::default();
            }
            _ => {}
        }
    }
}

/// Turns frames of pad state into actions
#[derive(Debug, Default)]
pub struct PadNav {
    a: Hold,
    x: Hold,
    /// Y, only while the page reads the sticks itself: held it is that page's help
    y: Hold,
    buttons: u32,
    lt: bool,
    rt: bool,
    stick: Option<Dir>,
    held: Option<Dir>,
    next_at: f64,
    /// Whether the last step's direction was a new one (the stick or d-pad just went over), not a held one repeating
    fresh_move: bool,
    /// The right stick was scrolling at the last step, and whether this step started a scroll
    scrolling: bool,
    fresh_scroll: bool,
    /// The right stick is pushed across (a turn was given for the push)
    turning: bool,
    /// The sticks and RT are read by the page itself, and the d-pad does not repeat
    split: bool,
    /// While the page reads them (`split`), it is on a list: the left stick moves the focus there and a held direction
    /// repeats, as on the other pages
    list: bool,
    last: Option<PadState>,
}

impl PadNav {
    /// Whether the last step brought a direction that was just pressed (a held one repeating is not)
    pub fn fresh_move(&self) -> bool {
        self.fresh_move
    }

    /// Whether the last step started a scroll (the right stick just went past its dead zone; a scroll held on is not)
    pub fn fresh_scroll(&self) -> bool {
        self.fresh_scroll
    }

    /// Drops the A and X presses under way: letting go of them, or holding them on, gives nothing (the page or the
    /// menu they began on has gone)
    pub fn cancel_gestures(&mut self) {
        (self.a, self.x, self.y) = (Hold::default(), Hold::default(), Hold::default());
    }

    /// Whether A is down now
    pub fn confirm_held(&self) -> bool {
        self.buttons & Btn::South.bit() != 0
    }

    /// Takes the pad as it is now without acting on it (after the window was away, or a pad came back)
    pub fn resync(&mut self, s: &PadState) {
        self.buttons = s.buttons;
        // A or X already down is not a press: letting go of it gives nothing
        (self.a, self.x, self.y) = (Hold::default(), Hold::default(), Hold::default());
        self.lt = s.lt >= ON || s.buttons & Btn::LTrigger.bit() != 0;
        self.rt = s.rt >= ON || s.buttons & Btn::RTrigger.bit() != 0;
        self.stick = stick_dir(None, s.lx, s.ly);
        self.held = dpad_of(s.buttons).or(self.stick);
        self.next_at = s.now + FIRST_REPEAT;
        // A stick already scrolling is no scroll starting
        self.scrolling = s.ry.abs() > SCROLL_DEAD;
    }

    /// On a list or off it. A stick already pushed as the list opens moves nothing until it is let go
    fn set_list(&mut self, on: bool) {
        if on && !self.list {
            self.stick = self.last.as_ref().and_then(|s| stick_dir(None, s.lx, s.ly));
            self.held = self.held.or(self.stick);
            self.next_at = f64::INFINITY;
        }
        self.list = on;
    }

    /// The actions this frame of the pad brings
    pub fn step(&mut self, s: &PadState) -> Vec<Action> {
        let mut out = Vec::new();
        self.fresh_move = false;
        self.last = Some(s.clone());
        let was = self.buttons;
        self.buttons = s.buttons;
        let pressed = |b: Btn| s.buttons & b.bit() != 0 && was & b.bit() == 0;
        let down = |b: Btn| s.buttons & b.bit() != 0;
        let was_down = |b: Btn| was & b.bit() != 0;
        self.a.step(down(Btn::South), was_down(Btn::South), s.now, Action::Confirm, Action::Menu, &mut out);
        self.x.step(down(Btn::West), was_down(Btn::West), s.now, Action::X, Action::GiveAll, &mut out);
        for (b, a) in [
            (Btn::East, Action::Back),
            (Btn::LShoulder, Action::LB),
            (Btn::RShoulder, Action::RB),
            (Btn::RStick, Action::R3),
            (Btn::LStick, Action::L3),
            (Btn::Start, Action::Start),
            (Btn::Back, Action::Auto),
        ] {
            if pressed(b) {
                out.push(a);
            }
        }
        if self.split {
            self.y.step(down(Btn::North), was_down(Btn::North), s.now, Action::Y, Action::Help, &mut out);
        } else {
            self.y = Hold::default();
            if pressed(Btn::North) {
                out.push(Action::Y);
            }
        }
        // The triggers are analog: down past ON, up under OFF
        let (lt, rt) = (trigger(self.lt, s.lt.max(if s.buttons & Btn::LTrigger.bit() != 0 { 1.0 } else { 0.0 })), trigger(self.rt, s.rt.max(if s.buttons & Btn::RTrigger.bit() != 0 { 1.0 } else { 0.0 })));
        if lt && !self.lt {
            out.push(Action::LT);
        }
        if rt && !self.rt && !self.split {
            out.push(Action::RT);
        }
        (self.lt, self.rt) = (lt, rt);
        // A direction: the d-pad, else the left stick (past ON, held until under OFF)
        let dpad = dpad_of(s.buttons);
        let own = self.split && !self.list;
        self.stick = if own { None } else { stick_dir(self.stick, s.lx, s.ly) };
        let dir = dpad.or(self.stick);
        match dir {
            Some(d) if self.held != Some(d) => {
                self.fresh_move = true;
                out.push(Action::Move(d));
                self.next_at = s.now + FIRST_REPEAT;
            }
            Some(d) if s.now >= self.next_at && !own => {
                out.push(Action::Move(d));
                self.next_at = s.now + REPEAT;
            }
            _ => {}
        }
        self.held = dir;
        let scrolling = !self.split && s.ry.abs() > SCROLL_DEAD;
        if scrolling {
            out.push(Action::Scroll(s.ry));
        }
        // The right stick across turns one step a push: past ON, again only after it has come back under OFF
        let turn = !self.split && if self.turning { s.rx.abs() > OFF } else { s.rx.abs() >= ON };
        if turn && !self.turning {
            out.push(Action::Turn(if s.rx < 0.0 { -1 } else { 1 }));
        }
        self.turning = turn;
        self.fresh_scroll = scrolling && !self.scrolling;
        self.scrolling = scrolling;
        out
    }
}

fn dpad_of(buttons: u32) -> Option<Dir> {
    [(Btn::DUp, Dir::Up), (Btn::DDown, Dir::Down), (Btn::DLeft, Dir::Left), (Btn::DRight, Dir::Right)].into_iter().find(|(b, _)| buttons & b.bit() != 0).map(|(_, d)| d)
}

fn trigger(down: bool, v: f32) -> bool {
    if down { v > OFF } else { v >= ON }
}

/// The direction of the left stick: the stronger axis past ON, kept while it is over OFF (y grows downward)
fn stick_dir(held: Option<Dir>, x: f32, y: f32) -> Option<Dir> {
    let (ax, ay) = (x.abs(), y.abs());
    let dir = if ax >= ay { if x < 0.0 { Dir::Left } else { Dir::Right } } else if y < 0.0 { Dir::Up } else { Dir::Down };
    let strength = ax.max(ay);
    match held {
        Some(h) if strength > OFF => Some(if strength >= ON { dir } else { h }),
        _ if strength >= ON => Some(dir),
        _ => None,
    }
}

/// What the pointer goes over this frame: the window, where the ring is and the lists with more, in points
#[derive(Clone, Debug)]
pub struct Menu {
    pub screen: [f32; 4],
    pub origin: Option<[f32; 2]>,
    pub areas: Vec<Area>,
}

/// The pad reader: opens a pad when one is plugged in and gives its actions. Built without the
/// `pad` feature, or with no pad, it gives none.
#[derive(Default)]
pub struct PadReader {
    nav: PadNav,
    /// The right stick's pointer, what it goes over (none: no pointer here) and what it has done since last taken
    pointer: Pointer,
    menu: Option<Menu>,
    events: Vec<Ev>,
    /// The actions of the frame whose button hid the pointer: given the frame after, so the pages have put the ring
    /// back first
    held_back: Vec<Action>,
    /// The pad's clock at the last step
    at: Option<f64>,
    #[cfg(feature = "pad")]
    reader: Option<crate::pad::sdl::SdlPad>,
    #[cfg(feature = "pad")]
    retry: Option<std::time::Instant>,
    #[cfg(feature = "pad")]
    settled: bool,
    /// The next state read only brings the pad up to date (the window was away, or the pad came back)
    quarantine: bool,
    /// The pad was lost (unplugged, or the window was away): what it held is dropped
    lost: bool,
}

impl PadReader {
    /// How soon an idle window should look at the pad again (none when it has no pad support)
    pub fn cadence(&self) -> Option<std::time::Duration> {
        #[cfg(feature = "pad")]
        {
            Some(std::time::Duration::from_millis(if self.reader.is_some() { 33 } else { 1000 }))
        }
        #[cfg(not(feature = "pad"))]
        {
            None
        }
    }

    /// Lets the pad go, for another reader of it
    pub fn close(&mut self) {
        #[cfg(feature = "pad")]
        {
            (self.reader, self.retry, self.settled) = (None, None, false);
        }
        self.quarantine = true;
        self.lose_pad();
    }

    /// Whether what the last poll brought holds a direction that was just pressed (not one held and repeating)
    pub fn fresh_move(&self) -> bool {
        self.nav.fresh_move()
    }

    /// Whether what the last poll brought starts a scroll (see `PadNav::fresh_scroll`)
    pub fn fresh_scroll(&self) -> bool {
        self.nav.fresh_scroll()
    }

    /// Whether the pad opened is Steam's virtual one
    pub fn steam_virtual(&self) -> bool {
        #[cfg(feature = "pad")]
        {
            self.reader.as_ref().is_some_and(|r| r.kind == crate::pad::detect::Kind::SteamVirtual)
        }
        #[cfg(not(feature = "pad"))]
        {
            false
        }
    }

    /// The family of the pad opened, for its prompts' pictures (none when no pad is open)
    pub fn gamepad_type(&self) -> Option<crate::pad::detect::GamepadType> {
        #[cfg(feature = "pad")]
        {
            self.reader.as_ref().map(|r| r.gamepad_type())
        }
        #[cfg(not(feature = "pad"))]
        {
            None
        }
    }

    /// The actions of one frame of pad state, as a read of the device gives them (a test's pad)
    /// Leave the sticks and RT to the page (the PLAN page), or give them back
    pub fn set_split(&mut self, on: bool) {
        self.nav.split = on;
    }

    /// Whether the page that reads the sticks itself is on a list or a menu, off its map
    pub fn set_list(&mut self, on: bool) {
        self.nav.set_list(on);
    }

    /// The pad as last read
    pub fn state(&self) -> Option<PadState> {
        self.nav.last.clone()
    }

    pub fn step_state(&mut self, s: &PadState) -> Vec<Action> {
        let mut s = s.clone();
        let hid = self.step_pointer(&mut s).iter().any(|e| matches!(e, Ev::Hide(_)));
        let mut out = std::mem::take(&mut self.held_back);
        let now = self.nav.step(&s);
        if hid {
            self.held_back = now;
        } else {
            out.extend(now);
        }
        out
    }

    /// One frame of the pointer alone, for a page that reads the pads itself: what is the pointer's is taken out of `s`.
    /// What it did, which `take_pointer` gives too
    pub fn step_pointer(&mut self, s: &mut PadState) -> Vec<Ev> {
        // A hitch is not a long push
        let dt = self.at.replace(s.now).map_or(0.0, |t| (s.now - t).clamp(0.0, 0.1) as f32);
        let menu = self.menu.as_ref().map(|m| Frame { dt, screen: m.screen, origin: m.origin, areas: &m.areas });
        let events = self.pointer.step(s, menu.as_ref());
        self.events.extend(events.iter().copied());
        events
    }

    /// A frame in which no pad moves the pointer, at the pads' clock `now`: it goes, and the time does not count for its
    /// next move
    pub fn rest_pointer(&mut self, now: Option<f64>) {
        self.at = now.or(self.at);
        self.mouse_moved();
    }

    /// Where the pointer goes this frame (none: there is none)
    pub fn set_menu(&mut self, menu: Option<Menu>) {
        self.menu = menu;
    }

    /// Where the pointer is, while it shows
    pub fn pointer_at(&self) -> Option<[f32; 2]> {
        self.pointer.shown()
    }

    /// What the pointer has done since the last call
    pub fn take_pointer(&mut self) -> Vec<Ev> {
        std::mem::take(&mut self.events)
    }

    /// The mouse moved: it wins
    pub fn mouse_moved(&mut self) {
        self.events.extend(self.pointer.mouse_moved());
    }

    /// Whether the pad's A is down now
    pub fn confirm_held(&self) -> bool {
        self.nav.confirm_held()
    }

    /// Drops the A and X presses under way (see `PadNav::cancel_gestures`)
    pub fn cancel_gestures(&mut self) {
        self.nav.cancel_gestures();
    }

    /// The pad went away (unplugged) or the window lost it: what the reader held of it is dropped, so no button stays
    /// down in its memory
    pub fn lose_pad(&mut self) {
        self.nav = PadNav::default();
        self.lost = true;
        self.mouse_moved();
        self.held_back.clear();
    }

    /// Whether the pad was lost since the last call (its held buttons dropped)
    pub fn take_lost(&mut self) -> bool {
        std::mem::take(&mut self.lost)
    }

    /// Which PlayStation pad is open (None for any other, or none)
    pub fn ps_model(&self) -> Option<crate::pad::detect::PlayStationModel> {
        #[cfg(feature = "pad")]
        {
            self.reader.as_ref().and_then(|r| r.ps_model())
        }
        #[cfg(not(feature = "pad"))]
        {
            None
        }
    }

    /// What the pad did since the last call
    pub fn poll(&mut self, focused: bool) -> Vec<Action> {
        if !focused {
            self.quarantine = true;
            // Nothing held while the window was away stays down in the reader's memory
            self.lose_pad();
        }
        #[cfg(feature = "pad")]
        {
            if self.reader.is_none() {
                // Looks for a pad every few seconds, not every frame
                if self.retry.is_some_and(|t| t.elapsed().as_secs_f32() < 3.0) {
                    return Vec::new();
                }
                self.retry = Some(std::time::Instant::now());
                match crate::pad::sdl::SdlPad::open() {
                    Ok(pad) => self.reader = pad,
                    Err(e) => eprintln!("rrlaunch: no pad: {e}"),
                }
            }
            let Some(reader) = self.reader.as_mut() else { return Vec::new() };
            match reader.poll() {
                Some(mut state) => {
                    crate::pad::settle_stick(&mut state, &mut self.settled, crate::pad::MapperCfg::default().move_dead_zone);
                    if !focused {
                        return Vec::new();
                    }
                    if std::mem::take(&mut self.quarantine) {
                        self.nav.resync(&state);
                        return Vec::new();
                    }
                    self.step_state(&state)
                }
                None => {
                    // Unplugged: what it held is dropped, so a button down when it went does not stay down
                    self.reader = None;
                    self.settled = false;
                    self.quarantine = true;
                    self.lose_pad();
                    Vec::new()
                }
            }
        }
        #[cfg(not(feature = "pad"))]
        {
            let _ = (&self.nav, focused);
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Vec<Action> {
        Vec::new()
    }

    fn state(buttons: &[Btn], now: f64) -> PadState {
        PadState { buttons: buttons.iter().fold(0, |a, b| a | b.bit()), now, ..PadState::default() }
    }

    #[test]
    fn a_page_with_its_own_sticks_gives_the_left_one_back_on_its_lists() {
        let at = |now: f64, ly: f32| PadState { now, ly, ..PadState::default() };
        let down = |now: f64| PadState { now, buttons: Btn::DDown.bit(), ..PadState::default() };
        let mut nav = PadNav { split: true, ..PadNav::default() };
        assert_eq!(nav.step(&at(0.0, 1.0)), [], "on the map the stick is the cursor's");
        // A stick still pushed as the list opens moves nothing until it is let go
        nav.set_list(true);
        assert_eq!(nav.step(&at(0.1, 1.0)), []);
        assert_eq!(nav.step(&at(0.2, 0.0)), []);
        assert_eq!(nav.step(&at(0.3, 1.0)), [Action::Move(Dir::Down)]);
        assert_eq!(nav.step(&at(0.4, 0.0)), []);
        assert_eq!(nav.step(&down(1.0)), [Action::Move(Dir::Down)]);
        assert_eq!(nav.step(&down(1.5)), [Action::Move(Dir::Down)], "a held direction repeats");
        assert_eq!(nav.step(&PadState { now: 2.0, rt: 1.0, ry: 1.0, ..PadState::default() }), [], "RT and the right stick stay the page's");
        nav.set_list(false);
        assert_eq!(nav.step(&at(3.0, 1.0)), []);
    }

    #[test]
    fn y_held_on_a_page_with_its_own_sticks_is_help_and_let_go_sooner_y() {
        let y = |now: f64, down: bool| PadState { now, buttons: if down { Btn::North.bit() } else { 0 }, ..PadState::default() };
        let mut nav = PadNav { split: true, ..PadNav::default() };
        assert_eq!(nav.step(&y(0.0, true)), []);
        assert_eq!(nav.step(&y(0.2, false)), [Action::Y]);
        assert_eq!(nav.step(&y(1.0, true)), []);
        assert_eq!(nav.step(&y(1.0 + HOLD_X, true)), [Action::Help]);
        assert_eq!(nav.step(&y(2.0, false)), []);
        // On the other pages Y acts as it goes down
        let mut nav = PadNav::default();
        assert_eq!(nav.step(&y(0.0, true)), [Action::Y]);
        assert_eq!(nav.step(&y(1.0, true)), []);
    }

    #[test]
    fn a_face_button_acts_once_when_pressed() {
        let mut nav = PadNav::default();
        assert_eq!(nav.step(&state(&[Btn::North], 0.0)), [Action::Y]);
        assert_eq!(nav.step(&state(&[Btn::North], 0.016)), none(), "held is not pressed again");
        assert_eq!(nav.step(&state(&[], 0.03)), none());
        assert_eq!(nav.step(&state(&[Btn::North], 0.05)), [Action::Y]);
    }

    #[test]
    fn pad_back_is_auto_and_a_held_x_gives_to_all_once() {
        let mut nav = PadNav::default();
        assert_eq!(nav.step(&state(&[Btn::Back], 0.0)), [Action::Auto]);
        assert_eq!(nav.step(&state(&[], 0.05)), none());
        assert_eq!(nav.step(&state(&[Btn::West], 0.1)), none(), "X waits: a tap or a hold");
        assert_eq!(nav.step(&state(&[Btn::West], 0.4)), none());
        assert_eq!(nav.step(&state(&[Btn::West], 0.7)), [Action::GiveAll], "held 0.6 s");
        assert_eq!(nav.step(&state(&[Btn::West], 0.9)), none(), "once");
        assert_eq!(nav.step(&state(&[], 1.0)), none(), "no X on release after giving to all");
    }

    #[test]
    fn x_tapped_is_x_on_release() {
        let mut nav = PadNav::default();
        assert_eq!(nav.step(&state(&[Btn::West], 0.0)), none());
        assert_eq!(nav.step(&state(&[Btn::West], 0.1)), none());
        assert_eq!(nav.step(&state(&[], 0.2)), [Action::X], "held 0.2 s: X on release");
        assert_eq!(nav.step(&state(&[], 0.3)), none());
    }

    #[test]
    fn a_held_a_opens_the_menu_and_a_tapped_a_confirms_on_release() {
        let mut nav = PadNav::default();
        assert_eq!(nav.step(&state(&[Btn::South], 0.0)), none());
        assert_eq!(nav.step(&state(&[Btn::South], 0.6)), [Action::Menu]);
        assert_eq!(nav.step(&state(&[Btn::South], 0.8)), none());
        assert_eq!(nav.step(&state(&[], 0.9)), none(), "no Confirm after the menu");
        assert_eq!(nav.step(&state(&[Btn::South], 1.0)), none());
        assert_eq!(nav.step(&state(&[], 1.1)), [Action::Confirm], "a tap confirms on release");
        assert_eq!(nav.step(&state(&[Btn::South], 1.2)), none(), "held is not pressed again");
        assert_eq!(nav.step(&state(&[Btn::South], 1.3)), none());
        assert_eq!(nav.step(&state(&[], 1.35)), [Action::Confirm]);
    }

    #[test]
    fn a_release_first_seen_past_the_hold_time_is_the_hold_not_a_tap() {
        let mut nav = PadNav::default();
        assert_eq!(nav.step(&state(&[Btn::South], 0.0)), none());
        assert_eq!(nav.step(&state(&[Btn::South], 0.48)), none());
        assert_eq!(nav.step(&state(&[], 0.54)), [Action::Menu], "held 0.54 s, seen up in a slow frame: the menu, not a confirm");
        assert_eq!(nav.step(&state(&[], 0.6)), none(), "once");
        assert_eq!(nav.step(&state(&[Btn::West], 1.0)), none());
        assert_eq!(nav.step(&state(&[], 1.6)), [Action::GiveAll], "X the same");
    }

    #[test]
    fn a_press_cancelled_gives_nothing_held_or_let_go_and_the_next_press_acts() {
        let mut nav = PadNav::default();
        assert_eq!(nav.step(&state(&[Btn::South, Btn::West], 0.0)), none());
        assert!(nav.confirm_held());
        nav.cancel_gestures();
        assert_eq!(nav.step(&state(&[Btn::South, Btn::West], 0.7)), none(), "no hold after a cancel");
        assert!(nav.confirm_held(), "A is still down");
        assert_eq!(nav.step(&state(&[], 0.8)), none(), "no tap after a cancel");
        assert!(!nav.confirm_held());
        assert_eq!(nav.step(&state(&[Btn::South], 0.9)), none());
        assert_eq!(nav.step(&state(&[], 1.0)), [Action::Confirm]);
    }

    #[test]
    fn the_right_stick_across_turns_once_a_push() {
        let mut nav = PadNav::default();
        let mut s = state(&[], 0.0);
        s.rx = 0.9;
        assert_eq!(nav.step(&s), [Action::Turn(1)]);
        s.now = 0.5;
        assert_eq!(nav.step(&s), none(), "held: one step only");
        s.rx = 0.0;
        s.now = 0.6;
        assert_eq!(nav.step(&s), none());
        s.rx = -0.9;
        s.now = 0.7;
        assert_eq!(nav.step(&s), [Action::Turn(-1)]);
    }

    #[test]
    fn a_scroll_is_fresh_when_it_starts_and_not_while_held() {
        let mut nav = PadNav::default();
        let mut s = state(&[], 0.0);
        s.ry = 0.4;
        assert_eq!(nav.step(&s), [Action::Scroll(0.4)]);
        assert!(nav.fresh_scroll(), "a slow scroll starting");
        s.now = 0.1;
        assert_eq!(nav.step(&s), [Action::Scroll(0.4)]);
        assert!(!nav.fresh_scroll(), "held on");
        s.ry = 0.0;
        s.now = 0.2;
        nav.step(&s);
        assert!(!nav.fresh_scroll());
        s.ry = -0.5;
        s.now = 0.3;
        nav.step(&s);
        assert!(nav.fresh_scroll(), "a new start");
    }

    #[test]
    fn a_direction_just_pressed_is_fresh_and_a_held_one_repeating_is_not() {
        let mut nav = PadNav::default();
        assert_eq!(nav.step(&state(&[Btn::DDown], 0.0)), [Action::Move(Dir::Down)]);
        assert!(nav.fresh_move());
        assert_eq!(nav.step(&state(&[Btn::DDown], 5.0)), [Action::Move(Dir::Down)], "held long enough: it repeats");
        assert!(!nav.fresh_move(), "a repeat is not a fresh edge");
        nav.step(&state(&[], 5.1));
        assert!(!nav.fresh_move());
    }

    #[test]
    fn every_button_has_its_action() {
        let table = [
            (Btn::East, Action::Back),
            (Btn::North, Action::Y),
            (Btn::Back, Action::Auto),
            (Btn::LShoulder, Action::LB),
            (Btn::RShoulder, Action::RB),
            (Btn::RStick, Action::R3),
            (Btn::LStick, Action::L3),
            (Btn::Start, Action::Start),
        ];
        for (b, a) in table {
            let mut nav = PadNav::default();
            assert_eq!(nav.step(&state(&[b], 0.0)), [a], "{b:?}");
        }
        // A and X act when let go (held, they do their second thing)
        for (b, a) in [(Btn::South, Action::Confirm), (Btn::West, Action::X)] {
            let mut nav = PadNav::default();
            assert_eq!(nav.step(&state(&[b], 0.0)), none(), "{b:?}");
            assert_eq!(nav.step(&state(&[], 0.1)), [a], "{b:?}");
        }
    }

    #[test]
    fn the_triggers_act_once_past_the_threshold_with_hysteresis() {
        let mut nav = PadNav::default();
        let mut s = state(&[], 0.0);
        s.lt = 0.4;
        assert_eq!(nav.step(&s), none());
        s.lt = 0.6;
        assert_eq!(nav.step(&s), [Action::LT]);
        s.lt = 0.4;
        assert_eq!(nav.step(&s), none(), "between the thresholds it stays down");
        s.lt = 0.6;
        assert_eq!(nav.step(&s), none(), "so it is not pressed again");
        s.lt = 0.1;
        nav.step(&s);
        s.rt = 0.9;
        assert_eq!(nav.step(&s), [Action::RT]);
    }

    #[test]
    fn the_dpad_moves_and_repeats_when_held() {
        let mut nav = PadNav::default();
        assert_eq!(nav.step(&state(&[Btn::DDown], 0.0)), [Action::Move(Dir::Down)]);
        assert_eq!(nav.step(&state(&[Btn::DDown], 0.2)), none());
        assert_eq!(nav.step(&state(&[Btn::DDown], 0.41)), [Action::Move(Dir::Down)]);
        assert_eq!(nav.step(&state(&[Btn::DDown], 0.45)), none());
        assert_eq!(nav.step(&state(&[Btn::DDown], 0.54)), [Action::Move(Dir::Down)]);
        assert_eq!(nav.step(&state(&[], 0.6)), none());
        assert_eq!(nav.step(&state(&[Btn::DLeft], 0.61)), [Action::Move(Dir::Left)]);
    }

    #[test]
    fn the_left_stick_is_a_direction_with_hysteresis() {
        let mut nav = PadNav::default();
        let mut s = state(&[], 0.0);
        s.lx = 0.3;
        assert_eq!(nav.step(&s), none());
        s.lx = 0.8;
        assert_eq!(nav.step(&s), [Action::Move(Dir::Right)]);
        s.now = 0.02;
        s.lx = 0.4;
        assert_eq!(nav.step(&s), none(), "still held between the thresholds, no repeat yet");
        s.now = 0.1;
        s.lx = 0.2;
        nav.step(&s);
        s.now = 0.2;
        s.lx = 0.0;
        s.ly = -0.9;
        assert_eq!(nav.step(&s), [Action::Move(Dir::Up)]);
        s.now = 0.3;
        s.ly = 0.9;
        assert_eq!(nav.step(&s), [Action::Move(Dir::Down)], "y grows downward");
    }

    #[test]
    fn the_right_stick_scrolls_past_its_dead_zone() {
        let mut nav = PadNav::default();
        let mut s = state(&[], 0.0);
        s.ry = 0.1;
        assert_eq!(nav.step(&s), none());
        s.ry = 0.7;
        assert_eq!(nav.step(&s), [Action::Scroll(0.7)]);
        s.ry = -0.5;
        assert_eq!(nav.step(&s), [Action::Scroll(-0.5)]);
    }

    #[test]
    fn a_button_held_while_the_window_was_away_does_not_act_when_it_returns() {
        let mut nav = PadNav::default();
        let held = state(&[Btn::South, Btn::DDown], 5.0);
        nav.resync(&held);
        assert_eq!(nav.step(&held), none());
        assert_eq!(nav.step(&state(&[Btn::South], 6.0)), none(), "nor when held on past the hold time");
        // Let go and press again: that acts
        assert_eq!(nav.step(&state(&[], 6.1)), none());
        assert_eq!(nav.step(&state(&[Btn::South], 6.2)), none());
        assert_eq!(nav.step(&state(&[], 6.3)), [Action::Confirm]);
    }

    #[test]
    fn a_stick_pushed_at_an_angle_takes_the_stronger_axis() {
        assert_eq!(stick_dir(None, 0.6, 0.55), Some(Dir::Right));
        assert_eq!(stick_dir(None, 0.55, 0.6), Some(Dir::Down));
        assert_eq!(stick_dir(None, -0.2, -0.2), None);
    }

    #[test]
    fn the_notice_needs_a_reported_steam_pad_with_no_input_and_the_setting_on() {
        assert!(crate::pad::steam::notice_due(true, true, false));
        assert!(!crate::pad::steam::notice_due(true, true, true), "a pad that has spoken is not blocked");
        assert!(!crate::pad::steam::notice_due(true, false, false), "keys alone, or no Steam pad reported, say nothing of Steam");
        assert!(!crate::pad::steam::notice_due(false, true, false), "the setting is off");
    }
}
