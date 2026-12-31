//! The openings between a level's rooms as the PLAN page uses them: which one a waypoint's
//! FLASHBANG ROOM, FRAG ROOM or BREACH DOOR is for, and where the action's icon lies.

use super::plan_map::V3;

/// A facing part no longer than this counts as none
const FLAT: f32 = 0.0001;
/// How far past its doorway a flashbang or frag icon lies when no wall is nearer
pub const ICON_DEPTH: f32 = 400.0;
/// How far on from the wall's front an icon stopped by one lies
const WALL_DEPTH: f32 = 5.0;

/// An opening between two rooms
#[derive(Clone, Debug, PartialEq)]
pub struct Doorway {
    pub face: Vec<V3>,
    pub centre: V3,
    pub rooms: [u32; 2],
    /// The unit normal of the face, out of the first room and into the second
    pub facing: V3,
    /// Whether a door that opens by itself stands in it: it is never breached
    pub automatic: bool,
}

/// The way a face looks: its corners go round it one way in every level, so this leads out of the first room it names
fn facing(face: &[V3]) -> Option<V3> {
    crate::visibility::plane_normal(face).map(|n| n.map(|c| -c))
}

/// Every opening of the level, in the file's order
pub fn doorways(map: &dyn crate::level::Level, doors: &[crate::door::Door]) -> Vec<Doorway> {
    let automatic: Vec<(Option<u32>, V3)> = doors.iter().filter(|d| d.auto).map(|d| (crate::map::object_room(&d.name), d.origin)).collect();
    map.portals().iter().filter_map(|p| {
        let face: Vec<V3> = p.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect();
        let facing = facing(&face)?;
        let centre = [0, 1, 2].map(|k| face.iter().map(|c| c[k]).sum::<f32>() / face.len() as f32);
        let automatic = p.name.to_ascii_lowercase().contains('d')
            && automatic.iter().any(|&(room, at)| (room == Some(p.room) || room == Some(p.opposite_room)) && crate::map_view::wire::stands_in(&face, at));
        Some(Doorway { face, centre, rooms: [p.room, p.opposite_room], facing, automatic })
    }).collect()
}

