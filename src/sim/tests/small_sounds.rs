use super::*;
use crate::collision::{CollisionWorld, Params};

/// The demo room, a player's man, one the AI plays, and a terrorist and a woman hostage
fn room() -> Sim {
    let level = std::rc::Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: false };
    let npc = |name: &str, at: V3| Npc { pos: at, floor: at[1], name: name.into(), ..Npc::default() };
    let mut npcs = vec![npc("Tango", [300.0, 0.0, 300.0]), npc("Hostage1", [0.0, 0.0, -250.0])];
    npcs[0].terrorist = true;
    npcs[1].female = true;
    let mut sim = Sim::new(level, world, config, None, npcs);
    sim.add_player([0.0, 0.0, -350.0]);
    sim.add_player([200.0, 0.0, -350.0]);
    for p in &mut sim.players {
        p.player.on_ground = true;
    }
    let roles = vec![rules::Role::Terrorist, rules::Role::Hostage];
    sim.start_rules(rules::MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::parse(""), roles, None));
    sim.small_sounds = true;
    sim.original_hearing = true;
    sim
}

fn sounds(ev: &[Event]) -> Vec<(String, Option<SoundBy>)> {
    ev.iter().filter_map(|e| match e { Event::Sound { name, by, .. } | Event::CharacterLanding { name, by, .. } => Some((name.clone(), *by)), _ => None }).collect()
}

#[test]
fn a_bounce_sounds_by_the_material_of_the_face_and_no_material_makes_none() {
    let mut sim = room();
    let want = [
        (0, "C_GREAR"), (1, "C_GRCON"), (2, "C_GRWOD"), (3, "C_GRMET"), (4, "C_GRCON"), (5, "C_GREAR"), (6, "C_GREAR"), (7, "C_GREAR"),
        (8, "F_GRPUD1"), (9, "F_GRPUD1"), (10, "C_GREAR"), (11, "C_GRMET"), (12, "C_GRMET"), (13, "C_GRMET"), (14, "C_GRMET"), (15, "C_GRMET"),
        (16, "C_BHSNW"), (17, "C_BLSG"), (18, "C_BLSG"), (19, "C_GREAR"), (20, "C_GRPUD"), (21, "C_BLSG"),
    ];
    sim.surfaces = (0..22).map(Some).chain([None]).collect();
    let bounce = |material: Option<usize>, level: bool, rolled: bool| grenade::Bounce { point: [0.0; 3], normal: [0.0, 1.0, 0.0], incoming: [0.0, -300.0, 0.0], speed: 300.0, material, level, pane: None, off_pane: None, rolled };
    let mut heard = |b: grenade::Bounce| {
        let mut flying = Flying { id: 4, surface: Some(1), ..Flying::default() };
        let mut ev = Vec::new();
        sim.blast_rules = true;
        sim.bounced(&b, &mut flying, None, &mut ev);
        ev.into_iter().find_map(|e| match e { Event::Bounce { name, .. } => Some(name), _ => None })
    };
    for (m, name) in want {
        assert_eq!(heard(bounce(Some(m), true, false)), Some(format!("{name}.WAV")), "{m}");
    }
    assert_eq!(heard(bounce(Some(22), true, false)), None, "a face with no material");
    assert_eq!(heard(bounce(None, true, false)), None);
    assert_eq!(heard(bounce(Some(1), false, false)), None, "no part of the level");
    assert_eq!(heard(bounce(Some(1), true, true)), None, "rolling");
    // Without the rule, a face with none sounds by its broad kind, as recordings have it
    sim.small_sounds = false;
    let mut ev = Vec::new();
    let mut flying = Flying::default();
    sim.bounced(&bounce(Some(8), true, false), &mut flying, None, &mut ev);
    assert!(matches!(&ev[0], Event::Bounce { name, .. } if name != "F_GRPUD1.WAV"), "{ev:?}");
}

