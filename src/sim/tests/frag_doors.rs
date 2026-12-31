//! Shut doors and hand frags under modern handling (`Sim::frag_doors`): metal stops, wood weakens. Ours.

use super::*;
use crate::collision::CollisionWorld;
use crate::door::{LeafStuff, StuffFrom, leaf_stuff_of};
use crate::level::Level;

#[test]
fn a_leafs_stuff_goes_by_its_code_and_by_its_name_where_it_has_none() {
    let code = |c: &str| crate::stp::material(c);
    for metal in ["met", "mst", "ste", "mwt", "thn", "thk"] {
        assert_eq!(leaf_stuff_of(code(metal), Some("wood.bmp")), (LeafStuff::Metal, StuffFrom::Code), "{metal}");
    }
    assert_eq!(leaf_stuff_of(code("wod"), Some("metal.bmp")), (LeafStuff::Wood, StuffFrom::Code));
    assert_eq!(leaf_stuff_of(None, Some("steel_door.bmp")), (LeafStuff::Metal, StuffFrom::Name));
    assert_eq!(leaf_stuff_of(None, Some("plank.bmp")), (LeafStuff::Wood, StuffFrom::Name));
    // Neither says: as wood
    assert_eq!(leaf_stuff_of(None, Some("door01.bmp")), (LeafStuff::Wood, StuffFrom::Neither));
    assert_eq!(leaf_stuff_of(code("dry"), Some("metal.bmp")), (LeafStuff::Wood, StuffFrom::Neither));
    assert_eq!(leaf_stuff_of(None, None), (LeafStuff::Wood, StuffFrom::Neither));
}

