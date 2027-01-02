//! A round goes on through a man it has struck (`Sim::through_people`), turns a little after what it went through,
//! and a man who is falling still stops it. The chart here is made up: 9mm ball spends little on a person, the
//! hollow point more than it has.

use super::*;
use crate::mission::Alertness;
use crate::sim::aim::MP5K;
use crate::sim::characters::Npc;
use crate::sim::terrorist::Mind;

/// Ball: 0.1 a unit of thickness. Hollow point: 10. A row that wounds from 950 up, and one below it that does nothing
const CHART: &str = "BeginList
    9mmP(FMJ) 0 0
        0.1
        1000 0
        100 100
        0 0 0
        0 0
        BeginList EndList
    9mmP(JHP) 0 0
        10
        1000 0
        100 100
        0 0 0
        0 0
        BeginList EndList
    EndList
    BeginChart
    0 2000
        BeginList EndList
    EndChart
    BeginChart
    1 950
        0
        BeginList
        EndList
    950 2000
        0
        BeginList
        head BeginList wounded 1 100 EndList
        chest BeginList wounded 1 100 EndList
        abdomen BeginList wounded 1 100 EndList
        legs BeginList wounded 1 100 EndList
        arms BeginList wounded 1 100 EndList
        EndList
    EndChart";

/// The MP5's file, firing `round`
pub(super) fn gun(round: &str) -> Rc<crate::weapon::Weapon> {
    let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"{round}\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
    Rc::new(crate::weapon::parse(&text).unwrap())
}

fn long(v: V3) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

const EYE: V3 = [0.0, 130.0, 350.0];
const AHEAD: V3 = [0.0, 0.0, -1.0];

fn man(z: f32) -> Npc {
    Npc { pos: [0.0, 100.0, z], floor: 0.0, yaw: 0.0, stance: Some(crate::mission::Stance::Stand), mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)), ..Default::default() }
}

/// An open floor with a wall at z -350, the made-up bodies, men at each of `men` along the shot's line, and the
/// player off to one side with the gun of `round`
fn line_of(men: &[f32], round: &str, rule: bool) -> Sim {
    let mut sim = super::tests::demo();
    sim.world = CollisionWorld::floor_with_boxes(0.0, 2000.0, &[([-200.0, 0.0, -360.0], [200.0, 300.0, -350.0])]);
    let mut chars = characters::limb_tests::solid_puppet();
    chars.weapons.push(("test.wpn".to_string(), (*gun(round)).clone()));
    (chars.arm_sets, chars.weapon_arms) = (Vec::new(), vec![0]);
    sim.characters = Some(chars);
    sim.npcs = men.iter().map(|&z| man(z)).collect();
    sim.players[0].player.pos = [300.0, 0.0, 300.0];
    sim.arm(0, &[(gun(round), 3)]);
    sim.gunfire = Some(crate::gfcm::parse(CHART).unwrap());
    sim.through_people = rule;
    sim.terrorist_crossfire = true;
    sim.count_alone();
    sim
}

fn fire(sim: &mut Sim, by: Shooter) -> Vec<Event> {
    let mut ev = Vec::new();
    sim.bullet(EYE, AHEAD, by, &mut ev);
    ev
}

/// The characters struck, in the order struck
fn struck(ev: &[Event]) -> Vec<usize> {
    ev.iter().filter_map(|e| match e { Event::BodyHit { npc, .. } => Some(*npc), _ => None }).collect()
}

/// The players struck
fn struck_players(ev: &[Event]) -> Vec<usize> {
    ev.iter().filter_map(|e| match e { Event::OperativeHit { player, .. } | Event::ManHit { player, .. } => Some(*player), _ => None }).collect()
}

/// The shots reported: how far along z each ended, and whether it struck a man
fn reports(ev: &[Event]) -> Vec<(f32, bool)> {
    ev.iter().filter_map(|e| match e {
        Event::Shot { end, hit_character, .. } => Some((end[2], *hit_character)),
        Event::CharacterShot { end, .. } => Some((end[2], false)),
        _ => None,
    }).collect()
}

