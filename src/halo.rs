//! The glows at the lamps: the map's list of them, how large one is from where it is seen, and whether it is
//! seen at all. Each is one square turned to the eye with the game's flare picture on it.

use crate::collision::CollisionWorld;
use crate::map::{DynamicObject, DynamicObjectKind};
use crate::visibility::Visibility;

type V3 = [f32; 3];

/// Within this distance of the eye, in map units, a glow has no size
const NEAR: f32 = 75.0;
/// How fast half a glow's side grows past that: the root of this times the distance beyond it
const GROWTH: f32 = 25.0;

/// One glow of the map
#[derive(Clone, Debug, PartialEq)]
pub struct Halo {
    pub pos: V3,
    /// The most half its side can be
    pub size: f32,
    /// Red, green, blue and how solid
    pub color: [f32; 4],
    /// The room it is drawn with
    pub room: u32,
}

/// The room a glow's name begins with, before its first "_"
pub fn room_of(name: &str) -> Option<u32> {
    name.split_once('_')?.0.parse().ok()
}

/// The map's glows, leaving out those of no room
pub fn read(objects: &[DynamicObject]) -> Vec<Halo> {
    let lists = objects.iter().filter_map(|d| match &d.kind {
        DynamicObjectKind::Halo { halos } => Some(halos),
        _ => None,
    });
    lists.flatten().filter_map(|(name, v)| Some(Halo { pos: [v.x1, v.y1, v.z1], size: v.x2, color: [v.y2, v.z2, v.x3, v.y3], room: room_of(name)? })).collect()
}

/// Half the side of a glow of `size` seen from `distance` away
pub fn half_side(size: f32, distance: f32) -> f32 {
    size.min((GROWTH * (distance - NEAR).max(0.0)).sqrt())
}

