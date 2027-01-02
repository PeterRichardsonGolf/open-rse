//! A flashbang in a small room lights its doorways (`Sim::door_lights`)

use std::rc::Rc;

use super::*;
use crate::collision::Params;
use crate::map::{FlashSpace, Portal, Vertex};

/// The demo room as a flash space of `space` with a doorway 100 by 200 at z = 100 into a room 1000 past its number
fn sim_of(space: FlashSpace) -> (Sim, u32) {
    let mut map = crate::demo::map();
    map.rooms.rooms[0].flash_space = space;
    let room: u32 = map.rooms.rooms[0].section_name.parse().expect("the demo room is numbered");
    let v = |x: f32, y: f32| Vertex { x, y, z: 100.0 };
    map.portals.portals.push(Portal { id: 0, name: "door".into(), coordinates: vec![v(0.0, 0.0), v(100.0, 0.0), v(100.0, 200.0), v(0.0, 200.0)], room, opposite_room: room + 1000 });
    let level = Rc::new(map);
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    (Sim::new(level, world, config, None, Vec::new()), room)
}

#[test]
fn a_flashbang_in_a_small_room_lights_the_doorway_into_the_room_beyond() {
    let (sim, room) = sim_of(FlashSpace::Small);
    let got = sim.door_lights([50.0, 100.0, -200.0]);
    assert_eq!(got.iter().map(|l| l.room).collect::<Vec<_>>(), [room + 1000]);
    assert_eq!(got[0].normal, [0.0, 0.0, 1.0]);
}

#[test]
fn a_room_not_marked_small_lights_none() {
    for space in [FlashSpace::Enclosed, FlashSpace::Open] {
        assert!(sim_of(space).0.door_lights([50.0, 100.0, -200.0]).is_empty(), "{space:?}");
    }
}

/// How many faces a flashbang's light patch of half side `half` lies on, with every face of the level in the room
/// `faces` past the first one's number, and the doorway shut or not
fn patched(faces: u32, half: f32, shut: bool) -> usize {
    let (mut sim, room) = sim_of(FlashSpace::Open);
    sim.world.set_test_room(room + faces);
    sim.blocked_portals = vec![shut];
    sim.light_patch([50.0, 100.0, -200.0], half, 0.066).lit.len()
}

#[test]
fn a_blasts_light_lies_in_its_own_room_whatever_the_door() {
    assert!(patched(0, 1500.0, false) > 0);
    assert_eq!(patched(0, 1500.0, true), patched(0, 1500.0, false));
}

#[test]
fn a_blasts_light_goes_through_an_open_doorway_in_reach_and_not_through_a_shut_one() {
    assert!(patched(1000, 1500.0, false) > 0);
    assert_eq!(patched(1000, 1500.0, true), 0, "shut");
    // The doorway is 300 from the blast
    assert_eq!(patched(1000, 290.0, false), 0, "out of reach");
}

#[test]
fn a_blasts_light_never_lies_in_a_room_no_doorway_joins() {
    assert_eq!(patched(2000, 1500.0, false), 0);
}

#[test]
fn a_flashbang_behind_a_shut_door_lights_no_sheet_over_it() {
    let (mut sim, _) = sim_of(FlashSpace::Small);
    sim.blocked_portals = vec![true];
    assert!(sim.door_lights([50.0, 100.0, -200.0]).is_empty());
}
