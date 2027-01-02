use std::rc::Rc;

use super::*;
use crate::gadget::{Body, Destroyed, Hold, MissionObject, Shape, Target};
use crate::objectives::{Outcome, State, VicCond};

/// A shotgun of the game's buckshot, whose pellets have damage to things by the game's chart
const SHOTGUN: &str = "ST_EQP_SHOT\n\"i.rsb\"\n\"a.rsb\"\n7\n1\n1\t1\t0\t0\n\"s.wav\"\n\"NONE\"\n\"NONE\"\n\"r.wav\"\n\"m.wav\"\n\"NONE\"\n\"long arm\"\n\"shotgun\"\n\"long arm\"\n\"rsw_shotgun.qob\"\n0.00\t-76.00\t11.00\n1.00\n1\n\"12ga. 00 Buckshot\" 4\n\"12ga. 00 Buckshot\"\n2.33\n2.96\n7.38\n10.53\n18.09\n0.80\n2.89\n1.57\n0.33\n1\n1.25\n0\n31\n\"shotgun sight\"\n";

/// A floor and one shut door across z at the origin, and a man well off
fn room() -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, -2.0], [50.0, 200.0, 2.0]));
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -2000.0]);
    sim.god = true;
    sim.objects_break = true;
    sim.objective_objects = true;
    sim.mission_objects = true;
    sim.mission_verdicts = true;
    sim
}

/// An object 20 on each side standing on `at`, of the toughness `category`
fn thing(name: &str, at: V3, category: &str) -> MissionObject {
    MissionObject {
        action: "Disarm Bomb".into(), name: name.into(), model: "b.mso".into(), pos: at, turn: [0.0, 0.0, 0.0, 1.0], linked: vec![], done: false, minimum: Some(4.0), skill: None, active: true, done_sound: None,
        destroyed: Destroyed { effect: "none".into(), sound: Some("crash.wav".into()), category: category.into(), hit_sound: Some("tick.wav".into()) },
        wear: Default::default(), mso_type: None, body: Some(Body { shape: Shape::Box, lo: [-10.0, 0.0, -10.0], hi: [10.0, 20.0, 10.0], faces: Vec::new() }),
    }
}

fn by() -> Occupant {
    Occupant { slot: 0, joined: 0 }
}

fn harm(sim: &mut Sim, damage: u32, bullet: bool) -> Vec<Event> {
    let mut ev = Vec::new();
    sim.harm_objective(0, damage, bullet, [0.0; 3], by(), &mut ev);
    ev
}

fn gone(sim: &Sim) -> bool {
    sim.gadgets.objects[0].wear.gone
}

fn heard(ev: &[Event], wanted: &str) -> bool {
    ev.iter().any(|e| matches!(e, Event::Sound { name, .. } | Event::HitSound { name, .. } if name == wanted))
}

#[test]
fn each_word_for_how_tough_it_is_takes_its_own_damage() {
    for (word, points) in [("light", 4), ("medium", 45), ("heavy", 70), ("extraheavy", 150)] {
        let mut sim = room();
        sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], word)];
        harm(&mut sim, points - 1, false);
        assert!(!gone(&sim), "{word}");
        // A blast's damage adds up
        let ev = harm(&mut sim, 1, false);
        assert!(gone(&sim) && heard(&ev, "crash.wav"), "{word}: {ev:?}");
    }
    for word in ["none", "indestructable", ""] {
        let mut sim = room();
        sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], word)];
        harm(&mut sim, 10_000, false);
        assert!(!gone(&sim), "{word}");
    }
}

#[test]
fn bullets_take_points_off_the_light_and_the_medium_only() {
    for (word, falls) in [("light", true), ("medium", true), ("heavy", false), ("extraheavy", false), ("none", false)] {
        let mut sim = room();
        sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], word)];
        let ev = harm(&mut sim, 10_000, true);
        assert_eq!(gone(&sim), falls, "{word}");
        // Its hit sound plays whether or not it can go
        assert!(heard(&ev, "tick.wav"), "{word}: {ev:?}");
    }
}

