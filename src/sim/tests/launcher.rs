//! The rounds of a grenade launcher (`Sim::launched_rounds`).

use std::rc::Rc;

use super::*;
use crate::collision::Params;
use crate::weapon::{Launch, Weapon};

fn config() -> Config {
    Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }
}

/// A launcher whose round leaves at `speed` and is armed after `arm` seconds
fn launcher(speed: f32, arm: f32) -> Weapon {
    let text = "ST_TEST\n1\n1\n1 1 0 0\n\"C_one.wav\"\n\"NONE\"\n\"NONE\"\n\"NONE\"\n\"C_mag.wav\"\n\"NONE\"\n\"grenade launcher\"\n\"pistol\"\n\"pistol\"\n\"tube.qob\"\n0 -64 10.5\n1.0\n1.0\nround.qob\n\"Pop\"\n\"40mm\"\n2.0\n2.5\n5.5\n7.5\n12.5\n0.9\n2.25\n1.25\n0.1\n1\n1.25\n0\n20\n\"pistol sight\"";
    let gun = crate::weapon::parse(text).unwrap();
    Weapon { launch: Some(Launch { speed, arm, ..gun.launch.clone().unwrap() }), ..gun }
}

/// "Pop": it kills everyone within 5 m, by every roll
fn pop() -> crate::ecm::Ecm {
    let text = "BeginList\n\"Pop\" 0 \"grenade\"\n5.0 0.0\n5.0 5.0\n900.0 900.0\n0.0 0.0\n1.0\n0.0 0.0\nBeginList\nEndList\n5.0 13.0\n0.0 0.0 0.0 0.0\nEndList\nBeginChart\n0.0 100000.0\nBeginList\n\"no effect\" 1 100\nEndList\nEndChart\nBeginChart\n0.0 100000.0 10\nBeginList\n\"dead\" 1 100\nEndList\nEndChart\n";
    crate::ecm::parse(text).unwrap_or_else(|e| panic!("{e:?}"))
}

/// Player 0 at the south end of the demo room, looking up it, with a launcher
fn man(speed: f32, arm: f32) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let mut sim = Sim::new(level, world, config(), None, Vec::new());
    sim.add_player([0.0, 0.0, -400.0]);
    sim.players[0].look = (0, 0);
    sim.blast_rules = true;
    sim.thrown_collision = true;
    sim.ecm = pop();
    sim.arm(0, &[(Rc::new(launcher(speed, arm)), 3)]);
    sim
}

const UP_THE_ROOM: V3 = [0.0, 0.0, 1.0];

/// Player 0's shot up the room from `from`, and the events of it
fn shot(sim: &mut Sim, from: V3) -> Vec<Event> {
    let mut ev = Vec::new();
    sim.bullet(from, UP_THE_ROOM, Shooter::Player(0), &mut ev);
    ev
}

/// Ticks until the round is gone: how many, where it was last, whether it went off, and the events
fn flown(sim: &mut Sim, most: usize) -> (usize, V3, bool, Vec<Event>) {
    let (mut ticks, mut last, mut events) = (0, [0.0; 3], Vec::new());
    while let Some(t) = sim.thrown.first() {
        assert!(ticks < most, "still there: {:?} {:?}", t.grenade, t.flying);
        last = t.grenade.pos;
        events.extend(sim.tick(&vec![Input::default(); sim.players.len()], TICK));
        ticks += 1;
    }
    let burst = events.iter().any(|e| matches!(e, Event::Blast { .. }));
    (ticks, last, burst, events)
}

