//! How a sound gets from its room to the listener's, through the level's portals.
//!
//! A sound starts as one "virtual source" in its own room: its place, the near and far range
//! it is heard over, and its volume. The portals of that room are walked outward, at most
//! four hops: each portal a virtual source reaches (its opening within the source's far range)
//! gives a new virtual source in the room on the other side, placed at the nearest point of the
//! opening, with the volume the sound has by then (falling in a line from the near range to the
//! far one, along the way travelled) and the range that is left of it. Through a closed portal
//! the range left is cut to 0.67 of itself and the way is flagged. A portal is visited once.
//!
//! The listener hears the sound through the first virtual source in the listener's room that
//! has the listener inside what is left of its range. A sound with a far range over 5100 units
//! (a gunshot's is 10000) that no such source reaches is heard through the last virtual
//! source made. A sound whose first range does not reach the listener is not heard at all.
//! What the heard source says (its volume, its hops, its flag) goes to `occlusion`.
//!
//! The portals' own data is read from the level: their rooms and corners from the map, and from
//! their names whether they are always open (an `o` in it). A portal with a door is closed
//! while the door is shut. What a portal with no `o` and no door is, is not known, so it
//! is taken as open.

use std::collections::{HashMap, HashSet};

/// How many portals deep a sound is followed
pub const MAX_HOPS: i32 = 4;
/// The share of its range a sound keeps through a closed portal
pub const CLOSED_RANGE: f32 = 0.67;
/// A portal whose opening is at least this large (square units) is measured to its nearest
/// point; a smaller one to its middle
pub const POINT_PORTAL_AREA: f32 = 160_000.0;
/// A sound with a far range over this is heard even where no virtual source reaches
pub const FAR_REACH: f32 = 5100.0;

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    dot(sub(a, b), sub(a, b)).sqrt()
}

/// The nearest point of the triangle `a b c` to `p`
fn nearest_on_triangle(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [a[0] + ab[0] * v, a[1] + ab[1] * v, a[2] + ab[2] * v];
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [a[0] + ac[0] * w, a[1] + ac[1] * w, a[2] + ac[2] * w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [b[0] + (c[0] - b[0]) * w, b[1] + (c[1] - b[1]) * w, b[2] + (c[2] - b[2]) * w];
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    [a[0] + ab[0] * v + ac[0] * w, a[1] + ab[1] * v + ac[1] * w, a[2] + ab[2] * v + ac[2] * w]
}

/// A portal as sound sees it
#[derive(Clone, Debug, PartialEq)]
pub struct Portal {
    /// The numbers of the two rooms it joins
    pub rooms: [u32; 2],
    pub polygon: Vec<[f32; 3]>,
    /// The middle of the opening
    pub center: [f32; 3],
    /// Measured to its middle, not to its nearest point (a small opening)
    pub point: bool,
    /// Always open: its name says so (an `o`)
    pub open: bool,
}

impl Portal {
    /// A portal from its name in the map (`pd102_101`: the letters say what it is), its rooms and
    /// its corners
    pub fn new(name: &str, rooms: [u32; 2], polygon: Vec<[f32; 3]>) -> Portal {
        let k = polygon.len().max(1) as f32;
        let center = [0, 1, 2].map(|a| polygon.iter().map(|p| p[a]).sum::<f32>() / k);
        let open = name.to_ascii_lowercase().contains('o');
        let point = area(&polygon) < POINT_PORTAL_AREA;
        Portal { rooms, polygon, center, point, open }
    }

    /// The nearest point of the opening to `p`, and how far it is
    fn nearest(&self, p: [f32; 3]) -> ([f32; 3], f32) {
        if self.point || self.polygon.len() < 3 {
            return (self.center, distance(p, self.center));
        }
        let mut best = (self.polygon[0], f32::MAX);
        for i in 1..self.polygon.len() - 1 {
            let q = nearest_on_triangle(p, self.polygon[0], self.polygon[i], self.polygon[i + 1]);
            let d = distance(p, q);
            if d < best.1 {
                best = (q, d);
            }
        }
        best
    }
}

/// The area of the first four corners, as the original takes it
pub fn area(polygon: &[[f32; 3]]) -> f32 {
    let p = &polygon[..polygon.len().min(4)];
    if p.len() < 3 {
        return 0.0;
    }
    let mut sum = [0.0f32; 3];
    for i in 1..p.len() - 1 {
        let c = cross(sub(p[i], p[0]), sub(p[i + 1], p[0]));
        for a in 0..3 {
            sum[a] += c[a];
        }
    }
    0.5 * dot(sum, sum).sqrt()
}

/// A level's portals and which touch each room
#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub portals: Vec<Portal>,
    by_room: HashMap<u32, Vec<usize>>,
}

