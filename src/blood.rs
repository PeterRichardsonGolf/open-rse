//! The pool of blood under a corpse.
//!
//! The original watches a character's animation. Once a death animation is within
//! two frames of its end it lays a `bloodpool` decal once per body, and only with gore on at that
//! moment (read). Its radius follows the pose the body fell in (the table below), the point is
//! a bone of the body, and the decal is projected down onto the floor polygons within 30 units
//! as a static mesh: it never grows.
//!
//! What this code does instead (open items marked): a flat square of half side 25 (one
//! radius for every fall: our death motions are not matched to the original's pose numbers) at the middle of the
//! posed body (the bone is a runtime string, not read), on the character's floor height (no
//! projection onto stairs or slopes), full size when laid.

use crate::combat::NpcState;
use crate::sim::characters::Npc;

type V3 = [f32; 3];

/// The half side of the pool by the pose class the original's death animations fall in
/// (25 for the cases 2, 5 and 9, 30 for 1, 3 and 4, 15 for
/// 6 and 10, 20 for 13 and 16, 12 for 7, 11, 14 and 17, 7 for 8, 12, 15 and 18)
pub const POSE_RADII: [(&str, f32); 6] = [("on the back or front", 25.0), ("flat", 30.0), ("kneeling", 15.0), ("sitting", 20.0), ("half over", 12.0), ("small", 7.0)];

/// The radius for a body lying whole: the class most falls come to (our death motions
/// are not matched to the original's pose numbers)
pub const FULL_FALL_RADIUS: f32 = 25.0;

/// How far under the body's bone the pool is cast, and so how high it floats off the floor
/// at most (30 in the body's own room)
pub const CAST_DEPTH: f32 = 30.0;

/// Frames at which the original starts the pool: when the animation is within 2 frames of its end
pub const FRAMES_BEFORE_END: f32 = 2.0;

/// A pool of blood on the floor
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pool {
    /// The centre, on the floor
    pub pos: V3,
    /// The half side it grows to
    pub radius: f32,
    /// When it began to grow
    pub born: f32,
    /// Which character bled
    pub npc: usize,
}

impl Pool {
    /// The half side it has at `now`: all of it from the moment it is laid
    pub fn half_side(&self, now: f32) -> f32 {
        if now >= self.born { self.radius } else { 0.0 }
    }
}

/// The pools of a level and which bodies have been dealt with
#[derive(Default, Clone, Debug)]
pub struct Pools {
    pub pools: Vec<Pool>,
    /// By character: its fall was seen (a pool laid, or none because gore was off or the fall unknown)
    seen: Vec<bool>,
}

impl Pools {
    pub fn clear(&mut self) {
        self.pools.clear();
        self.seen.clear();
    }

    /// The pools to draw: none with gore off
    pub fn shown(&self, gore: bool) -> &[Pool] {
        if gore { &self.pools } else { &[] }
    }

    /// Look at the characters at `now` and lay a pool under each that has just finished falling.
    /// `frames(motion)` is how many frames (at 30 a second) a death motion lasts, None if it is not
    /// loaded (no pool then); `centre(npc, t)` is where the middle of its body lies (x, z) at `t`,
    /// asked only when a pool is laid. The gate is the original's: at the end of the
    /// fall, once; with gore off then, the body never gets one, even if gore is turned on later.
    /// A body already down when the level began (`start` far in the past) is not given one. A
    /// character that is alive again (a restart) or a different number of characters (a new level)
    /// start over, so nothing is kept from the last.
    pub fn update(&mut self, npcs: &[Npc], now: f32, gore: bool, frames: &dyn Fn(&str) -> Option<f32>, centre: &dyn Fn(&Npc, f32) -> Option<[f32; 2]>) {
        if self.seen.len() != npcs.len() {
            self.pools.clear();
            self.seen = vec![false; npcs.len()];
        }
        for (i, npc) in npcs.iter().enumerate() {
            let NpcState::Dead { motion, start } = npc.health.state else {
                if self.seen[i] {
                    self.seen[i] = false;
                    self.pools.retain(|p| p.npc != i);
                }
                continue;
            };
            if self.seen[i] {
                continue;
            }
            if start < -100.0 {
                self.seen[i] = true;
                continue;
            }
            let Some(frames) = frames(motion) else {
                self.seen[i] = true;
                continue;
            };
            let at_end = start + (frames - FRAMES_BEFORE_END).max(0.0) / 30.0;
            if now >= at_end {
                self.seen[i] = true;
                if gore {
                    let at = centre(npc, at_end).unwrap_or([npc.pos[0], npc.pos[2]]);
                    self.pools.push(Pool { pos: [at[0], npc.floor, at[1]], radius: FULL_FALL_RADIUS, born: at_end, npc: i });
                }
            }
        }
    }