#[test]
fn a_players_round_goes_through_three_men_in_line_as_one_shot() {
    for (rule, want) in [(true, vec![0, 1, 2]), (false, vec![0])] {
        let mut sim = line_of(&[150.0, 50.0, -50.0], "9mmP(FMJ)", rule);
        let ev = fire(&mut sim, Shooter::Player(0));
        assert_eq!(struck(&ev), want, "rule {rule}");
        let shots = reports(&ev);
        assert_eq!(shots.len(), 1, "rule {rule}: {shots:?}");
        assert!(shots[0].1, "rule {rule}");
        if rule {
            assert!(shots[0].0 < -340.0, "the tracer runs on to the wall: {shots:?}");
        }
        assert_eq!(sim.round[0].stats.hits as usize, want.len(), "rule {rule}");
    }
}

// Each man is wounded with what reaches him: a second round through wounds the second man no more once what is left
// is under the row that wounds
#[test]
fn a_man_is_wounded_with_the_energy_he_was_hit_with_and_the_next_with_what_is_left() {
    let mut sim = line_of(&[150.0, 50.0], "9mmP(FMJ)", true);
    let ev = fire(&mut sim, Shooter::Player(0));
    assert_eq!(struck(&ev), [0, 1]);
    // 1000 at the first, 1000 less at most 87.5 at the second, both over 950 unless the side's factor says otherwise
    assert!(sim.npcs[0].health.wounds == 1);
    let mut chart = crate::gfcm::parse(&CHART.replace("1 950", "1 999").replace("950 2000", "999 2000")).unwrap();
    std::mem::swap(sim.gunfire.as_mut().unwrap(), &mut chart);
    sim.npcs = vec![man(150.0), man(50.0)];
    let ev = fire(&mut sim, Shooter::Player(0));
    assert_eq!(struck(&ev), [0, 1]);
    assert_eq!((sim.npcs[0].health.wounds, sim.npcs[1].health.wounds), (1, 0));
}

#[test]
fn a_hollow_point_stops_in_the_first_man() {
    let mut sim = line_of(&[150.0, 50.0], "9mmP(JHP)", true);
    let ev = fire(&mut sim, Shooter::Player(0));
    assert_eq!(struck(&ev), [0]);
}

#[test]
fn a_terrorists_round_goes_through_another_and_never_hurts_the_man_who_fired_it() {
    for (rule, want) in [(true, vec![1, 2]), (false, vec![1])] {
        let mut sim = line_of(&[360.0, 150.0, 50.0], "9mmP(FMJ)", rule);
        sim.npcs[0].weapon = Some(0);
        let ev = fire(&mut sim, Shooter::Character(0));
        assert_eq!(struck(&ev), want, "rule {rule}");
        assert_eq!(reports(&ev).len(), 1, "rule {rule}");
    }
    // Without the crossfire rule his rounds pass terrorists, every one of them
    let mut sim = line_of(&[360.0, 150.0, 50.0], "9mmP(FMJ)", true);
    (sim.npcs[0].weapon, sim.terrorist_crossfire) = (Some(0), false);
    assert!(struck(&fire(&mut sim, Shooter::Character(0))).is_empty());
}

/// `line_of` without bodies for the players, two operatives at `at`, who hurt each other
fn operatives(at: [f32; 2], rule: bool) -> Sim {
    let mut sim = line_of(&[], "9mmP(FMJ)", rule);
    sim.add_player([0.0, 0.0, 0.0]);
    for (k, z) in at.into_iter().enumerate() {
        sim.players[k].player.pos = [0.0, 0.0, z];
    }
    sim.characters.as_mut().unwrap().rig = None;
    sim.npcs = vec![man(340.0)];
    sim.npcs[0].weapon = Some(0);
    (sim.coop, sim.friendly_fire) = (true, true);
    sim
}

