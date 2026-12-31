//! AUTO-TARGETING, the original's option: an enemy in sight close to where the player looks is taken as his target, and the
//! aim leaves the middle of the view and swings onto him, faster the longer he is held. The shots go to it and the reticle
//! rides on it. The other men aim at their targets of their own accord.

use super::Actor;
use crate::util::unit3;

type V3 = [f32; 3];

/// Half the angle a target is looked for in, to half the view's
const CONE: f32 = 0.4;
/// A step of `Input::auto`, in degrees
const STEP: f32 = 0.1;
/// The skill (out of 1) from which the head is aimed at, once the spread has closed to this share of its way
const HEAD_SKILL: f32 = 0.75;
const HEAD_SETTLE: f32 = 0.2;
/// The swing's speed at its fastest, in radians a second, for each point (of 1) of `SLOWEST` less the skill
const SWING: f32 = 10.0 * std::f32::consts::PI;
const SLOWEST: f32 = 1.3;
/// Nearer than this, in radians, the aim is on its target
const ON_IT: f32 = 0.0001;

/// Where a frame's auto-targeting comes from
#[derive(Clone, Copy, Debug)]
pub struct Source {
    /// The setting
    pub on: bool,
    /// The game is played alone (a client aims for himself)
    pub alone: bool,
    /// The mission is played on HARD, which has no auto-targeting
    pub hard: bool,
    /// The view watches a teammate
    pub observing: bool,
    /// The view's field of view now, in degrees across
    pub fov: f32,
}

/// The `Input::auto` of a frame's input: the angle round the look a target is taken in; 0 for no auto-targeting
pub fn for_frame(source: Source) -> u8 {
    if !source.on || !source.alone || source.hard || source.observing {
        return 0;
    }
    (source.fov / 2.0 * CONE / STEP).round().clamp(0.0, 255.0) as u8
}

/// The AUTO-TARGETING of the man the player plays: the key's choice once it was pressed, else the option
pub fn seat_on(option: bool, key: Option<bool>) -> bool {
    key.unwrap_or(option)
}

/// What the key (F4, Toggle Auto Aim) does: the new choice and the line said, or nothing on HARD and in a
/// game that is not played alone. The option itself does not change.
pub fn key_press(option: bool, key: Option<bool>, hard: bool, alone: bool) -> Option<(bool, &'static str)> {
    if hard || !alone {
        return None;
    }
    let on = !seat_on(option, key);
    Some((on, if on { "Auto aim on " } else { "Auto aim off " }))
}

/// The angle (radians) an `Input::auto` stands for
pub fn cone(steps: u8) -> f32 {
    (f32::from(steps) * STEP).to_radians()
}

/// Whether the head is aimed at, not the body
pub fn at_head(skill: f32, settle: f32) -> bool {
    settle <= HEAD_SETTLE && skill >= HEAD_SKILL
}

/// A man's hold on a target
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AutoAim {
    pub target: Option<Actor>,
    /// Seconds he has been held
    held: f32,
    /// Which way the aim points now
    dir: V3,
    /// The point aimed at, at the target's distance
    pub at: V3,
}

impl AutoAim {
    /// The aim `dt` on, from `eye`, at `point` on the target held; `time` is how long the swing takes to come to its full
    /// speed, `skill` (out of 1) sets that
    pub fn swing(&mut self, eye: V3, point: V3, skill: f32, time: f32, dt: f32) {
        let away = [point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]];
        let far = crate::util::dist3(point, eye);
        let to = unit3(away);
        self.held = (self.held + dt).min(time);
        let share = if time > 0.0 { self.held / time } else { 1.0 };
        let step = share * (SLOWEST - skill) * SWING * dt;
        let angle = between(self.dir, to);
        self.dir = if angle <= ON_IT || angle <= step {
            to
        } else {
            // Along the arc between the two
            let (a, b) = ((angle - step).sin() / angle.sin(), step.sin() / angle.sin());
            unit3([0, 1, 2].map(|k| self.dir[k] * a + to[k] * b))
        };
        self.at = [0, 1, 2].map(|k| eye[k] + self.dir[k] * far);
    }

    /// `target` taken, with the aim still along `look`
    pub fn take(&mut self, target: Actor, look: V3) {
        *self = AutoAim { target: Some(target), held: 0.0, dir: look, at: self.at };
    }
}