#[test]
fn onto_water_a_man_splashes_once_and_walking_out_is_silent_while_a_fall_from_it_is_not() {
    let mut sim = room();
    // 40 pictures of one floor, and one more so the level has water
    let floor = |m: u32| std::iter::repeat_n(Some(m), 40).chain([Some(9)]).collect::<Vec<_>>();
    let step = |sim: &mut Sim| {
        sim.heard.clear();
        let mut ev = Vec::new();
        sim.water_sounds(&mut ev);
        sounds(&ev)
    };
    sim.surfaces = floor(1);
    assert!(step(&mut sim).is_empty());
    sim.surfaces = floor(9);
    let all: Vec<(String, Option<SoundBy>)> = [SoundBy::Player(0), SoundBy::Player(1), SoundBy::Npc(0), SoundBy::Npc(1)].into_iter().map(|w| (WATER_IN.to_string(), Some(w))).collect();
    assert_eq!(step(&mut sim), all, "every man, once");
    // Whoever hears them hears a footstep, the setting for footsteps or not
    sim.footsteps_heard = false;
    assert!(step(&mut sim).is_empty(), "along the water none");
    sim.surfaces = floor(1);
    assert!(step(&mut sim).is_empty(), "out onto another floor none");
    sim.surfaces = floor(9);
    assert_eq!(step(&mut sim).len(), 4);
    assert_eq!(sim.heard.len(), 4);
    assert!(sim.heard.iter().all(|h| h.kinds == hearing::Kind::Footstep.bit()), "{:?}", sim.heard);
    let noise = hearing::classify(WATER_IN, &[], true);
    assert!(matches!(noise, terrorist::Noise::Footstep) && matches!(hearing::classify(WATER_OUT, &[], true), terrorist::Noise::Footstep), "{noise:?}");
    // Falling out of it plays nothing; climbing a ledge from it does, once, and leaves his floor
    // unknown, so the water he steps back onto is silent
    sim.players[0].player.on_ground = false;
    sim.players[0].drop_fall = Some(Fall { top: 400.0, airborne: true, sounded: false });
    assert!(step(&mut sim).is_empty());
    let at = sim.players[0].player.pos;
    sim.players[0].climbing = Some(Climb { from: at, to: at, start: 0.0, ledge: None });
    assert_eq!(step(&mut sim), [(WATER_OUT.to_string(), Some(SoundBy::Player(0)))]);
    assert!(step(&mut sim).is_empty());
    sim.players[0].climbing = None;
    sim.players[0].player.on_ground = true;
    assert!(step(&mut sim).is_empty(), "from an unknown floor");
}

#[test]
fn a_tick_in_water_makes_the_splash_for_the_men_who_stand_in_it() {
    let mut sim = room();
    sim.footsteps_heard = false;
    sim.surfaces = std::iter::repeat_n(Some(1), 40).chain([Some(9)]).collect();
    sim.tick(&[Input::default(), Input::default()], TICK);
    sim.surfaces = std::iter::repeat_n(Some(9), 41).collect();
    let ev = sim.tick(&[Input::default(), Input::default()], TICK);
    let splashes = sounds(&ev).into_iter().filter(|(n, _)| n == WATER_IN).count();
    assert_eq!(splashes, 4, "{ev:?}");
}

#[test]
fn only_a_fall_from_high_sounds_as_it_lands() {
    let landings = |ev: &[Event]| sounds(ev).into_iter().filter(|(n, _)| n.starts_with("F_FL_")).map(|(n, _)| n).collect::<Vec<_>>();
    for (height, small, want) in [(100.0_f32, true, 0), (200.0, true, 1), (100.0, false, 1)] {
        let mut sim = room();
        sim.small_sounds = small;
        sim.players[0].player.pos[1] = height;
        sim.players[0].player.on_ground = false;
        let ev: Vec<Event> = (0..(2.0 / TICK) as usize).flat_map(|_| sim.tick(&[Input::default(), Input::default()], TICK)).collect();
        assert_eq!(landings(&ev).len(), want, "{height} {small}");
    }
    let mut sim = room();
    let mut ev = Vec::new();
    sim.character_landing_sound(0, &mut ev);
    sim.character_landing_sound(1, &mut ev);
    assert_eq!(landings(&ev), ["F_FL_MH.WAV", "F_FL_FH.WAV"]);
    assert_eq!(priority("f_fl_mt.wav", Some(SoundBy::Player(1)), 1), Some(9));
    assert_eq!(priority("F_FL_MT.WAV", Some(SoundBy::Player(0)), 1), Some(4));
    assert_eq!(priority("F_FL_FH.WAV", Some(SoundBy::Npc(1)), 1), Some(4));
    assert_eq!(priority(WATER_OUT, None, 0), Some(2));
    assert_eq!(priority("C_GREAR.WAV", None, 0), None);
}

/// A floor's height and how far toward +x it goes, from -500
type Slab = (f32, f32);