impl Graph {
    /// Everything held, in an order that does not change from run to run, for comparing two builds of it
    #[cfg(test)]
    pub(crate) fn canon(&self) -> String {
        let by_room: std::collections::BTreeMap<_, _> = self.by_room.iter().collect();
        format!("{:?}", (&self.portals, by_room))
    }

    pub fn new(portals: Vec<Portal>) -> Graph {
        let mut by_room: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, p) in portals.iter().enumerate() {
            by_room.entry(p.rooms[0]).or_default().push(i);
            if p.rooms[1] != p.rooms[0] {
                by_room.entry(p.rooms[1]).or_default().push(i);
            }
        }
        Graph { portals, by_room }
    }

    /// The portals of a map
    pub fn of_map(map: &dyn crate::level::Level) -> Graph {
        Graph::new(map.portals().iter().map(|p| {
            Portal::new(&p.name, [p.room, p.opposite_room], p.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect())
        }).collect())
    }
}

/// A sound as it stands in one room: where it is there and what is left of it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub pos: [f32; 3],
    /// The range inside which it is at full volume, and the one beyond which it is not heard,
    /// as what is left of them here
    pub near: f32,
    pub far: f32,
    pub volume: f32,
    pub room: u32,
    pub hops: i32,
    /// It came through a closed portal
    pub closed: bool,
}

/// The virtual sources of a sound at `pos` in `room`, heard over `near` to `far` at `volume`; the
/// first is the sound itself. `closed` says whether a portal (by its index) is closed now.
pub fn spread(graph: &Graph, pos: [f32; 3], room: u32, near: f32, far: f32, volume: f32, closed: &dyn Fn(usize) -> bool) -> Vec<Source> {
    let mut sources = vec![Source { pos, near, far, volume, room, hops: 0, closed: false }];
    let mut used: HashSet<usize> = HashSet::new();
    let mut at = 0;
    while at < sources.len() {
        let from = sources[at];
        at += 1;
        if from.hops >= MAX_HOPS {
            continue;
        }
        for &p in graph.by_room.get(&from.room).map(Vec::as_slice).unwrap_or_default() {
            let portal = &graph.portals[p];
            if portal.rooms[0] == portal.rooms[1] || used.contains(&p) {
                continue;
            }
            if let Some(next) = reach(&sources, portal, closed(p) && !portal.open) {
                sources.push(next);
                used.insert(p);
            }
        }
    }
    sources
}

/// The virtual source a portal makes, from the strongest of the sources in the rooms it joins
/// that its opening is within the far range of
fn reach(sources: &[Source], portal: &Portal, closed: bool) -> Option<Source> {
    let mut best: Option<(usize, [f32; 3], f32, f32, f32)> = None;
    for (j, s) in sources.iter().enumerate() {
        if s.room != portal.rooms[0] && s.room != portal.rooms[1] {
            continue;
        }
        let (at, d) = portal.nearest(s.pos);
        if d > s.far {
            continue;
        }
        let (strength, left) = if d > s.near {
            (if s.far - s.near == 0.0 { 0.0 } else { (1.0 - (d - s.near) / (s.far - s.near)) * s.volume }, 0.0)
        } else {
            (s.volume, s.near - d)
        };
        if best.is_none_or(|(_, _, _, strength0, _)| strength >= strength0) {
            best = Some((j, at, d, strength, left));
        }
    }
    let (j, at, d, strength, left) = best?;
    let from = sources[j];
    let mut far = from.far - d;
    if closed {
        far *= CLOSED_RANGE;
    }
    Some(Source {
        pos: at,
        near: left,
        far,
        volume: strength,
        room: if from.room == portal.rooms[0] { portal.rooms[1] } else { portal.rooms[0] },
        hops: from.hops + 1,
        closed: from.closed || closed,
    })
}