#[test]
fn a_blast_makes_no_hit_sound_and_a_gone_object_none_at_all() {
    let mut sim = room();
    sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], "light")];
    assert!(!heard(&harm(&mut sim, 1, false), "tick.wav"));
    harm(&mut sim, 100, false);
    assert!(harm(&mut sim, 100, true).is_empty());
}

#[test]
fn by_an_older_recordings_rules_nothing_harms_it() {
    let mut sim = room();
    sim.objective_objects = false;
    sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], "light")];
    assert!(harm(&mut sim, 10_000, false).is_empty());
    assert!(!gone(&sim));
}

#[test]
fn a_blast_reaching_the_middle_of_it_destroys_it() {
    if crate::test_data_missing() {
        return;
    }
    let mut sim = room();
    sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], "medium"), thing("far", [500.0, 0.0, 30_000.0], "medium")];
    let mut ev = Vec::new();
    sim.blast([520.0, 10.0, 0.0], by(), None, "Large Spherical", None, None, &mut ev);
    assert!(gone(&sim) && !sim.gadgets.objects[1].wear.gone, "{ev:?}");
}

#[test]
fn its_effect_word_sets_off_its_blast() {
    if crate::test_data_missing() {
        return;
    }
    for (effect, size) in [("small explosion", Some(1.0)), ("medium explosion", Some(1.5)), ("large explosion", Some(2.0)), ("electrical explosion", None), ("none", None)] {
        let mut sim = room();
        let mut o = thing("bomb", [500.0, 0.0, 0.0], "medium");
        o.destroyed.effect = effect.into();
        // Disarmed already: it goes off all the same
        o.done = true;
        sim.gadgets.objects = vec![o];
        let ev = harm(&mut sim, 45, false);
        let blasts: Vec<(f32, f32)> = ev.iter().filter_map(|e| match e { Event::Blast { point, scale, .. } => Some((point[0], *scale)), _ => None }).collect();
        assert_eq!(blasts, size.map(|s| (500.0, s)).into_iter().collect::<Vec<_>>(), "{effect}");
    }
}

/// A shot along +z at the height of an object's middle, from 300 short of it, at `x`
fn shot(sim: &mut Sim, x: f32, ai: bool) -> Vec<Event> {
    sim.players[0].ai_played = ai;
    let mut ev = Vec::new();
    sim.bullet([x, 10.0, -300.0], [0.0, 0.0, 1.0], Shooter::Player(0), &mut ev);
    ev
}

#[test]
fn a_bullet_strikes_it_and_flies_on_whoever_fired() {
    if crate::test_data_missing() {
        return;
    }
    for ai in [false, true] {
        let mut sim = room();
        sim.arm(0, &[(Rc::new(crate::weapon::parse(SHOTGUN).unwrap()), 3)]);
        sim.gadgets.objects = vec![thing("near", [500.0, 0.0, 0.0], "light"), thing("behind", [500.0, 0.0, 100.0], "light"), thing("aside", [900.0, 0.0, 0.0], "light")];
        // A pellet's damage is small: a few of them
        let mut ev = Vec::new();
        for _ in 0..8 {
            ev.extend(shot(&mut sim, 500.0, ai));
        }
        let went: Vec<bool> = sim.gadgets.objects.iter().map(|o| o.wear.gone).collect();
        assert_eq!(went, [true, true, false], "ai {ai}: {ev:?}");
    }
}

#[test]
fn a_wall_before_it_saves_it_from_a_bullet() {
    if crate::test_data_missing() {
        return;
    }
    let mut sim = room();
    sim.arm(0, &[(Rc::new(crate::weapon::parse(SHOTGUN).unwrap()), 3)]);
    // Behind the door, which the shot strikes
    sim.gadgets.objects = vec![thing("bomb", [0.0, 0.0, 200.0], "light")];
    let ev = shot(&mut sim, 0.0, false);
    assert!(!gone(&sim) && !heard(&ev, "tick.wav"), "{ev:?}");
}

