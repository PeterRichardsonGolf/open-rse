//! What the build before the rules of version 107 and after made of two scenes, as text: its tape's header and the sums of
//! its scenes. This build has to play them to the same sums.

use std::rc::Rc;

use super::*;
use crate::collision::Params;
use crate::door::{Door, Motion};
use crate::equipment::{ChargeKind, GrenadeDef};
use crate::gadget::Placed;
use crate::recording::Recording;

/// Ticks between two sums
const EVERY: usize = 30;
const TICKS: usize = 900;
/// The tick the two mines trip in
const MINES: usize = 60;

/// "Grenade", "Flashbang" and "Claymore", of one chart: everyone within 5 m dies, whatever the roll
fn charts() -> crate::ecm::Ecm {
    let class = |name: &str, blast: f32| format!("\"{name}\" 0 \"grenade\"\n{blast} 13.0\n5.0 5.0\n900.0 900.0\n0.0 0.0\n1.0\n0.0 0.0\nBeginList\nEndList\n5.0 13.0\n0.0 0.0 0.0 0.0\n");
    let text = format!(
        "BeginList\n{}{}{}EndList\nBeginChart\n0.0 100000.0\nBeginList\n\"no effect\" 1 100\nEndList\nEndChart\nBeginChart\n0.0 100000.0 10\nBeginList\n\"dead\" 1 100\nEndList\nEndChart\n",
        class("Grenade", 5.0), class("Flashbang", 1.0), class("Claymore", 2.0),
    );
    crate::ecm::parse(&text).unwrap_or_else(|e| panic!("{e:?}"))
}

fn scene(world: CollisionWorld, level: &Rc<crate::map::Map>) -> Sim {
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 6, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level.clone(), world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -400.0]);
    sim.players[0].look = (0, 0);
    // One the AI plays, whom nothing here moves
    sim.add_player([-300.0, 0.0, -400.0]);
    sim.players[1].ai_played = true;
    let item = |def: GrenadeDef| crate::sim::arms::Item { def: Rc::new(def), left: 6, full: 6 };
    sim.players[0].gear.items = vec![item(GrenadeDef::frag()), item(GrenadeDef::flashbang()), item(GrenadeDef::smoke())];
    sim
}

/// The demo room with a door, a charge on it, and a man who trips two mines in one tick, the one laid last killing him
fn room_scene() -> Sim {
    let level = Rc::new(crate::demo::map());
    let mut sim = scene(CollisionWorld::from_map(&level, Params::default()), &level);
    sim.doors.push(Door {
        name: "d".into(), model: "d".into(), model_index: 0,
        origin: [0.0, 0.0, 100.0],
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        motion: Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
        seconds: 0.5, open_sound: "none".into(), close_sound: "none".into(), portal: None, rooms: vec![], center_local: [0.0, 100.0, 0.0], thin_axis: 2, ray_body: crate::door::RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
        leaf: Default::default(),
    });
    sim.door_states.push(crate::door::DoorState::default());
    for at in [[350.0, 100.0, 380.0], [-350.0, 100.0, 300.0]] {
        sim.npcs.push(crate::sim::characters::Npc { pos: at, floor: 0.0, scale: [1.0; 3], ..Default::default() });
    }
    sim
}

/// A floor with a pane before the man, whom his own grenades reach
fn glass_scene() -> Sim {
    let level = Rc::new(crate::demo::map());
    let q: [V3; 4] = [[-150.0, 0.0, -100.0], [150.0, 0.0, -100.0], [150.0, 250.0, -100.0], [-150.0, 250.0, -100.0]];
    let mut sim = scene(CollisionWorld::floor_with_panes(0.0, 3000.0, &[([-200.0, 0.0, 300.0], [200.0, 300.0, 320.0])], &[("pane", q)]), &level);
    let tri = |p: [V3; 3]| crate::glass::PaneTri { p, uv: [[0.0; 2]; 3] };
    sim.panes = vec![crate::glass::Pane { name: "pane".to_string(), kind: crate::glass::Kind::Standard, object: 0, material: 0, opacity: 0.5, tris: vec![tri([q[0], q[1], q[2]]), tri([q[0], q[2], q[3]])] }];
    (sim.broken_at, sim.pane_hits) = (vec![None], vec![0]);
    sim
}

/// A scene by `rules`, with its own charts and no other: the rules read the game's files, which not every machine has
fn started(room: bool, rules: &crate::recording::Rules) -> Sim {
    let mut sim = if room { room_scene() } else { glass_scene() };
    rules.apply(&mut sim);
    (sim.ecm, sim.gunfire) = (charts(), None);
    (sim.reaches, sim.ranges) = Default::default();
    sim
}