/// Half the side the glow shows with to an eye at `eye`, in the rooms `eye_rooms`, at DETAIL LEVEL `detail`
/// (0 low, 1 medium, 2 high), or none where it is not drawn. At medium the depth of the picture hides it; at
/// high it shows whole or not at all, by one ray to its middle: not when a wall, a door or an object stops a
/// bullet short of it, nor when `man_before` says a man does (given the way and how far), nor, for a glow of
/// another room than the eye's, when the way to it goes through none of the eye's room's doorways.
pub fn shows(halo: &Halo, detail: usize, eye: V3, eye_rooms: &[u32], visibility: &Visibility, world: &CollisionWorld, man_before: &dyn Fn(V3, f32) -> bool) -> Option<f32> {
    let to = [halo.pos[0] - eye[0], halo.pos[1] - eye[1], halo.pos[2] - eye[2]];
    let distance = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
    let half = half_side(halo.size, distance);
    if detail == 0 || half <= 0.0 {
        return None;
    }
    if detail == 1 {
        return Some(half);
    }
    let way = to.map(|c| c / distance);
    if !eye_rooms.contains(&halo.room) && !visibility.portal_ahead(eye_rooms, eye, way) {
        return None;
    }
    let mut rooms = visibility.rooms_along(eye_rooms, &[], eye, halo.pos, &[]).unwrap_or_default();
    rooms.push(halo.room);
    if world.bullet_hit_in(eye, way, distance, &rooms).is_some_and(|hit| hit.dist < distance) || man_before(way, distance) {
        return None;
    }
    Some(half)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::Level;
    use crate::map::{Map, Portal, Vertex};

    fn halo(pos: V3, room: u32) -> Halo {
        Halo { pos, size: 200.0, color: [1.0; 4], room }
    }

    /// The made-up one-room map, and past its north wall's plane a second room through a doorway there
    fn two_rooms() -> Map {
        let mut map = crate::demo::map();
        let (hz, v) = (crate::demo::DEPTH / 2.0, |x, y, z| Vertex { x, y, z });
        let mut room = map.rooms.rooms[0].clone();
        room.section_name = "2".to_string();
        let aabb = &mut room.sherman_levels[0].tm_with_aabb[0].aabb;
        (aabb[2], aabb[5]) = (hz, hz * 3.0);
        map.rooms.rooms.push(room);
        map.portals.portals.push(Portal { id: 1, name: "pd1_2".into(), coordinates: vec![v(-100.0, 0.0, hz), v(100.0, 0.0, hz), v(100.0, 200.0, hz), v(-100.0, 200.0, hz)], room: 1, opposite_room: 2 });
        map
    }

    #[test]
    fn half_a_side_grows_with_the_distance_up_to_the_record_s_size() {
        assert_eq!(half_side(200.0, 74.0), 0.0);
        assert_eq!(half_side(200.0, 75.0), 0.0);
        assert_eq!(half_side(200.0, 76.0), 5.0);
        assert_eq!(half_side(200.0, 100.0), 25.0);
        assert_eq!(half_side(200.0, 5000.0), 200.0);
    }

    #[test]
    fn the_room_is_the_number_the_name_begins_with() {
        assert_eq!(room_of("506_haloa01"), Some(506));
        assert_eq!(room_of("7_lamp"), Some(7));
        assert_eq!(room_of("haloa01"), None);
        assert_eq!(room_of("lamp_506"), None);
    }

    #[test]
    fn low_detail_draws_none_and_medium_leaves_hiding_to_the_depth() {
        let map = two_rooms();
        let (vis, world) = (Visibility::new(&map), CollisionWorld::from_level(&map, Default::default()));
        let h = halo([0.0, 100.0, 300.0], 1);
        let man = |_: V3, _: f32| true;
        assert_eq!(shows(&h, 0, [0.0, 100.0, 0.0], &[1], &vis, &world, &man), None);
        assert_eq!(shows(&h, 1, [0.0, 100.0, 0.0], &[1], &vis, &world, &man), Some(half_side(200.0, 300.0)));
    }

    #[test]
    fn at_high_detail_a_wall_or_a_man_nearer_than_the_glow_hides_it() {
        let map = two_rooms();
        let (vis, world) = (Visibility::new(&map), CollisionWorld::from_level(&map, Default::default()));
        let eye = [0.0, 100.0, 0.0];
        let nobody = |_: V3, _: f32| false;
        let h = halo([0.0, 100.0, 300.0], 1);
        assert_eq!(shows(&h, 2, eye, &[1], &vis, &world, &nobody), Some(half_side(200.0, 300.0)));
        // Past the west wall
        let beyond = halo([-crate::demo::WIDTH, 100.0, 0.0], 1);
        assert_eq!(shows(&beyond, 2, eye, &[1], &vis, &world, &nobody), None);
        // A man is asked about the way to the glow and no farther
        let man = |dir: V3, d: f32| dir == [0.0, 0.0, 1.0] && d == 300.0;
        assert_eq!(shows(&h, 2, eye, &[1], &vis, &world, &man), None);
    }

    #[test]
    fn a_glow_of_another_room_shows_only_through_a_doorway_of_the_eye_s() {
        let map = two_rooms();
        let vis = Visibility::new(&map);
        // No walls at all, so that only the doorway rule can hide it
        let mut bare = map.clone();
        bare.geometries.objects.clear();
        let world = CollisionWorld::from_level(&bare, Default::default());
        let nobody = |_: V3, _: f32| false;
        let hz = crate::demo::DEPTH / 2.0;
        let h = halo([0.0, 100.0, hz + 200.0], 2);
        assert!(shows(&h, 2, [0.0, 100.0, 0.0], &[1], &vis, &world, &nobody).is_some());
        // Over the doorway's head
        let high = halo([0.0, 600.0, hz + 200.0], 2);
        assert_eq!(shows(&high, 2, [0.0, 100.0, 0.0], &[1], &vis, &world, &nobody), None);
    }

    #[test]
    fn rm15_holds_the_glows_its_file_lists() {
        let path = std::path::Path::new("data/map/rm15/rm15.map");
        if !path.exists() {
            return;
        }
        let map = crate::map::read(path).expect("reads");
        assert_eq!(read(&map.dynamic_objects.dynamic_objects).len(), 68);
        assert_eq!(Level::halos(&map).len(), 68);
    }
}
