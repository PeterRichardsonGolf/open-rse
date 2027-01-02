//! The spark sprays and smoke columns of broken objects, the maps' steam vents and smoke stacks, and the smoke of
//! dead engines: drawing and sound only, with a generator of their own.

use crate::debris::between;
use crate::impact::ROOM_DRIFT;
use crate::level::StaticEffect;
use crate::mapobject::{placed, MapObject};

type V3 = [f32; 3];

/// One square facing the screen: its middle, half its side, its colour, and whether it is smoke (else a spark)
#[derive(Clone, Copy, Debug)]
pub struct Square {
    pub at: V3,
    pub half: f32,
    pub colour: [f32; 4],
    pub smoke: bool,
}

/// How long after its start a spark's burst is gone, and its sparks' speed, spread, size and cone
const BURST_LIFE: f32 = 0.3;
const SPARK_SPEED: f32 = 500.0;
const SPREAD: (f32, f32) = (0.8, 1.2);
const SPARK_HALF: f32 = 2.0;
const SPARK_CONE: (f32, f32) = (std::f32::consts::PI / 6.0, std::f32::consts::PI * 0.4);
/// The way of each pair of sparks, three pairs a burst, the second of a pair this much behind
const WAYS: usize = 3;
const BEHIND: f32 = -0.01;
/// The wait for the next burst: this much, and an even share of the first wait's most, or of an entry's own most
const WAIT: f32 = 0.3;
const FIRST_MOST: f32 = 5.0;
const OWN_MOST: (f32, f32) = (0.75, 2.25);
const GRAVITY: f32 = 980.0;
/// How long the sparks and the smoke of an object last
const LASTS: f32 = 100000.0;
/// A smoke column's puffs: their life, their ages as it starts, their speed, cone, size at the start, growth a second,
/// most size, and colour at the start and at the end of their life
const PUFF_LIFE: f32 = 2.0;
const PUFF_AGES: [f32; 4] = [2.0, 1.5, 1.0, 0.5];
const PUFF_SPEED: f32 = 50.0;
const SMOKE_CONE: (f32, f32) = (0.0, std::f32::consts::PI / 6.0);
const PUFF_HALF: f32 = 4.0;
const PUFF_GROWTH: f32 = 10.0;
const PUFF_MOST: f32 = 24.0;
const PUFF_FROM: [f32; 4] = [1.0, 1.0, 1.0, 0.5];
const PUFF_TO: [f32; 4] = [0.5, 0.5, 0.5, 0.05];
const UP: V3 = [0.0, 1.0, 0.0];
/// A dead engine's smoke: how long it lasts and its puffs live, the half angle of their spread, their speed, their
/// size at the start (half the side), what it gains a second and the most of it, their colour at the start and at the
/// end of their life, and its sound
const ENGINE_LASTS: f32 = 60.0;
const ENGINE_LIFE: f32 = 1.0;
const ENGINE_CONE: f32 = 0.448799;
const ENGINE_SPEED: f32 = 200.0;
const ENGINE_HALF: f32 = 20.0;
const ENGINE_GROWTH: f32 = 90.0;
const ENGINE_MOST: f32 = 110.0;
const ENGINE_FROM: [f32; 4] = [1.0, 1.0, 1.0, 0.3];
const ENGINE_TO: [f32; 4] = [0.8, 0.8, 0.8, 0.0];
const ENGINE_SOUND: &str = "l_mstm.wav";
/// How long the jet and the sparks a bullet's hit starts last
const JET_LASTS: f32 = 120.0;
const HIT_SPARKS_LASTS: f32 = 10.0;
/// No second jet or spray starts this near one that runs
const HIT_APART: f32 = 100.0;

/// A way turned from `axis` by an angle of `cone` about a random line across it
fn scattered(rng: &mut u64, axis: V3, (least, most): (f32, f32)) -> V3 {
    let (x, y) = (between(rng, -1.0, 1.0), between(rng, -1.0, 1.0));
    let long = (x * x + y * y).sqrt();
    let (x, y) = if long > 0.0 { (x / long, y / long) } else { (1.0, 0.0) };
    let (sin, cos) = between(rng, least, most).sin_cos();
    // (0, 0, 1) turned about (x, y, 0)
    let way = [y * sin, -x * sin, cos];
    // Then by the turn that takes (0, 0, 1) to the axis
    let long = axis.iter().map(|v| v * v).sum::<f32>().sqrt();
    let turn = crate::gadget::turn_from_z(if long > 0.0 { axis.map(|v| v / long) } else { [0.0, 0.0, 1.0] });
    placed(&crate::gadget::turned_matrix([0.0; 3], turn), way)
}

/// One kind of the maps' effects: how many puffs, the half angle of their spread, their colour as they start and as
/// they end, their life, their size as they start (half the side), their speed, what their size gains a second, and
/// the sound at its place
#[derive(Clone, Copy, Debug)]
struct StackKind {
    count: u32,
    cone: f32,
    from: [f32; 4],
    to: [f32; 4],
    life: f32,
    half: f32,
    speed: f32,
    growth: f32,
    sound: Option<&'static str>,
}

const STEAM_A: StackKind = StackKind { count: 6, cone: 0.448799, from: [1.0, 1.0, 1.0, 0.3], to: [0.8, 0.8, 0.8, 0.0], life: 0.6, half: 20.0, speed: 300.0, growth: 90.0, sound: None };
const STEAM: StackKind = StackKind { count: 6, cone: 0.628319, from: [1.0, 1.0, 1.0, 0.5], to: [1.0, 1.0, 1.0, 0.0], life: 0.75, half: 25.0, speed: 300.0, growth: 70.0, sound: Some("l_mstm.wav") };
const STACK_A: StackKind = StackKind { count: 10, cone: 0.628319, from: [1.0, 1.0, 1.0, 0.5], to: [0.5, 0.5, 0.5, 0.0], life: 4.5, half: 10.0, speed: 100.0, growth: 70.0, sound: None };
const STACK_B: StackKind = StackKind { count: 3, cone: 0.392699, from: [0.5, 0.5, 0.5, 0.6], to: [0.1, 0.1, 0.1, 0.0], life: 2.0, half: 5.0, speed: 30.0, growth: 35.0, sound: None };
const JET: StackKind = StackKind { to: STEAM.from, ..STEAM };
const STACK: StackKind = StackKind { count: 10, cone: 0.628319, from: [1.0, 1.0, 1.0, 1.0], to: [0.5, 0.5, 0.5, 0.0], life: 5.5, half: 5.0, speed: 100.0, growth: 70.0, sound: None };

