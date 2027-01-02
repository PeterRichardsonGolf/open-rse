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
//! The square is cut once, when the pool is laid, onto the floors of the body's room and of the
//! rooms behind the doorways it touches, so it follows steps and slopes and stops at a wall; the
//! random offset taken from the dead body's own state so every machine lays it the same.
//! A body with no zone (killed some other way than by a hit) gets no pool.

use crate::combat::NpcState;
use crate::map::Portal;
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
#[derive(Clone, Debug, PartialEq)]
pub struct Pool {
    /// The centre, at the height of the bone point it lies under
    pub pos: V3,
    /// The half side it grows to
    pub radius: f32,
    /// When it began to grow
    pub born: f32,
    /// Which character bled
    pub npc: usize,
    /// Where it lies: its square cut onto the floors once, when it was laid
    pub pieces: Vec<Piece>,
}

impl Pool {
    /// The half side it has at `now`: from nothing when it is laid to its radius, over radius / 4 seconds
    pub fn half_side(&self, now: f32) -> f32 {
        if now < self.born { 0.0 } else { self.radius.min((now - self.born) * POOL_GROWTH) }
    }

    /// The place on the picture of the point `at` of a pool's piece at `now`
    pub fn uv(&self, at: V3, now: f32) -> [f32; 2] {
        let side = 2.0 * self.half_side(now);
        [0.5 + (at[0] - self.pos[0]) / side, 0.5 + (at[2] - self.pos[2]) / side]
    }
}

/// One flat part of a pool, its corners in order round it
pub type Piece = Vec<V3>;

/// How far over the bone point the square is cut from
const CUT_ABOVE: f32 = 5.0;
/// How far down the floor is looked for in the body's own room, and in a room behind a doorway
const OWN_REACH: f32 = 30.0;
const NEXT_REACH: f32 = 50.0;

/// The pool of half side `radius` about `pos` cut onto the floors: `room` is the body's room,
/// `portals` the level's doorways and `faces` a room's faces that face up. Empty with no floor in reach
pub fn lay(pos: V3, radius: f32, room: u32, portals: &[Portal], faces: &dyn Fn(u32) -> Vec<[V3; 3]>) -> Vec<Piece> {
    let at = [pos[0], pos[1] + CUT_ABOVE, pos[2]];
    let mut rooms = vec![(room, OWN_REACH)];
    for p in portals.iter().filter(|p| p.room == room || p.opposite_room == room) {
        let other = if p.room == room { p.opposite_room } else { p.room };
        let polygon: Vec<V3> = p.coordinates.iter().map(|c| [c.x, c.y, c.z]).collect();
        if rooms.iter().all(|&(r, _)| r != other) && touches(at, radius, &polygon) {
            rooms.push((other, NEXT_REACH));
        }
    }
    let mut pieces = Vec::new();
    for (room, reach) in rooms {
        let (lo, hi) = ([at[0] - radius, at[1] - reach, at[2] - radius], [at[0] + radius, at[1], at[2] + radius]);
        pieces.extend(faces(room).iter().filter_map(|face| clipped(face, lo, hi)));
    }
    pieces
}

/// The part of `face` inside the box from `lo` to `hi`, if it has any area seen from above
fn clipped(face: &[V3; 3], lo: V3, hi: V3) -> Option<Piece> {
    let mut out: Piece = face.to_vec();
    for axis in 0..3 {
        for (limit, sign) in [(lo[axis], 1.0), (hi[axis], -1.0)] {
            // How far inside this side of the box a point is
            let inside = |p: &V3| (p[axis] - limit) * sign;
            let mut kept = Piece::new();
            for (i, a) in out.iter().enumerate() {
                let b = &out[(i + 1) % out.len()];
                let (da, db) = (inside(a), inside(b));
                if da >= 0.0 {
                    kept.push(*a);
                }
                if (da >= 0.0) != (db >= 0.0) {
                    let t = da / (da - db);
                    kept.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t));
                }
            }
            out = kept;
        }
    }
    let area: f32 = (0..out.len()).map(|i| {
        // From its first corner: far from the middle of the level the products are too big to tell a small part's area
        let from = |p: V3| (p[0] - out[0][0], p[2] - out[0][2]);
        let (a, b) = (from(out[i]), from(out[(i + 1) % out.len()]));
        a.0 * b.1 - b.0 * a.1
    }).sum();
    (area != 0.0).then_some(out)
}

