//! A team search's houses: the roofed places of the walk grid that are joined to one another without
//! going out under the sky, their doorways, and the bar that sends a team in by another than the one
//! another team takes or a man died at. Nothing here reads the game: `search_run.rs` hands it the grid.
//!
//! The team search is this engine's own addition; the original has none.

/// The house of each place of a grid of `n` places: places `roofed` says are under a roof and that
/// `links` joins, either way, without going through one open to the sky, are one house. An open place
/// is in none
pub fn houses<I: Iterator<Item = u32>>(n: usize, links: impl Fn(u32) -> I, roofed: impl Fn(u32) -> bool) -> Vec<Option<u32>> {
    let under: Vec<bool> = (0..n as u32).map(roofed).collect();
    let mut joined = vec![Vec::new(); n];
    for a in (0..n).filter(|&a| under[a]) {
        for b in links(a as u32).map(|b| b as usize).filter(|&b| b < n && under[b]) {
            joined[a].push(b);
            joined[b].push(a);
        }
    }
    let mut house = vec![None; n];
    let mut count = 0;
    for first in 0..n {
        if !under[first] || house[first].is_some() {
            continue;
        }
        house[first] = Some(count);
        let mut stack = vec![first];
        while let Some(a) = stack.pop() {
            for &b in &joined[a] {
                if house[b].is_none() {
                    house[b] = Some(count);
                    stack.push(b);
                }
            }
        }
        count += 1;
    }
    house
}

use std::collections::HashSet;

use crate::net::tactics::FLOOR;

type V3 = [f32; 3];

/// Links into a house whose middles lie this near one another are one doorway
const DOOR_WIDE: f32 = 150.0;

/// A way into a house: the links of the grid between it and the open that lie together
#[derive(Clone, Debug)]
pub struct Doorway {
    pub house: u32,
    /// The portal it goes through, none for an open side
    pub portal: Option<u32>,
    /// Its links, each the way the grid has it
    pub links: Vec<(u32, u32)>,
    /// The middle of each link
    pub mids: Vec<V3>,
}

impl Doorway {
    /// Whether `p` is within `within` of it, on its floor
    pub fn near(&self, p: V3, within: f32) -> bool {
        self.mids.iter().any(|m| beside(*m, p, within))
    }
}

fn beside(a: V3, b: V3, within: f32) -> bool {
    (a[0] - b[0]).hypot(a[2] - b[2]) < within && (a[1] - b[1]).abs() < FLOOR
}

/// The doorways of the houses `house` names: the links with one end in a house and the other in none,
/// those of one house through one portal, or with middles near one another, being one
pub fn doorways<I: Iterator<Item = (u32, Option<u32>)>>(n: usize, links: impl Fn(u32) -> I, at: impl Fn(u32) -> V3, house: &[Option<u32>]) -> Vec<Doorway> {
    let of = |i: u32| house.get(i as usize).copied().flatten();
    let mut all: Vec<Doorway> = Vec::new();
    for a in 0..n as u32 {
        for (b, portal) in links(a) {
            let h = match (of(a), of(b)) {
                (Some(h), None) | (None, Some(h)) => h,
                _ => continue,
            };
            let (p, q) = (at(a), at(b));
            let mid = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0, (p[2] + q[2]) / 2.0];
            let one = |d: &Doorway| d.house == h && ((portal.is_some() && d.portal == portal) || d.near(mid, DOOR_WIDE));
            let mut found = Doorway { house: h, portal, links: vec![(a, b)], mids: vec![mid] };
            // Every doorway the link touches becomes one with it
            let mut k = 0;
            let mut first = None;
            while k < all.len() {
                if !one(&all[k]) {
                    k += 1;
                    continue;
                }
                let d = all.remove(k);
                first.get_or_insert(k);
                found.portal = d.portal.or(found.portal);
                found.links.splice(0..0, d.links);
                found.mids.splice(0..0, d.mids);
            }
            all.insert(first.unwrap_or(all.len()), found);
        }
    }
    all
}

/// The doorway a walk to place `goal` last goes into the goal's house by, going back along `came`
/// (the place each was reached from, `u32::MAX` for none); none when the walk never goes in or `goal`
/// is in no house
pub fn way_in(doors: &[Doorway], house: impl Fn(u32) -> Option<u32>, came: &[(u32, Option<u32>)], goal: u32) -> Option<usize> {
    let target = house(goal)?;
    let mut node = goal;
    for _ in 0..came.len() {
        let &(from, _) = came.get(node as usize).filter(|c| c.0 != u32::MAX)?;
        if house(from) != Some(target) && house(node) == Some(target) {
            return doors.iter().position(|d| d.links.contains(&(from, node)));
        }
        node = from;
    }
    None
}