impl StackKind {
    /// The kind a record's name asks for, tested in the original's order
    fn of(name: &str) -> Option<&'static StackKind> {
        let name = name.to_ascii_lowercase();
        if name.contains("steam") {
            Some(if name.contains("steama") { &STEAM_A } else { &STEAM })
        } else if name.contains("smokestack") {
            Some(if name.contains("smokestacka") { &STACK_A } else if name.contains("smokestackb") { &STACK_B } else { &STACK })
        } else {
            None
        }
    }
}

/// Whether a record of this name makes an effect
pub fn is_static_effect(name: &str) -> bool {
    StackKind::of(name).is_some()
}

/// One of the map's effects in place
#[derive(Clone)]
struct Stack {
    kind: &'static StackKind,
    at: V3,
    way: V3,
    /// The number its name starts with: it is drawn with that room
    room: Option<u32>,
    /// What the room's air adds to each puff's velocity
    drift: V3,
}

/// The keys of the steam's sounds start here, past any object's
const STEAM_KEYS: usize = 1 << 40;
/// And those of the jets bullets have started here
const HIT_KEYS: usize = 1 << 41;

/// And those of dead engines' smoke here
const ENGINE_KEYS: usize = 1 << 42;

/// One puff of a dead engine's smoke: its age, and where and how fast it set off, once it has
struct EnginePuff {
    age: f32,
    set: Option<(V3, V3)>,
}

/// The smoke of the vehicle numbered `car`, whose engine died `age` seconds ago: where it comes from now, and the way
/// the vehicle faced and the room's drift as the engine died
struct EngineSmoke {
    car: usize,
    at: V3,
    way: V3,
    drift: V3,
    age: f32,
    puffs: Vec<EnginePuff>,
}

/// A spray of sparks as it starts: its first burst at once, its own wait's most drawn once
fn sparks_kind(rng: &mut u64) -> Kind {
    Kind::Sparks { since: 0.0, wait: 0.0, own_most: between(rng, OWN_MOST.0, OWN_MOST.1), bursts: 0, sparks: Vec::new() }
}

impl Stack {
    /// Its squares at `time`. The puffs are a `count`th of a life apart and each starts again at the place as its
    /// life ends, so they follow from the time alone: a stopped clock stops them, and nothing is stepped while the
    /// room is not drawn. `index` keeps each effect's ways its own.
    fn squares(&self, index: usize, time: f32) -> impl Iterator<Item = Square> + '_ {
        let k = self.kind;
        (0..k.count).map(move |puff| {
            let t = time + puff as f32 * k.life / k.count as f32;
            let cycle = (t / k.life).floor();
            let age = (t - cycle * k.life).max(0.0);
            // A way and a speed for each time round
            let mut rng = (index as u64) << 40 ^ u64::from(puff) << 32 ^ cycle as u64;
            let way = scattered(&mut rng, self.way, (0.0, k.cone));
            let speed = k.speed * between(&mut rng, SPREAD.0, SPREAD.1);
            let along = age / k.life;
            Square {
                at: std::array::from_fn(|i| self.at[i] + (way[i] * speed + self.drift[i]) * age),
                half: (k.half + k.growth * age).min(k.half + k.life * k.growth),
                colour: std::array::from_fn(|i| k.from[i] + (k.to[i] - k.from[i]) * along),
                smoke: true,
            }
        })
    }
}

struct Puff {
    age: f32,
    /// Its velocity, once it has been started
    going: Option<V3>,
}

enum Kind {
    Sparks {
        /// Since the latest burst started, how long till the next, and the most of its own wait
        since: f32,
        wait: f32,
        own_most: f32,
        bursts: u32,
        /// Each spark's velocity and how far behind it is
        sparks: Vec<(V3, f32)>,
    },
    Smoke([Puff; 4]),
}

struct Emitter {
    /// The broken object it is of; none: a bullet's hit started it, and it has chance of its own
    object: Option<usize>,
    own: u64,
    /// Which of the object's effect entries it is
    entry: usize,
    /// The record's point and way: both in the world
    point: V3,
    way: V3,
    at: V3,
    age: f32,
    kind: Kind,
}

pub struct Sprays {
    emitters: Vec<Emitter>,
    rng: u64,
    /// The steam jets bullets' hits have started: each one's number, itself and its age
    jets: Vec<(usize, Stack, f32)>,
    jets_made: usize,
    /// The smoke of the vehicles whose engines are dead, each kept until its engine runs again
    engines: Vec<EngineSmoke>,
    /// The map's steam vents and smoke stacks
    stacks: Vec<Stack>,
    /// The game's time and the rooms drawn, as the frame has them
    time: f32,
    rooms: Vec<u32>,
    seen: bool,
}

impl Default for Sprays {
    fn default() -> Self {
        Sprays { emitters: Vec::new(), jets: Vec::new(), jets_made: 0, engines: Vec::new(), rng: 1, stacks: Vec::new(), time: 0.0, rooms: Vec::new(), seen: false }
    }
}

impl Sprays {
    /// The map's steam vents and smoke stacks, with the rooms whose air moves
    pub fn set_static(&mut self, records: &[StaticEffect], drift_rooms: &std::collections::HashSet<u32>) {
        self.stacks = records.iter().filter_map(|r| {
            let room = r.name.split_once('_').and_then(|(room, _)| room.trim().parse::<u32>().ok());
            let drift = if room.is_some_and(|room| drift_rooms.contains(&room)) { ROOM_DRIFT } else { [0.0; 3] };
            Some(Stack { kind: StackKind::of(&r.name)?, at: r.at, way: r.dir, room, drift })
        }).collect();
    }

