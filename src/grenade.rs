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

/// Where the blast of a frag or flash lying at `at` starts: as far above it as its sound
pub fn blast_origin(at: [f32; 3]) -> [f32; 3] {
    [at[0], at[1] + BLAST_SOUND_ABOVE, at[2]]
}

/// Seconds from the pin to the blast, when the kind is not known
pub const FUSE: f32 = 3.0;
/// The original's fuses: the throw puts 3.0 for a flashbang and 4.0 for a frag grenade
/// (and a launcher's round) in the thrown object's counter, and the object update
/// takes each tick's time off it until it runs out
pub const FLASH_FUSE: f32 = 3.0;
pub const FRAG_FUSE: f32 = 4.0;

/// The fuse of a grenade of `def` (the frag grenade when no kit says): a flashbang's or a frag's.
/// A smoke grenade goes by `FUSE`, which says only when the game takes it away: its cloud starts a second
/// after the throw on its own timer.
pub fn fuse_of(def: Option<&crate::equipment::GrenadeDef>) -> f32 {
    match def {
        Some(d) if d.class == crate::equipment::Class::Flashbang => FLASH_FUSE,
        Some(d) if d.is_smoke() => FUSE,
        _ => FRAG_FUSE,
    }
}
/// Seconds from the throw to the original's blast, flash or smoke cloud (`Sim::blast_rules`), in the air or at rest
pub const ORIGINAL_FRAG_FUSE: f32 = 2.0;
pub const ORIGINAL_FLASH_FUSE: f32 = 1.0;
pub const ORIGINAL_SMOKE_FUSE: f32 = 1.0;