    /// The corners of a pool's square lying on the floor, counter-clockwise from above, `lift` off it
    pub fn corners(pool: &Pool, now: f32, lift: f32) -> [V3; 4] {
        let r = pool.half_side(now);
        let [x, y, z] = pool.pos;
        [[x - r, y + lift, z + r], [x + r, y + lift, z + r], [x + r, y + lift, z - r], [x - r, y + lift, z - r]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::NpcState;

    fn dead(start: f32) -> Npc {
        let mut n = Npc::default();
        n.pos = [10.0, 80.0, 20.0];
        n.floor = 0.0;
        n.health.state = NpcState::Dead { motion: "x", start };
        n
    }

    #[test]
    fn a_pool_starts_two_frames_before_the_fall_ends_and_only_once() {
        let mut p = Pools::default();
        let npcs = [dead(5.0)];
        // 62 frames: the pool starts at 5 + 60/30 = 7 s
        p.update(&npcs, 6.9, true, &|_| Some(62.0), &|_, _| None);
        assert!(p.pools.is_empty());
        p.update(&npcs, 7.0, true, &|_| Some(62.0), &|_, _| None);
        p.update(&npcs, 9.0, true, &|_| Some(62.0), &|_, _| None);
        assert_eq!(p.pools.len(), 1);
        assert_eq!(p.pools[0].pos, [10.0, 0.0, 20.0]);
    }

    #[test]
    fn no_gore_no_pool_and_bodies_down_before_play_stay_clean() {
        let mut p = Pools::default();
        p.update(&[dead(0.0)], 50.0, false, &|_| Some(10.0), &|_, _| None);
        assert!(p.pools.is_empty());
        p.update(&[dead(-1000.0)], 50.0, true, &|_| Some(10.0), &|_, _| None);
        assert!(p.pools.is_empty());
    }

    #[test]
    fn a_body_that_fell_with_gore_off_stays_clean_when_gore_comes_on() {
        let mut p = Pools::default();
        let npcs = [dead(1.0)];
        p.update(&npcs, 20.0, false, &|_| Some(10.0), &|_, _| None);
        p.update(&npcs, 21.0, true, &|_| Some(10.0), &|_, _| None);
        assert!(p.pools.is_empty());
    }

    #[test]
    fn an_unknown_motion_lays_no_pool_and_a_revived_body_starts_over() {
        let mut p = Pools::default();
        let mut npcs = [dead(1.0)];
        p.update(&npcs, 20.0, true, &|_| None, &|_, _| None);
        assert!(p.pools.is_empty());
        p.update(&npcs, 21.0, true, &|_| Some(10.0), &|_, _| None);
        assert!(p.pools.is_empty(), "decided once");
        // A restart: alive again, then it falls once more
        npcs[0].health.state = NpcState::Idle;
        p.update(&npcs, 22.0, true, &|_| Some(10.0), &|_, _| None);
        npcs[0].health.state = NpcState::Dead { motion: "x", start: 23.0 };
        p.update(&npcs, 30.0, true, &|_| Some(10.0), &|_, _| None);
        assert_eq!(p.pools.len(), 1);
        // Another number of characters: nothing is kept
        p.update(&[], 31.0, true, &|_| Some(10.0), &|_, _| None);
        assert!(p.pools.is_empty());
    }

    #[test]
    fn pools_are_not_shown_with_gore_off() {
        let mut p = Pools::default();
        p.update(&[dead(1.0)], 20.0, true, &|_| Some(10.0), &|_, _| None);
        assert_eq!(p.shown(true).len(), 1);
        assert!(p.shown(false).is_empty());
    }

    #[test]
    fn the_pool_appears_at_full_size_when_laid() {
        let pool = Pool { pos: [0.0; 3], radius: 25.0, born: 10.0, npc: 0 };
        assert_eq!(pool.half_side(9.0), 0.0);
        assert_eq!(pool.half_side(10.0), 25.0);
        assert_eq!(pool.half_side(100.0), 25.0);
        let c = Pools::corners(&pool, 100.0, 0.5);
        assert!(c.iter().all(|p| (p[1] - 0.5).abs() < 1e-6));
        assert_eq!(c[0], [-25.0, 0.5, 25.0]);
    }
}