/// The source through which a listener at `at` in `room` hears the sound `sources` spread from
/// (see `spread`), if it hears it
pub fn heard_through(sources: &[Source], at: [f32; 3], room: u32) -> Option<Source> {
    let first = sources.first()?;
    if distance(at, first.pos) > first.far {
        return None;
    }
    sources.iter().find(|s| s.room == room && distance(at, s.pos) <= s.far).copied()
        .or_else(|| (first.far > FAR_REACH).then(|| *sources.last().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A doorway of 100 by 200 at `x`, standing across the x axis
    fn door(name: &str, x: f32, rooms: [u32; 2]) -> Portal {
        Portal::new(name, rooms, vec![[x, 0.0, -50.0], [x, 0.0, 50.0], [x, 200.0, 50.0], [x, 200.0, -50.0]])
    }

    /// Rooms 1, 2, 3, 4, 5, 6 in a row, 1000 units apart: the doorway between n and n+1 at x = n * 1000
    fn row(names: &[&str]) -> Graph {
        Graph::new(names.iter().enumerate().map(|(i, n)| door(n, (i as f32 + 1.0) * 1000.0, [i as u32 + 1, i as u32 + 2])).collect())
    }

    #[test]
    fn a_portals_letters_and_size_come_from_the_map() {
        assert!(door("po12_13", 0.0, [1, 2]).open);
        assert!(door("pdo12_13", 0.0, [1, 2]).open);
        assert!(!door("pd102_101", 0.0, [1, 2]).open);
        assert!(!door("p102_101", 0.0, [1, 2]).open);
        assert_eq!(area(&door("p1_2", 0.0, [1, 2]).polygon), 100.0 * 200.0);
        assert!(door("p1_2", 0.0, [1, 2]).point, "100 x 200 is a small opening");
        let wide = Portal::new("p1_2", [1, 2], vec![[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [1000.0, 200.0, 0.0], [0.0, 200.0, 0.0]]);
        assert_eq!(area(&wide.polygon), 200_000.0);
        assert!(!wide.point);
        assert_eq!(door("p1_2", 10.0, [1, 2]).center, [10.0, 100.0, 0.0]);
    }

    #[test]
    fn a_wide_opening_is_measured_to_its_nearest_point_and_a_small_one_to_its_middle() {
        let wide = Portal::new("p1_2", [1, 2], vec![[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [1000.0, 200.0, 0.0], [0.0, 200.0, 0.0]]);
        let (at, d) = wide.nearest([300.0, 100.0, 500.0]);
        assert_eq!(at, [300.0, 100.0, 0.0]);
        assert!((d - 500.0).abs() < 1e-3);
        let (_, d) = wide.nearest([3000.0, 100.0, 0.0]);
        assert!((d - 2000.0).abs() < 1e-3, "past its edge: {d}");
        let small = door("p1_2", 0.0, [1, 2]);
        let (at, d) = small.nearest([0.0, 100.0, 400.0]);
        assert_eq!(at, [0.0, 100.0, 0.0]);
        assert!((d - 400.0).abs() < 1e-3);
    }

    #[test]
    fn the_sound_is_one_source_in_its_own_room_and_walks_the_portals_to_four_hops() {
        let g = row(&["p", "p", "p", "p", "p", "p"]);
        // Starts in room 1 at x = 900, near 4000, far 10000 at volume 100: portals at 1000, 2000, ...
        let s = spread(&g, [900.0, 100.0, 0.0], 1, 4000.0, 10_000.0, 100.0, &|_| false);
        assert_eq!(s.len(), 5, "the sound itself and four hops: {s:?}");
        assert_eq!(s.iter().map(|s| s.room).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5]);
        assert_eq!(s.iter().map(|s| s.hops).collect::<Vec<_>>(), vec![0, 1, 2, 3, 4]);
        assert!(s.iter().all(|s| !s.closed));
        assert_eq!(s[0].pos, [900.0, 100.0, 0.0]);
    }

    #[test]
    fn the_volume_falls_in_a_line_from_near_to_far_along_the_way_and_the_range_shrinks() {
        let g = row(&["p", "p"]);
        // 100 units to the first portal: inside near 400, so full volume, and 300 of near is left
        let s = spread(&g, [900.0, 100.0, 0.0], 1, 400.0, 1400.0, 100.0, &|_| false);
        assert_eq!(s[1].volume, 100.0);
        assert!((s[1].near - 300.0).abs() < 1e-3 && (s[1].far - 1300.0).abs() < 1e-3, "{:?}", s[1]);
        // From there the second portal is 1000 away: past near 300, a fraction (1000-300)/(1300-300) is lost
        assert!((s[2].volume - 30.0).abs() < 1e-2, "{:?}", s[2]);
        assert_eq!(s[2].near, 0.0);
        assert!((s[2].far - 300.0).abs() < 1e-3);
        // The same as one line over the whole way (1100 of 400..1400)
        assert!((s[2].volume - 100.0 * (1.0 - (1100.0 - 400.0) / 1000.0)).abs() < 1e-2);
    }

    #[test]
    fn a_portal_out_of_the_far_range_gives_nothing_and_a_listener_beyond_it_hears_nothing() {
        let g = row(&["p", "p"]);
        let s = spread(&g, [100.0, 100.0, 0.0], 1, 100.0, 800.0, 100.0, &|_| false);
        assert_eq!(s.len(), 1, "the portal at 1000 is 900 away, past 800");
        assert_eq!(heard_through(&s, [100.0, 100.0, 700.0], 1).map(|s| s.hops), Some(0));
        assert_eq!(heard_through(&s, [100.0, 100.0, 900.0], 1), None);
    }

    #[test]
    fn a_closed_portal_cuts_the_range_left_to_two_thirds_and_flags_the_way() {
        let g = row(&["pd", "p", "p"]);
        let shut = |i: usize| i == 0;
        let open = spread(&g, [900.0, 100.0, 0.0], 1, 100.0, 5000.0, 100.0, &|_| false);
        let s = spread(&g, [900.0, 100.0, 0.0], 1, 100.0, 5000.0, 100.0, &shut);
        // 100 to the portal: the range left is 4900, and 0.67 of it through a closed one
        assert!((open[1].far - 4900.0).abs() < 1e-3);
        assert!((s[1].far - 4900.0 * 0.67).abs() < 1e-2, "{}", s[1].far);
        assert!(s[1].closed && !open[1].closed);
        // Once closed, the way stays flagged
        assert!(s[2].closed && s[3].closed);
        // An always-open portal (an `o` in its name) is never closed
        let g = row(&["po"]);
        let s = spread(&g, [900.0, 100.0, 0.0], 1, 100.0, 5000.0, 100.0, &|_| true);
        assert!(!s[1].closed && (s[1].far - 4900.0).abs() < 1e-3);
    }

    #[test]
    fn a_portal_is_used_once_and_a_ring_of_rooms_does_not_loop() {
        // Rooms 1 and 2 joined twice, and 2 and 3
        let g = Graph::new(vec![door("p", 1000.0, [1, 2]), door("p", 1000.0, [2, 1]), door("p", 2000.0, [2, 3])]);
        let s = spread(&g, [900.0, 100.0, 0.0], 1, 4000.0, 10_000.0, 100.0, &|_| false);
        // The first portal gives room 2 a source. The second joins rooms the sources already stand in, so it is
        // reached from the strongest of them, the one in room 2, and gives a source on the far side: room 1 again
        assert_eq!(s.iter().filter(|s| s.room == 2).count(), 1);
        assert_eq!(s.iter().filter(|s| s.room == 1).count(), 2);
        assert_eq!(s.iter().filter(|s| s.room == 3).count(), 1);
        assert_eq!(s.len(), 4);
        // A portal that joins a room to itself is left alone
        let g = Graph::new(vec![door("p", 1000.0, [1, 1])]);
        assert_eq!(spread(&g, [900.0, 100.0, 0.0], 1, 400.0, 1400.0, 100.0, &|_| false).len(), 1);
    }

    #[test]
    fn the_listener_hears_through_the_first_source_in_his_room_that_still_reaches_him() {
        let g = row(&["p", "p"]);
        let s = spread(&g, [900.0, 100.0, 0.0], 1, 400.0, 1400.0, 100.0, &|_| false);
        // In room 3: the source there has 300 left, centred on the second portal at x = 2000
        let heard = heard_through(&s, [2100.0, 100.0, 100.0], 3).expect("within what is left");
        assert_eq!(heard.hops, 2);
        assert!(heard_through(&s, [2400.0, 100.0, 0.0], 3).is_none(), "the first range, 1400, does not reach it");
        // In the sound's own room it is heard through the sound itself
        assert_eq!(heard_through(&s, [100.0, 100.0, 0.0], 1).map(|s| s.hops), Some(0));
        // A sound whose far range is over 5100 is heard through the last source when none reaches
        let loud = spread(&g, [900.0, 100.0, 0.0], 1, 1000.0, 10_000.0, 100.0, &|_| false);
        let last = heard_through(&loud, [2400.0, 100.0, 0.0], 3).unwrap();
        assert_eq!(last, *loud.last().unwrap());
        // ...in a room no source is in too, as long as the first range reaches
        let far = heard_through(&loud, [100.0, 100.0, 0.0], 9).unwrap();
        assert_eq!(far, *loud.last().unwrap());
        assert_eq!(heard_through(&loud, [100.0, 100.0, 20_000.0], 9), None, "past the first far range");
    }
}
