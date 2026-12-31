use super::*;
use crate::sim::squad::tests::level;
use super::{WAYS, ways, measure_by};

/// The parts of terrorist `i` a round level with `y` above his floor strikes, from every way round
fn strikes_both(sim: &Sim, i: usize, y: f32) -> [Option<BodyPart>; WAYS] {
    let n = &sim.npcs[i];
    ways().map(|dir: V3| {
        let origin = [n.pos[0] - dir[0] * 300.0, n.floor + y, n.pos[2] - dir[2] * 300.0];
        sim.characters.as_ref().and_then(|c| c.raycast(n, sim.time, sim.fall_clock(), origin, dir)).map(|h| h.part)
    })
}

/// Whether a round level with `y` strikes one of `of`, from the side or the front
fn strikes(sim: &Sim, i: usize, y: f32, of: &[BodyPart]) -> bool {
    strikes_both(sim, i, y).iter().flatten().any(|p| of.contains(p))
}

// The owner's runs: a teammate aimed level over a kneeling terrorist, and head shots missed over
// and under. The body a stance and an actor's scale leave is shot at, and the mark is on it.
#[test]
fn the_mark_is_on_the_body_however_he_stands() {
    let Some((mut sim, _)) = level("bt02") else { return };
    let Some(i) = sim.npcs.iter().position(|n| n.mind.is_some()) else { return };
    if sim.characters.is_none() {
        return;
    }
    let (mut over_by_height, mut headless) = (Vec::new(), Vec::new());
    for stance in [Stance::Stand, Stance::Kneel, Stance::Squat, Stance::Cower, Stance::Sit, Stance::Slouch, Stance::Lean] {
        for scale in [1.0, 0.92] {
            sim.npcs[i].stance = Some(stance);
            sim.npcs[i].scale = [1.0, scale, 1.0];
            sim.npcs[i].aiming = false;
            let marks = Marks::default();
            let mark = marks.of(&sim, i);
            // A man curled up has no torso to strike: any part of him
            assert!(
                strikes(&sim, i, mark.chest, &[BodyPart::Torso, BodyPart::Abdomen]) || strikes_both(&sim, i, mark.chest).iter().any(Option::is_some),
                "{stance:?} at {scale}: the chest mark {mark:?} strikes nothing"
            );
            match mark.head {
                Some(y) => assert!(strikes(&sim, i, y, &[BodyPart::Head]), "{stance:?} at {scale}: the head mark {mark:?}"),
                None => headless.push(stance),
            }
            assert!(strikes_both(&sim, i, mark.low).iter().any(Option::is_some), "{stance:?} at {scale}: the low mark {mark:?}");
            // What the stance's height alone gave
            let old = by_height(&sim, i);
            if !strikes_both(&sim, i, old.chest).iter().any(Option::is_some) {
                over_by_height.push(format!("{stance:?}"));
            }
        }
    }
    println!("the old chest missed: {over_by_height:?}; no head to aim at: {headless:?}");
    // The heights alone aimed over a man cowering or sitting, where nothing of him is
    assert!(over_by_height.iter().any(|s| s == "Cower") && over_by_height.iter().any(|s| s == "Sit"), "{over_by_height:?}");
}

#[test]
fn without_a_model_the_mark_is_the_height_the_stance_gives() {
    let (mut sim, _squad) = crate::sim::squad::tests::room(1);
    sim.npcs.push(crate::sim::squad::tests::terrorist_at([0.0, 0.0, 300.0]));
    let marks = Marks::default();
    let m = marks.of(&sim, 0);
    let height = sim.world.params().body_height(false);
    assert_eq!(m, Mark { chest: 0.65 * height, head: Some(0.94 * height), low: 0.3 * height, aside: [[0.0; 2]; 3] });
    sim.npcs[0].stance = Some(Stance::Kneel);
    let m = marks.of(&sim, 0);
    let height = sim.world.params().body_height(true);
    assert_eq!(m.chest, 0.65 * height);
}