/// The demo room with a drawn face for each of `drawn` over its floor (pictures `over1.bmp`,
/// `over2.bmp`, ...), and a `.sht` whose list has the floors `listed`
fn floors(drawn: &[Slab], listed: &[Slab]) -> Sim {
    use crate::map::{Color4f, FaceNormal, Faces, NormalCoord, ObjectData, TextureVertices, UvCoord, Vertex};
    let mut level = crate::demo::map();
    for (k, &(y, x1)) in drawn.iter().enumerate() {
        let mut picture = level.materials.materials[0].clone();
        picture.filename = format!("over{}.bmp", k + 1);
        level.materials.materials.push(picture);
        let object = &mut level.geometries.objects[0];
        let base = object.vertices.len() as u16;
        object.vertices.extend([[-500.0, -500.0], [-500.0, 500.0], [x1, 500.0], [x1, -500.0]].map(|[x, z]| Vertex { x, y, z }));
        let indices = vec![(base, base + 1, base + 2), (base, base + 2, base + 3)];
        object.object_datas.push(ObjectData {
            material: k as u32 + 1,
            faces: Faces { normals: (0..2).map(|_| FaceNormal { x: 0.0, y: 1.0, z: 0.0, distance_origin_to_face: -y }).collect(), face_indices: indices, texture_indices: vec![(0, 1, 2), (0, 2, 3)] },
            texture_vertices: TextureVertices {
                normals: (0..4).map(|_| NormalCoord { x: 0.0, y: 1.0, z: 0.0 }).collect(),
                uv_coords: (0..4).map(|_| UvCoord { u: 0.0, v: 0.0 }).collect(),
                face_colors: (0..4).map(|_| Color4f { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }).collect(),
            },
        });
    }
    let level = std::rc::Rc::new(level);
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: false };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([-100.0, 0.0, 0.0]);
    sim.players[0].player.on_ground = true;
    let mut sht = crate::sht::tests::flat_level(500.0, Vec::new(), Vec::new());
    let room = &mut sht.rooms[0];
    room.floor_tris = listed.iter().map(|&(y, x1)| crate::sht::FloorTri { top: y, bottom: y, edges: [[1.0, 0.0, -x1], [1.0, 0.0, 500.0], [0.0, 1.0, 500.0]], sides: [false, true, true], ..Default::default() }).collect();
    room.areas[0].floor_tris = (0..listed.len() as u16).collect();
    sim.sht = Some(sht);
    sim.world.set_floor_list(true);
    sim.small_sounds = true;
    sim
}

/// The level's surface file: the floor's code and then each drawn face's
fn codes(sim: &mut Sim, floor: &str, over: &[&str]) -> crate::stp::Surfaces {
    let mut text = format!("bunker_slab_01.bmp\t{floor}\r\n");
    for (k, code) in over.iter().enumerate() {
        text += &format!("over{}.bmp\t{code}\r\n", k + 1);
    }
    let file = crate::stp::Surfaces::parse(&text);
    sim.set_surfaces(&file);
    file
}

/// What the water makes of the player's man at `at`
fn waded(sim: &mut Sim, at: V3) -> Vec<String> {
    sim.players[0].player.pos = at;
    let mut ev = Vec::new();
    sim.water_sounds(&mut ev);
    sounds(&ev).into_iter().map(|s| s.0).collect()
}

fn material_of(code: &str) -> Option<u32> {
    crate::stp::material(code)
}

#[test]
fn a_mans_floor_is_the_listed_one_under_him_and_not_the_water_drawn_over_it() {
    for (under, over, rise) in [("CON", "WAT", 2.0), ("WAT", "CON", 60.0)] {
        let mut sim = floors(&[(rise, 500.0)], &[(0.0, 500.0)]);
        let file = codes(&mut sim, under, &[over]);
        let feet = [-100.0, 0.0, 0.0];
        assert_eq!(sim.man_floor_surface(Actor::Player(0), feet), material_of(under), "{under} under {over}");
        let steps = crate::footsteps::Footsteps::new(file);
        assert_eq!(steps.code_at(&sim, sim.level.as_ref(), Actor::Player(0), feet), Some(under));
        // Older recordings look down from a little over his feet: a face that low stands for the floor
        let old = if rise < 25.0 { over } else { under };
        sim.small_sounds = false;
        assert_eq!(sim.man_floor_surface(Actor::Player(0), feet), material_of(old), "older recordings");
        assert_eq!(steps.code_at(&sim, sim.level.as_ref(), Actor::Player(0), feet), Some(old));
    }
}

