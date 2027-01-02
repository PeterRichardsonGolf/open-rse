//! Peeking round a corner, as the original does it. A peek plays one of the soldier's peek
//! motions up to the frame it holds at for as long as the key is down and the eye goes where the head goes, to the side and up or down.
//! Letting go plays the rest of the motion, which leans back; let go
//! before the hold and it leans back from as far as it got, and pressed again while leaning
//! back it leans out again from there. Peeking stands the player still.
//! The lean stops short where a wall is in the way: the original moves the body's cylinder to
//! the side as far as the head goes, and pauses the motion where that meets a wall.

/// The motions play at this many frames a second
const FPS: f32 = 30.0;

/// One of the peek motions: how far the head has moved right and up at each of its stored
/// keys, which come every `KEY_FRAMES` frames (from examples/peek-head.rs --keys)
struct Motion {
    frames: f32,
    hold: f32,
    keys: &'static [[f32; 2]],
}

const KEY_FRAMES: f32 = 4.0;

/// tau_plf, held at frame 21
const STANDING_LEFT: Motion = Motion {
    frames: 41.0,
    hold: 21.0,
    keys: &[[0.0, 0.0], [-1.4, 0.7], [-13.9, 2.2], [-35.9, -4.4], [-51.2, -18.2], [-57.0, -27.9], [-53.5, -22.5], [-39.1, -7.7], [-14.8, 0.8], [0.4, -0.4], [3.4, -1.0]],
};
/// tau_prt, held at frame 25
const STANDING_RIGHT: Motion = Motion {
    frames: 47.0,
    hold: 25.0,
    keys: &[[0.0, 0.0], [1.7, -0.2], [12.6, -0.8], [33.8, -9.0], [44.8, -17.3], [48.8, -21.1], [50.0, -22.2], [45.8, -18.2], [30.7, -6.1], [12.3, -0.1], [4.8, 0.1], [3.0, -0.1]],
};
/// tmac_plf, held at frame 27. The original holds it there or, for some characters (a
/// per-character setting), plays tac_plf, the same motion, and holds it at 19.
const CROUCHED_LEFT: Motion = Motion {
    frames: 52.0,
    hold: 27.0,
    keys: &[[0.0, 0.0], [-2.6, 0.8], [-12.1, 4.9], [-26.7, 8.0], [-38.3, 7.1], [-45.4, 4.5], [-48.9, 2.5], [-48.4, 3.3], [-44.4, 8.2], [-29.8, 16.3], [-10.5, 13.5], [1.2, 5.4], [4.5, 2.1]],
};
/// tmac_prt, held at frame 27 (or tac_prt at 17)
const CROUCHED_RIGHT: Motion = Motion {
    frames: 49.0,
    hold: 27.0,
    keys: &[[0.0, 0.0], [6.3, 5.2], [24.9, 13.3], [43.9, 12.3], [55.5, 8.2], [61.8, 4.7], [64.3, 3.8], [62.3, 5.4], [50.0, 11.5], [26.5, 12.0], [8.3, 3.5], [-0.0, -0.8], [-2.1, 0.4]],
};

impl Motion {
    fn of(right: bool, crouched: bool) -> &'static Motion {
        match (right, crouched) {
            (false, false) => &STANDING_LEFT,
            (true, false) => &STANDING_RIGHT,
            (false, true) => &CROUCHED_LEFT,
            (true, true) => &CROUCHED_RIGHT,
        }
    }

    /// The frame of the last key: let go on the way out, a peek leans back from this far before
    /// it, which brings the head back the way it went (and pressed again, out the same way)
    fn last_key(&self) -> f32 {
        (self.keys.len() - 1) as f32 * KEY_FRAMES
    }

    /// How far the head has moved right and up at `frame`, between the keys either side
    fn moved(&self, frame: f32) -> [f32; 2] {
        let at = (frame / KEY_FRAMES).max(0.0);
        let k = (at as usize).min(self.keys.len() - 1);
        let (a, b) = (self.keys[k], self.keys[(k + 1).min(self.keys.len() - 1)]);
        let t = (at - k as f32).min(1.0);
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }
}

/// How many times as fast a peek leans back when the player lets go of the key and moves off:
/// they walk or run at once as it plays back
pub const HURRY: f32 = 3.0;