/// The fuse of a grenade of `def` (the frag grenade when no kit says) as the original times it
pub fn original_fuse_of(def: Option<&crate::equipment::GrenadeDef>) -> f32 {
    match def {
        Some(d) if d.class == crate::equipment::Class::Flashbang => ORIGINAL_FLASH_FUSE,
        Some(d) if d.is_smoke() => ORIGINAL_SMOKE_FUSE,
        _ => ORIGINAL_FRAG_FUSE,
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

/// The original's flight and bounce (`Grenade::fly_original`): the share of its speed the air takes a second
const AIR_DRAG: f32 = 0.5;
/// A crouched man's throw, against a standing one's
const CROUCHED_THROW: f32 = 0.6;
/// The widest a bounce is turned at random: the tangent of the cone's half angle
pub const BOUNCE_CONE: f32 = 0.5236;
/// A bounce leaves with the speed it came at, times its angle from the surface's normal (radians), times these two
const BOUNCE_BY_ANGLE: f32 = 1.5710919;
const BOUNCE_KEEPS: f32 = 0.25;
/// Where a bounce puts it, out along the normal
const BOUNCE_OUT: f32 = 2.5;
/// Off a face of the level, slower than this (the speed squared) it lies still
const REST_SPEED_SQ: f32 = 200.0;
/// A grenade skips the men in its way for this long after it leaves the hand
pub const MEN_SKIPPED: f32 = 0.1;
/// From this speed a pane takes this share of the speed squared, and gives way where it is more than it resists
const PANE_SPEED: f32 = 900.0;
const PANE_SHARE: f32 = 0.0001;
/// The damage a pane takes from it, which counts toward its breaking (`glass::strike_count`)
pub const PANE_HIT: u32 = 2;

/// A launcher's round that struck something before it was armed is taken away this long after, in seconds
pub const DUD_SECONDS: f32 = 2.0;
/// How fast a launcher's round turns over on its way, in radians a second
pub const ROUND_SPIN: f32 = 1.57;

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

/// What a smoke grenade's cloud hides with the option `smoke_cloud`: about 6 m across, for about 30 s.
/// With the option off the cloud is only drawn.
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
    /// Which cloud it is (`Event::Smoke`), for the canister it goes with
    pub seed: u64,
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

/// What an original flight carries from one tick to the next, and asks of its caller
pub struct Flight<'a> {
    /// It struck something and has found nothing to strike since: no gravity
    pub rolling: &'a mut bool,
    /// Whether the pane (as the level lists them) gives way to a grenade striking it at this speed
    pub gives: &'a dyn Fn(usize, f32) -> bool,
    /// Whether it stays where it first strikes anything, for the rest of its flight
    pub stops: bool,
    /// Whether it struck anything
    pub touched: bool,
    /// What of a man a step from a point along a unit direction, so far, strikes: how far, and the face's normal
    pub men: &'a dyn Fn(V3, V3, f32) -> Option<(f32, V3)>,
    /// The sim's stream, for the random turn of a bounce; none where it is only worked out ahead
    pub rng: Option<&'a mut u64>,
    /// With no stream, each bounce is turned this far off its middle (the angle) toward this side (round the way): for
    /// a flight worked out ahead at its worst
    pub turn: Option<(f32, f32)>,
}

/// Whether a pane of `kind` gives way to a grenade striking it at `speed`, which goes on through it: ordinary glass alone
pub fn glass_gives(kind: crate::glass::Kind, speed: f32) -> bool {
    kind == crate::glass::Kind::Standard && strikes_glass(speed) && speed * speed * PANE_SHARE > kind.resistance()
}

/// Whether a grenade at `speed` strikes a pane hard enough for the pane to take a hit
pub fn strikes_glass(speed: f32) -> bool {
    speed >= PANE_SPEED
}

/// The share of its speed a grenade keeps past a pane it broke, going on along unit `way` from a pane whose `normal`
/// faces it: by the same angle as a bounce. The original's share is over the whole speed for a square throw, which
/// would leave the pane faster than it came; it is held to the speed it came at.
pub fn share_past_pane(way: V3, normal: V3) -> f32 {
    (angle_share(way, normal)).min(1.0)
}

/// What a contact makes of the speed: the angle from the surface's `normal`, times its two factors
fn angle_share(way: V3, normal: V3) -> f32 {
    dot(way, normal).clamp(-1.0, 1.0).acos() * BOUNCE_BY_ANGLE * BOUNCE_KEEPS
}

/// The unit vector `way` turned at random within the original's bounce cone, by two draws from `rng`
pub fn turned_at_random(way: V3, rng: &mut u64) -> V3 {
    let mut draw = || (crate::util::next_rng(rng) >> 40) as f32 / (1u64 << 24) as f32;
    let (radius, turn) = (draw() * BOUNCE_CONE, draw() * std::f32::consts::TAU);
    crate::sim::deflect(way, radius.atan(), turn)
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
    /// The unbroken pane it came back off
    pub off_pane: Option<usize>,
    /// A face of the level itself: no door, pane, object or man
    pub level: bool,
    /// It was rolling already when it struck
    pub rolled: bool,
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

    /// A grenade thrown by a man's hand as the original throws it, from `from` (his eye) along unit `dir`: nothing
    /// of the thrower's own motion, and less from a crouch
    pub fn by_hand(from: V3, dir: V3, charge: f32, crouched: bool) -> Grenade {
        let mut g = Grenade::thrown(from, dir, charge, [0.0; 3]);
        if crouched {
            g.vel = mul(g.vel, CROUCHED_THROW);
        }
        g
    }

    /// Fly for `dt` seconds as the original flies a thrown grenade, the fuse and the spin left alone: gravity and
    /// the air's drag, no gravity after a bounce until a step strikes nothing, and off the level, a door, a pane or
    /// a man the original's bounce. With `to_glass` it stops at a pane that gives way to it, as `fly` does.
    pub fn fly_original(&mut self, dt: f32, world: &CollisionWorld, to_glass: bool, flight: &mut Flight) -> (Vec<Bounce>, f32) {
        let mut bounces = Vec::new();
        let mut left = dt;
        while left > 0.0 && !self.at_rest {
            let h = left.min(1.0 / 120.0);
            left -= h;
            let drag = mul(self.vel, AIR_DRAG * h);
            if !*flight.rolling {
                self.vel[1] -= GRAVITY * h;
            }
            self.vel = sub(self.vel, drag);
            let step = mul(self.vel, h);
            let travel = len(step);
            if travel < 1e-4 {
                *flight.rolling = false;
                continue;
            }
            let dir = mul(step, 1.0 / travel);
            let level = world.grenade_hit(self.pos, dir, travel + RADIUS);
            let man = (flight.men)(self.pos, dir, travel + RADIUS).filter(|m| level.is_none_or(|l| m.0 < l.dist));
            let (dist, normal, material, pane, of_level) = match (man, level) {
                (Some((dist, normal)), _) => (dist, normal, None, None, false),
                (None, Some(l)) => (l.dist, l.normal, l.material, l.pane, l.pane.is_none() && l.door.is_none() && !l.object),
                (None, None) => {
                    self.pos = add(self.pos, step);
                    *flight.rolling = false;
                    continue;
                }
            };
            flight.touched = true;
            let rolled = *flight.rolling;
            let incoming = self.vel;
            let speed = len(incoming);
            let into = -dot(incoming, normal);
            let contact = add(self.pos, mul(dir, dist));
            if let Some(gi) = pane.filter(|&gi| to_glass && (flight.gives)(gi, speed)) {
                self.pos = add(self.pos, mul(dir, (dist - RADIUS).clamp(0.0, travel)));
                bounces.push(Bounce { point: contact, normal, material, speed: into, incoming, pane: Some(gi), off_pane: None, level: false, rolled });
                return (bounces, if flight.stops { 0.0 } else { left + h * (1.0 - dist / travel).clamp(0.0, 1.0) });
            }
            let mut way = mul(sub(incoming, mul(normal, 2.0 * dot(incoming, normal))), 1.0 / speed);
            if let Some(rng) = flight.rng.as_deref_mut() {
                way = turned_at_random(way, rng);
            } else if let Some((angle, round)) = flight.turn {
                way = crate::sim::deflect(way, angle, round);
            }
            self.vel = mul(way, speed * angle_share(way, normal));
            self.pos = add(contact, mul(normal, BOUNCE_OUT));
            *flight.rolling = true;
            if into > 60.0 || pane.is_some_and(|_| strikes_glass(speed)) {
                bounces.push(Bounce { point: contact, normal, material, speed: into, incoming, pane: None, off_pane: pane, level: of_level, rolled });
            }
            if flight.stops {
                return (bounces, 0.0);
            }
            if of_level && dot(self.vel, self.vel) < REST_SPEED_SQ {
                self.vel = [0.0; 3];
                self.at_rest = true;
            }
        }
        (bounces, 0.0)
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
                bounces.push(Bounce { point: add(from, mul(dir, hit.dist)), normal: hit.normal, material: hit.material, speed: into, incoming, pane: hit.pane, off_pane: None, level: false, rolled: false });
                return (bounces, left + h * (1.0 - moved / travel));
            }
            if into > 0.0 {
                let along = add(self.vel, mul(hit.normal, into));
                self.vel = add(mul(along, GRIP), mul(hit.normal, into * BOUNCINESS));
                if into > 60.0 {
                    bounces.push(Bounce { point: add(self.pos, mul(dir, RADIUS)), normal: hit.normal, material: hit.material, speed: into, incoming, pane: None, off_pane: None, level: true, rolled: false });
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
    doorway_nearest(poly, p).map_or(f32::MAX, |(_, d)| d)
}

/// The point of a doorway's opening, the polygon `poly`, nearest `p`, and its squared distance. None for no corners.
pub fn doorway_nearest(poly: &[V3], p: V3) -> Option<(V3, f32)> {
    let far = |q: V3| {
        let d = sub(p, q);
        (q, dot(d, d))
    };
    let nearer = |a: &(V3, f32), b: &(V3, f32)| a.1.total_cmp(&b.1);
    if poly.len() < 3 {
        return poly.iter().map(|&c| far(c)).min_by(nearer);
    }
    (1..poly.len() - 1).map(|i| far(nearest_on_triangle(poly[0], poly[i], poly[i + 1], p))).min_by(nearer)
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
        assert_eq!(doorway_nearest(&door, [300.0, 100.0, 50.0]).map(|(p, _)| p), Some([0.0, 100.0, 50.0]));
        assert_eq!(doorway_nearest(&[], [0.0; 3]), None);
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
        let cloud = SmokeCloud { seed: 1, pos: [0.0, 100.0, 0.0], born: 10.0 };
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
        let nearer = SmokeCloud { seed: 2, pos: [-500.0, 100.0, 0.0], born: 0.0 };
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

    /// Flies `g` for `steps` steps of the sim's flight (1/120 s each) the original's way
    fn fly_as_original(g: &mut Grenade, world: &CollisionWorld, steps: usize, rolling: &mut bool, mut rng: Option<&mut u64>) {
        for _ in 0..steps {
            let mut flight = Flight { rolling: &mut *rolling, gives: &|_, _| false, stops: false, touched: false, men: &|_, _, _| None, rng: rng.as_deref_mut(), turn: None };
            g.fly_original(1.0 / 120.0, world, false, &mut flight);
            if g.at_rest {
                break;
            }
        }
    }

    fn moving(pos: V3, vel: V3) -> Grenade {
        let mut g = Grenade::thrown(pos, [0.0, 0.0, 1.0], 0.0, [0.0; 3]);
        g.vel = vel;
        g
    }

    fn speed(g: &Grenade) -> f32 {
        len(g.vel)
    }

    #[test]
    fn the_air_takes_half_the_speed_a_second_from_a_thrown_grenade() {
        let world = CollisionWorld::flat_floor(-100000.0, 1000.0);
        let mut g = moving([0.0, 0.0, 0.0], [1000.0, 0.0, 0.0]);
        fly_as_original(&mut g, &world, 120, &mut false, None);
        assert!((g.vel[0] - 1000.0 * (1.0f32 - 0.5 / 120.0).powi(120)).abs() < 0.5, "{:?}", g.vel);
        assert!(g.vel[1] < -700.0 && g.vel[1] > -800.0, "gravity less the drag: {:?}", g.vel);
    }

    #[test]
    fn a_head_on_bounce_keeps_almost_nothing_and_lies_still_off_the_floor() {
        let world = CollisionWorld::flat_floor(0.0, 1000.0);
        let mut g = moving([0.0, 100.0, 0.0], [0.0, -500.0, 0.0]);
        fly_as_original(&mut g, &world, 120, &mut false, None);
        assert!(g.at_rest && g.vel == [0.0; 3], "{g:?}");
        assert!((g.pos[1] - 2.5).abs() < 0.01, "2.5 out along the normal: {:?}", g.pos);
    }

    #[test]
    fn a_grazing_bounce_keeps_about_six_tenths_of_the_speed() {
        let world = CollisionWorld::flat_floor(0.0, 100000.0);
        let mut g = moving([0.0, 0.05, 0.0], [1000.0, -10.0, 0.0]);
        let mut rolling = false;
        fly_as_original(&mut g, &world, 1, &mut rolling, None);
        assert!(rolling, "{g:?}");
        let kept = speed(&g) / 1000.0;
        assert!((0.60..0.62).contains(&kept), "{kept} {g:?}");
        assert!(g.vel[1] > 0.0);
        // Rolling: the next step takes nothing for gravity, the drag only, and ends it having struck nothing
        let up = g.vel[1];
        fly_as_original(&mut g, &world, 1, &mut rolling, None);
        assert!((g.vel[1] - up * (1.0 - 0.5 / 120.0)).abs() < 1e-3, "{up} {:?}", g.vel);
        assert!(!rolling);
    }

    #[test]
    fn a_door_leaf_never_holds_a_grenade_at_rest() {
        let world = CollisionWorld::floor_with_door(-10000.0, 3000.0, &[], ([-50.0, -100.0, -2.0], [50.0, 200.0, 2.0]));
        let mut g = moving([0.0, 100.0, -10.0], [0.0, 0.0, 200.0]);
        fly_as_original(&mut g, &world, 8, &mut false, None);
        assert!(g.vel[2] <= 0.0 && !g.at_rest, "{g:?}");
    }

    #[test]
    fn a_bounce_is_turned_at_random_by_the_sims_own_stream() {
        let world = CollisionWorld::flat_floor(0.0, 100000.0);
        let bounced = |seed: u64| {
            let mut g = moving([0.0, 6.0, 0.0], [600.0, -600.0, 0.0]);
            let mut rng = seed;
            fly_as_original(&mut g, &world, 1, &mut false, Some(&mut rng));
            (g.vel, rng)
        };
        assert_eq!(bounced(0x9E37_79B9_7F4A_7C15), bounced(0x9E37_79B9_7F4A_7C15));
        assert_ne!(bounced(0x9E37_79B9_7F4A_7C15).1, 0x9E37_79B9_7F4A_7C15, "drew from it");
        assert_ne!(bounced(0x9E37_79B9_7F4A_7C15).0, bounced(0xD1B5_4A32_D192_ED03).0);
        for seed in 1..50 {
            let v = bounced(seed).0;
            // The mirrored way is (600, 600, 0): the turn is within a cone of tangent 0.5236 about it
            let along = (v[0] + v[1]) / (len(v) * 2.0f32.sqrt());
            assert!(along >= 1.0 / (1.0f32 + 0.5236 * 0.5236).sqrt() - 1e-4, "{v:?} {along}");
        }
    }

    #[test]
    fn a_hand_throw_from_a_crouch_has_six_tenths_of_the_speed() {
        let standing = Grenade::by_hand([0.0; 3], [0.0, 0.0, 1.0], 1.0, false);
        let crouched = Grenade::by_hand([0.0; 3], [0.0, 0.0, 1.0], 1.0, true);
        assert_eq!(standing.vel, [0.0, 0.0, 1980.0]);
        assert!((crouched.vel[2] - 1188.0).abs() < 0.01, "{:?}", crouched.vel);
    }

    #[test]
    fn a_fast_grenade_breaks_ordinary_glass_and_no_resistant_glass() {
        use crate::glass::Kind;
        assert!(glass_gives(Kind::Standard, 900.0) && !glass_gives(Kind::Standard, 899.0));
        for kind in [Kind::Safety, Kind::BulletResistant, Kind::HeavyBulletResistant] {
            assert!(!glass_gives(kind, 1980.0), "{kind:?}");
        }
    }

    /// How far a throw at full power from eye height, level, first strikes the floor and where it is at
    /// the frag's fuse: ours before against the original's
    #[test]
    fn a_full_power_level_throw_lands_shorter_than_it_did() {
        let world = CollisionWorld::flat_floor(0.0, 100000.0);
        let mut old = Grenade::thrown([0.0, 160.0, 0.0], [0.0, 0.14 / (1.0f32 + 0.14 * 0.14).sqrt(), 1.0 / (1.0f32 + 0.14 * 0.14).sqrt()], 1.0, [0.0; 3]);
        let mut new = Grenade::by_hand([0.0, 160.0, 0.0], [0.0, 0.0, 1.0], 1.0, false);
        let (mut first_old, mut first_new, mut rolling) = (None, None, false);
        for _ in 0..(FRAG_FUSE * 120.0) as usize {
            let b = old.update(1.0 / 120.0, &world);
            first_old = first_old.or(b.first().map(|b| b.point[2]));
            let mut flight = Flight { rolling: &mut rolling, gives: &|_, _| false, stops: false, touched: false, men: &|_, _, _| None, rng: None, turn: None };
            if !new.at_rest {
                let (b, _) = new.fly_original(1.0 / 120.0, &world, false, &mut flight);
                first_new = first_new.or(b.first().map(|b| b.point[2]));
            }
        }
        println!("full power: before first floor at {first_old:?}, at {FRAG_FUSE} s {:.0}; now first floor at {first_new:?}, at {FRAG_FUSE} s {:.0}", old.pos[2], new.pos[2]);
        assert!(first_new.unwrap() < first_old.unwrap());
        assert!((900.0..1100.0).contains(&first_new.unwrap()), "{first_new:?}");
    }

    #[test]
    fn a_hand_grenade_bounces_off_a_man_by_the_object_rule_and_never_rests_on_him() {
        let world = CollisionWorld::flat_floor(-10000.0, 1000.0);
        // A man's side standing across z = 50, facing the grenade
        let man = |from: V3, dir: V3, max: f32| {
            let t = (50.0 - from[2]) / dir[2];
            (dir[2] > 0.0 && t >= 0.0 && t <= max).then_some((t, [0.0, 0.0, -1.0]))
        };
        let mut g = moving([0.0, 100.0, 40.0], [0.0, 0.0, 397.9]);
        let (mut rolling, mut bounces) = (false, Vec::new());
        for _ in 0..6 {
            let mut flight = Flight { rolling: &mut rolling, gives: &|_, _| false, stops: false, touched: false, men: &man, rng: None, turn: None };
            bounces.extend(g.fly_original(1.0 / 120.0, &world, false, &mut flight).0);
        }
        assert!(g.vel[2] <= 0.0 && !g.at_rest && g.pos[2] < 50.0, "{g:?} {bounces:?}");
    }

    #[test]
    fn the_originals_fuses_run_from_the_throw() {
        use crate::equipment::GrenadeDef;
        assert_eq!(original_fuse_of(Some(&GrenadeDef::frag())), 2.0);
        assert_eq!(original_fuse_of(None), 2.0);
        assert_eq!(original_fuse_of(Some(&GrenadeDef::flashbang())), 1.0);
        assert_eq!(original_fuse_of(Some(&GrenadeDef::smoke())), 1.0);
    }

    #[test]
    fn a_thrown_grenade_falls() {
        let mut g = Grenade::thrown([0.0, 100.0, 0.0], [0.0, 0.0, 1.0], 0.5, [0.0; 3]);
        let world = CollisionWorld::flat_floor(-100000.0, 1000.0);
        g.update(0.5, &world);
        assert!(g.pos[2] > 100.0 && g.pos[1] < 100.0, "{:?}", g.pos);
    }
}
