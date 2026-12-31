//! The pool of blood under a corpse.
//!
//! The original watches a character's animation. Once a death animation is within
//! two frames of its end it lays a `bloodpool` decal once per body, and only with gore on at that
//! moment. Where the pool lies and how big it is follow the zone of the hit that killed the body
//! (the table below): a point on a bone or between two, moved a little at random, and the decal is
//! projected down onto the floor polygons within 30 units. It grows about its middle to its full
//! size over radius / 4 seconds. A hit to the chest or the head lays a second pool, mirrored about
//! the first's bone point.
//!
//! What this code does instead: a flat square at that point on the floor under the body,
//! at the character's floor height (no projection onto stairs or slopes), the
//! random offset taken from the dead body's own state so every machine lays it the same.
//! A body with no zone (killed some other way than by a hit) gets no pool.

use crate::combat::NpcState;
use crate::sim::characters::Npc;

type V3 = [f32; 3];

/// Where a pool lies and how big it is, for the zone of the killing hit
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoolSpec {
    /// The bone the pool sits on, or the two it sits between
    pub bones: &'static [&'static str],
    /// The half side of the pool
    pub radius: f32,
    /// How far the pool is moved at random either way along each of the floor's two axes
    pub jitter: f32,
    /// Whether a second pool lies on the other side of the point
    pub second: bool,
}

const fn spec(bones: &'static [&'static str], radius: f32, jitter: f32, second: bool) -> Option<PoolSpec> {
    Some(PoolSpec { bones, radius, jitter, second })
}

/// The pool a hit zone (see `combat::zone_of`) makes. None for a zone that has none.
pub fn pool_for_zone(zone: u8) -> Option<PoolSpec> {
    match zone {
        1 => spec(&["Hips"], 30.0, 5.0, false),
        2 => spec(&["Chest", "Neck"], 25.0, 15.0, true),
        5 | 9 => spec(&["Chest", "Neck"], 25.0, 15.0, false),
        3 => spec(&["Head"], 30.0, 5.0, true),
        4 => spec(&["Head"], 30.0, 5.0, false),
        6 => spec(&["LeftUpArm", "LeftLowArm"], 15.0, 5.0, false),
        7 => spec(&["LeftLowArm", "LeftHand"], 12.0, 5.0, false),
        8 => spec(&["LeftHand"], 7.0, 5.0, false),
        10 => spec(&["RightUpArm", "RightLowArm"], 15.0, 5.0, false),
        11 => spec(&["RightLowArm", "RightHand"], 12.0, 5.0, false),
        12 => spec(&["RightHand"], 7.0, 5.0, false),
        13 => spec(&["LeftUpLeg", "LeftLowLeg"], 20.0, 5.0, false),
        14 => spec(&["LeftLowLeg", "LeftFoot"], 12.0, 5.0, false),
        15 => spec(&["LeftFoot"], 7.0, 5.0, false),
        16 => spec(&["RightUpLeg", "RightLowLeg"], 20.0, 5.0, false),
        17 => spec(&["RightLowLeg", "RightFoot"], 12.0, 5.0, false),
        18 => spec(&["RightFoot"], 7.0, 5.0, false),
        _ => None,
    }
}