/// Counts every shipped map's leaves, for the report: `cargo test -- --ignored count_the_leaves --nocapture`
#[test]
#[ignore]
fn count_the_leaves() {
    let mut maps: Vec<std::path::PathBuf> = std::fs::read_dir("data/map").unwrap().flatten()
        .filter_map(|d| std::fs::read_dir(d.path()).ok()).flat_map(|d| d.flatten().map(|f| f.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map"))).collect();
    maps.sort();
    let mut total = std::collections::BTreeMap::new();
    for path in maps {
        let Ok(level) = crate::map::read(&path) else { println!("UNREAD {}", path.display()); continue };
        let surfaces = crate::stp::Surfaces::read(&path.with_extension("stp"));
        for door in crate::door::read_doors(&level).iter().filter(|d| d.anim.is_none_or(|a| !a.object)) {
            let picture = crate::door::main_material(&door.leaf).and_then(|m| crate::level::Level::picture(&level, m));
            let code = picture.and_then(|p| surfaces.as_ref()?.code_of(p));
            let (stuff, from) = leaf_stuff_of(code.and_then(crate::stp::material), picture);
            *total.entry(format!("{from:?} {stuff:?}")).or_insert(0) += 1;
            println!("LEAF\t{}\t{}\t{}\t{}\t{stuff:?}\t{from:?}\t{:?}", path.display(), door.name, picture.unwrap_or("-"), code.unwrap_or("-"), door.center(0.0));
        }
    }
    println!("TOTAL {total:?}");
}

/// Two doors of bt02 by name: its metal one (`bt02_portemetal`) and a wooden one (`sp10f_door_inside`)
const METAL: &str = "102_door02";
const WOODEN: &str = "105_door02";

const BLASTS: usize = 2000;

/// bt02 by modern handling with a man of the player's 1 m behind the door `name` and where a frag lies 3.5 m before
/// it, too far to break the leaf (nearer than 2.5 m it does more than the door's points); none without the game data
fn behind(name: &str) -> Option<(Sim, usize, V3)> {
    let map = "data/map/bt02/bt02.map";
    let model = "data/character/team_hrt/blue_M_a.CRP";
    if !std::path::Path::new(map).exists() || !std::path::Path::new(model).exists() {
        eprintln!("SKIPPED: no game data");
        return None;
    }
    let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).expect("the level loads");
    let d = sim.doors.iter().position(|door| door.name == name).expect("the door is there");
    let (middle, n) = (sim.doors[d].center(0.0), sim.doors[d].normal());
    let off = |k: f32| [middle[0] + n[0] * k, middle[1], middle[2] + n[2] * k];
    let feet = off(100.0);
    let floor = sim.world.ground_at(feet[0], feet[2], feet[1]).expect("a floor behind the door");
    assert_eq!(sim.add_player([feet[0], floor, feet[2]]), Some(0));
    sim.blast_rules = true;
    sim.door_destroyed = true;
    (sim.modern_handling, sim.real_frags, sim.frag_doors) = (true, true, true);
    // These hold the table of the recordings before the fragments
    sim.frag_fragments = false;
    Some((sim, d, off(-350.0)))
}

fn open_door(sim: &mut Sim, d: usize) {
    sim.door_states[d].open = 1.0;
    sim.world.set_door_open(d, 1.0);
}

/// Over `BLASTS` frags at `burst` on the unhurt man: the shares, in percent, that put him down, hurt him and
/// stunned him
fn shares(sim: &mut Sim, burst: V3) -> [f32; 3] {
    let mut count = [0usize; 3];
    let by = Occupant { slot: usize::MAX, joined: 0 };
    for _ in 0..BLASTS {
        let p = &mut sim.players[0];
        (p.hp, p.wounds, p.respawn_at) = (PLAYER_HP, 0, None);
        sim.frag_blast = true;
        let stunned = sim.explosion_damage(burst, None, by, None, "Grenade", None, &mut Vec::new());
        let p = &sim.players[0];
        let down = p.respawn_at.is_some() || p.hp <= 0.0;
        count[0] += usize::from(down);
        count[1] += usize::from(down || p.hp < PLAYER_HP);
        count[2] += usize::from(!stunned.is_empty());
    }
    count.map(|n| n as f32 * 100.0 / BLASTS as f32)
}

#[test]
fn a_shut_metal_door_stops_a_frag_and_an_open_one_does_not() {
    let Some((mut sim, d, burst)) = behind(METAL) else { return };
    let feet = sim.players[0].player.pos;
    assert!(!sim.frag_endangers("Grenade", burst, 0, 0, feet));
    assert_eq!(shares(&mut sim, burst), [0.0; 3]);
    open_door(&mut sim, d);
    assert!(sim.frag_endangers("Grenade", burst, 0, 0, feet));
    assert!(shares(&mut sim, burst)[1] > 80.0);
}

#[test]
fn a_door_that_is_gone_stops_nothing() {
    let Some((mut sim, d, burst)) = behind(METAL) else { return };
    sim.door_states[d].gone = true;
    sim.world.set_door_gone(d, true);
    assert!(shares(&mut sim, burst)[1] > 80.0);
}

#[test]
fn a_shut_wooden_door_halves_a_frags_chances() {
    let Some((mut sim, d, burst)) = behind(WOODEN) else { return };
    let feet = sim.players[0].player.pos;
    assert!(sim.frag_endangers("Grenade", burst, 0, 0, feet));
    let shut = shares(&mut sim, burst);
    open_door(&mut sim, d);
    let open = shares(&mut sim, burst);
    println!("wood: shut {shut:?}, open {open:?}");
    for k in 0..3 {
        assert!(open[k] > 30.0 && (shut[k] - open[k] / 2.0).abs() <= 4.0, "{k}: shut {shut:?}, open {open:?}");
    }
}

#[test]
fn original_handling_and_the_rule_off_let_a_blast_through_every_door_as_before() {
    for name in [METAL, WOODEN] {
        for (modern, rule) in [(false, true), (true, false)] {
            let (Some((mut with, _, burst)), Some((mut plain, _, _))) = (behind(name), behind(name)) else { return };
            (with.modern_handling, with.frag_doors) = (modern, rule);
            (plain.modern_handling, plain.frag_doors) = (modern, false);
            let (a, b) = (shares(&mut with, burst), shares(&mut plain, burst));
            assert_eq!((a, with.rng), (b, plain.rng), "{name} {modern} {rule}");
            assert!(a[1] > 50.0, "{name}: {a:?}");
        }
    }
}

#[test]
fn a_terrorist_behind_a_door_is_shielded_as_the_player_is() {
    for (name, wanted) in [(METAL, 0.0..=0.0), (WOODEN, 0.3..=0.7)] {
        let Some((mut sim, _, burst)) = behind(name) else { return };
        let at = sim.players[0].player.pos;
        sim.players[0].player.pos = [0.0; 3];
        let by = Occupant { slot: usize::MAX, joined: 0 };
        let hurt = (0..400).filter(|_| {
            sim.npcs = vec![characters::Npc { pos: at, floor: at[1], ..characters::Npc::default() }];
            sim.frag_blast = true;
            sim.explosion_damage(burst, None, by, None, "Grenade", None, &mut Vec::new());
            sim.npcs[0].health.is_dead() || sim.npcs[0].health.wounds > 0
        }).count();
        let share = hurt as f32 / 400.0;
        assert!(wanted.contains(&share), "{name}: {share}");
    }
}

/// The log lines of one frag at `burst`
fn lines(sim: &mut Sim, burst: V3) -> Vec<String> {
    let mut ev = Vec::new();
    sim.frag_blast = true;
    sim.explosion_damage(burst, None, Occupant { slot: usize::MAX, joined: 0 }, None, "Grenade", None, &mut ev);
    ev.into_iter().filter_map(|e| match e {
        Event::Log(line) if line.contains(" frag ") => Some(line),
        _ => None,
    }).collect()
}

#[test]
fn the_log_says_what_a_door_did_and_why_a_man_in_reach_was_left_out() {
    let Some((mut sim, d, burst)) = behind(METAL) else { return };
    let picture = sim.level.picture(crate::door::main_material(&sim.doors[d].leaf).unwrap()).unwrap().to_string();
    let got = lines(&mut sim, burst);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].contains("frag at player 0") && got[0].ends_with(&format!("left out: {picture} (shut metal door)")), "{got:?}");
    let Some((mut sim, _, burst)) = behind(WOODEN) else { return };
    let got = lines(&mut sim, burst);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].ends_with("through a shut wooden door: chances halved"), "{got:?}");
}