#[test]
fn the_trigger_launches_a_round_in_place_of_the_bullet_from_the_eye_at_the_files_speed() {
    for ai in [false, true] {
        let mut sim = man(1500.0, 5.0);
        sim.players[0].ai_played = ai;
        let eye = sim.eye(0);
        let ev = sim.tick(&[Input { fire: true, ..Input::default() }], TICK);
        assert_eq!(sim.players[0].ammo, 0, "ai {ai}: the round left the magazine");
        assert!(ev.iter().any(|e| matches!(e, Event::Shot { player: 0, start, end, hit_character: false, .. } if dist3(*start, *end) < 2.0)), "ai {ai}: {ev:?}");
        assert!(!ev.iter().any(|e| matches!(e, Event::BulletHit { .. })), "ai {ai}: a bullet: {ev:?}");
        let [t] = &sim.thrown[..] else { panic!("ai {ai}: {} rounds", sim.thrown.len()) };
        assert_eq!((t.owner, t.by), (0, sim.occupant(0)));
        let def = t.def.as_ref().unwrap();
        assert_eq!((def.model.as_str(), def.class_name()), ("round.qob", "Pop"));
        assert!(dist3(t.grenade.pos, eye) < 1500.0 * TICK + 1.0, "{:?} from {eye:?}", t.grenade.pos);
        assert!((dist3(t.grenade.vel, [0.0; 3]) - 1500.0).abs() < 20.0, "{:?}", t.grenade.vel);
        // Within the gun's spread of where he looks
        assert!(t.grenade.vel[2] > 0.9 * 1500.0, "{:?}", t.grenade.vel);
    }
}

#[test]
fn a_terrorists_launcher_fires_a_round_of_his() {
    let Some(mut characters) = Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
    let gun = characters.add_weapon("pw_m4.wpn").expect("the M4");
    characters.weapons[gun].1 = launcher(1500.0, 0.01);
    let mut sim = man(1.0, 1.0);
    sim.characters = Some(characters);
    sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 100.0, -300.0], floor: 0.0, scale: [1.0; 3], weapon: Some(gun), ..Default::default() });
    let mut ev = Vec::new();
    sim.bullet([0.0, 150.0, -300.0], UP_THE_ROOM, Shooter::Character(0), &mut ev);
    assert!(matches!(ev[..], [Event::CharacterShot { npc: 0, .. }]), "{ev:?}");
    let [t] = &sim.thrown[..] else { panic!("{} rounds", sim.thrown.len()) };
    assert_eq!(t.by.slot, usize::MAX, "no player's");
    assert_eq!(t.grenade.vel, [0.0, 0.0, 1500.0]);
    assert!(flown(&mut sim, 120).2);
}

#[test]
fn an_armed_round_goes_off_where_it_strikes_and_kills_as_its_file_says() {
    // Armed within the first tick or so; the wall is 900 units off
    let mut sim = man(3000.0, 0.01);
    let other = sim.add_player([0.0, 0.0, 300.0]).unwrap();
    let far = sim.add_player([0.0, 0.0, -350.0]).unwrap();
    shot(&mut sim, [-200.0, 150.0, -400.0]);
    let (ticks, last, burst, events) = flown(&mut sim, 60);
    assert!(burst && last[2] > 400.0, "{ticks} ticks, at {last:?}");
    assert!((15..25).contains(&ticks), "{ticks}");
    assert!(sim.players[other].respawn_at.is_some() && sim.players[far].respawn_at.is_none());
    assert!(events.iter().any(|e| matches!(e, Event::Kill { killer: Some(0), victim, cause: Cause::Grenade, .. } if *victim == other)) || !sim.pvp, "{events:?}");
}

#[test]
fn a_round_that_strikes_before_it_is_armed_never_goes_off_and_is_gone_two_seconds_after() {
    let mut sim = man(3000.0, 1.0);
    shot(&mut sim, [0.0, 150.0, 300.0]);
    let (ticks, last, burst, events) = flown(&mut sim, 200);
    assert!(!burst, "{events:?}");
    // It struck the wall within 5 ticks, and lay about past its arming time
    let after = ticks as f32 * TICK;
    assert!((2.0..2.15).contains(&after), "{after} s, at {last:?}");
}