/// The angle between two unit vectors
pub fn between(a: V3, b: V3) -> f32 {
    (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0).acos()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYE: V3 = [0.0, 100.0, 0.0];

    #[test]
    fn the_key_flips_the_seats_auto_aim_and_leaves_the_option() {
        assert!(seat_on(true, None) && !seat_on(false, None));
        assert!(!seat_on(true, Some(false)) && seat_on(false, Some(true)));
        assert_eq!(key_press(true, None, false, true), Some((false, "Auto aim off ")));
        assert_eq!(key_press(true, Some(false), false, true), Some((true, "Auto aim on ")));
        assert_eq!(key_press(false, None, false, true), Some((true, "Auto aim on ")));
        // On HARD the press is not taken, and a game that is not played alone has no auto-targeting
        assert_eq!(key_press(true, None, true, true), None);
        assert_eq!(key_press(true, None, false, false), None);
    }

    /// A point `degrees` to the side of straight ahead, 1000 away
    fn off(degrees: f32) -> V3 {
        [1000.0 * degrees.to_radians().sin(), 100.0, 1000.0 * degrees.to_radians().cos()]
    }

    fn aimed(a: &AutoAim) -> f32 {
        between(unit3([a.at[0] - EYE[0], a.at[1] - EYE[1], a.at[2] - EYE[2]]), [0.0, 0.0, 1.0]).to_degrees()
    }

    #[test]
    fn the_cone_is_two_fifths_of_the_view_and_only_for_the_man_played_alone_and_not_on_hard() {
        let all = Source { on: true, alone: true, hard: false, observing: false, fov: 90.0 };
        assert!((cone(for_frame(all)).to_degrees() - 18.0).abs() < 0.06);
        assert!((cone(for_frame(Source { fov: 30.0, ..all })).to_degrees() - 6.0).abs() < 0.06, "a scope narrows it");
        for none in [Source { on: false, ..all }, Source { alone: false, ..all }, Source { hard: true, ..all }, Source { observing: true, ..all }] {
            assert_eq!(for_frame(none), 0, "{none:?}");
        }
    }

    #[test]
    fn the_swing_gathers_speed_while_the_target_is_held_and_ends_on_him() {
        let mut a = AutoAim::default();
        a.take(Actor::Npc(0), [0.0, 0.0, 1.0]);
        let dt = 1.0 / 60.0;
        let mut at = vec![0.0];
        for _ in 0..60 {
            a.swing(EYE, off(15.0), 0.9, 0.38, dt);
            at.push(aimed(&a));
        }
        // A tick after he is taken: 1/60 of 0.38 s of the way to 0.4 pi x 10 radians a second, for one tick
        let first = (dt / 0.38 * 0.4 * std::f32::consts::PI * 10.0 * dt).to_degrees();
        assert!((at[1] - first).abs() < 0.02, "{} for {first}", at[1]);
        assert!(at[2] - at[1] > at[1] - at[0], "it gathers speed: {:?}", &at[..4]);
        assert!((at[60] - 15.0).abs() < 0.02, "it ends on him: {}", at[60]);
        assert!((crate::util::dist3(a.at, off(15.0))) < 0.5);
    }

    #[test]
    fn a_better_shot_swings_slower_and_a_slower_gun_too() {
        let after = |skill: f32, time: f32| {
            let mut a = AutoAim::default();
            a.take(Actor::Npc(0), [0.0, 0.0, 1.0]);
            (0..4).for_each(|_| a.swing(EYE, off(15.0), skill, time, 1.0 / 60.0));
            aimed(&a)
        };
        assert!(after(0.5, 0.38) > after(1.0, 0.38) && after(1.0, 0.38) > after(1.0, 0.8));
        assert!(after(1.0, 0.8) > 0.0);
    }

    #[test]
    fn the_head_is_for_a_good_shot_whose_spread_has_closed() {
        assert!(at_head(0.75, 0.2) && at_head(1.0, 0.0));
        assert!(!at_head(0.74, 0.0) && !at_head(1.0, 0.21));
    }
}