#[test]
fn a_terrorists_round_goes_through_an_operative_into_the_next() {
    for (rule, want) in [(true, vec![0, 1]), (false, vec![0])] {
        let mut sim = operatives([150.0, 0.0], rule);
        let ev = fire(&mut sim, Shooter::Character(0));
        assert_eq!(struck_players(&ev), want, "rule {rule}");
        assert_eq!(reports(&ev).len(), 1);
    }
}

// A teammate's round, and the player's man the game plays while he watches: through the terrorist into the
// operative behind, and into him only where he may be hurt
#[test]
fn a_teammates_round_goes_on_and_spares_whom_it_may_not_hurt() {
    for watching in [false, true] {
        for (friendly_fire, spares, want) in [(true, false, vec![0]), (false, false, vec![]), (true, true, vec![])] {
            let mut sim = operatives([150.0, -50.0], true);
            sim.npcs = vec![man(150.0)];
            sim.players[0].player.pos = [300.0, 0.0, 300.0];
            sim.players[1].player.pos = [0.0, 0.0, -50.0];
            sim.players[0].ai_played = watching;
            sim.add_player([300.0, 0.0, 200.0]);
            sim.characters.as_mut().unwrap().rig = characters::limb_tests::solid_puppet().rig;
            sim.arm(2, &[(gun("9mmP(FMJ)"), 3)]);
            (sim.friendly_fire, sim.players[2].spares_friends) = (friendly_fire, spares);
            let by = if watching { 0 } else { 2 };
            sim.players[0].spares_friends = spares;
            let ev = fire(&mut sim, Shooter::Player(by));
            assert_eq!(struck(&ev), [0], "watching {watching}");
            let mine: Vec<usize> = struck_players(&ev);
            let want: Vec<usize> = want.into_iter().map(|_| 1).collect();
            assert_eq!(mine, want, "watching {watching}, friendly fire {friendly_fire}, spares {spares}");
        }
    }
}

/// A shut door across z 100 that the ball goes through
fn with_door(rule: bool) -> Sim {
    let mut sim = line_of(&[200.0, 0.0], "9mmP(FMJ)", rule);
    sim.world = CollisionWorld::floor_with_door(0.0, 2000.0, &[([-200.0, 0.0, -360.0], [200.0, 300.0, -350.0])], ([-100.0, 0.0, 98.0], [100.0, 250.0, 102.0]));
    sim.doors = vec![super::tests::demo_door([0.0, 0.0, 100.0])];
    sim.door_states = vec![crate::door::DoorState::default()];
    sim
}

#[test]
fn a_round_goes_through_a_man_a_door_and_a_man() {
    let mut sim = with_door(true);
    let ev = fire(&mut sim, Shooter::Player(0));
    assert_eq!(struck(&ev), [0, 1]);
    assert_eq!(reports(&ev).len(), 1);
    assert!(ev.iter().any(|e| matches!(e, Event::Log(l) if l.contains("went through door"))), "{ev:?}");
}

#[test]
fn every_pellet_of_a_shotgun_goes_on_by_itself() {
    let mut sim = line_of(&[150.0, 50.0], "9mmP(FMJ)", true);
    let mut all = Vec::new();
    for _ in 0..3 {
        all.extend(fire(&mut sim, Shooter::Player(0)));
    }
    assert_eq!(struck(&all), [0, 1, 0, 1, 0, 1]);
    assert_eq!(reports(&all).len(), 3);
}