#[test]
fn a_man_in_its_way_sets_an_armed_round_off_and_makes_a_dud_of_an_unarmed_one() {
    for (arm, goes_off) in [(0.12, true), (1.0, false)] {
        let mut sim = man(1500.0, arm);
        sim.god = true;
        sim.add_player([0.0, 0.0, -100.0]);
        shot(&mut sim, [0.0, 100.0, -400.0]);
        let (ticks, last, burst, _) = flown(&mut sim, 200);
        assert_eq!(burst, goes_off, "armed after {arm}: {ticks} ticks, {last:?}");
        if goes_off {
            assert!(last[2] < 0.0, "at him, not behind him: {last:?}");
        }
    }
}

#[test]
fn an_armed_round_goes_off_at_a_pane_it_breaks_and_an_unarmed_one_flies_on_as_a_dud() {
    for (arm, goes_off) in [(0.01, true), (1.0, false)] {
        let mut sim = man(1500.0, arm);
        let q: [V3; 4] = [[-50.0, 50.0, 0.0], [50.0, 50.0, 0.0], [50.0, 150.0, 0.0], [-50.0, 150.0, 0.0]];
        sim.world = CollisionWorld::floor_with_panes(0.0, 3000.0, &[], &[("pane", q)]);
        let tri = |p: [V3; 3]| crate::glass::PaneTri { p, uv: [[0.0; 2]; 3] };
        sim.panes = vec![crate::glass::Pane { name: "pane".to_string(), kind: crate::glass::Kind::Standard, object: 0, material: 0, opacity: 0.5, tris: vec![tri([q[0], q[1], q[2]]), tri([q[0], q[2], q[3]])] }];
        (sim.broken_at, sim.pane_hits) = (vec![None], vec![0]);
        shot(&mut sim, [0.0, 105.0, -150.0]);
        let mut furthest = -150.0f32;
        while let Some(t) = sim.thrown.first() {
            furthest = furthest.max(t.grenade.pos[2]);
            sim.tick(&[Input::default()], TICK);
            if sim.time > 5.0 {
                break;
            }
        }
        assert!(sim.broken_at[0].is_some(), "armed after {arm}: the pane holds");
        assert_eq!(furthest < 5.0, goes_off, "armed after {arm}: got to {furthest}");
        assert!(sim.thrown.is_empty());
    }
}

#[test]
fn a_round_with_no_floor_below_it_or_in_no_room_is_gone_with_no_blast() {
    // Past the edge of the only floor
    let mut sim = man(3000.0, 1.0);
    sim.world = CollisionWorld::flat_floor(0.0, 100.0);
    shot(&mut sim, [0.0, 100.0, 80.0]);
    assert_eq!(sim.thrown.len(), 1);
    let (ticks, _, burst, _) = flown(&mut sim, 5);
    assert!(ticks <= 2 && !burst);
    // Out of every room, over a floor that goes on
    let mut sim = man(3000.0, 1.0);
    sim.world = CollisionWorld::flat_floor(0.0, 5000.0);
    shot(&mut sim, [0.0, 200.0, 400.0]);
    let (ticks, last, burst, _) = flown(&mut sim, 60);
    assert!(!burst && (450.0..750.0).contains(&last[2]), "{ticks} ticks, {last:?}");
}

#[test]
fn a_shot_from_no_room_spends_the_round_and_launches_nothing() {
    let mut sim = man(3000.0, 1.0);
    sim.world = CollisionWorld::flat_floor(0.0, 5000.0);
    let ev = shot(&mut sim, [0.0, 150.0, 2000.0]);
    assert!(sim.thrown.is_empty() && matches!(ev[..], [Event::Shot { .. }]), "{ev:?}");
}

#[test]
fn without_the_rule_no_one_has_a_launcher() {
    let pistol = Rc::new(Weapon { launch: None, ..launcher(1.0, 1.0) });
    let mut sim = man(3000.0, 1.0);
    sim.arm(0, &[(pistol.clone(), 2), (Rc::new(launcher(3000.0, 1.0)), 3)]);
    assert_eq!(sim.players[0].arms.held.len(), 2);
    // Dealt before the rules are known, and after
    sim.set_launched_rounds(false);
    assert_eq!((sim.players[0].arms.held.len(), sim.players[0].arms.weapon().unwrap().launch.is_none()), (1, true));
    sim.arm(0, &[(Rc::new(launcher(3000.0, 1.0)), 3)]);
    assert!(sim.players[0].arms.held.is_empty());
}

