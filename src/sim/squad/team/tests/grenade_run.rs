//! The stock team runs from an enemy's grenade
use crate::sim::squad::{FIELD, Member, SIGHT, look_at_grenades, sees_grenade};
use super::*;

/// Where the grenade is: ahead of the team, on the side the cover points cover from
const FROM: V3 = [-300.0, 100.0, 250.0];
const PLACES: [V3; 2] = [[100.0, 0.0, -350.0], [200.0, 0.0, -350.0]];

/// A stock team of `n` on its way, facing where the grenade comes from, with `places` cover points
fn team(n: usize, places: &[V3], steps: &[Step]) -> (Sim, Squad, Vec<usize>) {
    let (mut sim, mut squad) = two_teams(0, n, (-300.0, -200.0), steps);
    (sim.original_brain, sim.plan_execution) = (true, true);
    let mut sht = strips(vec![]);
    let area = &mut sht.rooms[0].areas[0];
    // Each covers whoever is to the +z of it
    area.cover = places.iter().map(|&at| crate::sht::CoverPoint { at, d1: [-1.0, 0.1], d2: [1.0, 0.1], crouch: true }).collect();
    area.grid.cover = vec![(0..places.len() as u16).collect()];
    sim.sht = Some(sht);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for (m, &s) in squad.others[0].members.iter_mut().zip(&slots) {
        let to = sub(FROM, sim.eye(s));
        m.gunner.face_now(yaw_of(to), 0.0);
        sim.players[s].look.0 = crate::sim::quantize(yaw_of(to));
    }
    (sim, squad, slots)
}

/// A grenade in the air, thrown by a terrorist or by the man in `by`
fn toss(sim: &mut Sim, by: usize, def: Option<GrenadeDef>) {
    let by = crate::sim::Occupant { slot: by, joined: 0 };
    let grenade = crate::grenade::Grenade { pos: FROM, vel: [0.0, 300.0, 0.0], fuse: 30.0, spin: 0.0, at_rest: false };
    sim.thrown.push(crate::sim::Thrown { grenade, owner: 0, by, side: None, def: def.map(Rc::new), room: None, flying: Default::default() });
}

fn man<'a>(squad: &'a Squad, slot: usize) -> &'a Member {
    squad.others[0].members.iter().find(|m| m.slot == slot).unwrap()
}

#[test]
fn the_team_sees_it_in_the_air_looks_runs_to_cover_waits_and_goes_on() {
    let (mut sim, mut squad, s) = team(2, &PLACES, &[mv(-300.0, 0.0)]);
    go(&mut sim, &mut squad, 0.1);
    toss(&mut sim, usize::MAX, None);
    go(&mut sim, &mut squad, 0.1);
    assert!(!sim.thrown[0].grenade.at_rest, "still in the air");
    assert!(s.iter().all(|&s| sim.players[s].player.crouched), "the whole team crouches");
    assert!(s.iter().all(|&m| man(&squad, m).grenade_look.is_some()));
    go(&mut sim, &mut squad, 0.5);
    let held: Vec<_> = s.iter().map(|&m| man(&squad, m).refuge.and_then(|r| r.point)).collect();
    assert!(held.iter().all(Option::is_some) && held[0] != held[1], "each to his own place: {held:?}");
    let mut at_place = [None, None];
    let mut left = [None, None];
    for _ in 0..(12.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        for (k, &m) in s.iter().enumerate() {
            if at_place[k].is_none() && PLACES.iter().any(|&p| flat(sim.players[m].player.pos, p) <= 41.0) {
                at_place[k] = Some(sim.time);
            }
            if at_place[k].is_some() && left[k].is_none() && man(&squad, m).refuge.is_none() {
                left[k] = Some(sim.time);
            }
        }
    }
    for k in 0..2 {
        let (came, went) = (at_place[k].expect("came to cover"), left[k].expect("went on"));
        assert!((1.5..2.5).contains(&(went - came)), "waited {} there", went - came);
    }
    assert!(told(&squad).contains(&("MoveTo".to_string(), "done")), "and the plan goes on: {:?}", told(&squad));
}

#[test]
fn with_no_cover_point_they_crouch_where_they_stand() {
    let (mut sim, mut squad, s) = team(2, &[], &[mv(-300.0, 0.0)]);
    go(&mut sim, &mut squad, 0.1);
    toss(&mut sim, usize::MAX, None);
    go(&mut sim, &mut squad, 0.6);
    let at: Vec<V3> = s.iter().map(|&m| sim.players[m].player.pos).collect();
    go(&mut sim, &mut squad, 1.0);
    for (&m, &was) in s.iter().zip(&at) {
        assert!(sim.players[m].player.crouched);
        assert!(flat(sim.players[m].player.pos, was) < 10.0, "stays");
        assert!(man(&squad, m).refuge.is_some());
    }
    go(&mut sim, &mut squad, 3.0);
    assert!(s.iter().all(|&m| man(&squad, m).refuge.is_none() && !sim.players[m].player.crouched), "each grenade is noticed once, and he goes on");
}

