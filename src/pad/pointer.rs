//! The right stick (and a finger on a Steam Controller's right trackpad) as a mouse pointer in the
//! menus (the `pad_pointer` setting): RT its left button, LT its right one. The launcher and the
//! game's menus both use this; each turns its events into what its own mouse does.
//!
//! Arithmetic on [`PadState`] alone, so it is tested without a device.

use super::math::{Hysteresis, shape_stick};
use super::trackpad::{AimPad, Touch};
use super::{Btn, MapperCfg, PadState};

/// A full push crosses the screen's width in this long, in seconds; the PLAN map's cursor goes at the same share
pub const CROSS_SECONDS: f32 = 1.6;

/// A mouse button the triggers stand for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// RT
    Left,
    /// LT
    Right,
}

/// What a frame of the pad does to the pointer, for a front end to turn into what its mouse does
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ev {
    /// The pointer is here now
    Move([f32; 2]),
    /// Its button went down or up, where it is
    Button(Click, bool),
    /// It is held against the edge of the list at this place of the frame's areas, which has more that way: the seconds
    /// of full push of this frame, down positive
    Scroll(usize, f32),
    /// It went, from here: the ring comes back
    Hide([f32; 2]),
}

/// A list or a text that scrolls: its place (x, y, width, height) and whether there is more above and below
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub rect: [f32; 4],
    pub up: bool,
    pub down: bool,
}

/// What a menu gives the pointer each frame, in its own units
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    pub dt: f32,
    /// What it moves over: x, y, width, height
    pub screen: [f32; 4],
    /// Where it comes up: the ring's middle (none: the screen's)
    pub origin: Option<[f32; 2]>,
    pub areas: &'a [Area],
}

/// The buttons that hide the pointer as they are pressed
const FACE: u32 = Btn::South.bit() | Btn::East.bit() | Btn::West.bit() | Btn::North.bit();
const DPAD: u32 = Btn::DUp.bit() | Btn::DDown.bit() | Btn::DLeft.bit() | Btn::DRight.bit();
const TRIGGERS: [(Btn, Click); 2] = [(Btn::RTrigger, Click::Left), (Btn::LTrigger, Click::Right)];

/// The pointer the right stick moves
#[derive(Debug, Default)]
pub struct Pointer {
    at: [f32; 2],
    shown: bool,
    finger: AimPad,
    /// RT and LT past their threshold, as last read
    trigger: [Hysteresis; 2],
    /// Which of them it has pressed as a mouse button and not yet let go
    pressed: [bool; 2],
    /// Triggers that were the pointer's and are still held: no page job until let go
    swallow: [bool; 2],
    buttons: u32,
}

impl Pointer {
    /// Where it is, while it shows
    pub fn shown(&self) -> Option<[f32; 2]> {
        self.shown.then_some(self.at)
    }

    /// Whether this pad does what brings the pointer up: its right stick pushed, or a finger on its right trackpad
    pub fn wakes(s: &PadState) -> bool {
        let cfg = MapperCfg::default();
        s.right_pad.down || shape_stick(s.rx, s.ry, cfg.move_dead_zone, cfg.look_exponent) != (0.0, 0.0)
    }

    /// The mouse moved: it wins
    pub fn mouse_moved(&mut self) -> Vec<Ev> {
        let mut out = Vec::new();
        self.hide(&mut out);
        out
    }

    fn hide(&mut self, out: &mut Vec<Ev>) {
        if !std::mem::take(&mut self.shown) {
            return;
        }
        for (k, (_, click)) in TRIGGERS.iter().enumerate() {
            if std::mem::take(&mut self.pressed[k]) {
                out.push(Ev::Button(*click, false));
            }
            self.swallow[k] = self.trigger[k].down;
        }
        self.finger.suppress();
        out.push(Ev::Hide(self.at));
    }