#[test]
fn a_fall_over_water_splashes_at_the_edge_and_not_at_the_landing_and_one_out_of_it_is_silent() {
    for (high, low, want) in [("CON", "WAT", vec![WATER_IN.to_string()]), ("WAT", "CON", Vec::new())] {
        // A ledge 400 up as far as x = 0, the floor below on past it
        let mut sim = floors(&[(400.0, 0.0)], &[(400.0, 0.0), (0.0, 500.0)]);
        codes(&mut sim, low, &[high]);
        assert!(waded(&mut sim, [-100.0, 400.0, 0.0]).is_empty());
        sim.players[0].player.on_ground = false;
        sim.players[0].drop_fall = Some(Fall { top: 400.0, airborne: true, sounded: false });
        assert_eq!(waded(&mut sim, [50.0, 400.0, 0.0]), want, "{high} to {low}, over the edge");
        assert!(waded(&mut sim, [50.0, 100.0, 0.0]).is_empty());
        sim.players[0].player.on_ground = true;
        sim.players[0].drop_fall = None;
        assert!(waded(&mut sim, [50.0, 0.0, 0.0]).is_empty(), "as he lands");
    }
}

#[test]
fn a_listed_floor_that_is_not_drawn_leaves_the_mans_material_as_it_was() {
    // Water, then a listed floor with no face, then water
    let mut sim = floors(&[], &[(100.0, -200.0), (0.0, 500.0)]);
    codes(&mut sim, "WAT", &[]);
    assert!(waded(&mut sim, [0.0, 0.0, 0.0]).is_empty());
    assert!(waded(&mut sim, [-300.0, 100.0, 0.0]).is_empty());
    assert_eq!(sim.man_floor_surface(Actor::Player(0), [-300.0, 100.0, 0.0]), material_of("WAT"));
    assert!(waded(&mut sim, [0.0, 0.0, 0.0]).is_empty(), "still in water as far as he knows");
}

/// A level of the game with its floor list, None without the game's files
fn real(name: &str) -> Option<Sim> {
    let path = std::path::PathBuf::from(format!("data/map/{name}/{name}.map"));
    let level = std::rc::Rc::new(crate::map::read(&path).ok()?);
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: false };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0; 3]);
    sim.load_ladder_walls();
    sim.set_stair_floor_fix(true);
    sim.load_surfaces(&path);
    sim.small_sounds = true;
    sim.sht.is_some().then_some(sim)
}

/// The middle of each listed floor triangle
fn floor_middles(sim: &Sim) -> Vec<V3> {
    let sht = sim.sht.as_ref().unwrap();
    let cross = |a: [f32; 3], b: [f32; 3]| {
        let d = a[0] * b[1] - a[1] * b[0];
        (d.abs() > 1e-6).then(|| [(a[1] * b[2] - a[2] * b[1]) / d, (a[2] * b[0] - a[0] * b[2]) / d])
    };
    sht.rooms.iter().flat_map(|r| &r.floor_tris).filter_map(|t| {
        let c = [cross(t.edges[0], t.edges[1])?, cross(t.edges[1], t.edges[2])?, cross(t.edges[2], t.edges[0])?];
        let [x, z] = [0, 1].map(|k| (c[0][k] + c[1][k] + c[2][k]) / 3.0);
        Some([x, t.height_at(x, z)?, z])
    }).collect()
}

/// The material a man put at `at` stands on
fn stood(sim: &mut Sim, at: V3) -> Option<u32> {
    sim.man_floor_surface(Actor::Player(0), at)
}

#[test]
fn from_the_shore_onto_the_bottom_of_cl13_and_td01_one_splash() {
    for name in ["cl13", "td01"] {
        let Some(mut sim) = real(name) else { continue };
        let middles = floor_middles(&sim);
        let water = material_of("WAT");
        // A bottom with its water drawn over it, and a floor that is no water
        let over = |sim: &Sim, p: V3| sim.world.raycast_hit([p[0], p[1] + 100.0, p[2]], [0.0, -1.0, 0.0], 95.0).is_some();
        let bottom = middles.iter().copied().find(|&p| stood(&mut sim, p) == water && over(&sim, p)).expect("a bottom");
        let shore = middles.iter().copied().find(|&p| stood(&mut sim, p).is_some_and(|m| Some(m) != water)).expect("a shore");
        assert!(waded(&mut sim, shore).is_empty(), "{name}");
        assert_eq!(waded(&mut sim, bottom), [WATER_IN], "{name}");
        assert!(waded(&mut sim, bottom).is_empty(), "{name}");
    }
}