#[test]
fn smoke_and_the_teams_own_grenade_are_nothing_to_it() {
    for (by, def) in [(usize::MAX, Some(GrenadeDef::smoke())), (0, None)] {
        let (mut sim, mut squad, s) = team(2, &PLACES, &[mv(-300.0, 0.0)]);
        go(&mut sim, &mut squad, 0.1);
        toss(&mut sim, by, def);
        go(&mut sim, &mut squad, 1.0);
        assert!(s.iter().all(|&m| man(&squad, m).grenade_look.is_none() && man(&squad, m).refuge.is_none()), "{by}");
    }
}

#[test]
fn a_man_on_a_ladder_climbs_on() {
    let (mut sim, mut squad, s) = team(2, &PLACES, &[mv(-300.0, 0.0)]);
    go(&mut sim, &mut squad, 0.1);
    toss(&mut sim, usize::MAX, None);
    for _ in 0..(1.0 / TICK) as usize {
        sim.players[s[1]].ladder = Some(crate::ladder::OnLadder { index: 0, phase: crate::ladder::Phase::On { y: 0.0 }, lateral: 0.0, going_up: true });
        go(&mut sim, &mut squad, TICK);
        assert!(man(&squad, s[1]).refuge.is_none());
    }
    assert!(man(&squad, s[0]).refuge.is_some(), "the other runs");
}

#[test]
fn a_man_at_work_leaves_it_and_the_teams_step_is_taken_up_again() {
    let (mut sim, mut squad, s) = team(2, &PLACES, &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at: [0.0, 0.0, 60.0] }]);
    add_wide_door(&mut sim, 100.0);
    carry(&mut sim, s[1], GrenadeDef::flashbang(), 1);
    let mut winding = false;
    for _ in 0..(20.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if sim.players[s[1]].charge_from.is_some() {
            winding = true;
            break;
        }
    }
    assert!(winding, "{:?}", told(&squad));
    toss(&mut sim, usize::MAX, None);
    let burst = go(&mut sim, &mut squad, 1.0).iter().filter(|e| matches!(e, Event::Flash { .. })).count();
    assert_eq!(burst, 0, "it is put away, not let go");
    assert!(man(&squad, s[1]).refuge.is_some(), "the thrower runs too");
    let events = go(&mut sim, &mut squad, 40.0);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Flash { .. })).count(), 1, "{:?}", told(&squad));
}

// The Elite team's way with a grenade is its own
#[test]
fn an_elite_team_looks_only_once_it_lies_and_does_not_run() {
    let (mut sim, mut squad, s) = team(2, &PLACES, &[mv(-300.0, 0.0)]);
    squad.set_ai(RainbowAi::Elite, 7);
    go(&mut sim, &mut squad, 0.1);
    toss(&mut sim, usize::MAX, None);
    go(&mut sim, &mut squad, 0.3);
    assert!(s.iter().all(|&m| man(&squad, m).grenade_look.is_none()), "in the air it is not looked at");
    go(&mut sim, &mut squad, 6.0);
    assert!(s.iter().all(|&m| man(&squad, m).refuge.is_none()));
}

#[test]
fn the_players_own_team_and_a_watched_man_run_the_same_way() {
    for watched in [false, true] {
        let (mut sim, mut squad) = room(2);
        (sim.original_brain, sim.plan_execution) = (true, true);
        let mut sht = strips(vec![]);
        let area = &mut sht.rooms[0].areas[0];
        area.cover = [PLACES[0], PLACES[1], [300.0, 0.0, -350.0]].iter().map(|&at| crate::sht::CoverPoint { at, d1: [-1.0, 0.1], d2: [1.0, 0.1], crouch: true }).collect();
        area.grid.cover = vec![vec![0, 1, 2]];
        sim.sht = Some(sht);
        if watched {
            assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        }
        go(&mut sim, &mut squad, 0.2);
        // Watched, the player's team is one of the others
        let team = if watched { &mut squad.others[0] } else { &mut squad };
        let slots: Vec<usize> = team.members.iter().map(|m| m.slot).collect();
        assert_eq!(slots.contains(&HUMAN), watched);
        for (m, &s) in team.members.iter_mut().zip(&slots) {
            let to = sub(FROM, sim.eye(s));
            m.gunner.face_now(yaw_of(to), 0.0);
            sim.players[s].look.0 = crate::sim::quantize(yaw_of(to));
        }
        let stood = sim.players[HUMAN].player.pos;
        toss(&mut sim, usize::MAX, None);
        go(&mut sim, &mut squad, 0.6);
        let team = if watched { &squad.others[0] } else { &squad };
        assert!(team.members.iter().all(|m| m.refuge.is_some()), "watched {watched}");
        if !watched {
            assert!(flat(sim.players[HUMAN].player.pos, stood) < 1.0 && !sim.players[HUMAN].player.crouched, "the man the player plays does nothing by himself");
        }
    }
}