    /// What this frame's drawing goes by: the game's time and the rooms drawn (none given: every room is)
    pub fn see(&mut self, time: f32, rooms: &[u32]) {
        self.time = time;
        self.rooms.clear();
        self.rooms.extend_from_slice(rooms);
        self.seen = true;
    }

    /// As a level started over has it: the broken objects' sprays gone, the map's own effects there
    pub fn restart(&self) -> Self {
        Sprays { stacks: self.stacks.clone(), ..Sprays::default() }
    }

    /// `dt` seconds on: emitters come to the objects that are broken and go from the others. `state` says of each
    /// object its stage and how far it has fallen. Where bursts of sparks started.
    pub fn update(&mut self, dt: f32, objects: &[MapObject], state: impl Fn(usize) -> (usize, f32)) -> Vec<V3> {
        self.emitters.retain(|e| match e.object {
            Some(k) => k < objects.len() && state(k).0 == 1,
            None => e.age < HIT_SPARKS_LASTS,
        });
        for jet in &mut self.jets {
            jet.2 += dt;
        }
        self.jets.retain(|j| j.2 < JET_LASTS);
        for (k, o) in objects.iter().enumerate() {
            if state(k).0 != 1 || self.emitters.iter().any(|e| e.object == Some(k)) {
                continue;
            }
            for (entry, (name, point, way)) in o.effects.iter().enumerate() {
                let name = name.to_ascii_lowercase();
                let kind = if name.contains("spark") {
                    // The first burst at once
                    sparks_kind(&mut self.rng)
                } else if name.contains("smoke") {
                    Kind::Smoke(PUFF_AGES.map(|age| Puff { age, going: None }))
                } else {
                    continue;
                };
                self.emitters.push(Emitter { object: Some(k), own: 0, entry, point: *point, way: *way, at: *point, age: 0.0, kind });
            }
        }
        let mut heard = Vec::new();
        for e in &mut self.emitters {
            e.age += dt;
            e.at = [e.point[0], e.point[1] + e.object.map_or(0.0, |k| state(k).1), e.point[2]];
            let rng = if e.object.is_some() { &mut self.rng } else { &mut e.own };
            match &mut e.kind {
                Kind::Sparks { since, wait, own_most, bursts, sparks } => {
                    *since += dt;
                    if *since >= *wait && e.age < LASTS && (e.object.is_some() || e.age < HIT_SPARKS_LASTS) {
                        *since = 0.0;
                        *wait = WAIT + between(rng, 0.0, if *bursts == 0 { FIRST_MOST } else { *own_most });
                        *bursts += 1;
                        sparks.clear();
                        for _ in 0..WAYS {
                            let way = scattered(rng, e.way, SPARK_CONE);
                            for behind in [0.0, BEHIND] {
                                let speed = SPARK_SPEED * between(rng, SPREAD.0, SPREAD.1);
                                sparks.push((way.map(|v| v * speed), behind));
                            }
                        }
                        if e.object.is_some() {
                            heard.push(e.at);
                        }
                    }
                }
                Kind::Smoke(puffs) => {
                    for p in puffs {
                        p.age += dt;
                        if p.age >= PUFF_LIFE && e.age < LASTS - PUFF_LIFE {
                            p.age -= PUFF_LIFE;
                            let speed = PUFF_SPEED * between(rng, SPREAD.0, SPREAD.1);
                            p.going = Some(scattered(rng, UP, SMOKE_CONE).map(|v| v * speed));
                        }
                    }
                }
            }
        }
        heard
    }

    /// What is to be drawn for one who looks from `eye`: emitter by emitter, the farthest first by the emitter's own
    /// place (those as far as each other in the order they were made), and each one's squares in their own order
    pub fn squares(&self, eye: V3) -> Vec<Square> {
        let far = |at: V3| (0..3).map(|k| (at[k] - eye[k]).powi(2)).sum::<f32>();
        let mut parts: Vec<(f32, Vec<Square>)> = Vec::new();
        for e in &self.emitters {
            let mut out = Vec::new();
            match &e.kind {
                Kind::Sparks { since, sparks, .. } if *since < BURST_LIFE => out.extend(sparks.iter().map(|&(v, behind)| {
                    let a = since + behind;
                    let mut at: V3 = std::array::from_fn(|k| e.at[k] + v[k] * a);
                    at[1] -= 0.5 * GRAVITY * a * a;
                    Square { at, half: SPARK_HALF, colour: [1.0; 4], smoke: false }
                })),
                Kind::Sparks { .. } => {}
                Kind::Smoke(puffs) => out.extend(puffs.iter().filter(|p| p.age < PUFF_LIFE).filter_map(|p| {
                    let v = p.going?;
                    let along = p.age / PUFF_LIFE;
                    Some(Square {
                        at: std::array::from_fn(|k| e.at[k] + v[k] * p.age),
                        half: (PUFF_HALF + PUFF_GROWTH * p.age).min(PUFF_MOST),
                        colour: std::array::from_fn(|k| PUFF_FROM[k] + (PUFF_TO[k] - PUFF_FROM[k]) * along),
                        smoke: true,
                    })
                })),
            }
            parts.push((far(e.at), out));
        }
        let drawn = |s: &Stack| self.seen && s.room.is_some_and(|r| self.rooms.is_empty() || self.rooms.contains(&r));
        parts.extend(self.stacks.iter().enumerate().filter(|(_, s)| drawn(s)).map(|(i, s)| (far(s.at), s.squares(i, self.time).collect())));
        // A jet whose room was not found is drawn wherever one looks
        parts.extend(self.jets.iter().filter(|j| j.1.room.is_none() || drawn(&j.1)).map(|(n, jet, age)| (far(jet.at), jet.squares(HIT_KEYS + n, *age).collect())));
        parts.extend(self.engines.iter().map(|smoke| (far(smoke.at), smoke.puffs.iter().filter(|p| p.age < ENGINE_LIFE).filter_map(|p| {
            let (from, going) = p.set?;
            let along = p.age / ENGINE_LIFE;
            Some(Square {
                at: std::array::from_fn(|k| from[k] + going[k] * p.age),
                half: (ENGINE_HALF + ENGINE_GROWTH * p.age).min(ENGINE_MOST),
                colour: std::array::from_fn(|k| ENGINE_FROM[k] + (ENGINE_TO[k] - ENGINE_FROM[k]) * along),
                smoke: true,
            })
        }).collect())));
        parts.sort_by(|a, b| b.0.total_cmp(&a.0));
        parts.into_iter().flat_map(|p| p.1).collect()
    }

