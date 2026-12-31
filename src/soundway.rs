//! What the level does to one sound on its way to the listener: the glue between the level
//! (`propagation`'s portals, the world's rays, the rooms' flags) and the rules of `occlusion`.
//!
//! A sound is spread over the portals from its room, the listener hears it through one of the
//! virtual sources (or does not hear it), and a ray from the listener to the sound meets a
//! surface or not. What comes out is a `Render`: the gain of the direct path's highs and lows,
//! the scale of the send to the reverb, and how much of its volume the sound keeps.

use std::collections::HashMap;

use crate::occlusion::{compute, Inputs, Ray, Render};
use crate::propagation::{heard_through, spread, Graph, Source};
use crate::sim::Sim;
use crate::stp::Surfaces;

/// Everything about the level that a sound's way needs, kept for the length of a mission
pub struct Level {
    pub graph: Graph,
    /// The `RoomFlags` of the mission, by room number
    pub room_flags: HashMap<u32, u32>,
}

impl Level {
    pub fn new(map: &dyn crate::level::Level, room_flags: HashMap<u32, u32>) -> Level {
        Level { graph: Graph::of_map(map), room_flags }
    }

    fn flagged(&self, room: u32) -> bool {
        self.room_flags.get(&room).is_some_and(|f| f & crate::mission::SOUND_ROOM_FLAG != 0)
    }
}

/// The room (a number) a sound spreads from: its own, when it carries one the level has (a thrown
/// grenade's), else the room it is found in
pub fn emitter_room(own: Option<u32>, is_room: impl Fn(u32) -> bool, located: impl FnOnce() -> Option<u32>) -> Option<u32> {
    own.filter(|&r| is_room(r)).or_else(located)
}