/// How the pool is moved: two numbers in [-`jitter`, `jitter`] picked from the body's own
/// state (which character, when it fell, where it was hit), so that every machine picks the same
pub fn offsets(npc: usize, start: f32, zone: u8, jitter: f32) -> (f32, f32) {
    let mut z = (start.to_bits() as u64) << 32 | (npc as u64) << 8 | zone as u64;
    let mut next = || {
        z = z.wrapping_add(0x9E3779B97F4A7C15);
        let mut x = z;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D049BB133111EB);
        x ^= x >> 31;
        ((x >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    };
    (next() * jitter, next() * jitter)
}

/// Frames at which the original starts the pool: when the animation is within 2 frames of its end
pub const FRAMES_BEFORE_END: f32 = 2.0;

/// What a pool's half side gains a second (its radius over its grow time, radius / 4 seconds)
pub const POOL_GROWTH: f32 = 4.0;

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
    /// The half side it has at `now`: from nothing when it is laid to its radius, over radius / 4 seconds
    pub fn half_side(&self, now: f32) -> f32 {
        if now < self.born { 0.0 } else { self.radius.min((now - self.born) * POOL_GROWTH) }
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
    /// loaded (no pool then); a terrorist's fall plays `falls` times as fast (the host's
    /// `Sim::death_fall_speed`, see `fall_rate`), so its end comes that much sooner;
    /// `anchor(npc, t, bones)` is where the middle of those bones of its posed body lies in the world at `t`, asked only when a pool is laid. The gate is the original's: at the end of the
    /// fall, once; with gore off then, the body never gets one, even if gore is turned on later.
    /// A body already down when the level began (`start` far in the past) is not given one. A
    /// character that is alive again (a restart) or a different number of characters (a new level)
    /// start over, so nothing is kept from the last.
    pub fn update(&mut self, npcs: &[Npc], now: f32, gore: bool, falls: impl Into<crate::sim::characters::FallClock> + Copy, frames: &dyn Fn(&str) -> Option<f32>, anchor: &dyn Fn(&Npc, f32, &[&str]) -> Option<V3>) {
        if self.seen.len() != npcs.len() {
            self.pools.clear();
            self.seen = vec![false; npcs.len()];
        }
        for (i, npc) in npcs.iter().enumerate().filter(|(_, n)| n.in_play()) {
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
            let at_end = start + crate::sim::characters::fall_after(npc, (frames - FRAMES_BEFORE_END).max(0.0), falls);
            if now >= at_end {
                self.seen[i] = true;
                if let (true, Some(spec)) = (gore, pool_for_zone(npc.health.zone)) {
                    let at = anchor(npc, at_end, spec.bones).map_or([npc.pos[0], npc.pos[2]], |p| [p[0], p[2]]);
                    let (jx, jz) = offsets(i, start, npc.health.zone, spec.jitter);
                    self.pools.push(Pool { pos: [at[0] + jx, npc.floor, at[1] + jz], radius: spec.radius, born: at_end, npc: i });
                    if spec.second {
                        self.pools.push(Pool { pos: [at[0] - jx, npc.floor, at[1] - jz], radius: spec.radius, born: at_end, npc: i });
                    }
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
        n.health.zone = 1;
        n
    }

    fn at_100_200(_: &Npc, _: f32, _: &[&str]) -> Option<V3> {
        Some([100.0, 5.0, 200.0])
    }

    #[test]
    fn a_pool_grows_to_its_size_over_a_quarter_of_its_radius_in_seconds() {
        let pool = Pool { pos: [0.0; 3], radius: 20.0, born: 10.0, npc: 0 };
        assert_eq!([pool.half_side(9.0), pool.half_side(10.0), pool.half_side(12.5), pool.half_side(15.0), pool.half_side(99.0)], [0.0, 0.0, 10.0, 20.0, 20.0]);
    }

    #[test]
    fn a_pool_starts_two_frames_before_the_fall_ends_and_only_once() {
        let mut p = Pools::default();
        let npcs = [dead(5.0)];
        // 62 frames: the pool starts at 5 + 60/30 = 7 s
        p.update(&npcs, 6.9, true, 1.0, &|_| Some(62.0), &|_, _, _| None);
        assert!(p.pools.is_empty());
        p.update(&npcs, 7.0, true, 1.0, &|_| Some(62.0), &|_, _, _| None);
        p.update(&npcs, 9.0, true, 1.0, &|_| Some(62.0), &|_, _, _| None);
        assert_eq!(p.pools.len(), 1);
        // No anchor: the character's own place, moved by at most the pelvis's 5, on the floor
        assert!((p.pools[0].pos[0] - 10.0).abs() <= 5.0 && (p.pools[0].pos[2] - 20.0).abs() <= 5.0);
        assert_eq!(p.pools[0].pos[1], 0.0);
    }

    #[test]
    fn a_terrorists_pool_starts_as_much_sooner_as_his_fall_is_sped_up() {
        // 62 frames at twice the pace: the pool starts at 5 + 60/60 = 6 s, and is born then
        let terrorist = Npc { terrorist: true, ..dead(5.0) };
        let mut p = Pools::default();
        p.update(&[terrorist.clone()], 5.99, true, 2.0, &|_| Some(62.0), &|_, _, _| None);
        assert!(p.pools.is_empty());
        p.update(&[terrorist], 6.0, true, 2.0, &|_| Some(62.0), &|_, _, _| None);
        assert_eq!(p.pools.len(), 1);
        assert_eq!(p.pools[0].born, 6.0);
        // A hostage falls at its motion's own pace: the pool starts at 7 s, as before
        let mut p = Pools::default();
        p.update(&[dead(5.0)], 6.9, true, 2.0, &|_| Some(62.0), &|_, _, _| None);
        assert!(p.pools.is_empty());
        p.update(&[dead(5.0)], 7.0, true, 2.0, &|_| Some(62.0), &|_, _, _| None);
        assert_eq!(p.pools.len(), 1);
    }

    #[test]
    fn no_gore_no_pool_and_bodies_down_before_play_stay_clean() {
        let mut p = Pools::default();
        p.update(&[dead(0.0)], 50.0, false, 1.0, &|_| Some(10.0), &|_, _, _| None);
        assert!(p.pools.is_empty());
        p.update(&[dead(-1000.0)], 50.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None);
        assert!(p.pools.is_empty());
    }

    #[test]
    fn a_body_that_fell_with_gore_off_stays_clean_when_gore_comes_on() {
        let mut p = Pools::default();
        let npcs = [dead(1.0)];
        p.update(&npcs, 20.0, false, 1.0, &|_| Some(10.0), &|_, _, _| None);
        p.update(&npcs, 21.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None);
        assert!(p.pools.is_empty());
    }

    #[test]
    fn an_unknown_motion_lays_no_pool_and_a_revived_body_starts_over() {
        let mut p = Pools::default();
        let mut npcs = [dead(1.0)];
        p.update(&npcs, 20.0, true, 1.0, &|_| None, &|_, _, _| None);
        assert!(p.pools.is_empty());
        p.update(&npcs, 21.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None);
        assert!(p.pools.is_empty(), "decided once");
        // A restart: alive again, then it falls once more
        npcs[0].health.state = NpcState::Idle;
        p.update(&npcs, 22.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None);
        npcs[0].health.state = NpcState::Dead { motion: "x", start: 23.0 };
        p.update(&npcs, 30.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None);
        assert_eq!(p.pools.len(), 1);
        // Another number of characters: nothing is kept
        p.update(&[], 31.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None);
        assert!(p.pools.is_empty());
    }

    #[test]
    fn pools_are_not_shown_with_gore_off() {
        let mut p = Pools::default();
        p.update(&[dead(1.0)], 20.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None);
        assert_eq!(p.shown(true).len(), 1);
        assert!(p.shown(false).is_empty());
    }

    #[test]
    fn a_grown_pool_lies_flat_at_its_full_size() {
        let pool = Pool { pos: [0.0; 3], radius: 25.0, born: 10.0, npc: 0 };
        assert_eq!(pool.half_side(9.0), 0.0);
        assert_eq!(pool.half_side(100.0), 25.0);
        let c = Pools::corners(&pool, 100.0, 0.5);
        assert!(c.iter().all(|p| (p[1] - 0.5).abs() < 1e-6));
        assert_eq!(c[0], [-25.0, 0.5, 25.0]);
    }

    #[test]
    fn each_zone_has_the_bone_and_radius_of_the_table() {
        let radius = |z: u8| pool_for_zone(z).unwrap().radius;
        assert_eq!(radius(1), 30.0);
        assert_eq!(pool_for_zone(1).unwrap().bones, &["Hips"]);
        for z in [2, 5, 9] {
            assert_eq!(radius(z), 25.0);
            assert_eq!(pool_for_zone(z).unwrap().bones, &["Chest", "Neck"]);
            assert_eq!(pool_for_zone(z).unwrap().jitter, 15.0);
        }
        for z in [3, 4] {
            assert_eq!(radius(z), 30.0);
            assert_eq!(pool_for_zone(z).unwrap().bones, &["Head"]);
        }
        assert_eq!((radius(6), radius(10)), (15.0, 15.0));
        assert_eq!((radius(13), radius(16)), (20.0, 20.0));
        for z in [7, 11, 14, 17] {
            assert_eq!(radius(z), 12.0);
        }
        for z in [8, 12, 15, 18] {
            assert_eq!(radius(z), 7.0);
        }
        // Every one but the chest's takes 5 either way
        for z in [1, 3, 4, 6, 7, 8, 10, 11, 12, 13, 14, 15, 16, 17, 18] {
            assert_eq!(pool_for_zone(z).unwrap().jitter, 5.0, "zone {z}");
        }
        assert_eq!(pool_for_zone(0), None);
        assert_eq!(pool_for_zone(19), None);
    }

    #[test]
    fn the_offsets_stay_in_range_and_are_the_same_every_time() {
        for jitter in [5.0, 15.0] {
            for npc in 0..20 {
                let (x, z) = offsets(npc, 3.5 + npc as f32, 2, jitter);
                assert!(x.abs() <= jitter && z.abs() <= jitter, "{x} {z}");
                assert_eq!((x, z), offsets(npc, 3.5 + npc as f32, 2, jitter));
            }
        }
        // They are not all the same
        assert_ne!(offsets(0, 1.0, 2, 15.0), offsets(1, 1.0, 2, 15.0));
    }

    #[test]
    fn a_hit_to_the_chest_or_head_lays_a_second_pool_mirrored_about_the_bone_point() {
        let mut n = dead(1.0);
        n.health.zone = 2;
        let mut p = Pools::default();
        p.update(&[n], 20.0, true, 1.0, &|_| Some(10.0), &at_100_200);
        assert_eq!(p.pools.len(), 2);
        let (a, b) = (p.pools[0].pos, p.pools[1].pos);
        assert!((a[0] + b[0] - 200.0).abs() < 1e-3 && (a[2] + b[2] - 400.0).abs() < 1e-3);
        assert!((a[0] - 100.0).abs() <= 15.0 && (a[2] - 200.0).abs() <= 15.0);
        assert_eq!(p.pools[0].radius, 25.0);
        // Zone 3 (the head) too; none for zone 4, the pelvis or a limb
        for (z, count) in [(3u8, 2), (1, 1), (4, 1), (7, 1), (14, 1), (5, 1)] {
            let mut n = dead(1.0);
            n.health.zone = z;
            let mut p = Pools::default();
            p.update(&[n], 20.0, true, 1.0, &|_| Some(10.0), &at_100_200);
            assert_eq!(p.pools.len(), count, "zone {z}");
        }
    }

    #[test]
    fn a_body_with_no_zone_lays_no_pool() {
        let mut n = dead(1.0);
        n.health.zone = 0;
        let mut p = Pools::default();
        p.update(&[n], 20.0, true, 1.0, &|_| Some(10.0), &at_100_200);
        assert!(p.pools.is_empty());
    }
}