/// A floor with one shut metal leaf across z = 0, `toughness` in one, a man 1 m behind it
fn made(toughness: crate::door::Toughness) -> Option<(Sim, V3)> {
    made_with(toughness, "met", 200.0)
}

/// As `made`, the leaf's picture of the surface code `code` and the leaf `top` units high
pub(crate) fn made_with(toughness: crate::door::Toughness, code: &str, top: f32) -> Option<(Sim, V3)> {
    if !std::path::Path::new("data/kit/ecm.txt").exists() {
        eprintln!("SKIPPED: no game data");
        return None;
    }
    let level = std::rc::Rc::new(crate::demo::map());
    let world = CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, -2.0], [50.0, top, 2.0]));
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.ecm = crate::ecm::read(std::path::Path::new("data/kit/ecm.txt")).unwrap();
    sim.add_player([0.0, 0.0, 100.0]);
    let leaf = crate::door::Leaf { triangles: vec![([[-50.0, 0.0, 0.0], [50.0, 0.0, 0.0], [50.0, top, 0.0]], 0)], ..Default::default() };
    // The demo map's own doors give way to this one, the world's only leaf
    sim.doors.clear();
    sim.door_states.clear();
    sim.doors.push(crate::door::Door {
        name: "d".into(), model: "d".into(), model_index: 0, origin: [0.0; 3],
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        motion: crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
        seconds: 0.5, open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0, 100.0, 0.0], thin_axis: 2,
        ray_body: crate::door::RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
        leaf: std::sync::Arc::new(leaf),
    });
    sim.door_states.push(Default::default());
    sim.door_breaking = vec![crate::door::Breaking { toughness, half_thin: 2.0, scale: (1.0, 25.0), ..Default::default() }];
    sim.surfaces = vec![crate::stp::material(code)];
    sim.blast_rules = true;
    sim.door_destroyed = true;
    (sim.modern_handling, sim.real_frags, sim.frag_doors) = (true, true, true);
    Some((sim, [0.0, 100.0, -20.0]))
}

// A frag at the leaf itself, as near as this, does the door more than its points
#[test]
fn a_door_the_frag_itself_breaks_stops_nothing() {
    let Some((mut sim, burst)) = made(crate::door::Toughness::Heavy) else { return };
    assert!(sim.ecm.thing_at("Grenade", burst, None, sim.doors[0].center(0.0)) >= 70);
    assert!(shares(&mut sim, burst)[1] > 80.0);
    let Some((mut sim, burst)) = made(crate::door::Toughness::Indestructible) else { return };
    assert_eq!(shares(&mut sim, burst), [0.0; 3]);
}

/// Where a man's chest is, the man `made` puts 1 m behind the leaf
const CHEST: V3 = [0.0, 100.0, 100.0];

/// A frag far enough from the leaf of `made` that it does not break a heavy one
const FAR: V3 = [0.0, 100.0, -350.0];

fn line(sim: &Sim, from: V3) -> crate::sim::frag::FragLine {
    sim.frag_line("Grenade", None, from, CHEST)
}

#[test]
fn a_shut_leaf_that_cannot_be_broken_goes_by_its_stuff_and_an_open_one_is_nothing() {
    use crate::door::Toughness::{Heavy, Indestructible};
    use crate::sim::frag::FragLine::{Clear, Stopped, Wood};
    for (code, wanted) in [("wod", Wood), ("met", Stopped)] {
        for jammed in [false, true] {
            let Some((mut sim, burst)) = made_with(if jammed { Heavy } else { Indestructible }, code, 200.0) else { return };
            if jammed {
                sim.locked_doors = true;
                sim.gadgets.jammed.push(0);
            }
            assert_eq!(line(&sim, burst), wanted, "{code}, jammed {jammed}");
            // Standing open: nothing, though its faces are still where the line runs
            sim.door_states[0].open = 1.0;
            assert_eq!(line(&sim, burst), Clear, "{code} open, jammed {jammed}");
        }
    }
}