#[test]
fn a_round_turns_over_a_quarter_turn_a_second_the_way_it_was_fired() {
    let mut sim = man(400.0, 5.0);
    let mut ev = Vec::new();
    sim.bullet([-300.0, 200.0, 0.0], [1.0, 0.0, 0.0], Shooter::Player(0), &mut ev);
    for _ in 0..30 {
        sim.tick(&[Input::default()], TICK);
    }
    let t = &sim.thrown[0];
    assert!((t.grenade.spin - 45.0).abs() < 0.5, "{}", t.grenade.spin);
    assert_eq!(t.flying.round.unwrap().yaw, 90.0);
}

/// A client draws the round by its own model, and the snapshot gives it no more to do
#[test]
fn a_client_is_sent_the_round_and_the_canister() {
    let mut sim = man(1500.0, 1.0);
    shot(&mut sim, [0.0, 150.0, -400.0]);
    sim.canisters.push(Canister { grenade: Grenade { pos: [1.0, 5.0, 2.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, born: 0.0, seed: 99, by: sim.occupant(0), room: None, flying: Default::default() });
    let snap = crate::net::proto::Snapshot::capture(&sim, 1, 0, 0);
    let mut client = man(1.0, 1.0);
    snap.apply(&mut client, 0);
    let [t] = &client.thrown[..] else { panic!("{} thrown", client.thrown.len()) };
    assert_eq!((t.def.as_ref().unwrap().model.as_str(), t.flying.round.unwrap().yaw, t.grenade.pos), ("round.qob", 0.0, sim.thrown[0].grenade.pos));
    assert_eq!(client.canisters.iter().map(|c| (c.seed, c.grenade.pos)).collect::<Vec<_>>(), [(99, [1.0, 5.0, 2.0])]);
    // And none once it is over
    sim.canisters.clear();
    crate::net::proto::Snapshot::capture(&sim, 2, 0, 0).apply(&mut client, 0);
    assert!(client.canisters.is_empty());
}

/// The mod's own files, where they are: its gun, and its one explosion over the charts of the files before it
#[test]
fn the_launcher_mods_files_give_its_gun_and_its_explosion() {
    let kit = std::path::Path::new("mods/Grenade Launcher/kit");
    if !kit.exists() || !std::path::Path::new("data/kit/ecm.txt").exists() {
        // A folder of mods is no part of the game's data, so its absence is only said, whatever RR_DATA says
        eprintln!("SKIPPED: no mod files");
        return;
    }
    let gun = crate::weapon::read(&kit.join("sw_grenlaunch.wpn")).unwrap();
    let launch = gun.launch.clone().unwrap();
    println!("{launch:?}, {:?}", gun.ammo);
    assert!(gun.gun.is_some() && launch.speed > 0.0 && launch.arm > 0.0);
    let read = |p: &std::path::Path| crate::ecm::parse(&String::from_utf8_lossy(&std::fs::read(p).unwrap())).unwrap();
    let base = read(std::path::Path::new("data/kit/ecm.txt"));
    let merged = crate::ecm::layered(&[std::fs::read(kit.join("ecm.txt")).unwrap(), std::fs::read("data/kit/ecm.txt").unwrap()]).unwrap();
    assert!(base.explosion(&launch.explosion).is_none());
    let e = merged.explosion(&launch.explosion).expect("the mod's explosion");
    assert!(e.blast_radius > 0.0 && merged.explosion("Grenade") == base.explosion("Grenade"));
}

/// A man given the gun on the KIT page: from the mod's list, into his plan's lines, and in his hands in the mission
#[test]
fn a_man_given_the_gun_on_the_kit_page_carries_it_into_the_mission() {
    use crate::shell::kit_page::{Catalogue, apply_user_kit, parse_rounds, parse_weapons};
    let (kit, plan) = (std::path::Path::new("mods/Grenade Launcher/kit"), std::path::Path::new("data/plan/BT02_ASL.pln"));
    let Ok(list) = std::fs::read(kit.join("secondary.itm")) else {
        // A folder of mods is no part of the game's data, so its absence is only said, whatever RR_DATA says
        eprintln!("SKIPPED: no mod files");
        return;
    };
    if !plan.exists() {
        assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and the plan is missing");
        return;
    }
    let items = parse_weapons(&String::from_utf8_lossy(&list));
    let [item] = &items[..] else { panic!("{items:?}") };
    let cat = Catalogue::of(Vec::new(), items.clone(), Vec::new(), Vec::new());
    let mut plan = crate::plan::read(plan).unwrap();
    let me = plan.members.iter_mut().find(|m| m.avatar).unwrap();
    assert!(apply_user_kit(me, &format!("\"none.eq\"\n\"none.wpn\"\n\"\"\n\"{}\"\n\"\"\n\"none.eq\"\n\"none.eq\"\n", item.file), &cat));
    let start = plan.start(crate::plan::StartRule::Before).unwrap();
    let mine: Vec<(String, u32)> = start.kits[start.place].iter().filter(|(f, _)| f != "none.wpn").cloned().collect();
    assert_eq!(mine, [(item.file.clone(), item.count)]);
    let guns = crate::weapon::read_kit(kit, &mine);
    let [(gun, spare)] = &guns[..] else { panic!("the gun is not read") };
    assert_eq!(parse_rounds(&String::from_utf8_lossy(&std::fs::read(kit.join(&item.file)).unwrap())), Some(gun.magazine));
    let mut sim = man(1000.0, 1.0);
    sim.arm(0, &guns);
    assert_eq!((sim.players[0].ammo, sim.players[0].reserve), (gun.magazine, gun.magazine * spare));
    shot(&mut sim, [0.0, 160.0, -350.0]);
    let round = sim.thrown[0].def.as_ref().unwrap();
    assert_eq!((&round.model, sim.thrown.len()), (&gun.launch.as_ref().unwrap().model, 1));
}

/// A frag and a launcher's shot, recorded with the rules on or off, and the ticks each was in the air
fn taped(rules: crate::recording::Rules) -> (crate::recording::Recording, (usize, usize)) {
    let mut sim = man(800.0, 0.2);
    rules.apply(&mut sim);
    let mut checks = Vec::new();
    let mut inputs = Vec::new();
    let mut thrown = (0, 0);
    for tick in 0..400u32 {
        let input = Input { fire: tick == 100 || (180..200).contains(&tick), grenade: tick == 150, ..Input::default() };
        sim.tick(&[input], TICK);
        for t in &sim.thrown {
            let round = t.flying.round.is_some();
            thrown = (thrown.0 + usize::from(!round), thrown.1 + usize::from(round));
        }
        inputs.push(input);
        checks.push((tick + 1, sim.checksum()));
    }
    let header = crate::recording::Header { rules, ..crate::recording::tests::header() };
    (crate::recording::Recording { version: crate::recording::VERSION, header, inputs, checks, radio: None }, thrown)
}

#[test]
fn a_recorded_throw_and_shot_play_back_by_the_rules_of_their_version() {
    use crate::recording::{LiveSettings, Recording, Rules};
    // (the frag is wound up at once: a grenade taken out by its motions is another rule's; and the trigger's rules,
    // which a file of the older version does not have, would part the two shots; nor has it those of the peek, whose state
    // the sums hold under them)
    let on = Rules { gesture_arms: false, rail_gaps: false, peek_rules: false, reload_rules: false, hands_busy: false, pace_rules: false, throw_motion: false, trigger_rules: false, ..Rules::live(&LiveSettings::default(), false, &[]) };
    let off = Rules { blast_rules: false, blast_senses: false, launched_rounds: false, stock_ai_rest: false, ..on };
    let play = |bytes: &[u8]| {
        let rec = Recording::from_bytes(bytes).unwrap();
        let mut sim = man(800.0, 0.2);
        rec.header.rules.apply(&mut sim);
        rec.replay(&mut sim)
    };
    let ((new, flew), (old, before)) = (taped(on), taped(off));
    assert!(flew.0 > 0 && flew.1 > 0 && before.0 > 0 && before.1 == 0, "{flew:?} {before:?}");
    assert!(new.checks != old.checks, "the rules change the flight");
    assert!(play(&new.to_bytes()).is_ok());
    // The file of the last version before the rules: with the flags it had, and even with their bits set
    let mut as_old = old.to_bytes();
    as_old = crate::recording::tests::older_form(&as_old, 107);
    assert!(play(&as_old).is_ok());
    let mut wrong = new.to_bytes();
    wrong = crate::recording::tests::older_form(&wrong, 107);
    assert!(play(&wrong).is_err(), "a file of the older version plays without the rules");
}

#[test]
fn a_round_just_past_the_edge_of_the_last_floor_is_lost() {
    let mut sim = man(3000.0, 1.0);
    sim.world = CollisionWorld::flat_floor(0.0, 100.0);
    assert!(!sim.round_lost([0.0, 100.0, 99.0]));
    assert!(sim.round_lost([0.0, 100.0, 102.0]), "a hair past the edge");
}

/// Every grenade and round in the air has a number of its own from its first tick, which it keeps and is sent with, whoever
/// threw it; the sums two games compare do not hold it
#[test]
fn what_flies_is_numbered() {
    let mut sim = man(400.0, 5.0);
    let mut ev = Vec::new();
    for x in [-300.0, 0.0, 300.0] {
        sim.bullet([x, 200.0, 0.0], [0.0, 0.0, 1.0], Shooter::Player(0), &mut ev);
    }
    let ids = |sim: &mut Sim| {
        sim.tick(&[Input::default()], TICK);
        sim.thrown.iter().map(|t| t.flying.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(&mut sim), [1, 2, 3]);
    sim.thrown.remove(0);
    sim.bullet([-300.0, 200.0, 0.0], [0.0, 0.0, 1.0], Shooter::Player(0), &mut ev);
    assert_eq!(ids(&mut sim), [2, 3, 4]);
    let sent: Vec<u32> = crate::net::proto::Snapshot::capture(&sim, 1, 0, 0).thrown.iter().map(|t| t.id).collect();
    assert_eq!(sent, [2, 3, 4]);
    let before = sim.checksum();
    sim.thrown[0].flying.id = 99;
    assert_eq!(sim.checksum(), before);
}

/// A client that comes in while a cloud is up is told when it began
#[test]
fn a_client_is_told_how_old_a_cloud_is() {
    let mut sim = man(1500.0, 1.0);
    sim.time = 20.0;
    sim.canisters.push(Canister { grenade: Grenade { pos: [1.0, 5.0, 2.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, born: 12.5, seed: 99, by: sim.occupant(0), room: None, flying: Default::default() });
    let mut client = man(1.0, 1.0);
    crate::net::proto::Snapshot::capture(&sim, 1, 0, 0).apply(&mut client, 0);
    assert_eq!(client.canisters[0].born, 12.5);
}

#[test]
fn a_terrorist_whose_launcher_the_rule_takes_no_longer_carries_its_weight() {
    let Some(mut characters) = Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else {
        eprintln!("SKIPPED: no game data");
        return;
    };
    let gun = characters.add_weapon("pw_m4.wpn").expect("the M4");
    characters.weapons[gun].1 = launcher(1500.0, 0.01);
    characters.weapons[gun].1.encumbrance = 12;
    let mut sim = man(1.0, 1.0);
    sim.characters = Some(characters);
    sim.npcs.push(crate::sim::characters::Npc { weapon: Some(gun), gear_load: 12 + 5, ..Default::default() });
    sim.set_launched_rounds(false);
    sim.set_launched_rounds(false);
    assert_eq!((sim.npcs[0].weapon, sim.npcs[0].load()), (None, 5));
}