#[test]
fn cl01s_pool_has_a_wooden_bottom_and_no_water_sound() {
    let Some(mut sim) = real("cl01") else { return };
    let bottom = [25950.0, 32623.0, 35204.0];
    assert_eq!(stood(&mut sim, bottom), material_of("WOD"));
    let water = material_of("WAT");
    let shore = floor_middles(&sim).into_iter().find(|&p| stood(&mut sim, p).is_some_and(|m| Some(m) != water)).expect("a shore");
    assert!(waded(&mut sim, shore).is_empty());
    assert!(waded(&mut sim, bottom).is_empty());
}

/// The demo room with a ledge `high` over its floor, and a floor past the room for him to walk on to
fn ledge(high: f32) -> Sim {
    let level = std::rc::Rc::new(crate::demo::map());
    let mut world = CollisionWorld::from_map(&level, Params::default());
    world.add_room_floor(0, high, -500.0, -100.0);
    world.add_room_floor(0, 0.0, 500.0, 3000.0);
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: false };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, high, -300.0]);
    sim.add_player([200.0, high, -300.0]);
    sim.falls_hurt = true;
    sim.small_sounds = true;
    sim.original_hearing = true;
    sim
}

/// Both walk off the ledge: the landing sounds made
fn walk_off(sim: &mut Sim) -> Vec<(String, Option<SoundBy>)> {
    let ahead = Input { forward: true, run: true, ..Input::default() };
    (0..(4.0 / TICK) as usize).flat_map(|_| sounds(&sim.tick(&[ahead, ahead], TICK))).filter(|(n, _)| n.starts_with("F_FL_")).collect()
}

#[test]
fn a_drop_of_175_sounds_for_the_players_man_and_his_teammate() {
    for (high, want) in [(160.0, 0), (175.0, 2), (400.0, 2)] {
        let made = walk_off(&mut ledge(high));
        assert_eq!(made.len(), want, "{high}: {made:?}");
    }
}

#[test]
fn the_terrorists_hear_a_landing_of_the_players_man_or_a_teammate() {
    for (small, want) in [(true, 1), (false, 0)] {
        for slot in 0..2 {
            let mut sim = ledge(0.0);
            sim.small_sounds = small;
            sim.players[slot].player.on_ground = true;
            sim.players[slot].drop_fall = Some(Fall { top: 400.0, airborne: true, sounded: false });
            let mut ev = Vec::new();
            sim.landing_sound(slot, &mut ev);
            assert_eq!(sounds(&ev).len(), 1, "a sound either way");
            let heard = sim.heard.iter().filter(|h| h.kinds == hearing::Kind::Landing.bit() && h.side == hearing::Side::Operative && h.by.is_none()).count();
            assert_eq!(heard, want, "{small} {slot}");
        }
    }
}

#[test]
fn a_characters_landing_from_a_fall_or_a_drop_of_175_is_no_cue_of_a_sound_event() {
    for from in [175.0, 900.0] {
        let mut sim = room();
        sim.falls_hurt = true;
        sim.plunges_start(&[], &[[300.0, from, 300.0]], TICK);
        let mut ev = Vec::new();
        for i in std::mem::take(&mut sim.short_landings) {
            sim.character_landing_sound(i, &mut ev);
        }
        for _ in 0..(3.0 / TICK) as usize {
            ev.extend(sim.tick(&[Input::default(), Input::default()], TICK));
        }
        let landings: Vec<&Event> = ev.iter().filter(|e| sounds(std::slice::from_ref(*e)).iter().any(|s| s.0.starts_with("F_FL_"))).collect();
        assert_eq!(landings.len(), 1, "{from}: {landings:?}");
        assert!(matches!(landings[0], Event::CharacterLanding { .. }) && landings[0].sound_point().is_none(), "{landings:?}");
    }
}

#[test]
fn with_the_rule_off_a_sound_named_for_water_is_heard_as_any_other() {
    for (small, footstep) in [(true, true), (false, false)] {
        let mut sim = room();
        sim.small_sounds = small;
        assert_eq!(matches!(sim.sound_noise(WATER_IN).0, terrorist::Noise::Footstep), footstep);
    }
}

#[test]
fn a_new_round_forgets_what_each_man_stood_on() {
    let mut sim = room();
    sim.surfaces = std::iter::repeat_n(Some(1), 40).chain([Some(9)]).collect();
    sim.water_sounds(&mut Vec::new());
    sim.new_round(3);
    sim.surfaces = std::iter::repeat_n(Some(9), 41).collect();
    let mut ev = Vec::new();
    sim.water_sounds(&mut ev);
    assert!(sounds(&ev).is_empty(), "{ev:?}");
}