// His weapon up, a standing man's near arm hides his head from the side and the front: the head is
// still found from the way round, as a member sees it from where he stands
#[test]
fn a_terrorist_with_his_weapon_up_still_has_a_head_to_aim_at() {
    let Some((mut sim, _)) = level("rm10") else { return };
    sim.npcs.retain(|n| n.mind.is_none());
    sim.npcs.push(crate::sim::squad::tests::terrorist_at([32447.0, 32767.0, 30007.0]));
    if sim.characters.is_none() {
        return;
    }
    for aiming in [false, true] {
        sim.npcs[0].aiming = aiming;
        let mark = Marks::default().of(&sim, 0);
        let head = mark.head.unwrap_or_else(|| panic!("aiming {aiming}: no head in {mark:?}"));
        assert!(strikes(&sim, 0, head, &[BodyPart::Head]), "aiming {aiming}: the head mark {mark:?}");
    }
}

// Measuring a body shoots at him many times round (`measure`): each shot is level, so it can only strike the triangles at
// its height. The mark must be the same one however the shots are tested, and far fewer triangles be tested.
#[test]
fn a_mark_measured_by_height_is_the_one_measured_against_every_triangle() {
    let Some((mut sim, _)) = level("bt02") else { return };
    if sim.characters.is_none() {
        return;
    }
    let mut checked = 0;
    let bodies: Vec<usize> = (0..sim.npcs.len()).filter(|&i| sim.npcs[i].mind.is_some()).collect();
    for i in bodies {
        for stance in [None, Some(Stance::Kneel), Some(Stance::Squat), Some(Stance::Cower), Some(Stance::Sit), Some(Stance::Slouch), Some(Stance::Lean)] {
            for aiming in [false, true] {
                for scale in [1.0, 0.92, 1.2] {
                    sim.npcs[i].stance = stance;
                    sim.npcs[i].aiming = aiming;
                    sim.npcs[i].scale = [1.0, scale, 1.0];
                    assert_eq!(measure_by(&sim, i, true), measure_by(&sim, i, false), "terrorist {i} {stance:?} aiming {aiming} scale {scale}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 0);
}

#[test]
fn measuring_a_body_tests_a_fraction_of_its_triangles() {
    let Some((sim, _)) = level("bt02") else { return };
    let Some(i) = sim.npcs.iter().position(|n| n.mind.is_some()) else { return };
    if sim.characters.is_none() {
        return;
    }
    let tests = |fast: bool| {
        let before = crate::combat::RAY_TESTS.with(|n| n.get());
        let mark = measure_by(&sim, i, fast);
        (crate::combat::RAY_TESTS.with(|n| n.get()) - before, mark)
    };
    let (all, slow) = tests(false);
    let (listed, fast) = tests(true);
    assert_eq!(fast, slow);
    assert!(all > 100_000, "the full scan tested only {all}");
    assert!(listed * 8 < all, "listed by height {listed} tests, every triangle {all}");
}

/// Proof by hand (--ignored, game data), beside `which_parts_of_a_man_each_place_sees`: the mark the elite look measures on
/// the man's own model, the heights at which a shot meets his head, and when each man first has a clear line to those
/// heights. `RR_RAY_MAP`, `RR_RAY_MAN` and `RR_RAY_FROM` as there; `RR_RAY_MISSION` is the mission's file, `RR_RAY_TEAM`
/// the name of his team in its hunt roster.
#[test]
#[ignore]
fn which_parts_of_a_man_each_place_sees_measured() {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let point = |text: &str| -> V3 {
        let v: Vec<f32> = text.split(',').map(|n| n.trim().parse().expect("a number")).collect();
        [v[0], v[1], v[2]]
    };
    let (map, mission, team) = (env("RR_RAY_MAP"), env("RR_RAY_MISSION"), env("RR_RAY_TEAM"));
    let man = point(&env("RR_RAY_MAN"));
    let from = env("RR_RAY_FROM");
    // The viewers' logged places: who, when, and his feet
    let places: Vec<(&str, f32, V3)> = from
        .split(';')
        .filter(|f| !f.trim().is_empty())
        .map(|f| {
            let (name, at) = f.split_once(':').expect("a name and x,y,z");
            let (who, t) = name.split_once('@').expect("a name and its seconds");
            (who, t.parse().expect("seconds"), point(at))
        })
        .collect();
    let mut sim = logged_man(&map, mission, &team, man);
    let params = sim.world.params();
    let (height, eye_up) = (params.body_height(false), params.eye(false));
    // As the logged man stood: the sixteenth placed, which sets where his idle is
    (sim.npcs[0].pos, sim.npcs[0].floor, sim.npcs[0].stagger) = (man, man[1], 16.0 * 0.73);
    println!("measured: scale {:?}, body height {height}", sim.npcs[0].scale);
    let ways_of = |sim: &Sim| -> Option<(f32, f32)> {
        let chars = sim.characters.as_ref()?;
        let n = &sim.npcs[0];
        let (model, rig) = chars.body(n);
        let rig = rig?;
        let verts = chars.pose(n, sim.time, sim.fall_clock(), Characters::idle_frame(n, sim.time));
        let place = chars.placement(n);
        let shots = combat::LevelShots::new(model, &verts);
        let heights: Vec<f32> = (0..=(TALLEST / STEP) as usize)
            .map(|k| k as f32 * STEP)
            .filter(|&y| {
                ways().iter().any(|dir| {
                    let origin = [n.pos[0] - dir[0] * BACK, n.floor + y, n.pos[2] - dir[2] * BACK];
                    combat::raycast_character_level(&shots, model, &rig.skeleton, &rig.skin, &verts, &place, origin, *dir).is_some_and(|h| h.part == BodyPart::Head)
                })
            })
            .collect();
        Some((*heights.first()?, *heights.last()?))
    };
    let mut names: Vec<&str> = places.iter().map(|p| p.0).collect();
    names.dedup();
    names.sort_unstable();
    names.dedup();
    let start = places.iter().map(|p| p.1).fold(f32::MAX, f32::min);
    let end = places.iter().map(|p| p.1).fold(f32::MIN, f32::max);
    for aiming in [false, true] {
        // Where each viewer first had a clear line: to the measured head, to the highest struck head height, and to any of
        // the three points the look tries
        let mut first: Vec<[Option<(f32, f32)>; 3]> = vec![[None; 3]; names.len()];
        let mut t = start;
        while t <= end {
            sim.time = t;
            sim.npcs[0].aiming = aiming;
            let p0 = at_time(&places, "p0", t).unwrap_or(man);
            sim.npcs[0].yaw = (p0[0] - man[0]).atan2(p0[2] - man[2]).to_degrees();
            let mark = measure(&sim, 0);
            let head_range = ways_of(&sim);
            let mark_or = mark.unwrap_or_else(|| by_height(&sim, 0));
            if (467.0..=470.0).contains(&t) && ((t * 10.0).round() as i64) % 5 == 0 {
                let share = |y: f32| y / height;
                println!(
                    "measured aiming {aiming} at {t:.1}: from the model {}, chest {:.0} ({:.2}), head {:?} ({:?}), low {:.0} ({:.2}), head struck from and to {head_range:?} of {height}",
                    mark.is_some(), mark_or.chest, share(mark_or.chest), mark_or.head, mark_or.head.map(share), mark_or.low, share(mark_or.low),
                );
            }
            for (k, who) in names.iter().enumerate() {
                let Some(feet) = at_time(&places, who, t) else { continue };
                let eye = [feet[0], feet[1] + eye_up, feet[2]];
                let clear = |y: f32| sim.sees_clear(eye, [man[0], man[1] + y, man[2]]);
                let found = [
                    mark_or.head.is_some_and(&clear),
                    head_range.is_some_and(|r| clear(r.1)),
                    clear(mark_or.chest) || mark_or.head.is_some_and(&clear) || clear(mark_or.low),
                ];
                let away = ((eye[0] - man[0]).powi(2) + (eye[2] - man[2]).powi(2)).sqrt();
                for (slot, clear) in first[k].iter_mut().zip(found) {
                    if clear && slot.is_none() {
                        *slot = Some((t, away));
                    }
                }
            }
            t += 0.1;
        }
        for (who, [head, top, look]) in names.iter().zip(first) {
            println!("measured aiming {aiming}: {who} first clear (seconds, units): head {head:?}, top of struck head {top:?}, the look's three points {look:?}");
        }
    }
}

/// The level with its mission's characters, and in it the one man of the hunt team `team`, standing with his feet at `man`
fn logged_man(map: &str, mission: String, team: &str, man: V3) -> Sim {
    let setup = crate::net::proto::Setup { map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), mission: Some(mission), respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim_placing(&setup, |mission, _, world, characters| {
        let mut roster = crate::mission::read(mission)?;
        roster.retain(|t| t.name == team);
        let mut rng = 7;
        let mut one = crate::mission::hunt(&roster, 1, &mut rng);
        for t in &mut one {
            t.starts = vec![(man, 0.0)];
            t.members.iter_mut().for_each(|m| m.stance = Stance::Stand);
        }
        Ok(crate::sim::characters::place_terrorists(&one, 7, &crate::mission::Setting::default(), world, characters))
    })
    .expect("the level and the mission load");
    let read = crate::map::read(std::path::Path::new(map)).unwrap();
    sim.sht = Some(crate::sht::read_with_planes(std::path::Path::new(map), &read).unwrap());
    assert_eq!(sim.npcs.len(), 1, "no man of team {team}");
    sim
}

/// Proof by hand (--ignored, game data): the share of rounds from a viewer's place that strike the man's head, and any of
/// him, aimed at a height of his head, with the round thrown within a spread as the gun throws it and stopped by the level.
/// The variables of `which_parts_of_a_man_each_place_sees_measured`; the viewer is p0 at `RR_RAY_AT` seconds (a list).
#[test]
#[ignore]
fn hits_per_round_at_a_height_of_the_head() {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let point = |text: &str| -> V3 {
        let v: Vec<f32> = text.split(',').map(|n| n.trim().parse().expect("a number")).collect();
        [v[0], v[1], v[2]]
    };
    let man = point(&env("RR_RAY_MAN"));
    let sim = logged_man(&env("RR_RAY_MAP"), env("RR_RAY_MISSION"), &env("RR_RAY_TEAM"), man);
    let from = env("RR_RAY_FROM");
    let places: Vec<(&str, f32, V3)> = from
        .split(';')
        .filter_map(|f| {
            let (name, at) = f.split_once(':')?;
            let (who, t) = name.split_once('@')?;
            Some((who, t.parse().ok()?, point(at)))
        })
        .collect();
    let chars = sim.characters.as_ref().expect("the characters");
    let n = &sim.npcs[0];
    let eye_up = sim.world.params().eye(false);
    let bottom = by_height(&sim, 0).head.expect("a head");
    let middle = {
        let heights: Vec<f32> = (0..=(TALLEST / STEP) as usize)
            .map(|k| k as f32 * STEP)
            .filter(|&y| {
                ways().iter().any(|dir| {
                    let origin = [n.pos[0] - dir[0] * BACK, n.floor + y, n.pos[2] - dir[2] * BACK];
                    chars.raycast(n, sim.time, sim.fall_clock(), origin, *dir).is_some_and(|h| h.part == BodyPart::Head)
                })
            })
            .collect();
        (heights.first().expect("a head is struck") + heights.last().unwrap()) / 2.0
    };
    // The spread at the man, units: the widest a head alone is fired with, and half that
    for at in env("RR_RAY_AT").split(',').map(|t| t.trim().parse::<f32>().expect("seconds")) {
        let feet = at_time(&places, "p0", at).expect("p0 then");
        let eye = [feet[0], feet[1] + eye_up, feet[2]];
        for wide in [crate::sim::HIT_RADIUS, crate::sim::HIT_RADIUS / 2.0] {
            for (label, up) in [("bottom edge", bottom), ("middle", middle)] {
                let to = [man[0], man[1] + up, man[2]];
                let dist = ((to[0] - eye[0]).powi(2) + (to[1] - eye[1]).powi(2) + (to[2] - eye[2]).powi(2)).sqrt();
                let dir = [0, 1, 2].map(|k| (to[k] - eye[k]) / dist);
                let aim = crate::sim::aim::Aim { angle: wide / dist, ..Default::default() };
                let (mut head, mut any) = (0, 0);
                let mut rng = 7u64;
                const ROUNDS: u32 = 4000;
                for _ in 0..ROUNDS {
                    let mut u = [0.0; 3];
                    for v in &mut u {
                        *v = (crate::util::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
                    }
                    let (off, round) = aim.throw(u);
                    let way = crate::sim::deflect(dir, off, round);
                    let Some(hit) = chars.raycast(n, sim.time, sim.fall_clock(), eye, way) else { continue };
                    if sim.shot_reach(eye, [0, 1, 2].map(|k| eye[k] + way[k] * hit.distance)) < hit.distance - 1.0 {
                        continue;
                    }
                    any += 1;
                    head += u32::from(hit.part == BodyPart::Head);
                }
                println!(
                    "hits at {at:.1} s, {dist:.0} away, spread {wide:.1}, aimed at the {label} ({up:.0}): head {:.3} any {:.3} a round",
                    head as f32 / ROUNDS as f32, any as f32 / ROUNDS as f32,
                );
            }
        }
    }
}

/// Where the viewer `who` stood at `t`, between his logged places
fn at_time(places: &[(&str, f32, V3)], who: &str, t: f32) -> Option<V3> {
    let way: Vec<(f32, V3)> = places.iter().filter(|p| p.0 == who).map(|p| (p.1, p.2)).collect();
    way.windows(2).find(|w| (w[0].0..=w[1].0).contains(&t)).map(|w| {
        let f = (t - w[0].0) / (w[1].0 - w[0].0).max(1e-3);
        [0, 1, 2].map(|k| w[0].1[k] + (w[1].1[k] - w[0].1[k]) * f)
    })
}

/// The share of level-headed rounds with no spread that strike terrorist `i` at `to`, from 16 ways at 2, 6 and 20 m
fn share_struck(sim: &Sim, i: usize, to: V3) -> f32 {
    let (n, chars) = (&sim.npcs[i], sim.characters.as_ref().unwrap());
    let (mut hit, mut rounds) = (0, 0);
    for far in [200.0f32, 600.0, 2000.0] {
        for k in 0..16 {
            let turn = (k as f32 * 22.5).to_radians();
            let from = [to[0] + turn.sin() * far, n.floor + 150.0, to[2] + turn.cos() * far];
            let way = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
            let long = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt();
            rounds += 1;
            hit += u32::from(chars.raycast(n, sim.time, sim.fall_clock(), from, way.map(|w| w / long)).is_some());
        }
    }
    hit as f32 / rounds as f32
}

/// Sets terrorist `i` `k` sixths through `motion`, a gesture or the reaction to a hit. False when it is not loaded
fn playing(sim: &mut Sim, i: usize, motion: &'static str, gesture: bool, k: u32) -> bool {
    let length = sim.characters.as_ref().unwrap().frames_of(motion).map_or(0.0, |f| f / 30.0);
    sim.time = 20.0;
    let since = 20.0 - length * (k as f32 + 0.5) / 6.0;
    let n = &mut sim.npcs[i];
    n.gesture = gesture.then_some((motion, since));
    n.health.state = if gesture { NpcState::Idle } else { NpcState::Reacting { motion, start: since } };
    length > 0.0
}

// The owner's round: kneeling men startled or stunned were shot through where they stood a moment before, 2 hits in 27.
// While a gesture or the reaction to a hit plays, the body is not where the column's mark was measured
#[test]
fn the_mark_is_on_the_posed_body_while_a_gesture_or_a_reaction_plays() {
    let Some((mut sim, _)) = level("bt02") else { return };
    let Some(i) = sim.npcs.iter().position(|n| n.mind.is_some()) else { return };
    if sim.characters.is_none() {
        return;
    }
    let gestures = ["tar_c1", "tar_c2", "tar_u1", "tar_u2", "tic_1", "tic_3", "rr_1", "rr_2", "rr_6", "tia_2", "tib_1"].map(|m| (m, true));
    let mut missed = Vec::new();
    let mut played = 0;
    for stance in [Stance::Stand, Stance::Kneel] {
        for (motion, gesture) in gestures.into_iter().chain(["rhwc_br", "rhwc_bf"].map(|m| (m, false))) {
            let (mut chest, mut head, mut low) = (1.0f32, 1.0f32, 1.0f32);
            for k in 0..6 {
                (sim.npcs[i].stance, sim.npcs[i].aiming) = (Some(stance), true);
                if !playing(&mut sim, i, motion, gesture, k) {
                    continue;
                }
                played += 1;
                // Each frame as a tick of its own would have it
                let mark = Marks::default().of(&sim, i);
                let n = &sim.npcs[i];
                chest = chest.min(share_struck(&sim, i, mark.chest_at(n)));
                low = low.min(share_struck(&sim, i, mark.low_at(n)));
                head = head.min(mark.head_at(n).map_or(1.0, |p| share_struck(&sim, i, p)));
            }
            if chest < 0.95 || head < 0.95 || low < 0.9 {
                missed.push(format!("{stance:?} {motion}: chest {chest:.2} head {head:.2} low {low:.2}"));
            }
        }
    }
    assert!(played > 100, "only {played} poses played");
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn a_mark_kept_from_before_a_gesture_serves_after_it_and_not_during_it() {
    let Some((mut sim, _)) = level("bt02") else { return };
    let Some(i) = sim.npcs.iter().position(|n| n.mind.is_some()) else { return };
    if sim.characters.is_none() {
        return;
    }
    let marks = Marks::default();
    (sim.npcs[i].stance, sim.time) = (Some(Stance::Kneel), 19.0);
    let before = marks.of(&sim, i);
    assert!(playing(&mut sim, i, "tar_c2", true, 3));
    let during = marks.of(&sim, i);
    assert_ne!(during.chest_at(&sim.npcs[i]), before.chest_at(&sim.npcs[i]));
    sim.npcs[i].gesture = None;
    assert_eq!(marks.of(&sim, i), before);
}

// Every member who looks at him asks for his mark, several times a tick: he is posed once for them all
#[test]
fn a_gesturing_man_is_posed_once_a_tick() {
    let Some((mut sim, _)) = level("bt02") else { return };
    let Some(i) = sim.npcs.iter().position(|n| n.mind.is_some()) else { return };
    if sim.characters.is_none() {
        return;
    }
    assert!(playing(&mut sim, i, "tar_c2", true, 2));
    let marks = Marks::default();
    let posed = || super::POSED.with(|p| p.get());
    let before = posed();
    let first = marks.of(&sim, i);
    for _ in 0..7 {
        assert_eq!(marks.of(&sim, i), first);
    }
    assert_eq!(posed() - before, 1);
    sim.time += crate::sim::TICK;
    marks.of(&sim, i);
    assert_eq!(posed() - before, 2);
    // What a posing costs, for the report
    let started = std::time::Instant::now();
    for _ in 0..1000 {
        sim.time += crate::sim::TICK;
        marks.of(&sim, i);
    }
    println!("POSE {:.1} us each", started.elapsed().as_secs_f64() * 1000.0);
}

// The owner's M48 hunt: nine rounds past a kneeling man with his gun up. The head's mark was beside his head, and the
// chest's at the top edge of his torso, on every body with every weapon
#[test]
fn a_kneeling_man_with_his_gun_up_is_aimed_at_where_his_head_and_chest_are() {
    let Some((mut sim, _)) = level("bt02") else { return };
    if sim.characters.is_none() {
        return;
    }
    let mut kinds = Vec::new();
    for (i, n) in sim.npcs.iter().enumerate().filter(|(_, n)| n.mind.is_some()) {
        if !kinds.iter().any(|k: &(_, usize)| k.0 == n.body) {
            kinds.push((n.body, i));
        }
    }
    let weapons = sim.characters.as_ref().unwrap().weapons.len();
    let mut missed = Vec::new();
    for &(body, i) in &kinds {
        for weapon in 0..weapons {
            sim.time = 20.0;
            let n = &mut sim.npcs[i];
            (n.stance, n.aiming, n.walking, n.aim_since, n.weapon, n.gesture) = (Some(Stance::Kneel), true, false, -10.0, Some(weapon), None);
            let mark = Marks::default().of(&sim, i);
            let n = &sim.npcs[i];
            let head = mark.head_at(n).map_or(1.0, |p| share_struck(&sim, i, p));
            // And a gun a little off the chest, as a hand holds it
            let chest = mark.chest_at(n);
            let off = [[0.0, 10.0, 0.0], [0.0, -10.0, 0.0], [10.0, 0.0, 0.0], [0.0, 0.0, 10.0]]
                .map(|d| share_struck(&sim, i, [chest[0] + d[0], chest[1] + d[1], chest[2] + d[2]]));
            let off = off.iter().sum::<f32>() / off.len() as f32;
            if head < 0.95 || off < 0.85 || share_struck(&sim, i, mark.low_at(n)) < 0.9 {
                missed.push(format!("body {body:?} weapon {weapon}: head {head:.2} chest 10 off {off:.2} low {:.2}", share_struck(&sim, i, mark.low_at(n))));
            }
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}