/// Whether the square of half side `radius` about `at` touches the opening: the point dropped onto
/// its plane falls inside it, or an edge of it is nearer than `radius`
fn touches(at: V3, radius: f32, polygon: &[V3]) -> bool {
    let sub = |a: V3, b: V3| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: V3, b: V3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: V3, b: V3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let [a, b, c, ..] = polygon else { return false };
    let normal = cross(sub(*b, *a), sub(*c, *a));
    let edges = || (0..polygon.len()).map(|i| (polygon[i], polygon[(i + 1) % polygon.len()]));
    // Dropped along the normal, a point is on the same side of an edge as it was over it
    let inside = dot(normal, normal) > 0.0 && edges().all(|(p, q)| dot(cross(sub(q, p), sub(at, p)), normal) >= 0.0);
    inside || edges().any(|(p, q)| {
        let along = sub(q, p);
        let t = (dot(sub(at, p), along) / dot(along, along)).clamp(0.0, 1.0);
        let off = sub(at, std::array::from_fn(|k| p[k] + along[k] * t));
        dot(off, off) < radius * radius
    })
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
    pub fn update(&mut self, npcs: &[Npc], now: f32, gore: bool, falls: impl Into<crate::sim::characters::FallClock> + Copy, frames: &dyn Fn(&str) -> Option<f32>, anchor: &dyn Fn(&Npc, f32, &[&str]) -> Option<V3>, cut: &dyn Fn(V3, f32) -> Vec<Piece>) {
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
                    let at = anchor(npc, at_end, spec.bones).unwrap_or([npc.pos[0], npc.floor, npc.pos[2]]);
                    let (jx, jz) = offsets(i, start, npc.health.zone, spec.jitter);
                    for side in if spec.second { &[1.0, -1.0][..] } else { &[1.0] } {
                        let pos = [at[0] + jx * side, at[1], at[2] + jz * side];
                        let pieces = cut(pos, spec.radius);
                        // No floor in reach, no pool
                        if !pieces.is_empty() {
                            self.pools.push(Pool { pos, radius: spec.radius, born: at_end, npc: i, pieces });
                        }
                    }
                }
            }
        }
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

    fn square(at: V3, r: f32) -> Vec<Piece> {
        lay(at, r, 1, &[], &|_| flat(-5000.0, 5000.0, -5000.0, 5000.0, at[1]))
    }

    fn at_100_200(_: &Npc, _: f32, _: &[&str]) -> Option<V3> {
        Some([100.0, 5.0, 200.0])
    }

    #[test]
    fn a_pool_grows_to_its_size_over_a_quarter_of_its_radius_in_seconds() {
        let pool = Pool { pos: [0.0; 3], radius: 20.0, born: 10.0, npc: 0, pieces: Vec::new() };
        assert_eq!([pool.half_side(9.0), pool.half_side(10.0), pool.half_side(12.5), pool.half_side(15.0), pool.half_side(99.0)], [0.0, 0.0, 10.0, 20.0, 20.0]);
    }

    #[test]
    fn a_pool_starts_two_frames_before_the_fall_ends_and_only_once() {
        let mut p = Pools::default();
        let npcs = [dead(5.0)];
        // 62 frames: the pool starts at 5 + 60/30 = 7 s
        p.update(&npcs, 6.9, true, 1.0, &|_| Some(62.0), &|_, _, _| None, &square);
        assert!(p.pools.is_empty());
        p.update(&npcs, 7.0, true, 1.0, &|_| Some(62.0), &|_, _, _| None, &square);
        p.update(&npcs, 9.0, true, 1.0, &|_| Some(62.0), &|_, _, _| None, &square);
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
        p.update(&[terrorist.clone()], 5.99, true, 2.0, &|_| Some(62.0), &|_, _, _| None, &square);
        assert!(p.pools.is_empty());
        p.update(&[terrorist], 6.0, true, 2.0, &|_| Some(62.0), &|_, _, _| None, &square);
        assert_eq!(p.pools.len(), 1);
        assert_eq!(p.pools[0].born, 6.0);
        // A hostage falls at its motion's own pace: the pool starts at 7 s, as before
        let mut p = Pools::default();
        p.update(&[dead(5.0)], 6.9, true, 2.0, &|_| Some(62.0), &|_, _, _| None, &square);
        assert!(p.pools.is_empty());
        p.update(&[dead(5.0)], 7.0, true, 2.0, &|_| Some(62.0), &|_, _, _| None, &square);
        assert_eq!(p.pools.len(), 1);
    }

    #[test]
    fn no_gore_no_pool_and_bodies_down_before_play_stay_clean() {
        let mut p = Pools::default();
        p.update(&[dead(0.0)], 50.0, false, 1.0, &|_| Some(10.0), &|_, _, _| None, &square);
        assert!(p.pools.is_empty());
        p.update(&[dead(-1000.0)], 50.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None, &square);
        assert!(p.pools.is_empty());
    }

    #[test]
    fn a_body_that_fell_with_gore_off_stays_clean_when_gore_comes_on() {
        let mut p = Pools::default();
        let npcs = [dead(1.0)];
        p.update(&npcs, 20.0, false, 1.0, &|_| Some(10.0), &|_, _, _| None, &square);
        p.update(&npcs, 21.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None, &square);
        assert!(p.pools.is_empty());
    }

    #[test]
    fn an_unknown_motion_lays_no_pool_and_a_revived_body_starts_over() {
        let mut p = Pools::default();
        let mut npcs = [dead(1.0)];
        p.update(&npcs, 20.0, true, 1.0, &|_| None, &|_, _, _| None, &square);
        assert!(p.pools.is_empty());
        p.update(&npcs, 21.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None, &square);
        assert!(p.pools.is_empty(), "decided once");
        // A restart: alive again, then it falls once more
        npcs[0].health.state = NpcState::Idle;
        p.update(&npcs, 22.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None, &square);
        npcs[0].health.state = NpcState::Dead { motion: "x", start: 23.0 };
        p.update(&npcs, 30.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None, &square);
        assert_eq!(p.pools.len(), 1);
        // Another number of characters: nothing is kept
        p.update(&[], 31.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None, &square);
        assert!(p.pools.is_empty());
    }

    #[test]
    fn pools_are_not_shown_with_gore_off() {
        let mut p = Pools::default();
        p.update(&[dead(1.0)], 20.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None, &square);
        assert_eq!(p.shown(true).len(), 1);
        assert!(p.shown(false).is_empty());
    }

    #[test]
    fn a_pool_grows_from_nothing_to_its_full_size() {
        let pool = Pool { pos: [0.0; 3], radius: 25.0, born: 10.0, npc: 0, pieces: Vec::new() };
        assert_eq!(pool.half_side(9.0), 0.0);
        assert_eq!(pool.half_side(100.0), 25.0);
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
        p.update(&[n], 20.0, true, 1.0, &|_| Some(10.0), &at_100_200, &square);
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
            p.update(&[n], 20.0, true, 1.0, &|_| Some(10.0), &at_100_200, &square);
            assert_eq!(p.pools.len(), count, "zone {z}");
        }
    }

    #[test]
    fn a_body_with_no_zone_lays_no_pool() {
        let mut n = dead(1.0);
        n.health.zone = 0;
        let mut p = Pools::default();
        p.update(&[n], 20.0, true, 1.0, &|_| Some(10.0), &at_100_200, &square);
        assert!(p.pools.is_empty());
    }

    fn flat(x0: f32, x1: f32, z0: f32, z1: f32, y: f32) -> Vec<[V3; 3]> {
        vec![[[x0, y, z0], [x1, y, z1], [x1, y, z0]], [[x0, y, z0], [x0, y, z1], [x1, y, z1]]]
    }

    /// The box round every corner of the pieces
    fn bounds(pieces: &[Piece]) -> (V3, V3) {
        let all = || pieces.iter().flatten();
        (std::array::from_fn(|k| all().map(|p| p[k]).fold(f32::MAX, f32::min)), std::array::from_fn(|k| all().map(|p| p[k]).fold(f32::MIN, f32::max)))
    }

    /// The pieces' area seen from above
    fn area(pieces: &[Piece]) -> f32 {
        pieces.iter().map(|p| (0..p.len()).map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a[0] * b[2] - b[0] * a[2]
        }).sum::<f32>().abs() / 2.0).sum()
    }

    fn doorway(room: u32, opposite_room: u32, x: f32) -> Portal {
        let coordinates = [[x, 0.0, -50.0], [x, 100.0, -50.0], [x, 100.0, 50.0], [x, 0.0, 50.0]].map(|[x, y, z]| crate::map::Vertex { x, y, z }).to_vec();
        Portal { id: 0, name: String::new(), coordinates, room, opposite_room }
    }

    #[test]
    fn on_a_flat_floor_the_pool_is_its_square() {
        let got = lay([10.0, 3.0, 20.0], 30.0, 1, &[], &|_| flat(-500.0, 500.0, -500.0, 500.0, 0.0));
        assert_eq!(bounds(&got), ([-20.0, 0.0, -10.0], [40.0, 0.0, 50.0]));
        assert!((area(&got) - 3600.0).abs() < 0.01, "{got:?}");
    }

    #[test]
    fn a_small_part_of_a_floor_far_from_the_middle_is_kept() {
        let at = 32768.0;
        let face = [[at, 0.0, at], [at + 7.0, 0.0, at], [at, 0.0, at + 7.0]];
        assert_eq!(lay([at, 3.0, at], 30.0, 1, &[], &|_| vec![face]).len(), 1);
    }

    #[test]
    fn across_a_step_the_pool_lies_at_both_heights() {
        let faces = |_| [flat(-500.0, 0.0, -500.0, 500.0, 0.0), flat(0.0, 500.0, -500.0, 500.0, -20.0)].concat();
        let got = lay([0.0; 3], 30.0, 1, &[], &faces);
        assert!((area(&got) - 3600.0).abs() < 0.01, "{got:?}");
        for p in &got {
            let right = p.iter().any(|c| c[0] > 0.01);
            assert!(p.iter().all(|c| c[1] == if right { -20.0 } else { 0.0 }), "{p:?}");
        }
        assert!(got.iter().any(|p| p[0][1] == 0.0) && got.iter().any(|p| p[0][1] == -20.0), "{got:?}");
    }

    #[test]
    fn nothing_hangs_over_a_ledge_and_with_no_floor_in_reach_there_is_no_pool() {
        let faces = |_| [flat(-500.0, 0.0, -500.0, 500.0, 0.0), flat(0.0, 500.0, -500.0, 500.0, -100.0)].concat();
        let got = lay([0.0; 3], 30.0, 1, &[], &faces);
        assert!((area(&got) - 1800.0).abs() < 0.01 && bounds(&got).1[0] == 0.0, "{got:?}");
        assert!(lay([0.0; 3], 30.0, 1, &[], &|_| flat(-500.0, 500.0, -500.0, 500.0, -100.0)).is_empty());
        let mut p = Pools::default();
        p.update(&[dead(1.0)], 20.0, true, 1.0, &|_| Some(10.0), &|_, _, _| None, &|_, _| Vec::new());
        assert!(p.pools.is_empty());
    }

    #[test]
    fn the_pool_goes_through_a_doorway_onto_the_next_rooms_floor_and_not_through_a_wall() {
        // Room 2 lies past x = 0, 40 under: out of the own room's reach, within the next room's
        let faces = |room: u32| if room == 1 { flat(-500.0, 0.0, -500.0, 500.0, 0.0) } else { flat(0.0, 500.0, -500.0, 500.0, -40.0) };
        let through = lay([-10.0, 0.0, 0.0], 30.0, 1, &[doorway(2, 1, 0.0)], &faces);
        assert!((area(&through) - 3600.0).abs() < 0.01 && bounds(&through).0[1] == -40.0, "{through:?}");
        let walled = lay([-10.0, 0.0, 0.0], 30.0, 1, &[doorway(3, 4, 0.0)], &faces);
        assert_eq!(bounds(&walled).1[0], 0.0, "{walled:?}");
        // A doorway the square does not touch
        let mut far = doorway(1, 2, 0.0);
        far.coordinates.iter_mut().for_each(|c| c.z += 500.0);
        assert_eq!(bounds(&lay([-10.0, 0.0, 0.0], 30.0, 1, &[far], &faces)).1[0], 0.0);
    }

    #[test]
    fn half_grown_the_picture_covers_half_the_side_on_every_piece() {
        let pool = Pool { pos: [0.0; 3], radius: 20.0, born: 10.0, npc: 0, pieces: Vec::new() };
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5;
        // At 12.5 s the half side is 10
        assert!(near(pool.uv([10.0, 0.0, 10.0], 12.5), [1.0, 1.0]) && near(pool.uv([-10.0, -20.0, -10.0], 12.5), [0.0, 0.0]));
        assert!(near(pool.uv([20.0, 0.0, 0.0], 12.5), [1.5, 0.5]), "past the picture");
        assert!(near(pool.uv([20.0, 0.0, 0.0], 99.0), [1.0, 0.5]), "full size");
    }
}
