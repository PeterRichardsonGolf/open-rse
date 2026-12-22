//! A bot's sight stops where a bullet does (`Sim::bullet_sight`): on EP06 a prop's face that a bullet stops at, in a room the
//! sight test did not take, let a man see a terrorist he then shot into the prop at, and a terrorist see the men.

use std::path::Path;

use super::*;

/// EP06 as the game builds it with no mission file of its own, with one man in the room the mark's squad started in
fn ep06() -> Option<Sim> {
    let (map, model) = ("data/map/ep06/ep06.map", "data/character/team_hrt/blue_M_a.CRP");
    if !Path::new(map).exists() || !Path::new(model).exists() {
        println!("skipped: no EP06 data");
        return None;
    }
    let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).expect("ep06 builds");
    assert_eq!(sim.add_player([32827.0, 32897.0, 32199.0]), Some(0));
    Some(sim)
}

/// Eyes on a lattice of `step` round `at` (over the floor, one eye height up) with a line to `to` of a length that is a
/// sighting's: the ones where sight reaches `to` but a bullet stops short of it, and those where sight stops later than a
/// bullet does at all, as (eye, distance, sight reach, bullet reach)
fn disagreements(sim: &Sim, at: V3, to: V3, reach: f32, step: f32, eye_up: f32) -> (usize, Vec<(V3, f32, f32, f32)>, Vec<(V3, f32, f32, f32)>) {
    let (mut n, mut leaks, mut later) = (0, Vec::new(), Vec::new());
    let mut x = -reach;
    while x <= reach {
        let mut z = -reach;
        while z <= reach {
            let p = [at[0] + x, at[1], at[2] + z];
            if let Some(f) = sim.world.ground_at(p[0], p[2], p[1] + 100.0).filter(|f| (f - at[1]).abs() < 150.0) {
                let eye = [p[0], f + eye_up, p[2]];
                let d = dist3(eye, to);
                if d < 3500.0 && d > 100.0 {
                    n += 1;
                    let (sight, bullet) = (sim.bot_sight_reach(eye, to), sim.shot_reach(eye, to));
                    if sight >= d - 30.0 && bullet < d - 30.0 {
                        leaks.push((eye, d, sight, bullet));
                    }
                    if sight > bullet + 1.0 {
                        later.push((eye, d, sight, bullet));
                    }
                }
            }
            z += step;
        }
        x += step;
    }
    (n, leaks, later)
}

/// A squad man's eye (the mark's first shooter stood about here) to the terrorist's chest 17 m off, and a terrorist's eye
/// (his place) to a man's chest: without the rule some lines are seen through a face a bullet stops at; with it none is.
#[test]
fn a_squad_mans_and_a_terrorists_sight_stop_where_a_bullet_does() {
    let Some(mut sim) = ep06() else { return };
    let lines = [
        ("a squad man", [32827.0, 32897.0, 32199.0], [32186.0, 33217.0, 33738.0], 165.0),
        ("a terrorist", [32186.0, 33117.0, 33738.0], [32765.0, 33014.0, 32079.0], 165.0),
    ];
    for (who, at, to, eye_up) in lines {
        sim.bullet_sight = false;
        let (n, leaks, _) = disagreements(&sim, at, to, 1000.0, 20.0, eye_up);
        println!("BULLETSIGHT {who}: spots {n}, leaks without the rule {}", leaks.len());
        assert!(!leaks.is_empty(), "{who}: the room-limited sight has lines through a face a bullet stops at");
        sim.bullet_sight = true;
        let (_, leaks, later) = disagreements(&sim, at, to, 1000.0, 20.0, eye_up);
        println!("BULLETSIGHT {who}: leaks with the rule {}", leaks.len());
        assert!(leaks.is_empty(), "{who}: with the rule sight reaches no point a bullet stops short of, such as {:?}", leaks.first());
        assert!(later.is_empty(), "{who}: with the rule sight never reaches further than a bullet, such as {:?}", later.first());
    }
}

/// With the rule sight is never longer than before: it stops at the nearer of the faces of the rooms about and the faces
/// a bullet stops at.
#[test]
fn the_rule_only_shortens_sight() {
    let Some(mut sim) = ep06() else { return };
    let (at, to) = ([32827.0, 32897.0, 32199.0], [32186.0, 33217.0, 33738.0]);
    let mut spots = 0;
    for x in (-600..=600).step_by(40) {
        for z in (-600..=600).step_by(40) {
            let eye = [at[0] + x as f32, at[1] + 165.0, at[2] + z as f32];
            sim.bullet_sight = false;
            let before = sim.bot_sight_reach(eye, to);
            sim.bullet_sight = true;
            let after = sim.bot_sight_reach(eye, to);
            assert!(after <= before + 1e-3, "eye {eye:?}: sight reached {after} with the rule and {before} without");
            spots += 1;
        }
    }
    assert!(spots > 100);
}