/// Over a drum's top the use key's line has a number that is no distance: a bullet goes by where it meets the top
#[test]
fn a_bullet_stopped_by_a_wall_strikes_no_drum_behind_it() {
    let mut sim = room();
    let drum = |mut o: MissionObject| {
        o.body.as_mut().unwrap().shape = Shape::Cylinder;
        o
    };
    sim.gadgets.objects = vec![drum(thing("drum", [0.0, 0.0, 400.0], "light"))];
    // Down onto its top, 20 up, 5 past the middle of it, from 300 above: 504 along
    let (eye, far) = ([0.0, 320.0, 0.0], 300.0_f32.hypot(405.0));
    let dir = [0.0, -300.0 / far, 405.0 / far];
    sim.strike_objectives(eye, dir, 300.0, None, None, 0.0);
    assert!(sim.objective_hits.is_empty(), "stopped 200 short of it: {:?}", sim.objective_hits);
    sim.strike_objectives(eye, dir, 600.0, None, None, 0.0);
    assert!(matches!(sim.objective_hits[..], [(0, _, at)] if (at[1] - 20.0).abs() < 0.01 && (at[2] - 405.0).abs() < 0.01), "{:?}", sim.objective_hits);
}

#[test]
fn a_gone_object_cannot_be_used_and_its_loop_stops() {
    let mut sim = room();
    let eye = sim.eye(0);
    sim.gadgets.objects = vec![thing("bomb", [eye[0], eye[1] - 10.0, eye[2] + 60.0], "light")];
    assert!(sim.object_ahead(eye, [0.0, 0.0, 1.0]).is_some());
    let loops = |sim: &Sim| crate::work_anim::object_loops(&sim.gadgets, &mut |_| Some("l.wav".into()))[0].3;
    assert!(loops(&sim));
    harm(&mut sim, 10, false);
    assert!(sim.object_ahead(eye, [0.0, 0.0, 1.0]).is_none());
    assert!(!loops(&sim));
    let mut ev = Vec::new();
    sim.start_object_work(0, 0, true, &mut ev);
    assert!(!sim.is_working(0));
}

#[test]
fn a_mans_work_on_it_ends_with_nothing_done() {
    for ai in [false, true] {
        let mut sim = room();
        sim.players[0].ai_played = ai;
        sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], "light")];
        sim.gadgets.set_hold(0, Some(Hold { target: Target::Object(0), elapsed: 1.0, duration: 4.0 }));
        harm(&mut sim, 10, false);
        sim.players[0].use_holding = true;
        let mut ev = Vec::new();
        assert!(!sim.step_use_hold(0, true, false, 10.0, &mut ev), "ai {ai}");
        assert!(!sim.is_working(0) && !sim.gadgets.objects[0].done);
    }
}

#[test]
fn a_link_or_a_terrorist_naming_it_finds_nothing() {
    let mut sim = room();
    rules(&mut sim, "OBJECT_CONDITION\nDESCRIPTION a\nOBJECT other\nRESULT SUCCESS\n");
    let mut switch = thing("sw", [600.0, 0.0, 0.0], "none");
    (switch.action, switch.linked) = ("Switch".into(), vec!["other".into()]);
    let mut other = thing("other", [500.0, 0.0, 0.0], "light");
    (other.action, other.active) = ("Plant Bug".into(), false);
    sim.gadgets.objects = vec![other, switch];
    harm(&mut sim, 10, false);
    let mut ev = Vec::new();
    sim.object_worked("other", &mut ev);
    sim.finish_object_work(Some(SoundBy::Player(0)), 1, &mut ev);
    assert!(!sim.gadgets.objects[0].done && !sim.gadgets.objects[0].active);
    assert!(!sim.rules.as_ref().unwrap().tracker.worked_has("other"));
}

fn rules(sim: &mut Sim, vc: &str) {
    sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::Recon, VicCond::parse(vc), vec![], None));
}

fn run(sim: &mut Sim) {
    for _ in 0..3 {
        sim.tick(&[Input::default()], TICK);
    }
}

#[test]
fn its_condition_is_met_by_its_going_also_before_it_is_active() {
    let vc = "OBJECT_CONDITION\nDESCRIPTION first\nOBJECT phone\nRESULT SUCCESS\nOBJECT_CONDITION\nDESCRIPTION second\nOBJECT bomb\nRESULT SUCCESS\nPREDECESSOR 0 1\n";
    let mut sim = room();
    rules(&mut sim, vc);
    sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], "light")];
    harm(&mut sim, 10, false);
    run(&mut sim);
    let states = |sim: &Sim| sim.rules.as_ref().unwrap().tracker.states.clone();
    assert_eq!(states(&sim), [State::Pending, State::Pending]);
    sim.objective_event("phone");
    run(&mut sim);
    assert_eq!(states(&sim), [State::Met, State::Met]);
}

