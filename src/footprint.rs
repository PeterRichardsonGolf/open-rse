//! Footprints in snow: what every man who walks (an operative, a terrorist, a hostage, the man
//! watched) leaves on a snow floor.
//!
//! A step is a foot's height coming down under 16 after being above it. On snow the step leaves a
//! print and the boots carry snow on; the next four steps on any floor leave fainter prints (alpha
//! 1 - n/5 for n = 0 to 3). The prints sit in a ring (20, 40 or 150 by DETAIL LEVEL) that reuses the oldest, and fade by a
//! tenth of alpha a second. All of it is for looks: it is read from the bones the frame poses, never
//! from the sim's state, and it is not sent or recorded.

use std::collections::HashMap;

type V3 = [f32; 3];

/// A foot is up at or over this height (in the man's own space), and a step is it coming down under
pub const STEP_HEIGHT: f32 = 16.0;
/// How many prints a ring holds until `Prints::keep` says, High's; the oldest is reused
pub const POOL: usize = 150;
/// How much alpha a print loses a second
pub const FADE_PER_SECOND: f32 = 0.1;
/// How many steps off the snow still leave a print
pub const CARRIED_STEPS: u32 = 4;
/// How far over the floor a print lies, along the floor's normal
pub const LIFT: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foot {
    Left,
    Right,
}

impl Foot {
    fn index(self) -> usize {
        match self {
            Foot::Left => 0,
            Foot::Right => 1,
        }
    }
}

/// What is under a foot that has come down
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    /// The point on the floor under the foot
    pub point: V3,
    /// The floor's unit normal there
    pub normal: V3,
    pub snow: bool,
}

/// A print to lay
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Print {
    pub at: V3,
    pub normal: V3,
    /// The way the man walked, as the yaw a character facing it has (degrees)
    pub yaw: f32,
    pub alpha: f32,
    pub foot: Foot,
}

/// What one man's feet have done
#[derive(Clone, Debug, Default)]
struct Walker {
    /// Whether each foot has been seen up since it last came down
    up: [bool; 2],
    /// Snow on the boots, and how many steps since it was last picked up
    carrying: bool,
    since: u32,
    /// Where the last step was
    last: Option<V3>,
}

impl Walker {
    /// Note a foot's height; true when the foot has just come down
    fn step(&mut self, foot: Foot, height: f32) -> bool {
        let up = &mut self.up[foot.index()];
        if height >= STEP_HEIGHT {
            *up = true;
            false
        } else if *up {
            *up = false;
            true
        } else {
            false
        }
    }

    /// A step has landed at `point` on a floor that is snow or not: the print it leaves, if any
    fn land(&mut self, foot: Foot, ground: Ground) -> Option<Print> {
        let Ground { point, normal, snow: on_snow } = ground;
        let last = self.last.replace(point);
        let alpha = if on_snow {
            self.carrying = true;
            self.since = 0;
            1.0
        } else if self.carrying {
            let a = 1.0 - self.since as f32 / 5.0;
            self.since += 1;
            if self.since >= CARRIED_STEPS {
                self.carrying = false;
            }
            a
        } else {
            return None;
        };
        // Pointing the way the step went; the first step of a man has no way yet
        let last = last?;
        let (dx, dz) = (point[0] - last[0], point[2] - last[2]);
        if dx * dx + dz * dz < 1e-6 {
            return None;
        }
        Some(Print { at: [point[0] + normal[0] * LIFT, point[1] + normal[1] * LIFT, point[2] + normal[2] * LIFT], normal, yaw: dx.atan2(dz).to_degrees(), alpha, foot })
    }
}

/// The ring of prints, and what each man's feet are doing. Men are told apart by a key of the
/// caller's choosing.
#[derive(Debug)]
pub struct Prints {
    slots: Vec<Option<Print>>,
    next: usize,
    walkers: HashMap<u32, Walker>,
}

impl Default for Prints {
    fn default() -> Prints {
        Prints { slots: vec![None; POOL], next: 0, walkers: HashMap::new() }
    }
}

impl Prints {
    /// Note a foot of man `key` at `height` over his floor. When it has just come down, `floor` is
    /// asked for what is on the floor under it, and the print the step leaves is laid.
    pub fn foot(&mut self, key: u32, foot: Foot, height: f32, floor: impl FnOnce() -> Option<Ground>) {
        let walker = self.walkers.entry(key).or_default();
        if !walker.step(foot, height) {
            return;
        }
        let Some(ground) = floor() else { return };
        if let Some(print) = walker.land(foot, ground) {
            self.place(print);
        }
    }