/// The opening of `room` nearest to `at` and no farther than `reach_sq` (squared), by the nearest
/// point of its face; `breach` passes over those with an automatic door. An opening that stands
/// at a slant to the map's axes is never found.
pub fn nearest(doorways: &[Doorway], room: u32, at: V3, reach_sq: f32, breach: bool) -> Option<usize> {
    doorways.iter().enumerate()
        .filter(|(_, d)| d.rooms.contains(&room))
        .filter(|(_, d)| d.facing[0].abs() <= FLAT || d.facing[2].abs() <= FLAT)
        .filter(|(_, d)| !(breach && d.automatic))
        .map(|(i, d)| {
            let q = crate::map_view::wire::nearest_on_face(&d.face, at);
            (i, (0..3).map(|k| (q[k] - at[k]).powi(2)).sum::<f32>())
        })
        .filter(|(_, far)| *far <= reach_sq)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

impl Doorway {
    /// The way through it from `room`
    pub fn way_from(&self, room: u32) -> V3 {
        if self.rooms[0] == room { self.facing } else { self.facing.map(|c| -c) }
    }

    /// Where a flashbang or frag icon lies, seen from `room`: `ICON_DEPTH` past the opening, or at
    /// the first wall on the way. `wall` gives the nearest one from a point along a flat unit way
    /// within a reach: where it is met, and its normal toward the start.
    pub fn past(&self, room: u32, wall: impl Fn(V3, V3, f32) -> Option<(V3, V3)>) -> V3 {
        let way = self.way_from(room);
        let c = self.centre;
        let flat = way[0].hypot(way[2]);
        let met = (flat > 0.0).then(|| wall([0, 1, 2].map(|k| c[k] + way[k]), [way[0] / flat, 0.0, way[2] / flat], ICON_DEPTH)).flatten();
        match met {
            Some((at, n)) => [0, 1, 2].map(|k| at[k] - n[k] * WALL_DEPTH),
            None => [0, 1, 2].map(|k| c[k] + way[k] * ICON_DEPTH),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An opening 100 wide and 200 high at x = 500 between rooms 1 (below x 500) and 2
    pub fn doorway() -> Doorway {
        Doorway {
            face: vec![[500.0, 0.0, 450.0], [500.0, 200.0, 450.0], [500.0, 200.0, 550.0], [500.0, 0.0, 550.0]],
            centre: [500.0, 100.0, 500.0],
            rooms: [1, 2],
            facing: [1.0, 0.0, 0.0],
            automatic: false,
        }
    }

    #[test]
    fn a_doorway_is_near_by_the_nearest_point_of_its_opening() {
        let d = vec![doorway()];
        // Beside the jamb: 140 from the middle of the opening, 90 from its edge
        assert_eq!(nearest(&d, 1, [500.0, 0.0, 360.0], 100.0 * 100.0, false), Some(0));
        assert_eq!(nearest(&d, 1, [400.0, 0.0, 500.0], 100.0 * 100.0, false), Some(0), "the reach itself counts");
        assert_eq!(nearest(&d, 1, [399.0, 0.0, 500.0], 100.0 * 100.0, false), None);
        // Only the openings of the waypoint's own room
        assert_eq!(nearest(&d, 3, [450.0, 0.0, 500.0], 100.0 * 100.0, false), None);
    }

    #[test]
    fn a_slanted_doorway_is_never_found_and_an_automatic_one_is_not_breached() {
        let mut d = vec![doorway()];
        d[0].automatic = true;
        let at = [450.0, 0.0, 500.0];
        assert_eq!(nearest(&d, 1, at, 1e4, true), None);
        assert_eq!(nearest(&d, 1, at, 1e4, false), Some(0), "a grenade goes through it all the same");
        d[0].facing = [0.8, 0.0, 0.6];
        assert_eq!(nearest(&d, 1, at, 1e4, false), None);
    }

    #[test]
    fn the_grenade_icon_lies_in_the_far_room_and_stops_at_its_wall() {
        let d = doorway();
        assert_eq!(d.past(1, |_, _, _| None), [900.0, 100.0, 500.0]);
        assert_eq!(d.past(2, |_, _, _| None), [100.0, 100.0, 500.0]);
        let wall = |from: V3, way: V3, reach: f32| {
            assert_eq!((from, way, reach), ([501.0, 100.0, 500.0], [1.0, 0.0, 0.0], 400.0));
            Some(([700.0, 100.0, 500.0], [-1.0, 0.0, 0.0]))
        };
        assert_eq!(d.past(1, wall), [705.0, 100.0, 500.0]);
    }

    /// On the game's levels an opening's facing runs from the first room it names to the second
    #[test]
    fn a_doorways_facing_leads_out_of_its_first_room() {
        let (mut right, mut wrong) = (0, Vec::new());
        for m in ["cl01/cl01", "cl10/cl10", "rm15/rm15", "cl06/cl06"] {
            let path = format!("data/map/{m}.map");
            if !std::path::Path::new(&path).exists() {
                continue;
            }
            let map = crate::map::read(std::path::Path::new(&path)).unwrap();
            let sees = crate::visibility::Visibility::new(&map);
            for (i, p) in map.portals.portals.iter().enumerate() {
                let face: Vec<V3> = p.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect();
                let (Some(n), Some(side)) = (facing(&face), sees.side_point(i, p.opposite_room)) else { continue };
                if (0..3).map(|k| (side[k] - face[0][k]) * n[k]).sum::<f32>() > 0.0 { right += 1 } else { wrong.push(format!("{m} {}", p.name)) }
            }
        }
        eprintln!("{right} right, {} wrong", wrong.len());
        assert!(wrong.len() * 20 <= right, "{right} right, wrong: {wrong:?}");
    }
}
