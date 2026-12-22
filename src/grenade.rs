//! Thrown grenades: how they fly and bounce, and how far a blast reaches.
//!
//! Units are map units, about a centimeter each. What a blast does comes from the game's own
//! explosion model (`ecm`); the throw, the bounce and the fuse are ours: the original does not
//! give them.

use crate::collision::CollisionWorld;

type V3 = [f32; 3];

fn add(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn mul(a: V3, s: f32) -> V3 { [a[0] * s, a[1] * s, a[2] * s] }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn len(a: V3) -> f32 { dot(a, a).sqrt() }

pub const GRAVITY: f32 = 980.0;
/// Half the grenade's width: how close it gets to a surface before it bounces
pub const RADIUS: f32 = 5.0;
/// How far above a thrown grenade's position (the centre of its sphere) the original plays its
/// blast's sound: the frag and flash detonate adds 5.0 to the position's up axis
pub const BLAST_SOUND_ABOVE: f32 = 5.0;
/// Seconds from the pin to the blast, when the kind is not known
pub const FUSE: f32 = 3.0;
/// The original's fuses: the throw puts 3.0 for a flashbang and 4.0 for a frag grenade
/// (and a launcher's round) in the thrown object's counter, and the object update
/// takes each tick's time off it until it runs out
pub const FLASH_FUSE: f32 = 3.0;
pub const FRAG_FUSE: f32 = 4.0;

/// The fuse of a grenade of `def` (the frag grenade when no kit says): a flashbang's or a frag's.
/// A smoke grenade keeps ours (`FUSE`): the original's smoke counter is 100 s and its cloud comes
/// of something else.
pub fn fuse_of(def: Option<&crate::equipment::GrenadeDef>) -> f32 {
    match def {
        Some(d) if d.class == crate::equipment::Class::Flashbang => FLASH_FUSE,
        Some(d) if d.is_smoke() => FUSE,
        _ => FRAG_FUSE,
    }
}
/// The throw's power rises this much a second while it is held, up to 1 (the original's, from its
/// action code: 0.6 a second, so 1.67 s to full)
pub const POWER_RATE: f32 = 0.6;
/// Holding the throw this long makes it as hard as it goes
pub const CHARGE_SECONDS: f32 = 1.0 / POWER_RATE;
/// The launch speeds at no power and at full power, in map units a second (the original's 750 and
/// 1980, in the world's centimetres)
const SLOWEST_THROW: f32 = 750.0;
const FASTEST_THROW: f32 = 1980.0;
/// Speed kept along the surface's normal, and across it, at each bounce
const BOUNCINESS: f32 = 0.38;
const GRIP: f32 = 0.72;

/// Glass this near a blast breaks
pub const GLASS_REACH: f32 = 800.0;
/// The player feels a blast this far away: shaken and deafened
pub const SHAKE_REACH: f32 = 1500.0;

/// How a blast's reach is measured: the explosion model (`ecm`) is in meters, the map in units
/// of about a centimeter
pub const UNITS_PER_METER: f32 = 100.0;
/// Heights above a character's feet at which a blast tries them: the original samples a
/// character at three points, each a roll of its own (the abdomen, the chest and the head)
pub const SAMPLES: [f32; 3] = [50.0, 100.0, 160.0];
/// The field of view, in degrees, that a flash judges whoever sees it by: their own view, which is
/// the game's normal view angle (1.8 radians) unless a scope narrows it. Our sim keeps no one's
/// zoom, so everyone has the normal view. Within half of it, someone looks at the flash.
pub fn view_angle() -> f32 {
    crate::sim::terrorist::NORMAL_VIEW
}

/// Seconds a player is blinded by the strong level of a flashbang (ours: the original's
/// durations are drawn from constants whose unit is not known), and a terrorist stunned
pub const BLIND_SECONDS: f32 = 6.0;
pub const STUN_SECONDS: f32 = 8.0;
/// The weak level lasts half as long: the original's weak draws are half the strong ones
pub const WEAK_SHARE: f32 = 0.5;

/// Seconds a flash of this level blinds a player and rings in their ears
pub fn blind_seconds(level: crate::ecm::Flash) -> f32 {
    use crate::ecm::Flash;
    match level {
        Flash::None => 0.0,
        Flash::Weak => BLIND_SECONDS * WEAK_SHARE,
        Flash::Strong => BLIND_SECONDS,
    }
}

/// Seconds a terrorist is stunned by a flash of this level
pub fn stun_seconds(level: crate::ecm::Flash) -> f32 {
    use crate::ecm::Flash;
    match level {
        Flash::None => 0.0,
        Flash::Weak => STUN_SECONDS * WEAK_SHARE,
        Flash::Strong => STUN_SECONDS,
    }
}

/// The flash level the stun chart's state amounts to (a stunned person is as one hit by the
/// weak flash, a dazed or wounded one as by the strong)
pub fn flash_of(stun: crate::ecm::Stun) -> crate::ecm::Flash {
    use crate::ecm::{Flash, Stun};
    match stun {
        Stun::Nothing => Flash::None,
        Stun::Stunned => Flash::Weak,
        Stun::Dazed | Stun::Wounded => Flash::Strong,
    }
}

/// Whether someone at `from` facing `yaw` degrees (0 faces +z, 90 faces +x: a character's yaw; a
/// player's look is the other way about, so it is handed in negated), with a field of view `view`
/// degrees wide, looks within half of it of the point `to`, flat across the floor (whether the
/// original also counts how far up or down it is, is not known)
pub fn looks_toward(yaw: f32, view: f32, from: V3, to: V3) -> bool {
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    if dx * dx + dz * dz < 1.0 {
        return true;
    }
    let facing = [yaw.to_radians().sin(), yaw.to_radians().cos()];
    let along = (dx * facing[0] + dz * facing[1]) / (dx * dx + dz * dz).sqrt();
    along >= (view / 2.0).to_radians().cos()
}

/// A smoke grenade's cloud (the option `smoke_cloud`; the original has none): about 6 m across,
/// for about 30 s
pub const SMOKE_RADIUS: f32 = 300.0;
pub const SMOKE_SECONDS: f32 = 30.0;
/// A smoke grenade (with the cloud on) whose fuse has run out waits this long to land before it
/// smokes wherever it is
pub const SMOKE_LAND_WAIT: f32 = 5.0;
/// Its middle sits this high above where the canister lies
pub const SMOKE_LIFT: f32 = 80.0;
/// It swells to its full size over this long
pub const SMOKE_SWELL: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmokeCloud {
    pub pos: V3,
    pub born: f32,
}

impl SmokeCloud {
    /// How wide it is `now`, none once it has thinned away
    pub fn radius(&self, now: f32) -> f32 {
        let age = now - self.born;
        if !(0.0..SMOKE_SECONDS).contains(&age) {
            return 0.0;
        }
        SMOKE_RADIUS * (age / SMOKE_SWELL).min(1.0)
    }

    /// How far along the line from `a` to `b` it first stops sight, if it does: nothing is seen
    /// through it, nor out of it
    pub fn stops(&self, now: f32, a: V3, b: V3) -> Option<f32> {
        let r = self.radius(now);
        if r <= 0.0 {
            return None;
        }
        let d = sub(b, a);
        let length = len(d);
        if length < 1e-3 {
            return None;
        }
        let dir = mul(d, 1.0 / length);
        let m = sub(a, self.pos);
        let (half, c) = (dot(m, dir), dot(m, m) - r * r);
        let disc = half * half - c;
        if disc < 0.0 {
            return None;
        }
        let (enter, leave) = (-half - disc.sqrt(), -half + disc.sqrt());
        (leave >= 0.0 && enter <= length).then_some(enter.max(0.0))
    }
}

/// How far along the line from `a` to `b` sight goes before a cloud in `clouds` stops it
pub fn smoke_reach(clouds: &[SmokeCloud], now: f32, a: V3, b: V3) -> Option<f32> {
    clouds.iter().filter_map(|c| c.stops(now, a, b)).min_by(f32::total_cmp)
}

/// How hard the player is shaken `distance` from a blast (0..1), more when nothing is in the way
pub fn shake(distance: f32, in_the_open: bool) -> f32 {
    let near = (1.0 - distance / SHAKE_REACH).clamp(0.0, 1.0);
    near * near * if in_the_open { 1.0 } else { 0.45 }
}

/// How hard a thrown grenade leaves the hand after holding the throw for `charge` (0..1)
pub fn throw_speed(charge: f32) -> f32 {
    SLOWEST_THROW + (FASTEST_THROW - SLOWEST_THROW) * charge.clamp(0.0, 1.0)
}

/// Whether nothing between `from` and `to` stops a blast: walls do, but not a chain fence or a
/// door (see `CollisionWorld::blast_hit`)
pub fn clear_between(world: &CollisionWorld, from: V3, to: V3) -> bool {
    let d = sub(to, from);
    let dist = len(d);
    dist < 1.0 || world.blast_hit(from, mul(d, 1.0 / dist), dist).is_none_or(|hit| hit.dist > dist - 6.0)
}

/// A surface the grenade struck
#[derive(Clone, Copy, Debug)]
pub struct Bounce {
    pub point: V3,
    pub normal: V3,
    pub material: Option<usize>,
    /// How fast it was going into the surface
    pub speed: f32,
    /// Its velocity just before it struck
    pub incoming: V3,
    /// The unbroken pane it struck, as the level lists them, when `fly` stopped there to break it
    pub pane: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Grenade {
    pub pos: V3,
    pub vel: V3,
    /// Seconds until it goes off
    pub fuse: f32,
    /// How far it has turned in the air, in degrees
    pub spin: f32,
    pub at_rest: bool,
}

impl Grenade {
    /// A grenade leaving the hand at `from` along unit `dir`, as hard as `charge` (0..1) says,
    /// carrying the thrower's own `motion`
    pub fn thrown(from: V3, dir: V3, charge: f32, motion: V3) -> Grenade {
        Grenade { pos: from, vel: add(mul(dir, throw_speed(charge)), motion), fuse: FUSE, spin: 0.0, at_rest: false }
    }

    /// The same grenade with `fuse` seconds to burn
    pub fn with_fuse(mut self, fuse: f32) -> Grenade {
        self.fuse = fuse;
        self
    }

    pub fn goes_off(&self) -> bool {
        self.fuse <= 0.0
    }

    /// Put at `pos` by a surface that moved into it (a door's leaf), the surface facing it along
    /// unit `normal` and moving at `surface` units a second: it bounces off it as off the level,
    /// keeping the same shares of its speed along and across it, relative to the surface, and it
    /// is no longer at rest
    pub fn pushed(&mut self, pos: V3, normal: V3, surface: V3) {
        self.pos = pos;
        let relative = sub(self.vel, surface);
        let into = -dot(relative, normal);
        if into > 0.0 {
            let along = add(relative, mul(normal, into));
            self.vel = add(add(mul(along, GRIP), mul(normal, into * BOUNCINESS)), surface);
        }
        self.at_rest = false;
    }

    /// Fly for `dt` seconds, bouncing off whatever it meets. Returns each bounce.
    pub fn update(&mut self, dt: f32, world: &CollisionWorld) -> Vec<Bounce> {
        self.fuse -= dt;
        if self.at_rest {
            return Vec::new();
        }
        self.spin += len(self.vel) * dt * 2.0;
        self.fly(dt, world, false).0
    }

    /// Fly for `dt` seconds, bouncing off whatever it meets, as `update` does but with the fuse
    /// and the spin left alone. With `to_glass` it stops where it first strikes an unbroken pane
    /// hard enough to bounce off it, there to break it: that strike is the last bounce (its `pane`
    /// set), and the seconds it has still to fly come with the bounces (0 once it flew them all).
    pub fn fly(&mut self, dt: f32, world: &CollisionWorld, to_glass: bool) -> (Vec<Bounce>, f32) {
        let mut bounces = Vec::new();
        let mut left = dt;
        while left > 0.0 {
            // Small steps, so a fast throw cannot pass through a thin wall
            let h = left.min(1.0 / 120.0);
            left -= h;
            self.vel[1] -= GRAVITY * h;
            let step = mul(self.vel, h);
            let travel = len(step);
            if travel < 1e-4 {
                continue;
            }
            let dir = mul(step, 1.0 / travel);
            // Not stopped by the faces grenades pass, such as a railing
            let Some(hit) = world.grenade_hit(self.pos, dir, travel + RADIUS) else {
                self.pos = add(self.pos, step);
                continue;
            };
            let from = self.pos;
            let moved = (hit.dist - RADIUS).clamp(0.0, travel);
            self.pos = add(self.pos, mul(dir, moved));
            let incoming = self.vel;
            let into = -dot(self.vel, hit.normal);
            if to_glass && hit.pane.is_some() && into > 60.0 {
                // Where it struck the pane, and the part of this step it has not flown
                bounces.push(Bounce { point: add(from, mul(dir, hit.dist)), normal: hit.normal, material: hit.material, speed: into, incoming, pane: hit.pane });
                return (bounces, left + h * (1.0 - moved / travel));
            }
            if into > 0.0 {
                let along = add(self.vel, mul(hit.normal, into));
                self.vel = add(mul(along, GRIP), mul(hit.normal, into * BOUNCINESS));
                if into > 60.0 {
                    bounces.push(Bounce { point: add(self.pos, mul(dir, RADIUS)), normal: hit.normal, material: hit.material, speed: into, incoming, pane: None });
                }
            }
            // Lying on something level: it stays
            if hit.normal[1] > 0.7 && len(self.vel) < 45.0 {
                self.vel = [0.0; 3];
                self.at_rest = true;
                break;
            }
        }
        (bounces, 0.0)
    }
}

/// The squared distance from `p` to the nearest point of a doorway's opening, the polygon `poly`
/// (corners in drawing order, flat): the rooms a flash reaches through a doorway go by it
pub fn doorway_distance_sq(poly: &[V3], p: V3) -> f32 {
    let mut best = f32::MAX;
    for i in 1..poly.len().saturating_sub(1) {
        let q = nearest_on_triangle(poly[0], poly[i], poly[i + 1], p);
        let d = sub(p, q);
        best = best.min(dot(d, d));
    }
    if poly.len() < 3 {
        for &c in poly {
            let d = sub(p, c);
            best = best.min(dot(d, d));
        }
    }
    best
}

/// The point of the triangle `a`, `b`, `c` nearest `p`
fn nearest_on_triangle(a: V3, b: V3, c: V3, p: V3) -> V3 {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return add(a, mul(ab, d1 / (d1 - d3)));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return add(a, mul(ac, d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return add(b, mul(sub(c, b), w));
    }
    let denom = 1.0 / (va + vb + vc);
    add(a, add(mul(ab, vb * denom), mul(ac, vc * denom)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doorways_nearest_point_is_in_its_opening_or_at_its_edge() {
        // A doorway 100 wide and 200 high in the plane x = 0
        let door = [[0.0, 0.0, 0.0], [0.0, 0.0, 100.0], [0.0, 200.0, 100.0], [0.0, 200.0, 0.0]];
        // Level with the opening, 300 off: straight across
        assert!((doorway_distance_sq(&door, [300.0, 100.0, 50.0]) - 90000.0).abs() < 1e-2);
        // Off to the side of it: to its edge
        assert!((doorway_distance_sq(&door, [0.0, 100.0, 400.0]) - 90000.0).abs() < 1e-2);
        // Beside and past the corner
        assert!((doorway_distance_sq(&door, [300.0, 100.0, 500.0]) - (90000.0 + 160000.0)).abs() < 1e-1);
    }

    #[test]
    fn the_power_rises_by_the_originals_rate_and_the_speed_follows_its_curve() {
        // 0.6 a second, full in 1.67 s
        assert!((CHARGE_SECONDS - 1.0 / 0.6).abs() < 1e-6);
        let power = |held: f32| (held * POWER_RATE).clamp(0.0, 1.0);
        assert!((power(1.0) - 0.6).abs() < 1e-6 && power(2.0) == 1.0);
        // 750 at none, 1980 at full, a straight line between
        assert_eq!((throw_speed(0.0), throw_speed(1.0)), (750.0, 1980.0));
        assert!((throw_speed(0.5) - 1365.0).abs() < 1e-3);
        assert!((throw_speed(0.6) - (750.0 + 1230.0 * 0.6)).abs() < 1e-3);
        assert_eq!(throw_speed(3.0), 1980.0);
    }

    #[test]
    fn a_harder_throw_goes_faster() {
        assert!(throw_speed(1.0) > throw_speed(0.5) && throw_speed(0.5) > throw_speed(0.0));
        assert_eq!(throw_speed(5.0), throw_speed(1.0));
    }

    #[test]
    fn the_weak_flash_lasts_half_as_long_as_the_strong_and_none_not_at_all() {
        use crate::ecm::Flash;
        assert_eq!(blind_seconds(Flash::Strong), BLIND_SECONDS);
        assert_eq!(blind_seconds(Flash::Weak), BLIND_SECONDS / 2.0);
        assert_eq!((blind_seconds(Flash::None), stun_seconds(Flash::None)), (0.0, 0.0));
        assert!(stun_seconds(Flash::Strong) > stun_seconds(Flash::Weak));
    }

    #[test]
    fn someone_looks_toward_what_is_within_half_the_field_of_view_of_where_they_face() {
        // The normal view is 1.8 radians across: half of it either side
        assert!((view_angle().to_radians() - 1.8).abs() < 1e-5);
        assert!(looks_toward(0.0, view_angle(), [0.0; 3], [-0.77 * 500.0, 0.0, 0.64 * 500.0]), "50 degrees off");
        assert!(!looks_toward(0.0, view_angle(), [0.0; 3], [-0.83 * 500.0, 0.0, 0.56 * 500.0]), "56 degrees off");
        // A view 90 wide, for these:
        // Facing +z: a point ahead, a little off, to the side and behind
        assert!(looks_toward(0.0, 90.0, [0.0; 3], [0.0, 0.0, 500.0]));
        assert!(looks_toward(0.0, 90.0, [0.0; 3], [300.0, 0.0, 400.0]));
        assert!(!looks_toward(0.0, 90.0, [0.0; 3], [500.0, 0.0, 100.0]));
        assert!(!looks_toward(0.0, 90.0, [0.0; 3], [0.0, 0.0, -500.0]));
        // Facing +x (yaw 90) it is the other way about
        assert!(looks_toward(90.0, 90.0, [0.0; 3], [500.0, 0.0, 0.0]));
        assert!(!looks_toward(90.0, 90.0, [0.0; 3], [0.0, 0.0, 500.0]));
    }

    #[test]
    fn a_cloud_swells_then_stops_sight_through_it_until_it_thins_away() {
        let cloud = SmokeCloud { pos: [0.0, 100.0, 0.0], born: 10.0 };
        assert_eq!(cloud.radius(9.0), 0.0);
        assert!(cloud.radius(10.5) > 0.0 && cloud.radius(10.5) < SMOKE_RADIUS);
        assert_eq!(cloud.radius(13.0), SMOKE_RADIUS);
        assert_eq!(cloud.radius(10.0 + SMOKE_SECONDS), 0.0);
        let (a, b) = ([-1000.0, 100.0, 0.0], [1000.0, 100.0, 0.0]);
        // A line through it is stopped where it enters; one beside it, or short of it, is not
        let hit = cloud.stops(13.0, a, b).unwrap();
        assert!((hit - 700.0).abs() < 1.0, "{hit}");
        assert!(cloud.stops(13.0, [-1000.0, 100.0, 500.0], [1000.0, 100.0, 500.0]).is_none());
        assert!(cloud.stops(13.0, a, [-500.0, 100.0, 0.0]).is_none());
        // From inside it nothing is seen
        assert_eq!(cloud.stops(13.0, [0.0, 100.0, 0.0], [900.0, 100.0, 0.0]), Some(0.0));
        assert!(cloud.stops(10.0 + SMOKE_SECONDS, a, b).is_none());
        // Of two in the way, the nearer stops it
        let nearer = SmokeCloud { pos: [-500.0, 100.0, 0.0], born: 0.0 };
        assert!((smoke_reach(&[cloud, nearer], 13.0, a, b).unwrap() - 200.0).abs() < 1.0);
    }

    #[test]
    fn a_wall_softens_the_shake() {
        assert!(shake(200.0, true) > shake(200.0, false));
        assert!(shake(200.0, true) > shake(900.0, true));
        assert_eq!(shake(SHAKE_REACH, true), 0.0);
    }

    #[test]
    fn the_fuses_are_the_originals_a_flashbang_three_seconds_a_frag_four() {
        use crate::equipment::GrenadeDef;
        assert_eq!(fuse_of(Some(&GrenadeDef::flashbang())), 3.0);
        assert_eq!(fuse_of(Some(&GrenadeDef::frag())), 4.0);
        assert_eq!(fuse_of(None), 4.0, "the frag grenade when no kit says");
        assert_eq!(fuse_of(Some(&GrenadeDef::smoke())), FUSE);
        let g = Grenade::thrown([0.0; 3], [0.0, 0.0, 1.0], 0.5, [0.0; 3]).with_fuse(FRAG_FUSE);
        assert_eq!(g.fuse, 4.0);
    }

    #[test]
    fn the_fuse_burns_down_even_at_rest() {
        let mut g = Grenade::thrown([0.0; 3], [0.0, 0.0, 1.0], 0.5, [0.0; 3]);
        g.at_rest = true;
        let world = CollisionWorld::flat_floor(-100000.0, 1000.0);
        g.update(FUSE - 0.1, &world);
        assert!(!g.goes_off());
        g.update(0.2, &world);
        assert!(g.goes_off());
    }

    // Dropped onto a floor it bounces a little, then lies still and stays above the floor
    #[test]
    fn a_dropped_grenade_comes_to_rest_on_the_floor() {
        let world = CollisionWorld::flat_floor(0.0, 1000.0);
        let mut g = Grenade::thrown([0.0, 120.0, 0.0], [0.0, 0.0, 0.0], 0.0, [0.0; 3]);
        g.vel = [0.0; 3];
        let mut bounces = 0;
        for _ in 0..600 {
            bounces += g.update(1.0 / 60.0, &world).len();
        }
        assert!(g.at_rest, "{:?}", g.pos);
        assert!((g.pos[1] - RADIUS).abs() < 1.5, "{:?}", g.pos);
        assert!(bounces >= 1 && bounces < 6, "{bounces}");
    }

    #[test]
    fn a_thrown_grenade_falls() {
        let mut g = Grenade::thrown([0.0, 100.0, 0.0], [0.0, 0.0, 1.0], 0.5, [0.0; 3]);
        let world = CollisionWorld::flat_floor(-100000.0, 1000.0);
        g.update(0.5, &world);
        assert!(g.pos[2] > 100.0 && g.pos[1] < 100.0, "{:?}", g.pos);
    }
}
