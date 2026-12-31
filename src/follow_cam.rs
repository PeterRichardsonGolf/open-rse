//! How the third-person camera follows: it glides to its place instead of being put there, at the classic pace or
//! close behind (the `camera_follow` setting). The place it glides to is `net::watch::third_person`'s.

use std::collections::VecDeque;

use crate::sim::Sim;

type V3 = [f32; 3];

/// The classic pull toward the wanted place: this many times the gap ...
const PULL: f32 = 100.0;
/// ... less this much of the step before's speed
const DRAG: f32 = 0.2;
/// A gap, or a step, under these lengths is nothing and there
const NO_GAP: f32 = 0.001;
const THERE: f32 = 0.01;
/// How many of the man's head places are kept
const RING: usize = 30;
/// The close glide closes its gap as `exp(-CLOSE_RATE * seconds)`
const CLOSE_RATE: f32 = 12.0;

/// The classic glide is worked in steps of this length whatever the frame rate, and drawn between two of them
pub const STEP: f32 = 1.0 / 30.0;

#[derive(Clone, Debug, Default)]
pub struct Glide {
    slot: Option<usize>,
    at: Option<V3>,
    prev: V3,
    velocity: V3,
    room: Option<usize>,
    /// The man's last head places and their rooms, newest last
    ring: VecDeque<(Option<usize>, V3)>,
    carry: f32,
    ring_carry: f32,
    /// How far the camera has climbed over the man, pulled in by a wall
    pub rise: f32,
}

impl Glide {
    /// One frame of `dt` seconds for the man `slot` whose head is at `head`: where the camera is drawn.
    /// `place` gives, for a rise, the place the camera wants and the rise it goes toward.
    pub fn frame(&mut self, sim: &Sim, slot: usize, head: V3, close: bool, dt: f32, place: &dyn Fn(f32) -> (V3, f32)) -> V3 {
        if self.slot != Some(slot) || self.at.is_none() {
            self.begin(sim, slot, head);
        }
        self.remember(sim, head, dt);
        if close {
            if dt > 0.0 {
                self.step(sim, place, dt, true);
            }
            self.carry = 0.0;
            self.prev = self.at.unwrap_or(head);
            return self.prev;
        }
        self.carry += dt;
        // A hair under, so that frames that add up to a step make one
        while self.carry >= STEP * (1.0 - 1e-4) {
            self.prev = self.at.unwrap_or(head);
            self.step(sim, place, STEP, false);
            self.carry = (self.carry - STEP).max(0.0);
        }
        self.drawn().unwrap_or(head)
    }

    /// Where the camera was last drawn behind him
    pub fn drawn(&self) -> Option<V3> {
        self.at.map(|at| [0, 1, 2].map(|k| self.prev[k] + (at[k] - self.prev[k]) * (self.carry / STEP)))
    }

    /// A frame with the camera at the man's eyes (first person, a scope up, the free view): the glide
    /// starts from his head when the view goes behind him again
    pub fn rest(&mut self, sim: &Sim, slot: usize, head: V3, dt: f32) {
        if self.slot != Some(slot) {
            self.begin(sim, slot, head);
        }
        self.remember(sim, head, dt);
        self.at = None;
        self.rise = 0.0;
    }

    fn begin(&mut self, sim: &Sim, slot: usize, head: V3) {
        if self.slot != Some(slot) {
            self.ring.clear();
            self.ring_carry = STEP;
        }
        self.slot = Some(slot);
        self.at = Some(head);
        self.prev = head;
        self.velocity = [0.0; 3];
        self.room = room(sim, head, None);
        self.carry = 0.0;
    }

    fn remember(&mut self, sim: &Sim, head: V3, dt: f32) {
        self.ring_carry += dt;
        if self.ring_carry < STEP * (1.0 - 1e-4) {
            return;
        }
        self.ring_carry = 0.0;
        if self.ring.len() == RING {
            self.ring.pop_front();
        }
        let before = self.ring.back().and_then(|e| e.0);
        self.ring.push_back((room(sim, head, before), head));
    }

    fn step(&mut self, sim: &Sim, place: &dyn Fn(f32) -> (V3, f32), dt: f32, close: bool) {
        let (goal, target) = place(self.rise);
        let share = if close { 1.0 - (-CLOSE_RATE * dt).exp() } else { crate::net::watch::THIRD_RISE_RATE };
        self.rise += (target - self.rise) * share;
        let Some(c) = self.at else { return };
        let gap = sub(goal, c);
        if length(gap) < NO_GAP {
            return;
        }
        if !blocked(sim, c, goal) {
            let moved = if close {
                let share = 1.0 - (-CLOSE_RATE * dt).exp();
                self.velocity = gap.map(|v| v * share / dt);
                gap.map(|v| v * share)
            } else {
                self.velocity = [0, 1, 2].map(|k| (PULL * gap[k] - DRAG * self.velocity[k]) * dt);
                self.velocity.map(|v| v * dt)
            };
            let next = add(c, moved);
            if length(moved) < THERE || blocked(sim, c, next) {
                self.go(sim, goal);
            } else {
                self.go(sim, next);
            }
            return;
        }
        // The way is shut: back through where his head has been in the camera's room, at the speed it had
        let Some(&(their, past)) = self.ring.iter().rev().find(|e| e.0 == self.room) else { return self.go(sim, goal) };
        let way = sub(past, c);
        let speed = length(self.velocity);
        let far = length(way);
        self.velocity = if far < NO_GAP { [0.0; 3] } else { way.map(|v| v / far * speed) };
        let next = add(c, self.velocity.map(|v| v * dt));
        if length(sub(next, c)) < THERE || blocked(sim, c, next) {
            self.at = Some(past);
            self.room = their;
        } else {
            self.go(sim, next);
        }
    }

