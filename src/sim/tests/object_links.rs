use std::rc::Rc;

use super::*;
use super::hearing::Side;
use crate::gadget::MissionObject;
use crate::mission::{MissionPlate, SoundEmitter};
use crate::objectives::VicCond;

const AT: V3 = [500.0, 0.0, 0.0];

fn room() -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, crate::collision::Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -2000.0]);
    sim.god = true;
    sim.npcs.push(super::characters::Npc { pos: AT, floor: AT[1], electronics: 50.0, demolitions: 100.0, ..Default::default() });
    (sim.mission_objects, sim.mission_verdicts, sim.mission_sounds, sim.mission_plates, sim.plate_sets_off) = (true, true, true, true, true);
    sim.object_links = true;
    sim.original_hearing = true;
    sim
}

fn object(name: &str, action: &str, linked: &[&str]) -> MissionObject {
    MissionObject {
        action: action.into(), name: name.into(), model: "x.mso".into(), pos: AT, turn: [0.0, 0.0, 0.0, 1.0], linked: linked.iter().map(|l| l.to_string()).collect(), done: false, minimum: Some(4.0),
        skill: None, active: true, done_sound: Some("done.wav".into()), destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None,
    }
}

fn alarms(sim: &mut Sim, names: &[&str]) {
    let sounds = names.iter().map(|n| SoundEmitter { name: n.to_string(), at: AT, playback: 2, kinds: 16, file: "none_such.wav".into(), ..Default::default() }).collect();
    sim.set_mission_sounds(sounds);
}

fn playing(sim: &Sim) -> Vec<bool> {
    sim.placed_loops().iter().map(|l| l.4).collect()
}

/// What an event says, without who did it and when
fn said(ev: &[Event]) -> Vec<String> {
    ev.iter().filter_map(|e| match e {
        Event::Sound { name, .. } => Some(format!("sound {name}")),
        Event::PlacedSound { name, on, .. } => Some(format!("placed {name} {on}")),
        _ => None,
    }).collect()
}

const NAMES: [&str; 5] = ["a1", "a2", "a3", "a4", "a5"];

fn switch_room() -> Sim {
    let mut sim = room();
    alarms(&mut sim, &NAMES);
    sim.gadgets.objects = vec![object("sw", "Switch", &NAMES)];
    sim
}

fn work_by(sim: &mut Sim, man: &str) -> Vec<Event> {
    let mut ev = Vec::new();
    match man {
        "terrorist" => {
            sim.tally.objects.push(("sw".into(), 0, sim.time));
            sim.report_worked_objects(&mut ev);
        }
        _ => {
            sim.players[0].ai_played = man == "teammate";
            sim.start_object_work(0, 0, true, &mut ev);
        }
    }
    ev
}

#[test]
fn a_switch_starts_all_its_linked_sounds_whoever_works_it() {
    let mut runs = Vec::new();
    for man in ["player", "teammate", "terrorist"] {
        let mut sim = switch_room();
        let ev = work_by(&mut sim, man);
        assert!(sim.gadgets.objects[0].done, "{man}");
        assert_eq!(playing(&sim), [true; 5], "{man}");
        let side = if man == "terrorist" { Side::Terrorist } else { Side::Operative };
        assert_eq!(sim.heard.iter().filter(|h| h.side == side).count(), 5, "terrorists in range hear the alarm as its maker's: {man}");
        runs.push(said(&ev));
    }
    assert_eq!(runs[0], runs[1]);
    assert_eq!(runs[0], runs[2], "the same events in the same order");
    assert!(runs[0].contains(&"sound done.wav".to_string()));
}

#[test]
fn a_plate_stops_the_sounds_the_switch_started() {
    let mut sim = switch_room();
    work_by(&mut sim, "terrorist");
    assert_eq!(playing(&sim), [true; 5]);
    let here = [0.0, 0.0, -300.0];
    sim.players[0].player.pos = here;
    sim.set_mission_plates(vec![MissionPlate { name: "p".into(), pressure: false, text: "None".into(), at: here, half: [50.0, 40.0, 50.0], objects: NAMES.iter().map(|n| n.to_string()).collect(), ..Default::default() }]);
    let mut ev = Vec::new();
    sim.step_mission_plates(&mut ev);
    assert_eq!(playing(&sim), [false; 5]);
}

#[test]
fn a_link_that_names_nothing_does_nothing() {
    let mut sim = room();
    sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::Recon, VicCond::parse("OBJECT_CONDITION\nDESCRIPTION a\nOBJECT nobody\nRESULT SUCCESS\n"), vec![], None));
    sim.gadgets.objects = vec![object("sw", "Switch", &["nobody"])];
    work_by(&mut sim, "player");
    assert!(!sim.rules.as_ref().unwrap().tracker.worked_has("nobody"));
}

#[test]
fn a_terrorists_work_activates_a_linked_object_and_does_not_do_it() {
    let mut sim = room();
    sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::Recon, VicCond::parse("OBJECT_CONDITION\nDESCRIPTION a\nOBJECT sw\nRESULT SUCCESS\n"), vec![], None));
    let mut other = object("other", "Plant Bug", &[]);
    other.active = false;
    sim.gadgets.objects = vec![object("sw", "Switch", &["other"]), other];
    work_by(&mut sim, "terrorist");
    let other = &sim.gadgets.objects[1];
    assert!(other.active && !other.done);
    let tracker = &sim.rules.as_ref().unwrap().tracker;
    assert!(tracker.worked_has("sw") && !tracker.worked_has("other"));
}

#[test]
fn a_terrorist_does_not_work_a_done_object_again() {
    let mut sim = switch_room();
    sim.gadgets.objects[0].done = true;
    let ev = work_by(&mut sim, "terrorist");
    assert!(said(&ev).is_empty() && playing(&sim) == [false; 5], "{ev:?}");
}

#[test]
fn without_the_rule_a_terrorists_work_marks_the_linked_done_and_rings_nothing() {
    let mut sim = switch_room();
    sim.gadgets.objects[0].linked.push("other".into());
    sim.gadgets.objects.push(object("other", "Plant Bug", &[]));
    sim.object_links = false;
    let ev = work_by(&mut sim, "terrorist");
    assert!(sim.gadgets.objects.iter().all(|o| o.done));
    assert!(said(&ev).is_empty() && playing(&sim) == [false; 5], "{ev:?}");
    let mut sim = switch_room();
    sim.object_links = false;
    work_by(&mut sim, "player");
    assert_eq!(playing(&sim), [false; 5]);
}

#[test]
fn rm13s_mine_switches_light_their_mines_fuses_when_a_terrorist_works_them() {
    if crate::test_data_missing() {
        return;
    }
    let mut sim = room();
    sim.gadgets.objects = crate::gadget::read_objects(std::path::Path::new("data/mission/RM13Med.mdf"));
    sim.tally.objects.push(("Switch4".into(), 0, sim.time));
    sim.report_worked_objects(&mut Vec::new());
    let mut lit: Vec<&str> = sim.pending_bombs.iter().map(|b| b.0.as_str()).collect();
    lit.sort_unstable();
    assert_eq!(lit, ["Mine7", "Mine8"]);
    assert!(sim.pending_bombs.iter().all(|b| b.2 >= sim.time && b.2 <= sim.time + 5.0));
}