// With half the energy gone, k is a half: each of the two offsets is within k of 100 ahead, so the new way is
// at most atan(sqrt(2) k / 100) off the old
#[test]
fn a_round_turns_after_what_it_went_through_by_no_more_than_the_energy_it_spent_allows() {
    let mut sim = super::tests::demo();
    sim.through_people = true;
    let most = (0.5f32 * std::f32::consts::SQRT_2 / 100.0).atan();
    let mut widest = 0.0f32;
    for (n, way) in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], crate::util::unit3([0.3, -0.5, -0.8])].into_iter().cycle().take(1000).enumerate() {
        let turned = sim.turned(way, 1000.0, 500.0);
        let along: f32 = (0..3).map(|k| turned[k] * way[k]).sum();
        let across = long([0, 1, 2].map(|k| turned[k] - way[k] * along));
        let angle = across.atan2(along);
        assert!(angle <= most * 1.001, "{n}: {angle} for {way:?}");
        assert!((long(turned) - 1.0).abs() < 1e-4);
        widest = widest.max(angle);
    }
    assert!(widest > most * 0.8, "it does turn: {widest}");
    sim.through_people = false;
    let rng = sim.rng;
    let way = crate::util::unit3([0.3, -0.5, -0.8]);
    assert_eq!(sim.turned(way, 1000.0, 500.0), way);
    assert_eq!(sim.rng, rng, "nothing drawn without the rule");
}

/// `line_of` with a fall of 30 frames, and the first man down in it from now
fn falling(rule: bool) -> Sim {
    let mut sim = line_of(&[150.0, 50.0], "9mmP(FMJ)", rule);
    let chars = sim.characters.as_mut().unwrap();
    let mut fall = chars.motions["idle"].clone();
    fall.frames = 30;
    chars.motions.insert("fall".to_string(), fall);
    sim.npcs[0].health.state = combat::NpcState::Dead { motion: "fall", start: sim.time };
    sim.npcs[0].health.hp = 0.0;
    sim
}

#[test]
fn a_man_is_hit_while_he_falls_and_passed_once_he_lies() {
    let mut sim = falling(true);
    let ev = fire(&mut sim, Shooter::Player(0));
    assert_eq!(struck(&ev), [0, 1]);
    assert_eq!(sim.round[0].stats.kills, 0, "he is killed once");
    sim.time += 10.0;
    assert_eq!(struck(&fire(&mut sim, Shooter::Player(0))), [1]);
    // A hollow point stops in him
    let mut sim = falling(true);
    sim.arm(0, &[(gun("9mmP(JHP)"), 3)]);
    assert_eq!(struck(&fire(&mut sim, Shooter::Player(0))), [0]);
    let mut sim = falling(false);
    assert_eq!(struck(&fire(&mut sim, Shooter::Player(0))), [1]);
}

// An operative who is down and hit again in his fall can die of it; one who lies is passed
#[test]
fn an_operative_incapacitated_dies_of_a_hit_in_his_fall() {
    for (rule, hit) in [(true, true), (false, false)] {
        let mut sim = operatives([150.0, 0.0], rule);
        let chars = sim.characters.as_mut().unwrap();
        let mut fall = chars.motions["idle"].clone();
        fall.frames = 30;
        chars.motions.insert("fall".to_string(), fall);
        chars.rig = characters::limb_tests::solid_puppet().rig;
        let start = sim.time;
        let p = &mut sim.players[0];
        (p.respawn_at, p.incapacitated, p.hp) = (Some(start + 100.0), true, 0.0);
        p.hit = Some(Struck { motion: "fall", start, zone: 0 });
        let dead = CHART.replace("chest BeginList wounded", "chest BeginList dead").replace("head BeginList wounded", "head BeginList dead")
            .replace("abdomen BeginList wounded", "abdomen BeginList dead").replace("legs BeginList wounded", "legs BeginList dead").replace("arms BeginList wounded", "arms BeginList dead");
        sim.gunfire = Some(crate::gfcm::parse(&dead).unwrap());
        let ev = fire(&mut sim, Shooter::Character(0));
        assert_eq!(struck_players(&ev).contains(&0), hit, "rule {rule}");
        assert_eq!(sim.players[0].incapacitated, !hit, "rule {rule}");
        sim.time += 10.0;
        sim.players[0].incapacitated = true;
        assert!(!struck_players(&fire(&mut sim, Shooter::Character(0))).contains(&0), "lying, he is passed");
    }
}