/// What the sound at `at`, heard over `near` to `far` units, does by the time it is at the
/// listener `from` in room `listener_room` (an index into the map's rooms). The sound's own room is
/// `own` (a room number: a thrown grenade's, which its blast spreads from), else where it is. A
/// sound or a listener in no room is left as it is.
#[allow(clippy::too_many_arguments)]
pub fn way(sim: &Sim, level: &Level, surfaces: &Surfaces, from: [f32; 3], listener_room: Option<usize>, at: [f32; 3], near: f32, far: f32, own: Option<u32>) -> Render {
    let rooms = &sim.level.rooms();
    let number = |i: usize| sim.visibility.number_of(i);
    let emitter = emitter_room(own, |r| sim.visibility.is_room(r), || rooms.locate([at[0], at[1] + 50.0, at[2]], listener_room).and_then(number));
    let (Some(listener), Some(emitter)) = (listener_room.and_then(number), emitter) else { return Render::NEUTRAL };
    // Out in the open with nothing between, the two count as in one room
    let emitter = if sim.heard_in_the_open(at, from, far) { listener } else { emitter };
    // The volume only matters as a ratio: 1 is where the sound starts
    let blocked = &sim.blocked_portals;
    let sources = spread(&level.graph, at, emitter, near, far, 1.0, &|p| blocked.get(p).copied().unwrap_or(false));
    let ray = || {
        let d = [at[0] - from[0], at[1] - from[1], at[2] - from[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len < 1e-3 {
            return Ray::Open;
        }
        // The ray walks the listener's room and the rooms it goes into through portals
        let walked = sim.visibility.rooms_along(&[listener], &[], from, at, &[]).unwrap_or_else(|| vec![listener]);
        match sim.world.sound_hit_in(from, [d[0] / len, d[1] / len, d[2] / len], len, &walked) {
            None => Ray::Open,
            Some(hit) => Ray::Blocked(hit.material.map(|m| {
                let texture = crate::level::Level::picture(&*sim.level, m).unwrap_or("");
                surfaces.material_of(texture).map_or(-1, |n| n as i32)
            })),
        }
    };
    render_of(&sources, from, listener, at, ray, level.flagged(emitter), level.flagged(listener))
}

/// The properties of a sound whose virtual sources are `sources` (the first is the sound in its
/// own room), for a listener at `from` in room `listener`: `ray` says what a ray from the
/// listener to the sound at `at` meets (asked only if the sound is heard), the two flags those of the
/// sound's room and the listener's
pub fn render_of(sources: &[Source], from: [f32; 3], listener: u32, at: [f32; 3], ray: impl FnOnce() -> Ray, emitter_flag: bool, listener_flag: bool) -> Render {
    let Some(through) = heard_through(sources, from, listener) else { return Render::MUTED };
    let d = [at[0] - from[0], at[1] - from[1], at[2] - from[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let emitter_room = sources[0].room;
    let out = compute(&Inputs {
        ray: ray(),
        same_room: emitter_room == listener,
        emitter_flag,
        listener_flag,
        portal_flag: through.closed,
        hops: through.hops,
        at_listener: len < 1e-4,
    });
    // The volume the first source starts with is what the others are measured against
    Render { volume: if sources[0].volume > 0.0 { through.volume / sources[0].volume } else { 0.0 }, ..out.render() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::propagation::{Graph, Portal};

    fn door(name: &str, x: f32, rooms: [u32; 2]) -> Portal {
        Portal::new(name, rooms, vec![[x, 0.0, -50.0], [x, 0.0, 50.0], [x, 200.0, 50.0], [x, 200.0, -50.0]])
    }

    fn sound(g: &Graph, shut: &[usize], near: f32, far: f32) -> Vec<Source> {
        spread(g, [900.0, 100.0, 0.0], 1, near, far, 1.0, &|p| shut.contains(&p))
    }

    #[test]
    fn a_sound_carrying_its_own_room_spreads_from_it_and_any_other_from_where_it_is() {
        let is_room = |r: u32| r == 4 || r == 9;
        assert_eq!(emitter_room(Some(4), is_room, || Some(9)), Some(4));
        assert_eq!(emitter_room(None, is_room, || Some(9)), Some(9));
        // A room the level does not have is not taken
        assert_eq!(emitter_room(Some(77), is_room, || Some(9)), Some(9));
    }

    #[test]
    fn in_the_sounds_own_room_nothing_but_a_wall_in_the_way_changes_it() {
        let g = Graph::new(vec![door("p", 1000.0, [1, 2])]);
        let s = sound(&g, &[], 400.0, 1400.0);
        let open = render_of(&s, [100.0, 100.0, 0.0], 1, [900.0, 100.0, 0.0], || Ray::Open, false, false);
        assert_eq!(open, Render::NEUTRAL);
        // A wall in one room: obstruction of a sixth of the surface's occlusion (concrete -6000: -1000 mB)
        let wall = render_of(&s, [100.0, 100.0, 0.0], 1, [900.0, 100.0, 0.0], || Ray::Blocked(Some(1)), false, false);
        assert!((wall.hf - 10f32.powf(-0.5)).abs() < 1e-6 && wall.lf == 1.0 && wall.send == 1.0 && wall.volume == 1.0, "{wall:?}");
    }

    #[test]
    fn a_sound_through_a_wall_two_rooms_off_is_occluded_by_its_hops_and_loses_volume_and_send() {
        let g = Graph::new(vec![door("pd", 1000.0, [1, 2]), door("pd", 2000.0, [2, 3])]);
        // The sound in room 1 at x 900, near 400, far 1400; the listener in room 3 at x 2100
        let s = sound(&g, &[], 400.0, 1400.0);
        let heard = render_of(&s, [2100.0, 100.0, 100.0], 3, [900.0, 100.0, 0.0], || Ray::Blocked(Some(1)), false, false);
        // Two hops, no closed portal: occlusion 2 * -6000 / 3 = -4000, halved to -2000 mB; its lows 0.68 of it
        assert!((heard.hf - 0.1).abs() < 1e-6, "{heard:?}");
        assert!((heard.lf - 10f32.powf(-2000.0 * 0.68 / 2000.0)).abs() < 1e-6);
        // The send is cut by the occlusion's room ratio, half of it: -1000 mB
        assert!((heard.send - 10f32.powf(-0.5)).abs() < 1e-6);
        // The volume: 30 of 100 by the second portal (see propagation), kept as a ratio
        assert!((heard.volume - 0.3).abs() < 1e-3, "{}", heard.volume);
        // An open line of sight through open portals is only quieter
        let line = render_of(&s, [2100.0, 100.0, 100.0], 3, [900.0, 100.0, 0.0], || Ray::Open, false, false);
        assert_eq!((line.hf, line.lf, line.send), (1.0, 1.0, 1.0));
        assert!((line.volume - 0.3).abs() < 1e-3);
        // With a closed door in the way the same open ray counts as an unknown surface, no longer halved
        let shut = sound(&g, &[0], 400.0, 3000.0);
        let closed = render_of(&shut, [2100.0, 100.0, 100.0], 3, [900.0, 100.0, 0.0], || Ray::Open, false, false);
        // 2 * -4400 / 3 = -2933 mB
        assert!((closed.hf - 10f32.powf(-2933.0 / 2000.0)).abs() < 1e-4, "{closed:?}");
    }

    #[test]
    fn a_listener_the_sound_does_not_reach_does_not_hear_it() {
        let g = Graph::new(vec![door("pd", 1000.0, [1, 2]), door("pd", 2000.0, [2, 3])]);
        let s = sound(&g, &[], 400.0, 1400.0);
        let none = render_of(&s, [5000.0, 100.0, 0.0], 3, [900.0, 100.0, 0.0], || Ray::Open, false, false);
        assert_eq!(none, Render::MUTED);
        assert_eq!(none.volume, 0.0);
    }

    #[test]
    fn a_flagged_room_heard_from_an_unflagged_one_sends_thirty_decibels_less() {
        let g = Graph::new(vec![door("po", 1000.0, [1, 2])]);
        let s = sound(&g, &[], 400.0, 5000.0);
        let outside = render_of(&s, [1100.0, 100.0, 0.0], 2, [900.0, 100.0, 0.0], || Ray::Open, true, false);
        assert!((outside.send - 10f32.powf(-1.5)).abs() < 1e-6, "{outside:?}");
        let both = render_of(&s, [1100.0, 100.0, 0.0], 2, [900.0, 100.0, 0.0], || Ray::Open, true, true);
        assert_eq!(both.send, 1.0);
    }

    /// The owner's three frag blasts on BT02 (session log positions): listener feet, blast
    fn bt02_blasts() -> Option<(Sim, Vec<([f32; 3], [f32; 3])>)> {
        let path = std::path::Path::new("data/map/BT02/bt02.map");
        if !path.exists() {
            return None;
        }
        let level = std::rc::Rc::new(crate::map::read(path).expect("loads"));
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let sim = Sim::new(level, world, config, None, Vec::new());
        Some((sim, vec![
            ([33033.0, 32414.0, 34239.0], [32866.0, 32415.0, 33219.0]),
            ([32933.0, 32764.0, 33821.0], [33298.0, 32813.0, 33391.0]),
            ([33375.0, 32764.0, 34254.0], [34294.0, 32765.0, 34341.0]),
        ]))
    }

    #[test]
    fn three_frag_blasts_on_bt02_are_heard_through_the_walls_the_sound_ray_meets() {
        let Some((sim, blasts)) = bt02_blasts() else { return };
        let surfaces = Surfaces::read(std::path::Path::new("data/map/BT02/bt02.stp")).unwrap_or_default();
        let level = Level::new(&sim.level, HashMap::new());
        let heard: Vec<Render> = blasts.iter().map(|&(feet, at)| {
            let eye = [feet[0], feet[1] + 165.0, feet[2]];
            way(&sim, &level, &surfaces, eye, sim.level.rooms().locate(feet, None), at, 2500.0, 15000.0, None)
        }).collect();
        // Into the next room through a wall: a tenth of the highs' gain
        assert!((heard[0].hf - 0.316).abs() < 0.01, "{:?}", heard[0]);
        // The same room, a plain wall of it in the ray (no pass flag): obstructed, as before
        assert!((heard[1].hf - 0.4645).abs() < 0.01 && heard[1].lf == 1.0, "{:?}", heard[1]);
        // The same room, nothing in the ray: heard in full
        assert_eq!(heard[2], Render::NEUTRAL);
    }
}
