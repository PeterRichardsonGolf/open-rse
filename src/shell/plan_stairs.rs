//! A click on a stairs well or beside a ladder, on the planning map: the point goes to the far end
//! of the way, on the other floor, as the original does it.

use crate::sht::Sht;

type V3 = [f32; 3];

/// An area of the level's graph, as (room, area)
pub type AreaAt = (usize, usize);

/// How near a ladder's line a click in a room of one floor takes the ladder, across the map
pub const LADDER_REACH: f32 = 50.0;

/// What a click on the map comes to
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// The point stays where it was clicked
    Stays,
    /// The point goes to the other end of a way: where, and the number of the floor the view goes to
    Moved(V3, f32),
    /// Stairs that lead to no other room: the click gives nothing
    Nothing,
}

/// The click at `at` in the area `from`, with the floor numbered `shown` on show
pub fn stairs_pick(sht: &Sht, from: AreaAt, shown: f32, at: V3) -> Pick {
    let Some(area) = area(sht, from) else { return Pick::Stays };
    let way = if area.levels.len() < 2 {
        let ladder = area.links.iter().copied().find(|&l| {
            sht.links.get(l).is_some_and(|w| w.name.to_ascii_lowercase().contains("ladder") && from_line(w.line, [at[0], at[2]]) <= LADDER_REACH)
        });
        match ladder {
            Some(l) => (l, from),
            None => return Pick::Stays,
        }
    } else {
        match walk(sht, from, shown, &mut Vec::new()) {
            Some(way) => way,
            None => return Pick::Nothing,
        }
    };
    let (link, room) = way;
    let w = &sht.links[link];
    let far = usize::from(w.ends[0] == room);
    let to = self::area(sht, w.ends[far]).and_then(|a| a.levels.first().copied());
    match to {
        Some(key) => Pick::Moved(w.points[far], key),
        None => Pick::Stays,
    }
}

fn area(sht: &Sht, (room, area): AreaAt) -> Option<&crate::sht::Area> {
    sht.rooms.get(room)?.areas.get(area)
}

/// Through the area's ways in their order: the first that reaches a room of one floor, not named
/// for stairs or a landing and not on the shown floor, with the area it leads from. Rooms of
/// several floors, and named ones off the shown floor, are walked through.
fn walk(sht: &Sht, from: AreaAt, shown: f32, passed: &mut Vec<AreaAt>) -> Option<(usize, AreaAt)> {
    passed.push(from);
    for &l in &area(sht, from)?.links {
        let Some(w) = sht.links.get(l) else { continue };
        let next = if w.ends[0] == from { w.ends[1] } else { w.ends[0] };
        if passed.contains(&next) {
            continue;
        }
        let Some(n) = area(sht, next) else { continue };
        let several = n.levels.len() >= 2;
        let off = several || !n.levels.contains(&shown);
        let name = n.name.to_ascii_lowercase();
        if !several && !name.contains("stairs") && !name.contains("landing") {
            if off {
                return Some((l, from));
            }
        } else if off {
            if let Some(found) = walk(sht, next, shown, passed) {
                return Some(found);
            }
        }
    }
    None
}

/// How far a point is from a line's segment, across the map
fn from_line(line: [[f32; 2]; 2], p: [f32; 2]) -> f32 {
    let [a, b] = line;
    let d = [b[0] - a[0], b[1] - a[1]];
    let long = d[0] * d[0] + d[1] * d[1];
    let t = if long > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - d[0] * t).hypot(p[1] - a[1] - d[1] * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sht::{Area, Link, Room};

    /// One room whose areas are `areas` (name, floors), joined by `ways` (name, from, to): each
    /// way's line lies along z at x = 100 times its place, its two points 10 to each side of it
    fn sht(areas: &[(&str, &[f32])], ways: &[(&str, usize, usize)]) -> Sht {
        let mut list: Vec<Area> = areas.iter().map(|(n, l)| Area { name: n.to_string(), levels: l.to_vec(), ..Area::default() }).collect();
        let links = ways.iter().enumerate().map(|(i, &(name, a, b))| {
            list[a].links.push(i);
            list[b].links.push(i);
            let x = 100.0 * i as f32;
            Link { name: name.to_string(), ends: [(0, a), (0, b)], line: [[x, 0.0], [x, 200.0]], points: [[x - 10.0, a as f32, 100.0], [x + 10.0, b as f32, 100.0]], ..Link::default() }
        }).collect();
        Sht { rooms: vec![Room { areas: list, ..Room::default() }], links }
    }

    #[test]
    fn a_click_within_50_of_a_ladder_line_goes_to_its_other_end() {
        let s = sht(&[("hall", &[1.0]), ("loft", &[2.0])], &[("shed_ladder", 0, 1)]);
        assert_eq!(stairs_pick(&s, (0, 0), 1.0, [50.0, 0.0, 100.0]), Pick::Moved([10.0, 1.0, 100.0], 2.0));
        // From the far room back down
        assert_eq!(stairs_pick(&s, (0, 1), 2.0, [-50.0, 0.0, 100.0]), Pick::Moved([-10.0, 0.0, 100.0], 1.0));
        // Past the line's end the reach is from the end
        assert_eq!(stairs_pick(&s, (0, 0), 1.0, [30.0, 0.0, 240.0]), Pick::Moved([10.0, 1.0, 100.0], 2.0));
        assert_eq!(stairs_pick(&s, (0, 0), 1.0, [51.0, 0.0, 100.0]), Pick::Stays);
    }

    #[test]
    fn a_door_beside_the_click_is_no_ladder() {
        let s = sht(&[("hall", &[1.0]), ("room", &[1.0])], &[("door01", 0, 1)]);
        assert_eq!(stairs_pick(&s, (0, 0), 1.0, [0.0, 0.0, 100.0]), Pick::Stays);
    }

    #[test]
    fn a_click_on_stairs_walks_to_the_first_room_off_the_shown_floor() {
        // hall (shown) - stairs (both floors) - landing (upper) - office (upper)
        let s = sht(&[("stairs01", &[1.0, 2.0]), ("hall", &[1.0]), ("landing", &[2.0]), ("office", &[2.0])], &[("a", 0, 1), ("b", 0, 2), ("c", 2, 3)]);
        assert_eq!(stairs_pick(&s, (0, 0), 1.0, [0.0, 0.0, 0.0]), Pick::Moved([210.0, 3.0, 100.0], 2.0));
        // With the upper floor on show the hall below is the far end
        assert_eq!(stairs_pick(&s, (0, 0), 2.0, [0.0, 0.0, 0.0]), Pick::Moved([10.0, 1.0, 100.0], 1.0));
    }

    #[test]
    fn stairs_that_reach_no_room_off_the_shown_floor_give_nothing() {
        // A named one-floor room on the shown floor is left out, not walked
        let s = sht(&[("stairs01", &[1.0, 2.0]), ("landing", &[1.0]), ("office", &[2.0])], &[("a", 0, 1), ("b", 1, 2)]);
        assert_eq!(stairs_pick(&s, (0, 0), 1.0, [0.0, 0.0, 0.0]), Pick::Nothing);
    }
}