/// A peek under way
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peek {
    pub right: bool,
    /// Which motion it plays, chosen as it starts
    pub crouched: bool,
    /// How far through the motion it is
    pub frame: f32,
    /// The key was let go, and it is leaning back
    pub returning: bool,
}

impl Peek {
    /// The peek one tick on with the peek keys held so: one starts when only one of them is
    /// down, keeps its side until it has played out, and ends when it has. `clearance` says how
    /// far the body would be from the walls moved this far to the right (negative inside one).
    pub fn step(peek: Option<Peek>, left: bool, right: bool, crouched: bool, dt: f32, clearance: impl Fn(f32) -> f32) -> Option<Peek> {
        let Some(mut p) = peek else {
            return (left != right).then_some(Peek { right, crouched, frame: 0.0, returning: false });
        };
        let m = Motion::of(p.right, p.crouched);
        let held = if p.right { right } else { left };
        if held {
            // Pressed again while leaning back, it leans out again from where it has got to
            if p.returning {
                p.returning = false;
                if p.frame > m.hold {
                    p.frame = (m.last_key() - p.frame).clamp(0.0, m.hold);
                }
            }
            // Out to the hold and still there, unless a wall is in the way
            if p.frame < m.hold {
                let next = (p.frame + FPS * dt).min(m.hold);
                let (now, then) = (clearance(m.moved(p.frame)[0]), clearance(m.moved(next)[0]));
                if then >= 0.0 || then >= now {
                    p.frame = next;
                }
            }
            // A player walking while leaning (`Sim::lean_move`, which the original does not
            // allow) brings the leaned head up to walls it was clear of: it comes in, back along
            // the motion, until the body moved that far is clear, or it is upright. Leaning away
            // from a wall the body stands against is the lean helping, and stays.
            let upright = clearance(0.0);
            let into = |frame: f32| {
                let c = clearance(m.moved(frame)[0]);
                c < 0.0 && c < upright
            };
            if into(p.frame) {
                let mut frame = p.frame.min(m.hold);
                while frame > 0.0 && into(frame) {
                    frame = (frame - 1.0).max(0.0);
                }
                p.frame = frame;
            }
            return Some(p);
        }
        if !p.returning {
            p.returning = true;
            // Let go on the way out, it leans back from the same place on the way back
            if p.frame < m.hold {
                p.frame = m.last_key() - p.frame;
            }
        }
        p.frame += FPS * dt;
        (p.frame < m.frames - 1.0).then_some(p)
    }

    /// A peek leant all the way out and held there
    pub fn held(right: bool, crouched: bool) -> Peek {
        Peek { right, crouched, frame: Motion::of(right, crouched).hold, returning: false }
    }

    /// Whether a man who starts to peek now gets all the way out, by `clearance` as `step` has it
    pub fn gets_out(right: bool, crouched: bool, clearance: impl Fn(f32) -> f32) -> bool {
        let hold = Motion::of(right, crouched).hold;
        let mut peek = None;
        // A frame at a time, and one to start it
        for _ in 0..=hold as usize {
            peek = Peek::step(peek, !right, right, crouched, 1.0 / FPS, &clearance);
        }
        peek.is_some_and(|p| p.frame >= hold)
    }

    /// How far the eye is moved, to the right and up
    pub fn eye(&self) -> [f32; 2] {
        Motion::of(self.right, self.crouched).moved(self.frame)
    }
}

/// A man's motions are set to a frame each this many seconds
const FRAME_SECONDS: f32 = 0.03;
/// The frames a blend from one pose into another takes
const BLEND: f32 = 5.0;
/// How much of the eye's share of the head goes in a second once the peek keys are up
const SHARE_FALLS: f32 = 0.4;

/// The keys of a tick that work a peek
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub peek_left: bool,
    pub peek_right: bool,
    pub left: bool,
    pub right: bool,
    pub forward: bool,
    pub back: bool,
}

/// What a man's peek keeps besides the motion it plays (`Sim::peek_rules`). The default is a man whose peek is not
/// stepped here, as a client has another man: all of his eye goes with the head
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// How much of the eye goes with the head, 0 to 1; none is all of it
    share: Option<f32>,
    /// The motion stopped on the way out, at the hold or against a wall: it stays there until the keys are up
    stopped: bool,
    /// A blend under way: the head's place it started from, and the frames it has run
    blend: Option<([f32; 2], f32)>,
    /// The sidestep keys that count as peek keys, left and right, and how they were held the tick before
    sides: [bool; 2],
    side_keys_were: [bool; 2],
}

