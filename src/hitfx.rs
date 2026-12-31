//! What a bullet throws up where it strikes the level, an object or a pane, by the struck material: a puff of smoke,
//! grains and chips. Drawing only, with chance of its own from the hit's seed. (The steam jet and the sparks of
//! two materials are sprays: see `sprays`.)

use crate::impact::{Puff, PuffKind, Rng, Rule, in_cone};

type V3 = [f32; 3];

/// One square of a grain or a chip as it is drawn now
pub struct Bit<'a> {
    pub at: V3,
    pub half: f32,
    pub colour: [f32; 4],
    /// The struck face's texture; none: the flare's picture
    pub face: Option<&'a str>,
    /// A chip lies flat and turns about this axis, by this angle; a grain faces the screen
    pub turn: Option<(V3, f32)>,
}

/// The smoke: how long it lasts, what its size gains a second, its size as it starts (half the side), its speed,
/// and the half angle of its way
#[derive(Clone, Copy)]
struct Smoke {
    life: f32,
    grow: f32,
    half: f32,
    speed: f32,
    cone: f32,
}

/// The half angle of the smoke's way, where the material names none
const SMOKE_CONE: f32 = std::f32::consts::PI / 6.0;
const DUST: Smoke = Smoke { life: 0.5, grow: 15.0, half: 15.0, speed: 75.0, cone: SMOKE_CONE };
const PLAIN: Smoke = Smoke { life: 0.5, grow: 10.0, half: 15.0, speed: 75.0, cone: SMOKE_CONE };
const METAL: Smoke = Smoke { life: 0.5, grow: 10.0, half: 10.0, speed: 75.0, cone: SMOKE_CONE };
const SOFT: Smoke = Smoke { life: 0.7, grow: 20.0, half: 15.0, speed: 70.0, cone: std::f32::consts::PI / 3.0 };
const SMOKE_OPACITY: f32 = 0.5;

/// Bits thrown: `ways` directions of `each` bits, from `least` to `most` radians off the normal
#[derive(Clone, Copy)]
struct Spray {
    ways: usize,
    each: usize,
    least: f32,
    most: f32,
    speed: f32,
    /// Each bit's speed is its own, this share either way; 0: all have the speed
    vary: f32,
    life: f32,
    half: f32,
    colour: f32,
    chip: bool,
    /// Drawn with the flare's picture, not the struck face's
    flare: bool,
}

const GREY: f32 = 150.0 / 255.0;
const GRAINS: Spray = Spray { ways: 3, each: 8, least: std::f32::consts::PI / 6.0, most: std::f32::consts::PI * 0.4, speed: 500.0, vary: 0.2, life: 0.3, half: 2.0, colour: GREY, chip: false, flare: false };
const METAL_GRAINS: Spray = Spray { colour: 1.0, flare: true, ..GRAINS };
const RUG_CHIPS: Spray = Spray { speed: 600.0, vary: 0.0, half: 1.0, chip: true, ..GRAINS };
const WOOD_CHIPS: Spray = Spray { each: 1, ..RUG_CHIPS };
const WATER_CHIPS: Spray = Spray { ways: 1, each: 6, least: 0.0, most: 0.1, life: 2.0, colour: 1.0, ..RUG_CHIPS };

/// What each material's hit throws: smoke, on a coin, and grains or chips
fn thrown(record: i32) -> (Option<Smoke>, Option<Spray>, Option<Spray>) {
    match record {
        -1 => (Some(PLAIN), None, None),
        0 => (None, None, Some(RUG_CHIPS)),
        1 | 4 => (Some(DUST), Some(GRAINS), None),
        2 | 6 | 7 => (None, None, Some(WOOD_CHIPS)),
        3 | 11 | 12 => (Some(METAL), Some(METAL_GRAINS), None),
        5 | 10 => (Some(SOFT), None, None),
        8 | 9 => (None, None, Some(WATER_CHIPS)),
        _ => (None, None, None),
    }
}