    /// One frame of the pad. `menu`: none where there is no pointer (play, the PLAN map, the setting off). Takes out of
    /// `s` what is the pointer's, so the page does not act on it too.
    pub fn step(&mut self, s: &mut PadState, menu: Option<&Frame>) -> Vec<Ev> {
        let cfg = MapperCfg::default();
        let pressed = s.buttons & !self.buttons;
        self.buttons = s.buttons;
        let was = [self.trigger[0].down, self.trigger[1].down];
        for (k, (b, _)) in TRIGGERS.iter().enumerate() {
            let analog = if *b == Btn::RTrigger { s.rt } else { s.lt };
            let v = if s.buttons & b.bit() != 0 { 1.0 } else { analog };
            self.trigger[k].update(v, cfg.trigger_on, cfg.trigger_off);
            self.swallow[k] &= self.trigger[k].down;
        }
        let mut out = Vec::new();
        match menu {
            None => self.hide(&mut out),
            Some(f) => {
                let left = s.lx.hypot(s.ly) >= cfg.move_on;
                if s.buttons & DPAD != 0 || left || pressed & FACE != 0 {
                    self.hide(&mut out);
                } else {
                    self.drive(s, f, &cfg, &mut out);
                    for (k, (_, click)) in TRIGGERS.iter().enumerate() {
                        let down = self.trigger[k].down;
                        if self.shown && down != was[k] && (down || self.pressed[k]) {
                            self.pressed[k] = down;
                            out.push(Ev::Button(*click, down));
                        }
                    }
                }
            }
        }
        if self.shown {
            (s.rx, s.ry, s.right_pad) = (0.0, 0.0, Touch::default());
        }
        for (k, (b, _)) in TRIGGERS.iter().enumerate() {
            if self.shown || self.swallow[k] {
                if *b == Btn::RTrigger {
                    s.rt = 0.0;
                } else {
                    s.lt = 0.0;
                }
                s.buttons &= !b.bit();
                s.edges.retain(|e| e.0 != *b);
            }
        }
        out
    }