impl State {
    pub fn share(&self) -> f32 {
        self.share.unwrap_or(1.0)
    }

    /// All of it as bits, for the checksum and for a server to send: which parts there are and the switches, then the
    /// share and the blend's three numbers, each 0 where there is none
    pub fn words(&self) -> (u8, [u32; 4]) {
        let switches = [self.share.is_some(), self.blend.is_some(), self.stopped, self.sides[0], self.sides[1], self.side_keys_were[0], self.side_keys_were[1]];
        let which = switches.iter().enumerate().fold(0, |acc, (n, &on)| acc | u8::from(on) << n);
        let (from, run) = self.blend.unwrap_or_default();
        (which, [self.share.unwrap_or(0.0), from[0], from[1], run].map(f32::to_bits))
    }

    /// The state `words` gave
    pub fn from_words(which: u8, words: [u32; 4]) -> State {
        let on = |n: u8| which >> n & 1 != 0;
        let [share, right, up, run] = words.map(f32::from_bits);
        State { share: on(0).then_some(share), blend: on(1).then_some(([right, up], run)), stopped: on(2), sides: [on(3), on(4)], side_keys_were: [on(5), on(6)] }
    }

    /// How far the head has moved right and up: the motion's, blended from where it was for five frames after a
    /// change, and into the standing pose over the motion's last five
    pub fn head(&self, peek: Option<Peek>) -> [f32; 2] {
        let clip = peek.map_or([0.0; 2], |p| {
            let m = Motion::of(p.right, p.crouched);
            let upright = if p.returning { ((m.frames - p.frame) / BLEND).clamp(0.0, 1.0) } else { 1.0 };
            m.moved(p.frame).map(|v| v * upright)
        });
        match self.blend {
            Some((from, run)) => [0, 1].map(|k| from[k] + (clip[k] - from[k]) * (run / BLEND).min(1.0)),
            None => clip,
        }
    }