#[test]
fn the_setting_that_shuts_blasts_out_at_doors_does_not_speak_for_a_hand_frag() {
    use crate::sim::frag::FragLine::{Clear, Wood};
    let Some((mut sim, near)) = made_with(crate::door::Toughness::Heavy, "wod", 200.0) else { return };
    sim.doors_stop_blasts = true;
    assert_eq!(line(&sim, FAR), Wood);
    // The leaf this blast breaks shields nobody
    assert_eq!(line(&sim, near), Clear);
    // Every other blast and the flashes: as the setting has it
    assert!(!sim.blast_clear(None, FAR, CHEST));
    // And so does a hand frag with the rule off
    sim.frag_doors = false;
    assert_eq!(line(&sim, FAR), crate::sim::frag::FragLine::Stopped);
}

#[test]
fn the_log_names_a_jammed_metal_leaf_as_the_door_it_is() {
    let Some((mut sim, burst)) = made(crate::door::Toughness::Heavy) else { return };
    sim.locked_doors = true;
    sim.gadgets.jammed.push(0);
    let got = lines(&mut sim, burst);
    assert!(got.len() == 1 && got[0].ends_with("(shut metal door)"), "{got:?}");
}

#[test]
fn an_animated_object_is_no_door() {
    let Some((mut sim, burst)) = made(crate::door::Toughness::Heavy) else { return };
    sim.doors[0].anim = Some(crate::door::Anim { repeat: crate::door::Repeat::Loop, speed: 1.0, amount: 1.0, object: true, at_start: false });
    assert_eq!(line(&sim, burst), crate::sim::frag::FragLine::Clear);
}

#[test]
fn a_point_behind_wood_counts_for_half_beside_a_clear_one() {
    let Some((sim, _)) = made_with(crate::door::Toughness::Heavy, "wod", 200.0) else { return };
    let class = sim.ecm.explosion("Grenade").unwrap();
    let armor = sim.armor_of(Actor::Player(0)).chest;
    for meters in [2.0, 4.0, 6.0, 9.0] {
        let d = meters * grenade::UNITS_PER_METER;
        let (one, two) = (sim.mixed_chances(class, &[d], &[d], armor), sim.mixed_chances(class, &[d, d], &[d, d], armor));
        let mixed = sim.mixed_chances(class, &[d], &[d, d], armor);
        let only_wood = sim.mixed_chances(class, &[], &[d, d], armor);
        for k in 0..3 {
            assert!((mixed[k] - (one[k] + two[k]) / 2.0).abs() < 1e-6, "{meters} m, {k}: {one:?} {mixed:?} {two:?}");
            assert!((only_wood[k] - two[k] / 2.0).abs() < 1e-6, "{meters} m, {k}: {two:?} {only_wood:?}");
        }
        assert!(one == two || mixed != one, "{meters} m: {one:?} {mixed:?} {two:?}");
    }
}

#[test]
fn a_man_whose_head_shows_over_a_metal_leaf_is_one_the_blast_would_reach() {
    // From low down, the chest is behind the leaf and the head is not
    let Some((mut sim, _)) = made_with(crate::door::Toughness::Indestructible, "met", 40.0) else { return };
    let at = [0.0, 15.0, -20.0];
    assert!(!sim.frag_clear("Grenade", None, sim.frag_judged_from(at), CHEST));
    assert!(sim.blast_samples(Actor::Player(0)).iter().any(|&p| sim.frag_clear("Grenade", None, sim.frag_judged_from(at), p)));
    assert!(sim.frag_would_reach(at, Actor::Player(0), CHEST));
    // With the rule off, the chest alone is judged, as before
    sim.frag_doors = false;
    sim.doors_stop_blasts = true;
    assert!(!sim.frag_would_reach(at, Actor::Player(0), CHEST));
}

#[test]
fn a_frag_is_judged_from_where_its_blast_starts() {
    let Some((mut sim, _)) = made(crate::door::Toughness::Heavy) else { return };
    let c = [1.0, 2.0, 3.0];
    assert_eq!(sim.frag_judged_from(c), [1.0, 2.0 + grenade::BLAST_SOUND_ABOVE, 3.0]);
    sim.frag_doors = false;
    assert_eq!(sim.frag_judged_from(c), c);
}
