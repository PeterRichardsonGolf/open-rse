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
    assert_eq!(m, Mark { chest: 0.65 * height, head: Some(0.94 * height), low: 0.3 * height });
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