    /// A bullet struck the material numbered `record` at `at`, on a face of `normal`: a jet of steam or a spray of
    /// sparks may start there
    pub fn hit(&mut self, record: i32, at: V3, normal: V3, room: Option<u32>, seed: u64) {
        let near = |p: V3| (0..3).map(|k| (p[k] - at[k]).powi(2)).sum::<f32>() < HIT_APART * HIT_APART;
        match record {
            14 if !self.jets.iter().any(|j| near(j.1.at)) => {
                self.jets_made += 1;
                self.jets.push((self.jets_made, Stack { kind: &JET, at, way: normal, room, drift: [0.0; 3] }, 0.0));
            }
            15 if !self.emitters.iter().any(|e| e.object.is_none() && e.age < HIT_SPARKS_LASTS && near(e.point)) => {
                let mut own = seed;
                let kind = sparks_kind(&mut own);
                self.emitters.push(Emitter { object: None, own, entry: 0, point: at, way: normal, at, age: 0.0, kind });
            }
            _ => {}
        }
    }

    /// `dt` seconds on for the smoke of dead engines. `dead` says of each vehicle whose engine is dead its number,
    /// where its engine is and the way it faces; `drift` what the room's air there adds. A new smoke has `count` puffs.
    pub fn engine_smoke(&mut self, dt: f32, count: u32, dead: &[(usize, V3, V3)], drift: impl Fn(V3) -> V3) {
        self.engines.retain(|s| dead.iter().any(|d| d.0 == s.car));
        for &(car, at, way) in dead {
            if !self.engines.iter().any(|s| s.car == car) {
                // A count-th of a life apart, so that the first is due at once and the stream fills up
                let puffs = (0..count).map(|i| EnginePuff { age: ENGINE_LIFE * (1.0 - i as f32 / count as f32), set: None }).collect();
                self.engines.push(EngineSmoke { car, at, way, drift: drift(at), age: 0.0, puffs });
            }
            let Some(smoke) = self.engines.iter_mut().find(|s| s.car == car) else { continue };
            smoke.at = at;
            smoke.age += dt;
            if smoke.age >= ENGINE_LASTS {
                smoke.puffs.clear();
            }
            for p in &mut smoke.puffs {
                p.age += dt;
                if p.age >= ENGINE_LIFE && smoke.age < ENGINE_LASTS - ENGINE_LIFE {
                    p.age %= ENGINE_LIFE;
                    let way = scattered(&mut self.rng, smoke.way, (0.0, ENGINE_CONE));
                    let speed = ENGINE_SPEED * between(&mut self.rng, SPREAD.0, SPREAD.1);
                    p.set = Some((at, std::array::from_fn(|k| way[k] * speed + smoke.drift[k])));
                }
            }
        }
    }

    /// A new round: what the last round's hits left running is gone
    pub fn new_round(&mut self) {
        self.jets.clear();
        self.engines.clear();
        self.emitters.retain(|e| e.object.is_some());
    }