/// The sums of a scene, every `EVERY` ticks, and the ticks its blasts, flashes and clouds were in
fn played(mut sim: Sim, room: bool) -> (Vec<u64>, Vec<usize>) {
    let (mut sums, mut blasts) = (Vec::new(), Vec::new());
    for tick in 0..TICKS {
        let mut ev = Vec::new();
        if room && tick == MINES {
            for x in [300.0, 370.0] {
                sim.gadgets.placed.push(Placed { kind: ChargeKind::Proximity, pos: [x, 2.0, 360.0], facing: [0.0, 0.0, 1.0], normal: [0.0, 1.0, 0.0], door: None, by: 0, record: "Claymore".into(), model: None, leaf: None, id: 0, set_at: 0.0 });
            }
        }
        if room && tick == 150 {
            sim.gadgets.placed.push(Placed { kind: ChargeKind::Breaching, pos: [0.0, 100.0, 96.0], facing: [0.0, 0.0, 1.0], normal: [0.0, 0.0, -1.0], door: Some(0), by: 0, record: "Claymore".into(), model: None, leaf: None, id: 0, set_at: 0.0 });
        }
        if tick == 170 {
            sim.detonate(0, &mut ev);
        }
        // A frag, a flash and a smoke grenade, the last with its cloud, and shots of the gun after each
        let (yaw, at) = (if tick < 200 { 0 } else { 2000 }, tick % 200);
        let input = Input { yaw, grenade: at == 2 || (tick > 200 && at == 4), gun: at == 160, fire: (20..40).contains(&at) || at > 185, crouch: tick > 780, forward: tick > 820, ..Input::default() };
        // The gadget's own tick comes first, as the game's frame has it
        sim.gadget_tick(0, false, TICK, &mut ev);
        ev.extend(sim.tick(&[input, Input::default()], TICK));
        blasts.extend(ev.iter().filter(|e| matches!(e, Event::Blast { .. } | Event::Flash { .. } | Event::Smoke { .. })).map(|_| tick));
        if (tick + 1) % EVERY == 0 {
            sums.push(sim.checksum());
        }
    }
    (sums, blasts)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

const TAPE: &str = "525244454d4f006a070061626331323334040064656d6f08000000010000000000000000000025430000af4300004841000040c007000000000000001e0000001e0000005a000000030000000000803f01010000003f2400646174612f6368617261637465722f7465616d5f6872742f626c75655f4d5f612e435250000000000000040064696e67011800646174612f6d697373696f6e2f524d30314d65642e6d64660102540000803f000001140000000000000000000000000101fafff5813f4000000000000000000000";
const ROOM: &[u64] = &[
    0x426670b759129dd4, 0x422d6acfcae6be2f, 0xfa64a3474d34091a, 0x9fc78d0bb3c5ef44, 0x0183f14764b99655,
    0x5af7ff8e32e7539f, 0x1de0a5f141d9e761, 0x3e974a7e3a7b03c3, 0x6dd6484acaa69d72, 0x104d3f843acc7a2e,
    0x13af1969d2c3bd44, 0xc523f6b92236dac5, 0x95e57465788bc48b, 0x30643c18a51c5992, 0xb05494b4d50d9816,
    0xcd638a78781e85b0, 0xa9efe4696726f54c, 0x271e848009025fc4, 0x1323a8f14945c706, 0xe909da64f0f77fa8,
    0xc3d7401e5cd9afa4, 0x8fed7586d3c0244c, 0xeab54bc8515e674f, 0x54416aa3b417fed6, 0xe9ae773dd8e6f2a9,
    0xc27fbd290ccc5031, 0x472f6076fd048a7c, 0xb7293fdb980aba4d, 0x292ca88d61ad01a2, 0xc423310766ad32c8,
];
const ROOM_BLASTS: &[usize] = &[60, 60, 170, 298, 438, 638, 838];
const GLASS: &[u64] = &[
    0xb8d60ade65c28328, 0x388f99ea380545db, 0x37693e38df4b6d91, 0x9358b495e5b39b97, 0x17c8a0c566e00558,
    0x69c5fa15c4243ddc, 0xacdbb3d5f92cf1ae, 0x8c13ecb586c0af41, 0x994bff7265d68e85, 0xf5c5522a4bd5795f,
    0xf013ccbd840c0cce, 0xe6e4fab6305b2231, 0xe54ccc9db6f9014f, 0x980bb3729cb1811c, 0x656ee59b5b958545,
    0xfabbfef9b16f8025, 0x569c950297d1eee5, 0xa674ed37bd27371f, 0xa63a9130dac3c85f, 0x71da067f20fcc107,
    0xd31fd715434cdb5b, 0x8a1459d3b21da07b, 0x443071080cd192ca, 0x666c9cacee00e2d6, 0x524c68077fc7b23c,
    0xe9587b8c071b6fb7, 0x0ac3073b8c1a4209, 0x88bf50decbdb90e8, 0xd07a1da20c8fdbd7, 0x84816c79b19a69a8,
];
const GLASS_BLASTS: &[usize] = &[298, 438, 838];

/// Run in the older build this prints what the constants above hold
#[test]
#[ignore]
fn the_older_builds_text() {
    let rules = crate::recording::Rules::live(&crate::recording::LiveSettings::default(), false, &[]);
    let rules = crate::recording::Rules { smoke_cloud: true, ..rules };
    let tape = Recording { version: crate::recording::VERSION, header: crate::recording::Header { rules, ..crate::recording::tests::header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
    println!("TAPE {}", hex(&tape.to_bytes()));
    for (name, room) in [("ROOM", true), ("GLASS", false)] {
        let sim = started(room, &rules);
        let (sums, blasts) = played(sim, room);
        println!("{name} {sums:x?}\nBLASTS {blasts:?}");
    }
}

/// Both scenes go as the older build had them, by the rules its own tape names: the two mines of one tick both go off, though
/// the first kills the only man who tripped them
#[test]
fn the_older_builds_scenes_play_to_the_same_sums() {
    let bytes: Vec<u8> = (0..TAPE.len() / 2).map(|i| u8::from_str_radix(&TAPE[2 * i..2 * i + 2], 16).unwrap()).collect();
    let tape = Recording::from_bytes(&bytes).unwrap();
    assert_eq!(tape.version, 106);
    for (name, room, sums, blasts) in [("the room", true, ROOM, ROOM_BLASTS), ("the glass", false, GLASS, GLASS_BLASTS)] {
        let sim = started(room, &tape.header.rules);
        let (now, went) = played(sim, room);
        assert_eq!(went, blasts, "{name}: the ticks its blasts were in");
        for (k, (a, b)) in now.iter().zip(sums).enumerate() {
            assert_eq!(a, b, "{name}: by tick {}", (k + 1) * EVERY);
        }
        assert_eq!(now.len(), sums.len());
    }
}