    /// The peek one tick of `dt` seconds on. `pace` is what the man's load, wounds and fatigue leave of the speed of
    /// his motions; `walks` lets him walk while leaning (`Sim::lean_move`); `clearance` as `Peek::step` has it.
    ///
    /// The keys are the original's: a sidestep key pressed while a peek key is down counts as its side's peek key; the
    /// side is chosen as a lean starts, the left one when both are down, and kept until both are up
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, peek: Option<Peek>, keys: Keys, crouched: bool, dt: f32, pace: f32, walks: bool, clearance: impl Fn(f32) -> f32) -> Option<Peek> {
        let frames = dt / FRAME_SECONDS * pace;
        if let Some((_, run)) = self.blend.as_mut() {
            *run += frames;
        }
        self.blend = self.blend.filter(|b| b.1 < BLEND);

        let peeking = keys.peek_left || keys.peek_right || self.sides[0] || self.sides[1];
        let side_keys = [keys.left, keys.right];
        for k in 0..2 {
            self.sides[k] = !walks && side_keys[k] && (self.sides[k] || (peeking && !self.side_keys_were[k]));
        }
        self.side_keys_were = side_keys;
        let [left, right] = [keys.peek_left || self.sides[0], keys.peek_right || self.sides[1]];

        if left || right {
            let (mut p, new) = match peek {
                None => (Peek { right: !left, crouched, frame: 0.0, returning: false }, true),
                Some(mut p) if p.returning => {
                    let m = Motion::of(p.right, p.crouched);
                    // The same side's motion still plays: out again from its mirror point, with no blend. Over its
                    // last frames the standing motion has taken its place
                    if (if p.right { right } else { left }) && m.frames - p.frame >= BLEND {
                        (p.frame, p.returning) = ((m.frames - p.frame).min(m.hold), false);
                        (self.blend, self.stopped) = (None, false);
                        (p, false)
                    } else {
                        (Peek { right: !left, crouched, frame: 0.0, returning: false }, true)
                    }
                }
                Some(p) => (p, false),
            };
            if new {
                // From what he was doing
                self.blend = Some((self.head(peek), 0.0));
                self.stopped = false;
            }
            let m = Motion::of(p.right, p.crouched);
            if !new && !self.stopped {
                let next = (p.frame + frames).min(m.hold);
                let (now, then) = (clearance(m.moved(p.frame)[0]), clearance(m.moved(next)[0]));
                if then >= 0.0 || then >= now {
                    p.frame = next;
                    self.stopped = next >= m.hold;
                } else {
                    // A man who may walk while leaning leans out again once he is past the wall
                    self.stopped = !walks;
                }
            }
            // Walking while leaning (our addition) brings the leaned head up to walls it was clear of
            if walks {
                let upright = clearance(0.0);
                let into = |frame: f32| {
                    let c = clearance(m.moved(frame)[0]);
                    c < 0.0 && c < upright
                };
                while p.frame > 0.0 && into(p.frame) {
                    p.frame = (p.frame - 1.0).max(0.0);
                    self.stopped = false;
                }
            }
            if !new {
                self.share = Some((self.share.unwrap_or(0.0) + frames / m.hold).min(1.0));
            } else {
                self.share = Some(self.share.unwrap_or(0.0));
            }
            return Some(p);
        }

        self.share = Some((self.share.unwrap_or(0.0) - SHARE_FALLS * dt).max(0.0));
        self.stopped = false;
        let mut p = peek?;
        // Walking off: the walk takes over at once, blended in over five frames
        if keys.forward || keys.back || keys.left || keys.right {
            self.blend = Some((self.head(peek), 0.0));
            return None;
        }
        let m = Motion::of(p.right, p.crouched);
        if !p.returning {
            p.returning = true;
            // Let go on the way out, the motion goes on from its mirror point, blended. (The original takes the frame
            // of an earlier peek here when this one never stopped: its own bug, not copied)
            if p.frame < m.hold {
                self.blend = Some((self.head(peek), 0.0));
                p.frame = m.frames - p.frame;
            }
        }
        p.frame += frames;
        (p.frame < m.frames).then_some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn hold(mut p: Option<Peek>, left: bool, right: bool, seconds: f32) -> Option<Peek> {
        for _ in 0..(seconds / DT).round() as usize {
            p = Peek::step(p, left, right, false, DT, |_| f32::INFINITY);
        }
        p
    }

    #[test]
    fn a_peek_leans_out_holds_and_leans_back_when_let_go() {
        let out = hold(None, true, false, 2.0).expect("peeking");
        assert_eq!(out.frame, STANDING_LEFT.hold);
        let [side, up] = out.eye();
        assert!(side < -50.0 && up < -20.0, "{side} {up}");
        // Back in the rest of the motion's 19 frames
        let back = hold(Some(out), false, false, 18.0 / FPS).expect("still leaning back");
        assert!(back.eye()[0].abs() < 20.0, "{:?}", back.eye());
        assert_eq!(hold(Some(back), false, false, 2.0 / FPS), None);
    }

    #[test]
    fn let_go_on_the_way_out_a_peek_leans_back_from_where_it_got() {
        let half = hold(None, false, true, 0.4).expect("peeking");
        let back = Peek::step(Some(half), false, false, false, 0.0, |_| f32::INFINITY).expect("leaning back");
        assert!(back.returning);
        assert!((back.eye()[0] - half.eye()[0]).abs() < 4.0, "{:?} from {:?}", back.eye(), half.eye());
    }

    #[test]
    fn a_wall_stops_the_lean_short_and_one_behind_lets_it_go() {
        // A wall 10 units to the left of the body
        let wall = |side: f32| 10.0 + side;
        let mut p = None;
        for _ in 0..120 {
            p = Peek::step(p, true, false, false, DT, wall);
        }
        let side = p.expect("peeking").eye()[0];
        assert!((-11.0..=-9.0).contains(&side), "{side}");
        // Already against it, leaning away is no trouble
        let mut p = None;
        for _ in 0..120 {
            p = Peek::step(p, false, true, false, DT, |side: f32| -5.0 + side);
        }
        assert_eq!(p.expect("peeking").frame, STANDING_RIGHT.hold);
    }

    /// Walking while leaning (lean_move), the leaned head came to a wall the lean had been clear
    /// of, and went on into it: a player's eye passed through the wall beside a doorway on cl01,
    /// where the sky showed. Held out, a lean comes in as far as a wall that is now beside it says.
    #[test]
    fn a_held_lean_that_comes_to_a_wall_comes_back_in_from_it() {
        let out = hold(None, true, false, 2.0).expect("peeking");
        assert!(out.eye()[0] < -50.0);
        // Walked up beside a wall 20 units to the left of the body
        let wall = |side: f32| 20.0 + side;
        let p = Peek::step(Some(out), true, false, false, DT, wall).expect("still peeking");
        assert!(wall(p.eye()[0]) >= 0.0, "the head is {} units into the wall", -wall(p.eye()[0]));
        assert!(!p.returning);
        // Past the wall, it leans out again
        assert_eq!(hold(Some(p), true, false, 1.0).expect("peeking").frame, STANDING_LEFT.hold);
    }

    #[test]
    fn pressed_again_while_leaning_back_a_peek_leans_out_again_from_where_it_got() {
        let out = hold(None, true, false, 2.0).expect("peeking");
        let back = hold(Some(out), false, false, 0.2).expect("leaning back");
        let again = Peek::step(Some(back), true, false, false, 0.0, |_| f32::INFINITY).expect("peeking");
        assert!(!again.returning && again.frame < STANDING_LEFT.hold);
        assert!((again.eye()[0] - back.eye()[0]).abs() < 4.0, "{:?} from {:?}", again.eye(), back.eye());
        assert_eq!(hold(Some(again), true, false, 1.0).expect("peeking").frame, STANDING_LEFT.hold);
    }

    #[test]
    fn a_peek_keeps_its_side_until_it_has_played_out() {
        let left = hold(None, true, false, 0.2).expect("peeking");
        let switched = hold(Some(left), false, true, 0.1).expect("leaning back");
        assert!(!switched.right && switched.returning);
        assert_eq!(hold(None, true, true, 0.5), None, "both keys is neither");
    }

    const OPEN: fn(f32) -> f32 = |_| f32::INFINITY;

    struct Man {
        peek: Option<Peek>,
        state: State,
        pace: f32,
    }

    impl Man {
        fn new() -> Man {
            Man { peek: None, state: State::default(), pace: 1.0 }
        }

        fn run(&mut self, keys: Keys, seconds: f32, wall: fn(f32) -> f32) {
            for _ in 0..(seconds / DT).round() as usize {
                self.peek = self.state.step(self.peek, keys, false, DT, self.pace, false, wall);
            }
        }

        fn eye(&self) -> f32 {
            self.state.head(self.peek)[0] * self.state.share()
        }

        fn frame(&self) -> f32 {
            self.peek.expect("peeking").frame
        }
    }

    const Q: Keys = Keys { peek_left: true, peek_right: false, left: false, right: false, forward: false, back: false };
    const E: Keys = Keys { peek_left: false, peek_right: true, ..Q };
    const NONE: Keys = Keys { peek_left: false, ..Q };

    // A frame each 0.03 s: 21 frames in 0.63 s, and longer by a burdened man's factor, at most 1.4
    #[test]
    fn a_lean_takes_a_frame_each_thirty_milliseconds_of_the_mans_motions() {
        for (pace, seconds) in [(1.0, 0.63), (1.0 / 1.4, 0.882)] {
            let mut man = Man { pace, ..Man::new() };
            man.run(Q, seconds - 0.04, OPEN);
            assert!(man.frame() < STANDING_LEFT.hold, "{pace}: {}", man.frame());
            man.run(Q, 0.08, OPEN);
            assert_eq!(man.frame(), STANDING_LEFT.hold, "{pace}");
        }
    }

    // The eye's share of the head grows from none to all by the hold, and falls by 0.4 a second only once let go
    #[test]
    fn the_eye_follows_the_head_by_a_share() {
        let mut man = Man::new();
        man.run(Q, 0.315, OPEN);
        assert!((man.state.share() - 0.5).abs() < 0.05, "{}", man.state.share());
        man.run(Q, 1.0, OPEN);
        assert_eq!(man.state.share(), 1.0);
        man.run(NONE, 0.5, OPEN);
        assert!((man.state.share() - 0.8).abs() < 0.01, "{}", man.state.share());
    }

    #[test]
    fn from_the_hold_he_is_upright_twenty_frames_later() {
        let mut man = Man::new();
        man.run(Q, 1.0, OPEN);
        man.run(NONE, 18.0 * 0.03, OPEN);
        assert!(man.peek.is_some() && man.eye() != 0.0);
        man.run(NONE, 3.0 * 0.03, OPEN);
        assert_eq!((man.peek, man.eye()), (None, 0.0));
    }

    #[test]
    fn stopped_by_a_wall_he_stays_there_though_the_wall_goes() {
        let mut man = Man::new();
        man.run(Q, 1.0, |side| 10.0 + side);
        let at = man.frame();
        assert!(at < STANDING_LEFT.hold);
        man.run(Q, 1.0, OPEN);
        assert_eq!(man.frame(), at);
    }

    #[test]
    fn the_side_keeps_until_both_keys_are_up_and_both_together_are_the_left() {
        let both = Keys { peek_right: true, ..Q };
        let mut man = Man::new();
        man.run(both, 0.3, OPEN);
        assert!(!man.peek.unwrap().right);
        man.run(Q, 1.0, OPEN);
        man.run(both, 0.3, OPEN);
        man.run(E, 0.3, OPEN);
        let p = man.peek.unwrap();
        assert!(!p.right && !p.returning && p.frame == STANDING_LEFT.hold);
    }

    // Let go on the way out the motion goes on from its mirror point, its frames less the one reached, blended over
    // five frames
    #[test]
    fn let_go_before_the_hold_the_motion_goes_on_from_its_mirror_point() {
        let mut man = Man::new();
        man.run(Q, 0.3, OPEN);
        let (frame, head) = (man.frame(), man.state.head(man.peek));
        man.run(NONE, DT, OPEN);
        assert!((man.frame() - (STANDING_LEFT.frames - frame + DT / 0.03)).abs() < 0.01, "{}", man.frame());
        assert!((man.state.head(man.peek)[0] - head[0]).abs() < 0.01, "the blend starts where he was");
        assert!(man.peek.unwrap().returning);
    }

    // The original's own bug is not copied: after a full peek a short tap leans only as far as it got
    #[test]
    fn a_short_tap_after_a_full_peek_leans_only_as_far_as_it_got() {
        let mut man = Man::new();
        man.run(Q, 1.0, OPEN);
        man.run(NONE, 3.0, OPEN);
        man.run(Q, 0.15, OPEN);
        man.run(NONE, DT, OPEN);
        assert!(man.frame() > STANDING_LEFT.frames - 7.0, "{}", man.frame());
    }

    #[test]
    fn walking_off_the_lean_is_gone_at_once_and_the_eye_in_five_frames() {
        let mut man = Man::new();
        man.run(Q, 1.0, OPEN);
        let walk = Keys { forward: true, ..NONE };
        man.run(walk, DT, OPEN);
        assert_eq!(man.peek, None);
        assert!(man.eye() < -40.0, "{}", man.eye());
        man.run(walk, 5.0 * 0.03, OPEN);
        assert_eq!(man.eye(), 0.0);
    }

    #[test]
    fn pressed_again_on_the_way_back_the_motion_goes_out_from_its_mirror_point() {
        let mut man = Man::new();
        man.run(Q, 1.0, OPEN);
        man.run(NONE, 0.3, OPEN);
        let (frame, head) = (man.frame(), man.state.head(man.peek));
        man.run(Q, DT, OPEN);
        let p = man.peek.unwrap();
        assert!(!p.returning && (p.frame - (STANDING_LEFT.frames - frame + DT / 0.03)).abs() < 0.01, "{}", p.frame);
        assert!((man.state.head(man.peek)[0] - head[0]).abs() < 8.0, "no blend: the clip's own pose");
        // The other key on the way back is the other side's motion from its start, blended from where he is
        man.run(NONE, 0.2, OPEN);
        let head = man.state.head(man.peek);
        man.run(E, DT, OPEN);
        assert!(man.peek.unwrap().right && man.frame() < 1.0);
        assert!((man.state.head(man.peek)[0] - head[0]).abs() < 0.01);
    }

    // A sidestep key pressed while a peek key is down counts as the peek key of its side; one already down does not
    #[test]
    fn a_sidestep_pressed_while_peeking_is_a_peek_key() {
        let strafe = Keys { right: true, ..NONE };
        let mut man = Man::new();
        man.run(Q, 1.0, OPEN);
        man.run(Keys { right: true, ..Q }, 0.1, OPEN);
        man.run(strafe, 1.0, OPEN);
        let p = man.peek.unwrap();
        assert!(!p.right && !p.returning, "still leaning");
        man.run(NONE, 1.0, OPEN);
        assert_eq!(man.peek, None);
        let mut man = Man::new();
        man.run(strafe, 0.1, OPEN);
        man.run(Keys { right: true, ..Q }, 0.5, OPEN);
        man.run(strafe, DT, OPEN);
        assert_eq!(man.peek, None, "walks off");
    }
}