/// The places a walk from `start` reaches: no link of `bar`, no portal `closed`
fn reached<I: Iterator<Item = (u32, Option<u32>)>>(n: usize, links: &impl Fn(u32) -> I, start: u32, closed: &impl Fn(u32) -> bool, bar: &HashSet<(u32, u32)>) -> Vec<bool> {
    let mut seen = vec![false; n];
    seen[start as usize] = true;
    let mut stack = vec![start];
    while let Some(a) = stack.pop() {
        for (b, portal) in links(a) {
            if !seen[b as usize] && !portal.is_some_and(closed) && !bar.contains(&(a, b)) {
                seen[b as usize] = true;
                stack.push(b);
            }
        }
    }
    seen
}

/// The links a team standing at place `start` is to keep off: the ways in (from the open into a place
/// `inside` a house, never the way out) of the doorways `used` by other teams and of those `killed`
/// at (both by index into `doors`). A house it could then not get into
/// keeps only the bar of the doorways a man died at, and with that too gone, none. A bar that would
/// leave any other place without a way is given up altogether
pub fn way_bars<I: Iterator<Item = (u32, Option<u32>)>>(doors: &[Doorway], used: &[usize], killed: &[usize], n: usize, links: impl Fn(u32) -> I, start: u32, closed: impl Fn(u32) -> bool, inside: impl Fn(u32) -> bool) -> HashSet<(u32, u32)> {
    // Each house's bar: 2 both kinds of doorway, 1 those a man died at, 0 none
    let mut tier: Vec<(u32, u8)> = Vec::new();
    for &d in used.iter().chain(killed) {
        if !tier.iter().any(|t| t.0 == doors[d].house) {
            tier.push((doors[d].house, 2));
        }
    }
    if tier.is_empty() {
        return HashSet::new();
    }
    let open = reached(n, &links, start, &closed, &HashSet::new());
    loop {
        let bar: HashSet<(u32, u32)> = tier.iter().flat_map(|&(house, t)| {
            (0..doors.len()).filter(move |&d| doors[d].house == house && ((t > 1 && used.contains(&d)) || (t > 0 && killed.contains(&d))))
        }).flat_map(|d| doors[d].links.iter().copied()).filter(|&(_, b)| inside(b)).collect();
        let with = reached(n, &links, start, &closed, &bar);
        // A house is got into when a place of it, at the inner end of one of its doorways, is reached
        let into = |house: u32| doors.iter().filter(|d| d.house == house).flat_map(|d| d.links.iter()).any(|&(a, b)| with[a as usize] && with[b as usize]);
        let mut again = false;
        for t in tier.iter_mut().filter(|t| t.1 > 0) {
            if !into(t.0) {
                t.1 -= 1;
                again = true;
            }
        }
        if !again {
            return if (0..n).any(|i| open[i] && !with[i]) { HashSet::new() } else { bar };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Links both ways between each pair
    fn joined(n: usize, pairs: &[(u32, u32)]) -> Vec<Vec<u32>> {
        let mut out = vec![Vec::new(); n];
        for &(a, b) in pairs {
            out[a as usize].push(b);
            out[b as usize].push(a);
        }
        out
    }

    /// A house of places 1 and 2 (house 0) with the yard at 0 and 3: a door of portal 7 from 0 to 1,
    /// an open side from 2 to 3 (two links side by side, 4 the second place of it), and 0 to 3 round
    /// the outside
    fn cottage() -> (Vec<Vec<(u32, Option<u32>)>>, Vec<[f32; 3]>, Vec<Option<u32>>) {
        let at = vec![[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [1100.0, 0.0, 0.0], [1200.0, 0.0, 0.0], [1100.0, 0.0, 100.0], [1200.0, 0.0, 100.0]];
        let mut links = vec![Vec::new(); 6];
        for (a, b, portal) in [(0u32, 1u32, Some(7u32)), (1, 2, None), (2, 3, None), (4, 5, None), (2, 4, None), (3, 5, None), (0, 3, None)] {
            links[a as usize].push((b, portal));
            links[b as usize].push((a, portal));
        }
        (links, at, vec![None, Some(0), Some(0), None, Some(0), None])
    }

    fn doors_of(c: &(Vec<Vec<(u32, Option<u32>)>>, Vec<[f32; 3]>, Vec<Option<u32>>)) -> Vec<Doorway> {
        doorways(c.1.len(), |i| c.0[i as usize].iter().copied(), |i| c.1[i as usize], &c.2)
    }

    #[test]
    fn a_doorway_is_the_links_into_a_house_that_lie_together() {
        let d = doors_of(&cottage());
        assert_eq!(d.len(), 2, "{d:?}");
        assert_eq!((d[0].house, d[0].portal), (0, Some(7)));
        assert_eq!(d[0].links.len(), 2, "both ways: {d:?}");
        assert_eq!((d[1].portal, d[1].links.len()), (None, 4), "the open side is one doorway: {d:?}");
        assert!(d[0].near([50.0, 0.0, 300.0], 400.0) && !d[0].near([50.0, 0.0, 500.0], 400.0) && !d[0].near([50.0, 400.0, 0.0], 400.0));
    }

    fn bars(c: &(Vec<Vec<(u32, Option<u32>)>>, Vec<[f32; 3]>, Vec<Option<u32>>), used: &[usize], killed: &[usize], shut: Option<u32>) -> std::collections::HashSet<(u32, u32)> {
        way_bars(&doors_of(c), used, killed, c.1.len(), |i| c.0[i as usize].iter().copied(), 0, |p| Some(p) == shut, |i| c.2[i as usize].is_some())
    }

    #[test]
    fn another_teams_doorway_is_barred_while_there_is_another_way_in() {
        let c = cottage();
        let bar = bars(&c, &[0], &[], None);
        assert!(bar.contains(&(0, 1)) && bar.len() == 1, "{bar:?}");
        // With the other way in shut to the team, the doorway is its own again
        let mut one = cottage();
        for (from, to) in [(2, 3), (3, 2), (4, 5), (5, 4)] {
            one.0[from].retain(|l| l.0 != to);
        }
        assert!(bars(&one, &[0], &[], None).is_empty());
        assert!(bars(&c, &[1], &[], Some(7)).is_empty(), "portal 7 is closed to it, so the open side is all it has");
    }

    #[test]
    fn a_barred_doorway_is_still_the_way_out_of_its_house() {
        let c = cottage();
        let bar = bars(&c, &[0], &[1], None);
        assert!(!bar.is_empty(), "the doorway with the death is barred");
        // Every barred link leads into the house, none out of it
        assert!(bar.iter().all(|&(a, b)| c.2[a as usize].is_none() && c.2[b as usize].is_some()), "{bar:?}");
    }

    #[test]
    fn a_doorway_a_man_died_at_is_barred_before_another_teams_and_used_only_with_no_other_way() {
        let c = cottage();
        // Both ways in spoken for: the other team's is taken, the one with the death stays barred
        let bar = bars(&c, &[0], &[1], None);
        assert!(bar.contains(&(3, 2)) && bar.contains(&(5, 4)) && !bar.contains(&(0, 1)), "{bar:?}");
        // The only way in is the one with the death: it is used
        assert!(bars(&c, &[], &[1], Some(7)).is_empty());
    }

    #[test]
    fn the_way_in_is_the_doorway_the_walk_to_a_place_goes_in_by() {
        let c = cottage();
        let d = doors_of(&c);
        let came = |pairs: &[(usize, u32)]| {
            let mut came = vec![(u32::MAX, None); 6];
            for &(n, from) in pairs {
                came[n] = (from, None);
            }
            came
        };
        let house = |n: u32| c.2[n as usize];
        assert_eq!(way_in(&d, house, &came(&[(1, 0), (2, 1)]), 2), Some(0));
        assert_eq!(way_in(&d, house, &came(&[(3, 0), (2, 3), (1, 2)]), 1), Some(1));
        assert_eq!(way_in(&d, house, &came(&[(2, 1)]), 2), None, "from inside");
        assert_eq!(way_in(&d, house, &came(&[(3, 0)]), 3), None, "to the yard");
    }

    #[test]
    fn roofed_places_joined_under_the_roof_are_one_house_and_the_sky_parts_them() {
        // 0-1 a hut, 2 the yard, 3-4 a second hut, 5 open and alone; 4-6 one way only (a drop)
        let mut links = joined(7, &[(0, 1), (1, 2), (2, 3), (3, 4), (2, 5)]);
        links[4].push(6);
        let h = houses(7, |i| links[i as usize].iter().copied(), |i| i != 2 && i != 5);
        assert_eq!(h[0], h[1]);
        assert_eq!(h[3], h[4]);
        assert_eq!(h[3], h[6]);
        assert!(h[0].is_some() && h[3].is_some() && h[0] != h[3], "{h:?}");
        assert_eq!((h[2], h[5]), (None, None));
    }
}