    /// The stick and the finger move it
    fn drive(&mut self, s: &PadState, f: &Frame, cfg: &MapperCfg, out: &mut Vec<Ev>) {
        let (x, y) = shape_stick(s.rx, s.ry, cfg.move_dead_zone, cfg.look_exponent);
        // A finger's swipe across the whole pad crosses the screen's width
        let (px, py) = if s.buttons & Btn::RPadClick.bit() != 0 {
            self.finger.suppress();
            (0.0, 0.0)
        } else {
            self.finger.update(&s.right_pad, f.dt)
        };
        let full = self.finger.cfg.counts_per_width;
        let speed = f.screen[2] / CROSS_SECONDS;
        let by = [x * speed * f.dt + px / full * f.screen[2], y * speed * f.dt + py / full * f.screen[2]];
        if by == [0.0; 2] {
            return;
        }
        let came = !self.shown;
        if came {
            self.shown = true;
            self.at = f.origin.unwrap_or([f.screen[0] + f.screen[2] / 2.0, f.screen[1] + f.screen[3] / 2.0]);
        }
        let from = self.at;
        let low = [f.screen[0], f.screen[1]];
        let high = [f.screen[0] + f.screen[2] - 1.0, f.screen[1] + f.screen[3] - 1.0];
        let mut to = [(from[0] + by[0]).clamp(low[0], high[0]), (from[1] + by[1]).clamp(low[1], high[1])];
        // A list with more that way holds it at its edge and scrolls
        for (k, a) in f.areas.iter().enumerate() {
            let [ax, ay, aw, ah] = a.rect;
            let (head, foot) = (ay, ay + ah - 1.0);
            if from[0] < ax || from[0] >= ax + aw || from[1] < head || from[1] > foot {
                continue;
            }
            let against = (by[1] > 0.0 && a.down && to[1] >= foot) || (by[1] < 0.0 && a.up && to[1] <= head);
            if against {
                to[1] = if by[1] > 0.0 { foot } else { head };
                out.push(Ev::Scroll(k, by[1] / speed));
                break;
            }
        }
        self.at = to;
        if came || to != from {
            out.insert(0, Ev::Move(to));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: [f32; 4] = [0.0, 0.0, 1280.0, 720.0];
    const BIG: [f32; 4] = [0.0, 0.0, 3840.0, 2160.0];
    const DT: f32 = 0.1;

    fn pad(rx: f32, ry: f32) -> PadState {
        PadState { rx, ry, ..PadState::default() }
    }

    fn buttons(b: &[Btn]) -> PadState {
        PadState { buttons: b.iter().fold(0, |a, b| a | b.bit()), ..PadState::default() }
    }

    fn step(p: &mut Pointer, mut s: PadState, screen: [f32; 4], origin: Option<[f32; 2]>, areas: &[Area]) -> (Vec<Ev>, PadState) {
        let out = p.step(&mut s, Some(&Frame { dt: DT, screen, origin, areas }));
        (out, s)
    }

    fn go(p: &mut Pointer, s: PadState) -> Vec<Ev> {
        step(p, s, SMALL, None, &[]).0
    }

    #[test]
    fn a_push_shows_it_at_the_ring_and_moves_the_same_share_of_any_screen() {
        let mut shares = Vec::new();
        for screen in [SMALL, BIG] {
            let origin = [screen[2] * 0.25, screen[3] * 0.5];
            let mut p = Pointer::default();
            let (out, _) = step(&mut p, pad(1.0, 0.0), screen, Some(origin), &[]);
            let [x, y] = p.shown().expect("shown");
            assert_eq!(out, [Ev::Move([x, y])]);
            assert_eq!(y, origin[1], "straight across");
            shares.push((x - origin[0]) / screen[2]);
        }
        assert!((shares[0] - shares[1]).abs() < 1e-5, "{shares:?}");
        assert!((shares[0] - DT / CROSS_SECONDS).abs() < 1e-5, "full push crosses the width in CROSS_SECONDS: {shares:?}");
    }

    #[test]
    fn it_goes_faster_the_further_the_stick_is_pushed_and_rests_in_the_dead_zone() {
        let far = |v: f32| {
            let mut p = Pointer::default();
            step(&mut p, pad(v, 0.0), SMALL, Some([100.0, 100.0]), &[]);
            p.shown().map_or(0.0, |[x, _]| x - 100.0)
        };
        assert_eq!(far(0.1), 0.0, "a resting stick shows nothing");
        assert!(far(0.5) > 0.0 && far(0.5) < far(1.0) * 0.5, "a half push is under half the speed");
        let mut p = Pointer::default();
        assert_eq!(go(&mut p, pad(0.0, 0.0)), []);
        assert_eq!(p.shown(), None);
    }

    #[test]
    fn with_no_ring_it_starts_in_the_middle_and_stays_on_the_screen() {
        let mut p = Pointer::default();
        go(&mut p, pad(0.2, 0.0));
        let [x, y] = p.shown().unwrap();
        assert!((x - 640.0).abs() < 2.0 && y == 360.0, "{x} {y}");
        for _ in 0..100 {
            go(&mut p, pad(1.0, 1.0));
        }
        assert_eq!(p.shown(), Some([1279.0, 719.0]));
        assert_eq!(go(&mut p, pad(1.0, 1.0)), [], "a pointer that did not move says nothing");
    }

    #[test]
    fn a_finger_on_the_right_trackpad_moves_it() {
        let mut p = Pointer::default();
        let finger = |x: f32| PadState { right_pad: Touch { down: true, x, y: 0.5 }, ..PadState::default() };
        assert_eq!(go(&mut p, finger(0.2)), [], "a finger put down shows nothing");
        go(&mut p, finger(0.3));
        let first = p.shown().expect("a moving finger shows it")[0];
        assert!(first > 640.0);
        go(&mut p, finger(0.4));
        assert!(p.shown().unwrap()[0] > first);
    }

    #[test]
    fn rt_is_the_left_button_and_lt_the_right_pressed_past_half_and_let_go_under_a_third() {
        let mut p = Pointer::default();
        go(&mut p, pad(1.0, 0.0));
        let rt = |v: f32| PadState { rt: v, ..PadState::default() };
        assert_eq!(go(&mut p, rt(0.45)), [], "a rest never clicks");
        assert_eq!(go(&mut p, rt(0.6)), [Ev::Button(Click::Left, true)]);
        assert_eq!(go(&mut p, rt(0.4)), [], "between the two it stays down");
        // Held and moved: a drag
        let drag = go(&mut p, PadState { rt: 0.9, rx: 1.0, ..PadState::default() });
        assert!(matches!(drag[..], [Ev::Move(_)]), "{drag:?}");
        assert_eq!(go(&mut p, rt(0.3)), [Ev::Button(Click::Left, false)]);
        let lt = PadState { lt: 1.0, ..PadState::default() };
        assert_eq!(go(&mut p, lt), [Ev::Button(Click::Right, true)]);
        assert_eq!(go(&mut p, PadState::default()), [Ev::Button(Click::Right, false)]);
    }

    #[test]
    fn a_trigger_seen_only_as_a_button_clicks_too() {
        let mut p = Pointer::default();
        go(&mut p, pad(1.0, 0.0));
        assert_eq!(go(&mut p, buttons(&[Btn::RTrigger])), [Ev::Button(Click::Left, true)]);
        assert_eq!(go(&mut p, buttons(&[])), [Ev::Button(Click::Left, false)]);
    }

    #[test]
    fn while_it_shows_the_page_sees_no_right_stick_and_no_triggers() {
        let mut p = Pointer::default();
        let mut s = pad(1.0, 0.5);
        (s.lt, s.rt) = (1.0, 1.0);
        s.buttons = Btn::LTrigger.bit() | Btn::RTrigger.bit() | Btn::LShoulder.bit();
        s.edges = vec![(Btn::RTrigger, true, 0.0)];
        s.right_pad = Touch { down: true, x: 0.5, y: 0.5 };
        let (_, seen) = step(&mut p, s, SMALL, None, &[]);
        assert_eq!((seen.rx, seen.ry, seen.lt, seen.rt, seen.buttons, seen.edges.len(), seen.right_pad.down), (0.0, 0.0, 0.0, 0.0, Btn::LShoulder.bit(), 0, false));
    }

    #[test]
    fn with_it_hidden_the_triggers_are_the_pages() {
        let mut p = Pointer::default();
        let (out, seen) = step(&mut p, PadState { lt: 1.0, rt: 1.0, ..PadState::default() }, SMALL, None, &[]);
        assert_eq!((out, seen.lt, seen.rt), (vec![], 1.0, 1.0));
        // A trigger already down as the pointer comes up is no click
        let (out, _) = step(&mut p, PadState { rt: 1.0, rx: 1.0, ..PadState::default() }, SMALL, None, &[]);
        assert!(matches!(out[..], [Ev::Move(_)]), "{out:?}");
        assert_eq!(go(&mut p, PadState::default()), [], "nor is its release");
    }

    #[test]
    fn the_dpad_the_left_stick_and_a_face_button_hide_it_and_go_on_to_the_page() {
        for s in [buttons(&[Btn::DDown]), PadState { lx: 0.9, ..PadState::default() }, buttons(&[Btn::South]), buttons(&[Btn::East]), buttons(&[Btn::West]), buttons(&[Btn::North])] {
            let mut p = Pointer::default();
            go(&mut p, pad(1.0, 0.0));
            let at = p.shown().unwrap();
            let (out, seen) = step(&mut p, s.clone(), SMALL, None, &[]);
            assert_eq!(out, [Ev::Hide(at)], "{s:?}");
            assert_eq!((seen.buttons, seen.lx), (s.buttons, s.lx), "the press still acts");
            assert_eq!(p.shown(), None);
        }
    }

    #[test]
    fn a_trigger_held_as_it_hides_does_no_page_job_until_pressed_anew() {
        let mut p = Pointer::default();
        go(&mut p, pad(1.0, 0.0));
        go(&mut p, PadState { rt: 1.0, ..PadState::default() });
        let at = p.shown().unwrap();
        let held = PadState { rt: 1.0, buttons: Btn::DDown.bit(), ..PadState::default() };
        let (out, seen) = step(&mut p, held, SMALL, None, &[]);
        assert_eq!(out, [Ev::Button(Click::Left, false), Ev::Hide(at)]);
        assert_eq!(seen.rt, 0.0);
        let (_, seen) = step(&mut p, PadState { rt: 1.0, ..PadState::default() }, SMALL, None, &[]);
        assert_eq!(seen.rt, 0.0, "still the same press");
        step(&mut p, PadState::default(), SMALL, None, &[]);
        let (_, seen) = step(&mut p, PadState { rt: 1.0, ..PadState::default() }, SMALL, None, &[]);
        assert_eq!(seen.rt, 1.0, "a new press is the page's");
    }

    #[test]
    fn a_menu_closed_by_a_click_keeps_the_trigger_from_the_game_until_let_go() {
        let mut p = Pointer::default();
        go(&mut p, pad(1.0, 0.0));
        go(&mut p, PadState { rt: 1.0, ..PadState::default() });
        let at = p.shown().unwrap();
        let mut s = PadState { rt: 1.0, rx: 0.5, ..PadState::default() };
        assert_eq!(p.step(&mut s, None), [Ev::Button(Click::Left, false), Ev::Hide(at)]);
        assert_eq!((s.rt, s.rx), (0.0, 0.5), "the stick is the game's again at once");
        let mut s = PadState::default();
        assert_eq!(p.step(&mut s, None), []);
        let mut s = PadState { rt: 1.0, rx: 1.0, ..PadState::default() };
        assert_eq!(p.step(&mut s, None), []);
        assert_eq!((s.rt, s.rx), (1.0, 1.0), "with no menu the pad is as it is");
    }

    #[test]
    fn a_mouse_moved_takes_over() {
        let mut p = Pointer::default();
        assert_eq!(p.mouse_moved(), [], "nothing showing");
        go(&mut p, pad(1.0, 0.0));
        go(&mut p, PadState { rt: 1.0, ..PadState::default() });
        let at = p.shown().unwrap();
        assert_eq!(p.mouse_moved(), [Ev::Button(Click::Left, false), Ev::Hide(at)]);
        assert_eq!(p.shown(), None);
        let (out, seen) = step(&mut p, PadState { rt: 1.0, ..PadState::default() }, SMALL, None, &[]);
        assert_eq!((out, seen.rt), (vec![], 0.0), "the press it had is not the page's");
    }

    #[test]
    fn held_against_the_edge_of_a_list_with_more_it_scrolls() {
        let list = Area { rect: [500.0, 200.0, 300.0, 200.0], up: false, down: true };
        let mut p = Pointer::default();
        let push = pad(0.0, 1.0);
        let mut scrolled = 0.0;
        for _ in 0..20 {
            for ev in step(&mut p, push.clone(), SMALL, Some([600.0, 300.0]), &[list]).0 {
                if let Ev::Scroll(k, by) = ev {
                    assert_eq!(k, 0);
                    scrolled += by;
                }
            }
        }
        assert_eq!(p.shown(), Some([600.0, 399.0]), "held just inside its foot");
        assert!(scrolled > 1.0, "seconds of push against the edge: {scrolled}");
        // Sideways it leaves the list, and then goes down past it
        for _ in 0..20 {
            step(&mut p, pad(1.0, 0.0), SMALL, None, &[list]);
        }
        let (out, _) = step(&mut p, push.clone(), SMALL, None, &[list]);
        assert!(matches!(out[..], [Ev::Move([_, y])] if y > 399.0), "{out:?}");
    }

    #[test]
    fn a_list_at_its_end_does_not_hold_it_and_it_enters_a_list_freely() {
        let list = Area { rect: [500.0, 200.0, 300.0, 200.0], up: true, down: false };
        let mut p = Pointer::default();
        for _ in 0..20 {
            let (out, _) = step(&mut p, pad(0.0, 1.0), SMALL, Some([600.0, 100.0]), &[list]);
            assert!(!out.iter().any(|e| matches!(e, Ev::Scroll(..))), "{out:?}");
        }
        assert!(p.shown().unwrap()[1] > 400.0);
        // Coming back up from below, it goes into the list and stops at its head, which has more above
        for _ in 0..40 {
            step(&mut p, pad(0.0, -1.0), SMALL, None, &[list]);
        }
        assert_eq!(p.shown(), Some([600.0, 200.0]));
    }
}