#[test]
fn a_failure_condition_loses_the_mission_when_its_object_goes() {
    let mut sim = room();
    rules(&mut sim, "OBJECT_CONDITION\nDESCRIPTION a\nOBJECT bomb\nRESULT FAILURE\n");
    sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], "light")];
    run(&mut sim);
    assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Going);
    harm(&mut sim, 10, false);
    run(&mut sim);
    assert!(matches!(sim.mission_status().unwrap().outcome, Outcome::Failed(_)));
}

#[test]
fn disarming_always_stops_the_switchs_timer() {
    let mut sim = room();
    sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], "medium")];
    sim.pending_bombs = vec![("bomb".into(), [500.0, 0.0, 0.0], 0.0)];
    sim.gadgets.objects[0].done = true;
    let mut ev = Vec::new();
    sim.tick_pending_bombs(&mut ev);
    assert!(!gone(&sim) && sim.pending_bombs.is_empty(), "{ev:?}");
}

#[test]
fn at_the_timers_end_the_bomb_is_destroyed_once_and_however_tough() {
    let mut sim = room();
    sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], "none")];
    rules(&mut sim, "OBJECT_CONDITION\nDESCRIPTION a\nOBJECT bomb\nRESULT FAILURE\n");
    sim.pending_bombs = vec![("bomb".into(), [500.0, 0.0, 0.0], 0.0)];
    let mut ev = Vec::new();
    sim.tick_pending_bombs(&mut ev);
    assert!(gone(&sim) && !sim.gadgets.objects[0].done && heard(&ev, "crash.wav"), "{ev:?}");
    run(&mut sim);
    assert!(matches!(sim.mission_status().unwrap().outcome, Outcome::Failed(_)));
    // One already shot to pieces does not go twice
    sim.pending_bombs = vec![("bomb".into(), [500.0, 0.0, 0.0], 0.0)];
    let mut again = Vec::new();
    sim.tick_pending_bombs(&mut again);
    assert!(!heard(&again, "crash.wav"), "{again:?}");
}

#[test]
fn a_new_round_puts_it_back() {
    let mut sim = room();
    sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], "light")];
    sim.mark_start();
    harm(&mut sim, 10, false);
    sim.new_round(3);
    assert_eq!(sim.gadgets.objects[0].wear, Default::default());
}

#[test]
fn the_object_file_says_how_tough_it_is_and_how_it_sounds_when_shot() {
    let mission = std::path::Path::new("data/mission/BT05_HRCMed.mdf");
    if !mission.exists() {
        return;
    }
    let gun = crate::gadget::read_objects(mission).into_iter().find(|o| o.name == "DisarmGun").unwrap();
    assert_eq!((gun.destroyed.category.as_str(), gun.destroyed.effect.as_str()), ("medium", "large explosion"));
    assert!(gun.destroyed.hit_sound.is_some());
}

#[test]
fn a_joined_client_is_told_which_are_gone() {
    let (mut server, mut client) = (room(), room());
    for sim in [&mut server, &mut client] {
        sim.gadgets.objects = vec![thing("bomb", [500.0, 0.0, 0.0], "light"), thing("phone", [600.0, 0.0, 0.0], "light")];
    }
    let mut ev = Vec::new();
    server.harm_objective(1, 10, false, [0.0; 3], by(), &mut ev);
    let told = |client: &mut Sim, server: &Sim| {
        crate::net::proto::Snapshot::capture(server, 1, 0, 0).apply(client, 0);
        client.gadgets.objects.iter().map(|o| o.wear.gone).collect::<Vec<_>>()
    };
    assert_eq!(told(&mut client, &server), [false, true]);
    // A new round on the server puts it back on the client too
    server.gadgets.objects[1].wear = Default::default();
    assert_eq!(told(&mut client, &server), [false, false]);
}
