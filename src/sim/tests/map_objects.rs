use std::rc::Rc;

use super::map_objects::ObjectState;
use super::*;
use crate::collision::{ObjectBody, ObjectFace};
use crate::mapobject::MapObject;

/// A floor with one object across z at the origin, of the material `material`
fn room(material: &str) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::flat_floor(0.0, 3000.0);
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -2000.0]);
    sim.map_objects = true;
    let (a, b, c) = ([-100.0, -100.0, 0.0], [100.0, -100.0, 0.0], [0.0, 200.0, 0.0]);
    let face = ObjectFace { corners: [a, b, c], normal: [0.0, 0.0, -1.0], material: usize::MAX };
    sim.world.add_objects(vec![ObjectBody { room: None, ray: [vec![face], Vec::new()], one_sided: false, walk: [None, None], way: Vec::new(), shields: [false; 2] }]);
    let mut object = MapObject::default();
    object.material = material.to_string();
    object.toughness = "light".into();
    object.broken_toughness = "medium".into();
    object.broken_at = Some(object.at);
    object.hit_sound = Some("hit.wav".into());
    object.broken_sound = Some("broke.wav".into());
    object.destroyed_sound = Some("gone.wav".into());
    sim.object_states = vec![ObjectState::whole("light", [None, None])];
    sim.objects = vec![object];
    sim
}

#[test]
fn a_bullet_keeps_what_the_objects_resistance_leaves_it() {
    let (soft, hard) = (room("NONE"), room("solidThickMetal"));
    if soft.gunfire.is_none() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    let ammo = Some(("12ga. 00 Buckshot".to_string(), false));
    let through = |sim: &Sim, energy| sim.pierce_object([0.0, 3.0, -300.0], [0.0, 0.0, 1.0], ammo.as_ref(), Some(energy), 0.0, None);
    assert!(through(&soft, 1.0).is_some_and(|(k, d, _)| k == 0 && d == 300.0), "no resistance: it always goes on");
    assert!(through(&hard, 1.0).is_none(), "and thick metal stops a spent one");
    assert!(through(&hard, 100000.0).is_some_and(|(_, _, left)| left < 100000.0));
}