    fn go(&mut self, sim: &Sim, to: V3) {
        self.at = Some(to);
        self.room = room(sim, to, self.room);
    }
}

fn room(sim: &Sim, at: V3, before: Option<usize>) -> Option<usize> {
    sim.level.rooms().locate(at, before).or(before)
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(a: V3) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// Whether the level stands between the two points
fn blocked(sim: &Sim, from: V3, to: V3) -> bool {
    let way = sub(to, from);
    let far = length(way);
    far >= NO_GAP && sim.world.raycast(from, way.map(|v| v / far), far).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::lab::demo_setup;

    const HEAD: V3 = [0.0, 165.0, 0.0];
    const GOAL: V3 = [0.0, 265.0, -200.0];

    fn sim() -> Sim {
        crate::net::setup::build_sim(&demo_setup()).unwrap()
    }

    fn gap(a: V3, b: V3) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    fn after(sim: &Sim, close: bool, fps: u32, seconds: f32) -> V3 {
        let mut glide = Glide::default();
        let mut at = HEAD;
        for _ in 0..(seconds * fps as f32).round() as u32 {
            at = glide.frame(sim, 0, HEAD, close, 1.0 / fps as f32, &|_| (GOAL, 0.0));
        }
        at
    }

    #[test]
    fn the_classic_glide_starts_at_the_head_and_closes_a_ninth_of_the_gap_a_step() {
        let sim = sim();
        let mut glide = Glide::default();
        // The first step's move is drawn once the step after it has begun
        glide.frame(&sim, 0, HEAD, false, STEP, &|_| (GOAL, 0.0));
        let at = glide.frame(&sim, 0, HEAD, false, STEP * 0.001, &|_| (GOAL, 0.0));
        let gone = gap(HEAD, at) / gap(HEAD, GOAL);
        assert!(gone > 0.0 && gone <= 1.0 / 9.0 + 1e-3, "{gone}");
        let full = after(&sim, false, 30, 1.0);
        assert!(gap(full, GOAL) < gap(HEAD, GOAL) * 0.06 && gap(full, GOAL) > 0.0, "{full:?}");
    }

    #[test]
    fn the_classic_glide_is_the_same_at_any_frame_rate_and_smooth_between_steps() {
        let sim = sim();
        let at30 = after(&sim, false, 30, 0.5);
        for fps in [60, 240] {
            assert!(gap(after(&sim, false, fps, 0.5), at30) < 0.5, "{fps} frames a second");
        }
        let mut glide = Glide::default();
        let mut last = HEAD;
        for _ in 0..48 {
            let at = glide.frame(&sim, 0, HEAD, false, 1.0 / 240.0, &|_| (GOAL, 0.0));
            assert!(gap(at, last) < 4.0, "a jump of {}", gap(at, last));
            last = at;
        }
    }

    #[test]
    fn the_close_glide_closes_the_same_at_30_60_and_240_and_over_three_times_as_quickly() {
        let sim = sim();
        let at30 = after(&sim, true, 30, 0.2);
        for fps in [60, 240] {
            let at = after(&sim, true, fps, 0.2);
            assert!(gap(at, at30) < 0.5, "{fps} frames a second: {at:?} {at30:?}");
        }
        // The gap the classic glide has after three tenths of a second, the close one has in a third of that
        let classic = gap(after(&sim, false, 240, 0.3), GOAL);
        assert!(classic > 20.0, "the classic one is still well on its way: {classic}");
        assert!(gap(after(&sim, true, 240, 0.1), GOAL) <= classic);
    }

    #[test]
    fn another_man_starts_the_camera_at_his_head() {
        let sim = sim();
        let mut glide = Glide::default();
        for _ in 0..60 {
            glide.frame(&sim, 0, HEAD, false, STEP, &|_| (GOAL, 0.0));
        }
        let other = [100.0, 165.0, 50.0];
        let at = glide.frame(&sim, 1, other, false, STEP * 0.001, &|_| (GOAL, 0.0));
        assert!(gap(at, other) < 1.0, "{at:?}");
        // And so does coming back from his eyes
        glide.rest(&sim, 1, other, STEP);
        let at = glide.frame(&sim, 1, other, false, STEP * 0.001, &|_| (GOAL, 0.0));
        assert!(gap(at, other) < 1.0, "{at:?}");
    }

    #[test]
    fn with_a_wall_between_it_goes_back_through_where_the_head_has_been() {
        // The demo's wall behind z = -450
        let sim = sim();
        let head = [0.0, 165.0, -450.0];
        let beyond = [0.0, 165.0, -600.0];
        assert!(sim.world.raycast(head, [0.0, 0.0, -1.0], 150.0).is_some(), "a wall between");
        // With nowhere it has been in the camera's room, it is put there
        let mut fresh = Glide::default();
        fresh.frame(&sim, 0, head, false, STEP, &|_| (head, 0.0));
        fresh.ring.clear();
        fresh.step(&sim, &|_| (beyond, 0.0), STEP, false);
        assert_eq!(fresh.at, Some(beyond));
        // His head was lately off to the side, in the camera's room: it goes there
        let side = [150.0, 165.0, -400.0];
        let mut glide = Glide::default();
        glide.rest(&sim, 0, side, STEP);
        glide.frame(&sim, 0, head, false, STEP, &|_| (head, 0.0));
        glide.ring = std::iter::once((glide.room, side)).collect();
        glide.velocity = [0.0, 0.0, 30.0];
        glide.step(&sim, &|_| (beyond, 0.0), STEP, false);
        let at = glide.at.unwrap();
        assert!(at[0] > head[0] && at[2] > head[2], "toward {side:?}, not through the wall: {at:?}");
    }
}