// The sight line goes to the grenade itself: lying on a real level's floor it is still seen, and behind a wall not
#[test]
fn a_grenade_lying_on_a_real_floor_is_noticed_and_one_behind_a_wall_is_not() {
    let Some((mut sim, spawns)) = level("cl07") else { return };
    sim.npcs.retain(|n| n.mind.is_none());
    let mut squad = Squad::new(None);
    sim.original_brain = true;
    assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 1).len(), 1);
    go(&mut sim, &mut squad, 0.5);
    let slot = squad.members[0].slot;
    let eye = sim.eye(slot);
    let feet = sim.players[slot].player.pos;
    // The level ways from his eye, 16 of them: the longest open one, and the nearest wall
    let ways: Vec<(V3, f32)> = (0..16)
        .map(|k| {
            let a = k as f32 * std::f32::consts::TAU / 16.0;
            let dir = [a.cos(), 0.0, a.sin()];
            (dir, sim.world.raycast_hit(eye, dir, 2000.0).map_or(2000.0, |h| h.dist))
        })
        .collect();
    let open = *ways.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    let wall = *ways.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    assert!(open.1 > 200.0 && wall.1 < 700.0, "no scene here: {open:?} {wall:?}");
    let along = |(dir, _): (V3, f32), d: f32| [feet[0] + dir[0] * d, feet[1] + 100.0, feet[2] + dir[2] * d];
    let by = crate::sim::Occupant { slot: usize::MAX, joined: 0 };
    let grenade = crate::grenade::Grenade { pos: along(open, (open.1 * 0.5).min(400.0)), vel: [0.0; 3], fuse: 60.0, spin: 0.0, at_rest: false };
    sim.thrown.push(crate::sim::Thrown { grenade, owner: 0, by, side: None, def: None, room: None, flying: Default::default() });
    go(&mut sim, &mut squad, 3.0);
    let lies = sim.thrown[0].grenade.pos;
    assert!(sim.thrown[0].grenade.at_rest, "still moving at {lies:?}");
    let floor = sim.world.ground_at(lies[0], lies[2], lies[1] + 50.0).expect("a floor under it");
    eprintln!("lies {:.2} over the floor, {:.0} from the eye", lies[1] - floor, dist3(sim.eye(slot), lies));
    let sees = |sim: &Sim, squad: &mut Squad, at: V3| {
        let to = sub(at, sim.eye(slot));
        squad.members[0].gunner.face_now(yaw_of(to), 0.0);
        sees_grenade(sim, &squad.members[0], at, FIELD, SIGHT)
    };
    assert!(sees(&sim, &mut squad, lies), "lying at {lies:?}, eye {:?}", sim.eye(slot));
    let beyond = along(wall, wall.1 + 100.0);
    assert!(!sees(&sim, &mut squad, [beyond[0], lies[1], beyond[2]]), "seen through the wall {wall:?}");
}

// An Elite team's look keeps its point a little above the grenade
#[test]
fn an_elite_teams_look_at_a_grenade_still_goes_over_it() {
    let (mut sim, mut squad, s) = team(1, &[], &[mv(-300.0, 0.0)]);
    go(&mut sim, &mut squad, 0.1);
    // The level's own geometry alone says what hides
    sim.original_brain = false;
    open_ground(&mut sim);
    go(&mut sim, &mut squad, 1.0);
    let eye = sim.eye(s[0]);
    // A box whose top is just over the sight line to the grenade and under the line to 10 over it
    let g = [eye[0], 100.0, eye[2] + 400.0];
    let top = (eye[1] + g[1]) * 0.5 + 3.0;
    let wall = ([eye[0] - 100.0, 0.0, eye[2] + 199.0], [eye[0] + 100.0, top, eye[2] + 201.0]);
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[wall]);
    squad.others[0].members[0].gunner.face_now(yaw_of(sub(g, eye)), 0.0);
    let m = &squad.others[0].members[0];
    assert!(!sees_grenade(&sim, m, g, FIELD, SIGHT), "the grenade itself is hidden");
    let by = crate::sim::Occupant { slot: usize::MAX, joined: 0 };
    let grenade = crate::grenade::Grenade { pos: g, vel: [0.0; 3], fuse: 30.0, spin: 0.0, at_rest: true };
    sim.thrown.push(crate::sim::Thrown { grenade, owner: 0, by, side: None, def: None, room: None, flying: Default::default() });
    let mut watch = Default::default();
    look_at_grenades(&sim, &mut watch, &mut squad.others[0].members, &[0], 1.0);
    assert!(squad.others[0].members[0].grenade_look.is_some(), "an elite team sees it");
}