    /// How many prints the level keeps, set as it starts (DETAIL LEVEL's number)
    pub fn keep(&mut self, most: usize) {
        self.slots = vec![None; most.max(1)];
        self.next = 0;
    }

    /// Lay a print, over the oldest if the ring is full
    pub fn place(&mut self, print: Print) {
        self.slots[self.next] = Some(print);
        self.next = (self.next + 1) % self.slots.len();
    }

    /// Let the prints fade by `dt` seconds; one at no alpha is gone
    pub fn update(&mut self, dt: f32) {
        for slot in self.slots.iter_mut() {
            if let Some(p) = slot {
                p.alpha -= FADE_PER_SECOND * dt;
                if p.alpha <= 0.0 {
                    *slot = None;
                }
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Print> {
        self.slots.iter().flatten()
    }

    pub fn len(&self) -> usize {
        self.iter().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: V3 = [0.0, 1.0, 0.0];

    /// A floor of snow or not, a foot `x` along it
    fn floor(x: f32, snow: bool) -> impl FnOnce() -> Option<Ground> {
        move || Some(Ground { point: [x, 0.0, 0.0], normal: UP, snow })
    }

    /// A step: the foot up, then down
    fn stride(p: &mut Prints, key: u32, foot: Foot, x: f32, snow: bool) {
        p.foot(key, foot, 30.0, || None);
        p.foot(key, foot, 5.0, floor(x, snow));
    }

    #[test]
    fn the_level_keeps_as_many_prints_as_it_is_told() {
        let mut p = Prints::default();
        p.keep(20);
        for i in 0..30 {
            stride(&mut p, 1, Foot::Left, i as f32 * 50.0, true);
        }
        assert_eq!(p.len(), 20);
    }

    #[test]
    fn a_step_is_a_foot_coming_down_under_sixteen_after_being_up() {
        let mut w = Walker::default();
        // Never seen up: no step
        assert!(!w.step(Foot::Right, 5.0));
        assert!(!w.step(Foot::Right, 16.0));
        assert!(!w.step(Foot::Right, 20.0));
        // Down: one step, then none until it is up again
        assert!(w.step(Foot::Right, 15.9));
        assert!(!w.step(Foot::Right, 3.0));
        // The other foot counts on its own
        assert!(!w.step(Foot::Left, 3.0));
        assert!(!w.step(Foot::Left, 40.0));
        assert!(w.step(Foot::Left, 3.0));
    }

    #[test]
    fn snow_makes_a_print_at_full_alpha_and_four_fainter_ones_follow_off_it() {
        let mut p = Prints::default();
        // The first step has no way yet; the next ones are on snow, then off it
        stride(&mut p, 1, Foot::Left, 0.0, true);
        assert!(p.is_empty());
        stride(&mut p, 1, Foot::Right, 50.0, true);
        stride(&mut p, 1, Foot::Left, 100.0, false);
        stride(&mut p, 1, Foot::Right, 150.0, false);
        stride(&mut p, 1, Foot::Left, 200.0, false);
        stride(&mut p, 1, Foot::Right, 250.0, false);
        stride(&mut p, 1, Foot::Left, 300.0, false);
        let alphas: Vec<f32> = p.iter().map(|x| x.alpha).collect();
        let want = [1.0, 1.0, 0.8, 0.6, 0.4];
        assert_eq!(alphas.len(), want.len(), "{alphas:?}");
        for (a, w) in alphas.iter().zip(want) {
            assert!((a - w).abs() < 1e-5, "{alphas:?}");
        }
    }

    #[test]
    fn a_man_who_never_stood_on_snow_leaves_nothing_and_walking_back_on_it_starts_over() {
        let mut p = Prints::default();
        stride(&mut p, 1, Foot::Left, 0.0, false);
        stride(&mut p, 1, Foot::Right, 50.0, false);
        stride(&mut p, 1, Foot::Left, 100.0, false);
        assert!(p.is_empty());
        stride(&mut p, 1, Foot::Right, 150.0, true);
        stride(&mut p, 1, Foot::Left, 200.0, false);
        stride(&mut p, 1, Foot::Right, 250.0, true);
        stride(&mut p, 1, Foot::Left, 300.0, false);
        let alphas: Vec<f32> = p.iter().map(|x| x.alpha).collect();
        assert_eq!(alphas.len(), 4, "{alphas:?}");
        assert!((alphas[1] - 1.0).abs() < 1e-5 && (alphas[3] - 1.0).abs() < 1e-5, "{alphas:?}");
    }

    #[test]
    fn a_print_points_the_way_the_step_went_and_lies_two_units_over_the_floor() {
        let mut p = Prints::default();
        stride(&mut p, 1, Foot::Left, 0.0, true);
        stride(&mut p, 1, Foot::Right, 60.0, true);
        let print = *p.iter().next().unwrap();
        // Along +x a man faces yaw 90
        assert!((print.yaw - 90.0).abs() < 1e-3, "{}", print.yaw);
        assert_eq!(print.at, [60.0, 2.0, 0.0]);
        assert_eq!(print.foot, Foot::Right);
        // On a slope it is lifted along the slope's normal
        let mut p = Prints::default();
        let n = [0.6, 0.8, 0.0];
        for (foot, x) in [(Foot::Left, 0.0), (Foot::Right, 60.0)] {
            p.foot(7, foot, 30.0, || None);
            p.foot(7, foot, 5.0, move || Some(Ground { point: [x, 10.0, 0.0], normal: n, snow: true }));
        }
        let print = *p.iter().next().unwrap();
        assert!((print.at[0] - 61.2).abs() < 1e-4 && (print.at[1] - 11.6).abs() < 1e-4, "{:?}", print.at);
    }

    #[test]
    fn the_ring_of_a_hundred_and_fifty_reuses_the_oldest() {
        let mut p = Prints::default();
        for i in 0..200 {
            p.place(Print { at: [i as f32, 0.0, 0.0], normal: UP, yaw: 0.0, alpha: 1.0, foot: Foot::Left });
        }
        assert_eq!(p.len(), POOL);
        let xs: Vec<f32> = p.iter().map(|x| x.at[0]).collect();
        assert!(xs.iter().all(|&x| x >= 50.0), "the first fifty are gone");
        assert!(xs.contains(&199.0));
    }

    #[test]
    fn prints_fade_a_tenth_a_second_and_are_gone_at_none() {
        let mut p = Prints::default();
        p.place(Print { at: [0.0; 3], normal: UP, yaw: 0.0, alpha: 1.0, foot: Foot::Left });
        p.place(Print { at: [1.0; 3], normal: UP, yaw: 0.0, alpha: 0.4, foot: Foot::Right });
        p.update(1.0);
        let alphas: Vec<f32> = p.iter().map(|x| x.alpha).collect();
        assert!((alphas[0] - 0.9).abs() < 1e-5 && (alphas[1] - 0.3).abs() < 1e-5);
        for _ in 0..30 {
            p.update(1.0);
        }
        assert!(p.is_empty());
        // Ten seconds from full
        let mut p = Prints::default();
        p.place(Print { at: [0.0; 3], normal: UP, yaw: 0.0, alpha: 1.0, foot: Foot::Left });
        for _ in 0..99 {
            p.update(0.1);
        }
        assert_eq!(p.len(), 1);
        for _ in 0..3 {
            p.update(0.1);
        }
        assert!(p.is_empty());
    }

    #[test]
    fn each_man_has_his_own_feet_and_every_kind_of_man_leaves_prints() {
        let mut p = Prints::default();
        // Two men (keys of an operative's slot and a terrorist's) stepping in turn
        for i in 0..3 {
            for key in [1, 1001] {
                stride(&mut p, key, if i % 2 == 0 { Foot::Left } else { Foot::Right }, i as f32 * 50.0, true);
            }
        }
        // Each has two prints (the first step has no way)
        assert_eq!(p.len(), 4);
    }

    #[test]
    fn a_step_with_no_floor_under_it_leaves_nothing_and_is_not_asked_for_twice() {
        let mut p = Prints::default();
        p.foot(1, Foot::Left, 30.0, || None);
        let mut asked = 0;
        p.foot(1, Foot::Left, 3.0, || {
            asked += 1;
            None
        });
        p.foot(1, Foot::Left, 2.0, || {
            asked += 1;
            None
        });
        assert_eq!(asked, 1);
        assert!(p.is_empty());
    }
}