/// The bits of one way follow each other this far apart on one path
const APART: f32 = 0.01;
const GRAVITY: f32 = 980.0;
/// How fast a chip turns
const CHIP_TURN: f32 = 4.0 * std::f32::consts::PI;

#[derive(Clone, Copy, Debug)]
struct Part {
    vel: V3,
    lag: f32,
    axis: V3,
}

/// One effect of grains or of chips
#[derive(Clone, Debug)]
struct Burst {
    at: V3,
    face: Option<String>,
    chip: bool,
    half: f32,
    colour: f32,
    age: f32,
    life: f32,
    parts: Vec<Part>,
}

impl Burst {
    fn new(kind: Spray, face: Option<&str>, at: V3, normal: V3, rng: &mut Rng) -> Burst {
        let mut parts = Vec::with_capacity(kind.ways * kind.each);
        for _ in 0..kind.ways {
            let way = in_cone(rng, normal, kind.least, kind.most);
            let speed = kind.speed * rng.range(1.0 - kind.vary, 1.0 + kind.vary);
            for k in 0..kind.each {
                let axis = in_cone(rng, normal, 0.0, std::f32::consts::PI);
                parts.push(Part { vel: way.map(|v| v * speed), lag: APART * k as f32, axis });
            }
        }
        let face = face.filter(|_| !kind.flare).map(str::to_string);
        Burst { at, face, chip: kind.chip, half: kind.half, colour: kind.colour, age: 0.0, life: kind.life, parts }
    }
}

/// The effects in the air from the hits
#[derive(Clone, Debug, Default)]
pub struct Hits {
    pub smoke: Vec<Puff>,
    grains: Vec<Burst>,
    chips: Vec<Burst>,
}

impl Hits {
    /// A bullet struck the material numbered `record` (-1: the texture has no code), of face texture `face`
    /// (none: an object's or a pane's, which the event does not carry), at `at`, on a face of `normal`. Each kind of thing holds `pool` effects: with no free
    /// place the new one is not shown.
    pub fn throw(&mut self, pool: usize, record: i32, face: Option<&str>, at: V3, normal: V3, seed: u64) {
        let (smoke, grains, chips) = thrown(record);
        let mut rng = Rng::new(seed);
        // Drawn once a hit; only the smoke hangs on it
        let coin = rng.next() < 0.5;
        if let Some(k) = smoke.filter(|_| coin && self.smoke.len() < pool) {
            let way = in_cone(&mut rng, normal, 0.0, k.cone);
            let speed = k.speed * rng.range(0.8, 1.2);
            let rule = Rule { opacity: SMOKE_OPACITY, fade: true, grow: k.grow, ..Rule::default() };
            self.smoke.push(Puff::original(PuffKind::Smoke, at, way.map(|v| v * speed), 0.0, k.life, k.half, [1.0; 3], rule));
        }
        for (kind, held) in [(grains, &mut self.grains), (chips, &mut self.chips)] {
            // With no picture to draw them with, they are not thrown
            if let Some(k) = kind.filter(|k| (k.flare || face.is_some()) && held.len() < pool) {
                held.push(Burst::new(k, face, at, normal, &mut rng));
            }
        }
    }

    pub fn update(&mut self, dt: f32) {
        for p in &mut self.smoke {
            p.fly(dt);
        }
        self.smoke.retain(|p| p.age < p.life);
        for held in [&mut self.grains, &mut self.chips] {
            for b in held.iter_mut() {
                b.age += dt;
            }
            held.retain(|b| b.age < b.life);
        }
    }