#[test]
fn bt08s_objects_are_in_play_only_with_the_rule() {
    let Ok(level) = crate::map::read(std::path::Path::new("data/map/bt08/bt08.map")) else {
        eprintln!("SKIPPED: no game data");
        return;
    };
    let level = Rc::new(level);
    let world = CollisionWorld::from_level(&*level, crate::collision::Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    let before = sim.world.triangle_count();
    let middle = [31703.57, 32978.77, 35946.29];
    let found = |sim: &Sim| {
        // From just off it, along each axis: something of the object is met
        (0..3).any(|axis| [-1.0f32, 1.0].into_iter().any(|way| {
            let mut from = middle;
            from[axis] -= way * 80.0;
            let mut dir = [0.0; 3];
            dir[axis] = way;
            sim.world.bullet_hit(from, dir, 80.0).is_some_and(|h| h.thing.is_some_and(|k| sim.objects[k].name.eq_ignore_ascii_case("108_dyn_ordi6")))
        }))
    };
    assert!(!sim.map_objects);
    sim.set_map_objects(true);
    assert!(sim.world.triangle_count() > before);
    assert!(found(&sim));
    sim.set_map_objects(false);
    assert!(!found(&sim));
}

fn harm(sim: &mut Sim, damage: u32, bullet: bool) -> Vec<String> {
    let mut ev = Vec::new();
    let by = sim.occupant(0);
    sim.harm_object(0, damage, [0.0; 3], bullet, by, &mut ev);
    ev.into_iter().filter_map(|e| match e { Event::Sound { name, .. } | Event::HitSound { name, .. } => Some(name), _ => None }).collect()
}

// A bullet's hit is a hit sound, heard by the men as any sound at that place is
#[test]
fn a_bullets_hit_on_an_object_is_a_hit_sound_that_the_men_hear_as_before() {
    let mut sim = room("NONE");
    let (mut ev, by) = (Vec::new(), sim.occupant(0));
    sim.harm_object(0, 1, [1.0, 2.0, 3.0], true, by, &mut ev);
    assert_eq!(ev, [Event::HitSound { name: "hit.wav".to_string(), at: [1.0, 2.0, 3.0], by: None, time: 0.0 }]);
    assert_eq!(ev[0].sound_point(), Some(("hit.wav", [1.0, 2.0, 3.0], None)));
}

#[test]
fn a_light_object_breaks_at_two_points_and_is_destroyed_at_four() {
    let mut sim = room("NONE");
    assert_eq!(harm(&mut sim, 1, true), ["hit.wav"]);
    assert_eq!(sim.object_stage(0), 0);
    assert_eq!(harm(&mut sim, 1, false), ["broke.wav"], "a blast is not heard striking it");
    assert_eq!(sim.object_stage(0), 1);
    assert_eq!(harm(&mut sim, 2, false), ["gone.wav"]);
    assert_eq!(sim.object_stage(0), 2);
    assert_eq!(harm(&mut sim, 50, true), Vec::<String>::new(), "it is out of the world");
}

#[test]
fn enough_at_once_breaks_and_destroys_it_in_one_hit() {
    let mut sim = room("NONE");
    assert_eq!(harm(&mut sim, 9, false), ["broke.wav", "gone.wav"]);
}

#[test]
fn one_that_breaks_into_the_indestructible_never_changes_again_nor_is_destroyed() {
    let mut sim = room("NONE");
    sim.objects[0].broken_toughness = "indestructable".into();
    assert_eq!(harm(&mut sim, 900, false), ["broke.wav"]);
    harm(&mut sim, 900, false);
    assert_eq!(sim.object_stage(0), 1);
}

#[test]
fn bullets_take_nothing_from_what_is_left_of_a_heavy_one_till_destroyed() {
    let mut sim = room("NONE");
    sim.objects[0].toughness = "heavy".into();
    sim.objects[0].broken_at = None;
    sim.object_states = vec![ObjectState::whole("heavy", [None, None])];
    harm(&mut sim, 500, true);
    assert_eq!((sim.object_stage(0), sim.object_states[0].destroy), (0, 70));
    harm(&mut sim, 70, false);
    assert_eq!(sim.object_stage(0), 2);
}

#[test]
fn an_exploding_object_goes_off_as_its_record_of_the_charts() {
    let mut sim = room("NONE");
    if sim.ecm.explosion("Small Spherical").is_none() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    sim.objects[0].effect = "small explosion".into();
    let mut ev = Vec::new();
    let by = sim.occupant(0);
    sim.harm_object(0, 9, [0.0; 3], false, by, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, Event::Blast { point, scale, .. } if point[1] <= 2.0 && *scale == 1.0)), "{ev:?}");
}

#[test]
fn a_server_says_how_the_objects_are_and_a_new_round_has_them_whole() {
    let mut sim = room("NONE");
    sim.map_objects = true;
    sim.apply_object_stages(&[(0, 1)]);
    assert_eq!(sim.object_stage(0), 1);
    sim.apply_object_stages(&[]);
    assert_eq!(sim.object_stage(0), 0);
    harm(&mut sim, 9, false);
    sim.reset_objects();
    assert_eq!((sim.object_stage(0), sim.object_states[0].destroy, sim.object_states[0].break_points), (0, 4, 2));
}

#[test]
fn the_loop_of_the_broken_model_takes_over_from_the_whole_ones() {
    let mut sim = room("NONE");
    sim.map_objects = true;
    sim.objects[0].loop_sound = Some("whole.wav".into());
    sim.objects[0].broken_loop_sound = Some("broken.wav".into());
    let on = |sim: &Sim| sim.door_loops().iter().filter(|l| l.3).map(|l| l.1.to_string()).collect::<Vec<_>>();
    assert_eq!(on(&sim), ["whole.wav"]);
    harm(&mut sim, 2, false);
    assert_eq!(on(&sim), ["broken.wav"]);
    harm(&mut sim, 2, false);
    assert_eq!(on(&sim), Vec::<String>::new());
}

#[test]
fn the_same_setting_again_leaves_broken_and_gone_objects_as_they_are() {
    let struck = |sim: &Sim| sim.world.bullet_hit([0.0, 3.0, -300.0], [0.0, 0.0, 1.0], 1000.0).is_some_and(|h| h.thing == Some(0));
    for damage in [2, 9] {
        let mut sim = room("NONE");
        assert!(struck(&sim));
        harm(&mut sim, damage, false);
        sim.drop_gone_objects();
        assert!(!struck(&sim), "the object has no broken shape");
        sim.set_map_objects(true);
        assert!(!struck(&sim), "set again, after {damage}");
        sim.set_map_objects(false);
        sim.set_map_objects(true);
        assert!(!struck(&sim), "switched off and on, after {damage}");
    }
}