    /// The looped sounds, each with its key, its file and its place: the smoke columns of broken objects, the
    /// map's steam and the dead engines' smoke
    pub fn loops(&self) -> Vec<(usize, &'static str, V3)> {
        let columns = self.emitters.iter().filter(|e| matches!(e.kind, Kind::Smoke(_))).map(|e| (e.object.unwrap_or(0) << 8 | e.entry, "A_spray.wav", e.at));
        let steam = self.stacks.iter().enumerate().filter_map(|(i, s)| Some((STEAM_KEYS + i, s.kind.sound?, s.at)));
        let jets = self.jets.iter().filter_map(|(n, jet, _)| Some((HIT_KEYS + n, jet.kind.sound?, jet.at)));
        let engines = self.engines.iter().filter(|s| s.age < ENGINE_LASTS).map(|s| (ENGINE_KEYS + s.car, ENGINE_SOUND, s.at));
        columns.chain(steam).chain(jets).chain(engines).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: V3 = [100.0, 200.0, 300.0];
    const STEP: f32 = 1.0 / 60.0;

    fn object(word: &str, way: V3) -> Vec<MapObject> {
        let mut o = MapObject::default();
        // Turned a quarter round, to show that neither the point nor the way is turned with it
        o.at = crate::gadget::turned_matrix([1000.0, 0.0, 0.0], [0.0, 0.70710677, 0.0, 0.70710677]);
        o.broken_at = Some(o.at);
        o.effects = vec![(word.into(), AT, way)];
        vec![o]
    }

    fn dist(a: V3, b: V3) -> f32 {
        (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
    }

    #[test]
    fn a_broken_object_bursts_six_sparks_at_once_that_fly_the_records_way_and_go_at_point_three_seconds() {
        let objects = object("spark01", [0.0, 0.0, 1.0]);
        let mut sprays = Sprays::default();
        assert!(sprays.update(STEP, &objects, |_| (0, 0.0)).is_empty() && sprays.squares([0.0; 3]).is_empty(), "whole");
        assert_eq!(sprays.update(0.0, &objects, |_| (1, 0.0)), [AT], "one burst at once, heard from the record's point");
        sprays.update(0.1, &objects, |_| (1, 0.0));
        let squares = sprays.squares([0.0; 3]);
        assert_eq!(squares.len(), 6);
        for s in &squares {
            assert_eq!((s.half, s.colour, s.smoke), (2.0, [1.0; 4], false));
            // Under gravity alone, back at its start: 500 times 0.8 to 1.2, 30 to 72 degrees off the way. The second
            // spark of each way is a hundredth of a second behind
            let fits = |age: f32| {
                let v: V3 = [(s.at[0] - AT[0]) / age, (s.at[1] - AT[1] + 0.5 * 980.0 * age * age) / age, (s.at[2] - AT[2]) / age];
                let speed = dist(v, [0.0; 3]);
                (399.9..=600.1).contains(&speed) && (0.52..=1.26).contains(&(v[2] / speed).acos())
            };
            assert!(fits(0.1) || fits(0.09), "{:?}", s.at);
        }
        sprays.update(0.19, &objects, |_| (1, 0.0));
        assert_eq!(sprays.squares([0.0; 3]).len(), 6);
        sprays.update(0.02, &objects, |_| (1, 0.0));
        assert!(sprays.squares([0.0; 3]).is_empty(), "all six go together");
    }

    #[test]
    fn bursts_come_again_for_the_rest_of_the_mission_until_the_object_is_gone() {
        let objects = object("spark01", [0.0, 0.0, 1.0]);
        let mut sprays = Sprays::default();
        let mut at = Vec::new();
        for tick in 0..60 * 200 {
            if !sprays.update(STEP, &objects, |_| (1, 0.0)).is_empty() {
                at.push(tick as f32 * STEP);
            }
        }
        let gaps: Vec<f32> = at.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(gaps.len() > 30, "{}", gaps.len());
        assert!((0.3 - STEP..=5.3 + STEP).contains(&gaps[0]), "{}", gaps[0]);
        assert!(gaps[1..].iter().all(|g| (0.3 - STEP..=2.55 + STEP).contains(g)), "{gaps:?}");
        sprays.update(STEP, &objects, |_| (2, 0.0));
        assert!(sprays.squares([0.0; 3]).is_empty() && (0..600).all(|_| sprays.update(STEP, &objects, |_| (2, 0.0)).is_empty()));
    }

    #[test]
    fn the_emitter_of_a_fallen_object_is_as_far_down() {
        let objects = object("spark01", [0.0, 0.0, 1.0]);
        let mut sprays = Sprays::default();
        assert_eq!(sprays.update(0.0, &objects, |_| (1, -40.0)), [[100.0, 160.0, 300.0]]);
    }

    #[test]
    fn a_smoke_entry_stands_at_the_records_point_with_four_puffs_that_rise_grow_and_fade() {
        let objects = object("smoke01", [1.0, 0.0, 0.0]);
        let mut sprays = Sprays::default();
        assert!(sprays.update(0.0, &objects, |_| (1, 0.0)).is_empty(), "no burst of sparks");
        assert_eq!(sprays.loops().iter().map(|c| (c.1, c.2)).collect::<Vec<_>>(), [("A_spray.wav", AT)]);
        for _ in 0..600 {
            sprays.update(STEP, &objects, |_| (1, 0.0));
        }
        let mut puffs = sprays.squares([0.0; 3]);
        assert_eq!(puffs.len(), 4);
        puffs.sort_by(|a, b| a.half.total_cmp(&b.half));
        for p in &puffs {
            assert!(p.smoke);
            // Size 4 and 10 a second more, at most 24: by it its age, up to the most
            let age = (p.half - 4.0) / 10.0;
            assert!((4.0..=24.0).contains(&p.half));
            let along = age / 2.0;
            assert!((p.colour[0] - (1.0 - 0.5 * along)).abs() < 1e-3 && (p.colour[3] - (0.5 - 0.45 * along)).abs() < 1e-3, "{:?} {age}", p.colour);
            let rise = p.at[1] - AT[1];
            let off = dist(p.at, AT);
            assert!((40.0 * age * 0.86..=60.0 * age + 0.01).contains(&rise), "{rise} {age}");
            assert!((40.0 * age - 0.01..=60.0 * age + 0.01).contains(&off), "straight flight: {off} {age}");
        }
        assert!(puffs.windows(2).all(|w| (w[1].half - w[0].half - 5.0).abs() < 0.2), "two a second");
    }

    #[test]
    fn the_emitters_are_drawn_the_farthest_first_by_their_own_places_and_each_ones_squares_stay_together() {
        // Three smoke columns along x, made in an order that is neither way along it
        let objects: Vec<MapObject> = [200.0, 900.0, 500.0].into_iter().map(|x| {
            let mut o = object("smoke01", [0.0, 1.0, 0.0]).remove(0);
            o.effects[0].1 = [x, 0.0, 0.0];
            o
        }).collect();
        let mut sprays = Sprays::default();
        for _ in 0..600 {
            sprays.update(STEP, &objects, |_| (1, 0.0));
        }
        // By the column each square is of: no puff is more than 60 across from its own
        let order = |eye: V3| sprays.squares(eye).iter().map(|s| [200.0, 500.0, 900.0].into_iter().find(|x| (s.at[0] - x).abs() < 130.0).expect("its column")).collect::<Vec<f32>>();
        assert_eq!(order([0.0; 3]), [[900.0; 4], [500.0; 4], [200.0; 4]].concat());
        assert_eq!(order([1000.0, 0.0, 0.0]), [[200.0; 4], [500.0; 4], [900.0; 4]].concat());
        // As far as each other: the one made first
        assert_eq!(order([350.0, 0.0, 0.0])[4..], [[200.0; 4], [500.0; 4]].concat());
    }

    #[test]
    fn other_entries_and_whole_objects_make_nothing() {
        let mut sprays = Sprays::default();
        assert!(sprays.update(1.0, &object("fire", [0.0, 1.0, 0.0]), |_| (1, 0.0)).is_empty());
        assert!(sprays.squares([0.0; 3]).is_empty() && sprays.loops().is_empty());
    }

    fn record(name: &str, at: V3, dir: V3) -> StaticEffect {
        StaticEffect { name: name.into(), at, dir }
    }

    /// One effect of `name` at `AT` blowing `dir`, its room drawn, at `time`
    fn blowing(name: &str, dir: V3, drifts: bool, time: f32) -> Vec<Square> {
        let mut sprays = Sprays::default();
        let rooms = if drifts { std::collections::HashSet::from([502]) } else { Default::default() };
        sprays.set_static(&[record(name, AT, dir)], &rooms);
        sprays.see(time, &[502]);
        sprays.squares([0.0; 3])
    }

    const UPWARD: V3 = [0.0, 1.0, 0.0];

    #[test]
    fn a_static_effects_kind_goes_by_its_name() {
        // count, half angle, start, end, life, half side, speed, growth
        let want = [
            ("502_fxsteama01", 6, 0.448799, [1.0, 1.0, 1.0, 0.3], [0.8, 0.8, 0.8, 0.0], 0.6, 20.0, 300.0, 90.0),
            ("502_fxsteam01", 6, 0.628319, [1.0, 1.0, 1.0, 0.5], [1.0, 1.0, 1.0, 0.0], 0.75, 25.0, 300.0, 70.0),
            ("502_fxSmokeStackA04", 10, 0.628319, [1.0, 1.0, 1.0, 0.5], [0.5, 0.5, 0.5, 0.0], 4.5, 10.0, 100.0, 70.0),
            ("502_fxsmokestackb01", 3, 0.392699, [0.5, 0.5, 0.5, 0.6], [0.1, 0.1, 0.1, 0.0], 2.0, 5.0, 30.0, 35.0),
            ("502_fxsmokestack01", 10, 0.628319, [1.0, 1.0, 1.0, 1.0], [0.5, 0.5, 0.5, 0.0], 5.5, 5.0, 100.0, 70.0),
        ];
        for (name, count, cone, from, to, life, half, speed, growth) in want {
            let k = StackKind::of(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!((k.count, k.from, k.to, k.life, k.half, k.speed, k.growth), (count, from, to, life, half, speed, growth), "{name}");
            assert!((k.cone - cone).abs() < 1e-6, "{name}");
        }
        assert!(StackKind::of("502_fxfire").is_none());
    }

    #[test]
    fn the_stream_is_steady_from_the_start_with_the_puffs_a_count_th_of_a_life_apart() {
        let squares = blowing("502_fxsmokestacka01", UPWARD, false, 0.0);
        assert_eq!(squares.len(), 10);
        let mut ages: Vec<f32> = squares.iter().map(|s| (s.half - 10.0) / 70.0).collect();
        ages.sort_by(f32::total_cmp);
        for (i, age) in ages.iter().enumerate() {
            assert!((age - 0.45 * i as f32).abs() < 1e-3, "{ages:?}");
        }
    }

    #[test]
    fn a_puff_flies_straight_within_the_cone_grows_blends_and_starts_again_at_the_end_of_its_life() {
        for time in [0.0, 1.3, 4.49, 4.51, 100.0, 1234.5] {
            for s in blowing("502_fxsmokestacka01", [1.0, 0.0, 0.0], false, time) {
                let age = (s.half - 10.0) / 70.0;
                assert!((0.0..4.5).contains(&age) && s.smoke, "{age}");
                assert!(s.half <= 10.0 + 4.5 * 70.0);
                let along = age / 4.5;
                let colour: [f32; 4] = [1.0 - 0.5 * along, 1.0 - 0.5 * along, 1.0 - 0.5 * along, 0.5 - 0.5 * along];
                assert!(s.colour.iter().zip(colour).all(|(a, b)| (a - b).abs() < 1e-3), "{:?} {colour:?}", s.colour);
                if age > 0.01 {
                    let off = dist(s.at, AT);
                    assert!((80.0 * age - 0.1..=120.0 * age + 0.1).contains(&off), "{off} {age}");
                    assert!(((s.at[0] - AT[0]) / off).acos() <= 0.628319 + 1e-3, "{:?}", s.at);
                }
            }
        }
        // A new way each time it starts again
        let first = blowing("502_fxsmokestacka01", UPWARD, false, 1.0);
        let again = blowing("502_fxsmokestacka01", UPWARD, false, 5.5);
        assert!(first.iter().zip(&again).all(|(a, b)| (a.half - b.half).abs() < 1e-2));
        assert!(first.iter().zip(&again).any(|(a, b)| dist(a.at, b.at) > 1.0));
    }

    #[test]
    fn in_a_room_whose_air_moves_the_puffs_drift() {
        let (still, moved) = (blowing("502_fxsteama01", UPWARD, false, 3.0), blowing("502_fxsteama01", UPWARD, true, 3.0));
        for (a, b) in still.iter().zip(&moved) {
            let age = (a.half - 20.0) / 90.0;
            for k in 0..3 {
                assert!((b.at[k] - a.at[k] - crate::impact::ROOM_DRIFT[k] * age).abs() < 0.01, "{age}");
            }
        }
    }

    #[test]
    fn a_stopped_clock_stops_the_effect() {
        let mut sprays = Sprays::default();
        sprays.set_static(&[record("502_fxsteama01", AT, UPWARD)], &Default::default());
        let at = |s: &Sprays| s.squares([0.0; 3]).iter().map(|s| (s.at, s.half, s.colour)).collect::<Vec<_>>();
        sprays.see(7.0, &[502]);
        let first = at(&sprays);
        sprays.update(1.0, &[], |_| (0, 0.0));
        sprays.see(7.0, &[502]);
        assert_eq!(at(&sprays), first);
        sprays.see(7.1, &[502]);
        assert_ne!(at(&sprays), first);
    }

    #[test]
    fn an_effect_shows_when_its_room_is_drawn_and_one_with_no_room_never() {
        let mut sprays = Sprays::default();
        sprays.set_static(&[record("502_fxsteama01", AT, UPWARD), record("fxsteama", AT, UPWARD), record("9_fxfire", AT, UPWARD)], &Default::default());
        sprays.see(1.0, &[501]);
        assert!(sprays.squares([0.0; 3]).is_empty());
        sprays.see(1.0, &[501, 502]);
        assert_eq!(sprays.squares([0.0; 3]).len(), 6);
        // Culling off: every room is drawn
        sprays.see(1.0, &[]);
        assert_eq!(sprays.squares([0.0; 3]).len(), 6);
    }

    #[test]
    fn static_effects_stand_in_the_one_order_farthest_first_with_the_broken_objects_columns() {
        let mut o = object("smoke01", [0.0, 1.0, 0.0]);
        o[0].effects[0].1 = [500.0, 0.0, 0.0];
        let mut sprays = Sprays::default();
        sprays.set_static(&[record("1_fxsteama", [200.0, 0.0, 0.0], UPWARD), record("1_fxsteama", [2000.0, 0.0, 0.0], UPWARD)], &Default::default());
        for _ in 0..600 {
            sprays.update(STEP, &o, |_| (1, 0.0));
        }
        sprays.see(0.0, &[1]);
        let halves: Vec<bool> = sprays.squares([0.0; 3]).iter().map(|s| s.half >= 20.0 && s.at[0] > 1000.0).collect();
        assert_eq!(halves.len(), 16);
        assert!(halves[..6].iter().all(|&far| far), "the far steam first");
        assert!(sprays.squares([0.0; 3])[6..10].iter().all(|s| s.half <= 24.0 && (s.at[0] - 500.0).abs() < 130.0), "then the column");
    }

    #[test]
    fn only_plain_steam_has_a_sound_and_a_level_started_over_keeps_its_effects() {
        let mut sprays = Sprays::default();
        let records = [record("1_fxsteam01", AT, UPWARD), record("1_fxsteama01", AT, UPWARD), record("1_fxsmokestacka", AT, UPWARD)];
        sprays.set_static(&records, &Default::default());
        let mut fresh = sprays.restart();
        let loops = fresh.loops();
        assert_eq!(loops.iter().map(|l| (l.1, l.2)).collect::<Vec<_>>(), [("l_mstm.wav", AT)]);
        fresh.see(1.0, &[1]);
        assert_eq!(fresh.squares([0.0; 3]).len(), 22);
    }

    /// A dead engine of car 3 whose box is at `at` of a car facing `way`, `steps` of `dt` on
    fn smoked(count: u32, steps: u32, dt: f32, way: V3, drift: V3) -> Sprays {
        let mut sprays = Sprays::default();
        for _ in 0..steps {
            sprays.engine_smoke(dt, count, &[(3, AT, way)], |_| drift);
        }
        sprays
    }

    #[test]
    fn a_dead_engines_stream_fills_up_over_its_first_second() {
        for count in [2, 4, 6] {
            assert_eq!(smoked(count, 1, 0.01, UPWARD, [0.0; 3]).squares([0.0; 3]).len(), 1, "{count}: the first puff is due at once");
            assert_eq!(smoked(count, 100, 0.01, UPWARD, [0.0; 3]).squares([0.0; 3]).len(), count as usize);
        }
        assert_eq!(smoked(4, 30, 0.01, UPWARD, [0.0; 3]).squares([0.0; 3]).len(), 2);
    }

    #[test]
    fn a_smoke_puff_flies_forward_in_its_cone_growing_and_fading() {
        let drift = [15.0, 40.0, 25.0];
        for steps in [101, 257, 1000] {
            let squares = smoked(6, steps, 0.01, [1.0, 0.0, 0.0], drift).squares([0.0; 3]);
            assert_eq!(squares.len(), 6);
            for s in squares {
                let age = (s.half - 20.0) / 90.0;
                assert!((0.0..1.0).contains(&age) && s.smoke && s.half <= 110.0, "{age}");
                let along = age;
                let colour = [1.0 - 0.2 * along, 1.0 - 0.2 * along, 1.0 - 0.2 * along, 0.3 - 0.3 * along];
                assert!(s.colour.iter().zip(colour).all(|(a, b)| (a - b).abs() < 1e-3), "{:?}", s.colour);
                let own: V3 = std::array::from_fn(|k| s.at[k] - AT[k] - drift[k] * age);
                let far = dist(own, [0.0; 3]);
                assert!((160.0 * age - 0.1..=240.0 * age + 0.1).contains(&far), "{far} {age}");
                if age > 0.02 {
                    assert!((own[0] / far).acos() <= 0.448799 + 1e-3, "{own:?}");
                }
            }
        }
    }

    #[test]
    fn the_smoke_keeps_its_way_and_drift_and_its_puffs_fly_free_of_the_car() {
        let mut sprays = smoked(2, 10, 0.01, [1.0, 0.0, 0.0], [0.0; 3]);
        let before = sprays.squares([0.0; 3]);
        assert_eq!(before.len(), 1);
        // The car drives off and turns: the puff in the air goes on as before
        let moved = [5000.0, 200.0, 300.0];
        sprays.engine_smoke(0.0, 2, &[(3, moved, UPWARD)], |_| [0.0, 900.0, 0.0]);
        assert_eq!(sprays.squares([0.0; 3]).iter().map(|s| s.at).collect::<Vec<_>>(), before.iter().map(|s| s.at).collect::<Vec<_>>());
        // The next starts where the box is then, the way it was at the death, with no new drift
        for _ in 0..145 {
            sprays.engine_smoke(0.01, 2, &[(3, moved, UPWARD)], |_| [0.0, 900.0, 0.0]);
        }
        assert_eq!(sprays.squares([0.0; 3]).len(), 2);
        for s in sprays.squares([0.0; 3]) {
            assert!(s.at[0] > moved[0] && (s.at[1] - moved[1]).abs() <= 120.0, "{:?}", s.at);
        }
    }

    #[test]
    fn the_smoke_and_its_sound_end_after_a_minute_and_do_not_start_again() {
        let mut sprays = smoked(2, 590, 0.1, UPWARD, [0.0; 3]);
        assert_eq!(sprays.loops().iter().map(|l| (l.1, l.2)).collect::<Vec<_>>(), [("l_mstm.wav", AT)]);
        assert_eq!(sprays.squares([0.0; 3]).len(), 2);
        for _ in 0..11 {
            sprays.engine_smoke(0.1, 2, &[(3, AT, UPWARD)], |_| [0.0; 3]);
        }
        assert!(sprays.squares([0.0; 3]).is_empty() && sprays.loops().is_empty());
        sprays.engine_smoke(0.1, 2, &[(3, AT, UPWARD)], |_| [0.0; 3]);
        assert!(sprays.squares([0.0; 3]).is_empty() && sprays.loops().is_empty());
        // A new round's engine runs, and may die again
        sprays.engine_smoke(0.1, 2, &[], |_| [0.0; 3]);
        sprays.engine_smoke(0.1, 2, &[(3, AT, UPWARD)], |_| [0.0; 3]);
        assert_eq!(sprays.loops().len(), 1);
    }

    #[test]
    fn a_new_round_and_a_level_started_over_have_no_engine_smoke() {
        let mut sprays = smoked(4, 100, 0.01, UPWARD, [0.0; 3]);
        assert!(sprays.restart().squares([0.0; 3]).is_empty());
        sprays.new_round();
        assert!(sprays.squares([0.0; 3]).is_empty() && sprays.loops().is_empty());
    }

    #[test]
    fn a_hit_on_steam_pipe_blows_a_jet_for_two_minutes_and_no_second_one_within_a_hundred_units() {
        let mut sprays = Sprays::default();
        sprays.hit(14, AT, UPWARD, None, 1);
        sprays.update(1.0, &[], |_| (0, 0.0));
        let jet = sprays.squares([0.0; 3]);
        assert_eq!(jet.len(), 6);
        for p in &jet {
            assert!(p.smoke && p.colour == [1.0, 1.0, 1.0, 0.5], "{:?}", p.colour);
            assert!((25.0..=25.0 + 0.75 * 70.0).contains(&p.half));
            let d = dist(p.at, AT);
            assert!(d <= 300.0 * 1.2 * 0.75 && (d == 0.0 || (p.at[1] - AT[1]) / d >= (std::f32::consts::PI * 0.2).cos() - 1e-4), "{:?}", p.at);
        }
        assert_eq!(sprays.loops().iter().map(|c| (c.1, c.2)).collect::<Vec<_>>(), [("l_mstm.wav", AT)]);
        sprays.hit(14, [AT[0] + 99.0, AT[1], AT[2]], UPWARD, None, 2);
        assert_eq!(sprays.loops().len(), 1);
        sprays.hit(14, [AT[0] + 101.0, AT[1], AT[2]], UPWARD, None, 3);
        assert_eq!(sprays.loops().len(), 2);
        sprays.update(118.9, &[], |_| (0, 0.0));
        assert_eq!(sprays.squares([0.0; 3]).len(), 12);
        sprays.update(0.2, &[], |_| (0, 0.0));
        assert_eq!(sprays.squares([0.0; 3]).len(), 6, "the first has run its two minutes, the second a second less");
        sprays.update(1.0, &[], |_| (0, 0.0));
        assert!(sprays.squares([0.0; 3]).is_empty() && sprays.loops().is_empty());
    }

    #[test]
    fn a_hit_on_electrics_sprays_sparks_for_ten_seconds_and_no_second_spray_within_a_hundred_units() {
        let mut sprays = Sprays::default();
        sprays.hit(15, AT, UPWARD, None, 1);
        assert!(sprays.update(0.0, &[], |_| (0, 0.0)).is_empty(), "no sound of its own");
        sprays.hit(15, [AT[0] + 99.0, AT[1], AT[2]], UPWARD, None, 2);
        sprays.update(0.1, &[], |_| (0, 0.0));
        let squares = sprays.squares([0.0; 3]);
        assert_eq!(squares.len(), 6);
        assert!(squares.iter().all(|s| !s.smoke && s.half == 2.0 && s.colour == [1.0; 4] && s.at[1] > AT[1]));
        assert!(sprays.loops().is_empty());
        let mut lit = 0;
        for _ in 0..(60.0 * 9.8) as usize {
            sprays.update(STEP, &[], |_| (0, 0.0));
            lit += usize::from(!sprays.squares([0.0; 3]).is_empty());
        }
        assert!(lit > 40, "the bursts come again: {lit}");
        sprays.update(0.2, &[], |_| (0, 0.0));
        // Gone: a new hit starts a new one
        for _ in 0..600 {
            sprays.update(STEP, &[], |_| (0, 0.0));
            assert!(sprays.squares([0.0; 3]).is_empty());
        }
        sprays.hit(15, AT, UPWARD, None, 1);
        sprays.update(0.0, &[], |_| (0, 0.0));
        assert_eq!(sprays.squares([0.0; 3]).len(), 6);
    }

    #[test]
    fn other_materials_start_no_spray_and_a_level_started_over_has_none() {
        let mut sprays = Sprays::default();
        for record in -1..=21 {
            if record != 14 && record != 15 {
                sprays.hit(record, AT, UPWARD, None, 1);
            }
        }
        sprays.update(0.1, &[], |_| (0, 0.0));
        assert!(sprays.squares([0.0; 3]).is_empty() && sprays.loops().is_empty());
        sprays.hit(14, AT, UPWARD, None, 1);
        assert!(sprays.restart().loops().is_empty());
    }

    // A jet is drawn with the room it stands in, as the map's steam vents are
    #[test]
    fn a_hits_jet_is_drawn_only_with_its_room() {
        let mut sprays = Sprays::default();
        sprays.hit(14, AT, UPWARD, Some(501), 1);
        sprays.update(0.5, &[], |_| (0, 0.0));
        sprays.see(1.0, &[502]);
        assert!(sprays.squares([0.0; 3]).is_empty());
        sprays.see(1.0, &[501]);
        assert_eq!(sprays.squares([0.0; 3]).len(), 6);
        sprays.new_round();
        assert!(sprays.squares([0.0; 3]).is_empty() && sprays.loops().is_empty(), "a new round has no jets");
    }
}