    pub fn bits(&self) -> Vec<Bit<'_>> {
        let mut out = Vec::new();
        for b in self.grains.iter().chain(&self.chips) {
            for p in &b.parts {
                let t = b.age - p.lag;
                if t <= 0.0 {
                    continue;
                }
                let mut at: V3 = std::array::from_fn(|k| b.at[k] + p.vel[k] * t);
                at[1] -= 0.5 * GRAVITY * t * t;
                let colour = [b.colour, b.colour, b.colour, 1.0];
                out.push(Bit { at, half: b.half, colour, face: b.face.as_deref(), turn: b.chip.then_some((p.axis, CHIP_TURN * t)) });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: V3 = [100.0, 200.0, 300.0];
    const UP: V3 = [0.0, 1.0, 0.0];

    /// What one hit of `record` throws, with the coin up: the smoke (life, growth, size, speed, cone in degrees)
    fn hit(record: i32) -> Hits {
        (1..200).map(|seed| {
            let mut h = Hits::default();
            h.throw(12, record, Some("x.bmp"), AT, UP, seed);
            h
        }).max_by_key(|h| h.smoke.len()).unwrap()
    }

    fn smoke_of(record: i32) -> Option<(f32, f32, f32, f32)> {
        let h = hit(record);
        let p = h.smoke.first()?;
        assert_eq!((h.smoke.len(), p.kind), (1, PuffKind::Smoke));
        assert_eq!((p.rgba(), p.pos), ([1.0, 1.0, 1.0, 0.5], AT));
        let speed = (0..3).map(|k| p.vel()[k].powi(2)).sum::<f32>().sqrt();
        Some((p.life, p.rule.unwrap().grow, p.half_side(), speed))
    }

    #[track_caller]
    fn smoke_is(record: i32, life: f32, grow: f32, size: f32, speed: f32) {
        let (l, g, s, v) = smoke_of(record).expect("smoke");
        assert_eq!((l, g, s), (life, grow, size), "record {record}");
        assert!((speed * 0.799..=speed * 1.201).contains(&v), "record {record} speed {v}");
    }

    /// Grains (count, textured with the face) and chips (count) of one hit
    fn bits_of(record: i32) -> (usize, usize, Option<bool>) {
        let mut h = hit(record);
        h.update(0.099);
        let bits = h.bits();
        let grains = bits.iter().filter(|b| b.turn.is_none()).count();
        let chips = bits.iter().filter(|b| b.turn.is_some()).count();
        (grains, chips, bits.first().map(|b| b.face.is_some()))
    }

    #[test]
    fn a_face_with_no_code_smokes_and_throws_nothing() {
        smoke_is(-1, 0.5, 10.0, 15.0, 75.0);
        assert_eq!(bits_of(-1), (0, 0, None));
    }

    #[test]
    fn rug_throws_twenty_four_grey_chips_and_no_smoke() {
        assert_eq!((smoke_of(0), bits_of(0)), (None, (0, 24, Some(true))));
        let h = hit(0);
        let mut h = h;
        h.update(0.099);
        for b in h.bits() {
            assert_eq!((b.half, b.colour), (1.0, [150.0 / 255.0, 150.0 / 255.0, 150.0 / 255.0, 1.0]));
        }
        h.update(0.2);
        assert_eq!(h.bits().len(), 24);
        h.update(0.002);
        assert!(h.bits().is_empty(), "gone at 0.3 s");
    }

    #[test]
    fn concrete_and_asphalt_smoke_and_throw_grains_of_the_face() {
        for record in [1, 4] {
            smoke_is(record, 0.5, 15.0, 15.0, 75.0);
            assert_eq!(bits_of(record), (24, 0, Some(true)));
        }
        let mut h = hit(1);
        h.update(0.099);
        assert!(h.bits().iter().all(|b| b.half == 2.0 && b.colour[0] == 150.0 / 255.0 && b.face == Some("x.bmp")));
        h.update(0.202);
        assert!(h.bits().is_empty());
    }

    #[test]
    fn wood_grass_and_brush_throw_three_chips() {
        for record in [2, 6, 7] {
            assert_eq!((smoke_of(record), bits_of(record)), (None, (0, 3, Some(true))), "record {record}");
        }
    }

    #[test]
    fn metals_smoke_and_throw_white_grains_of_the_flare() {
        for record in [3, 11, 12] {
            smoke_is(record, 0.5, 10.0, 10.0, 75.0);
            assert_eq!(bits_of(record), (24, 0, Some(false)));
        }
        let mut h = hit(3);
        h.update(0.099);
        assert!(h.bits().iter().all(|b| b.colour == [1.0; 4]));
    }

    #[test]
    fn sand_and_the_soft_materials_only_smoke() {
        for record in [5, 10] {
            smoke_is(record, 0.7, 20.0, 15.0, 70.0);
            assert_eq!(bits_of(record), (0, 0, None));
        }
    }

    #[test]
    fn water_throws_six_white_chips_for_two_seconds() {
        for record in [8, 9] {
            assert_eq!((smoke_of(record), bits_of(record)), (None, (0, 6, Some(true))));
        }
        let mut h = hit(8);
        h.update(1.99);
        assert!(h.bits().len() == 6 && h.bits().iter().all(|b| b.colour == [1.0; 4]));
        h.update(0.02);
        assert!(h.bits().is_empty());
    }

    #[test]
    fn the_other_materials_throw_nothing_here() {
        for record in 13..=21 {
            assert_eq!((smoke_of(record), bits_of(record)), (None, (0, 0, None)), "record {record}");
        }
    }

    #[test]
    fn grains_fly_off_the_normal_under_gravity_the_eight_of_a_way_on_one_path() {
        let mut h = hit(1);
        h.update(0.1);
        let bits = h.bits();
        assert_eq!(bits.len(), 24);
        for way in bits.chunks(8) {
            for (k, b) in way.iter().enumerate() {
                let t = 0.1 - 0.01 * k as f32;
                if t <= 0.0 {
                    continue;
                }
                let v: V3 = [(b.at[0] - AT[0]) / t, (b.at[1] - AT[1] + 0.5 * 980.0 * t * t) / t, (b.at[2] - AT[2]) / t];
                let speed = v.iter().map(|c| c * c).sum::<f32>().sqrt();
                assert!((399.0..=601.0).contains(&speed), "{speed}");
                assert!((0.52..=1.27).contains(&(v[1] / speed).acos()), "{v:?}");
            }
        }
    }

    #[test]
    fn about_half_of_the_hits_smoke_and_every_one_throws_its_grains() {
        let mut smoked = 0;
        for seed in 0..1000 {
            let mut h = Hits::default();
            h.throw(12, 1, Some("x.bmp"), AT, UP, seed);
            smoked += h.smoke.len();
            h.update(0.001);
            assert!(!h.bits().is_empty(), "seed {seed}");
        }
        assert!((430..=570).contains(&smoked), "{smoked}");
    }

    #[test]
    fn a_full_pool_refuses_the_new_effect() {
        for pool in [4, 8, 12] {
            let mut h = Hits::default();
            for seed in 0..100 {
                h.throw(pool, 1, Some("x.bmp"), AT, UP, seed);
                h.throw(pool, 0, Some("x.bmp"), AT, UP, seed);
            }
            h.update(0.099);
            assert_eq!(h.smoke.len(), pool);
            assert_eq!(h.bits().len(), pool * 24 * 2, "grains and chips have a pool each");
            // Places come free as effects end
            h.update(1.0);
            h.throw(pool, 1, Some("x.bmp"), AT, UP, 1);
            h.update(0.099);
            assert_eq!(h.bits().len(), 24);
        }
    }

    #[test]
    fn with_the_face_not_known_nothing_textured_by_it_is_drawn() {
        for record in [0, 1, 2, 8] {
            let mut h = Hits::default();
            h.throw(12, record, None, AT, UP, 1);
            h.update(0.05);
            assert!(h.bits().is_empty());
        }
        let mut h = Hits::default();
        h.throw(12, 3, None, AT, UP, 1);
        h.update(0.05);
        assert!(!h.bits().is_empty(), "metal's grains are the flare's");
    }
}
