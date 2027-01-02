//! The way from one point of the level to another by the level's `.sht` file, as the original finds
//! it for a man whose straight way is blocked: through the areas by the links that join them, and in
//! an area by its nodes. A floor that no walk joins to the rest, only a climb, has its nodes and
//! links too, so a man on a ledge finds his way off it.

use crate::sht::{Area, Link, Sht};
use crate::sim::sweep::{RADIUS, Sweep, sweep_from};

type V3 = [f32; 3];
type At = (usize, usize);

/// A link whose two nodes differ in height by more than this is a steep one
const STEEP: f32 = 175.0;
/// What a steep link costs more: this much at least, or `STEEP_BASE` and `STEEP_EACH` for each unit of the height
const STEEP_LEAST: f32 = 750.0;
const STEEP_BASE: f32 = 250.0;
const STEEP_EACH: f32 = 2.0;
/// Two links nearer each other than this are not gone between
const SAME_PLACE: f32 = 1.0;

/// The points to walk from `from` to `to`, both among them; none when the level's file has no way.
pub fn find(sht: &Sht, from: V3, to: V3) -> Option<Vec<V3>> {
    let (start, goal) = (sht.area_of(from)?, sht.area_of(to)?);
    if start == goal {
        return in_area(sht, start, from, to);
    }
    let links = across(sht, start, from, goal, to)?;
    let node = |l: usize, at: At| {
        let k = sht.links[l].node_in(at.0, at.1)?;
        area(sht, at)?.nodes.get(k as usize).map(|n| n.pos)
    };
    let mut way = in_area(sht, start, from, node(links[0], start)?)?;
    // The areas between, from the first link to the last
    let mut between = Vec::new();
    let mut at = goal;
    for k in (1..links.len()).rev() {
        let (here, before) = (&sht.links[links[k]], &sht.links[links[k - 1]]);
        if !here.ends.iter().all(|e| before.ends.contains(e)) {
            at = other(here, at);
        }
        between.push(through(area(sht, at)?, links[k - 1], links[k]).unwrap_or_default());
    }
    way.extend(between.into_iter().rev().flatten());
    way.extend(in_area(sht, goal, node(*links.last()?, goal)?, to)?);
    way.dedup();
    Some(way)
}

/// Whether a man at `p` sees no path point of his area, so that no way out of it is found: he stands by the end of a wall, nearer
/// than a body's radius, and every line from there catches on it
pub fn blind(sht: &Sht, p: V3) -> bool {
    sht.area_of(p).is_some_and(|at| area(sht, at).is_some_and(|a| !a.nodes.iter().any(|n| straight(sht, at, p, n.pos))))
}

fn area(sht: &Sht, at: At) -> Option<&Area> {
    sht.rooms.get(at.0)?.areas.get(at.1)
}

fn other(link: &Link, at: At) -> At {
    if link.ends[0] == at { link.ends[1] } else { link.ends[0] }
}

fn far(a: V3, b: V3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// Whether a man walks straight from `from` to `to` (a ledge he climbs between is no matter) and is in area `at` all the way
fn straight(sht: &Sht, at: At, from: V3, to: V3) -> bool {
    sweep_from(sht, Some(at), from, to, RADIUS) != Sweep::Blocked && sht.step_area(at, from, to) == at
}

/// The way inside one area: straight, or by its nodes
fn in_area(sht: &Sht, at: At, from: V3, to: V3) -> Option<Vec<V3>> {
    if straight(sht, at, from, to) {
        return Some(vec![from, to]);
    }
    let nodes = &area(sht, at)?.nodes;
    let left: Vec<f32> = nodes.iter().map(|n| far(n.pos, to)).collect();
    let mut cost: Vec<f32> = nodes.iter().map(|n| if straight(sht, at, from, n.pos) { far(from, n.pos) } else { f32::MAX }).collect();
    let mut came = vec![None; nodes.len()];
    let mut done = vec![false; nodes.len()];
    loop {
        let k = (0..nodes.len()).filter(|&k| !done[k] && cost[k] < f32::MAX).min_by(|&a, &b| (cost[a] + left[a]).total_cmp(&(cost[b] + left[b])))?;
        done[k] = true;
        if straight(sht, at, to, nodes[k].pos) {
            let mut way = vec![to];
            let mut back = Some(k);
            while let Some(n) = back {
                way.push(nodes[n].pos);
                back = came[n];
            }
            way.push(from);
            way.reverse();
            return Some(way);
        }
        for &(next, edge) in &nodes[k].edges {
            let next = next as usize;
            if next < nodes.len() && !done[next] && cost[k] + edge < cost[next] {
                cost[next] = cost[k] + edge;
                came[next] = Some(k);
            }
        }
    }
}

/// The links to go through from area `start` to area `goal`, in order
fn across(sht: &Sht, start: At, from: V3, goal: At, to: V3) -> Option<Vec<usize>> {
    let middle = |l: usize| {
        let link = &sht.links[l];
        [(link.line[0][0] + link.line[1][0]) * 0.5, link.height, (link.line[0][1] + link.line[1][1]) * 0.5]
    };
    let heights = |l: usize| -> Option<[f32; 2]> {
        let link = &sht.links[l];
        let y = |k: usize| area(sht, link.ends[k])?.nodes.get(link.nodes[k] as usize).map(|n| n.pos[1]);
        Some([y(0)?, y(1)?])
    };
    let steep = |l: usize| heights(l).map_or(0.0, |[a, b]| {
        let dy = (a - b).abs();
        if dy > STEEP { STEEP_LEAST.max(STEEP_BASE + STEEP_EACH * dy) } else { 0.0 }
    });
    let mut cost = vec![f32::MAX; sht.links.len()];
    let mut came: Vec<Option<usize>> = vec![None; sht.links.len()];
    let mut done = vec![false; sht.links.len()];
    for &l in &area(sht, start)?.links {
        cost[l] = far(middle(l), from) + far(middle(l), to) + steep(l);
    }
    // The area each closed link was entered into
    let mut into = vec![start; sht.links.len()];
    loop {
        let l = (0..sht.links.len()).filter(|&l| !done[l] && cost[l] < f32::MAX && heights(l).is_some()).min_by(|&a, &b| cost[a].total_cmp(&cost[b]))?;
        done[l] = true;
        let entered = other(&sht.links[l], came[l].map_or(start, |p| into[p]));
        into[l] = entered;
        if entered == goal {
            let mut way = vec![l];
            while let Some(p) = came[way[way.len() - 1]] {
                way.push(p);
            }
            way.reverse();
            return Some(way);
        }
        let here = area(sht, entered)?;
        for chain in &here.chains {
            let [Some(&a), Some(&b)] = chain.links.map(|k| here.links.get(k)) else { continue };
            let next = if a == l { b } else if b == l { a } else { continue };
            let apart = far(middle(l), middle(next));
            if done[next] || apart < SAME_PLACE {
                continue;
            }
            let c = cost[l] + chain.cost + steep(next) + apart;
            if c < cost[next] {
                cost[next] = c;
                came[next] = Some(l);
            }
        }
    }
}

/// The nodes from link `a` to link `b` through `area`
fn through(area: &Area, a: usize, b: usize) -> Option<Vec<V3>> {
    area.chains.iter().find_map(|c| {
        let [Some(&x), Some(&y)] = c.links.map(|k| area.links.get(k)) else { return None };
        let points = c.nodes.iter().filter_map(|&n| area.nodes.get(n as usize)).map(|n| n.pos);
        if (x, y) == (a, b) {
            Some(points.collect())
        } else if (y, x) == (a, b) {
            Some(points.rev().collect())
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sht::{Chain, Grid, Node, Room, Wall};

    fn node(x: f32, z: f32, edges: &[(u32, f32)]) -> Node {
        Node { pos: [x, 0.0, z], edges: edges.to_vec() }
    }

    /// A room 1000 by 1000 for each of `areas`, side by side along x and each joined to the next by a link; each has its nodes,
    /// its chains and its walls (along z at x, from z to z, 200 tall, both ways)
    fn level(areas: Vec<(Vec<Node>, Vec<Chain>, Vec<(f32, f32, f32)>)>, ends: &[[u32; 2]]) -> Sht {
        let count = areas.len();
        let rooms = areas.into_iter().enumerate().map(|(i, (nodes, chains, walls))| {
            let x = i as f32 * 1000.0;
            let bounds = [x, -10.0, 0.0, x + 1000.0, 300.0, 1000.0];
            let walls: Vec<Wall> = walls.iter().map(|&(at, a, b)| Wall { flags: 0, bottom: 0.0, top: 200.0, from: [at, a], to: [at, b], normal: [1.0, 0.0] }).collect();
            let grid = Grid { min: [x, 0.0], max: [x + 1000.0, 1000.0], cells: [1, 1], cover: vec![vec![]], walls: vec![(0..walls.len() as u16).collect()], floors: vec![] };
            let links = (0..count - 1).filter(|&l| l == i || l + 1 == i).collect();
            let area = Area { name: "a".into(), bounds, levels: vec![1.0], nodes, links, floor_tris: vec![0, 1], grid, chains, ..Area::default() };
            Room { name: i.to_string(), floor_tris: crate::sht::tests::square(x, 0.0, x + 1000.0, 1000.0, 0.0).to_vec(), walls, areas: vec![area], bounds, ..Room::default() }
        }).collect();
        let links = ends.iter().enumerate().map(|(l, &nodes)| {
            let x = (l + 1) as f32 * 1000.0;
            Link { ends: [(l, 0), (l + 1, 0)], nodes, line: [[x, 0.0], [x, 1000.0]], normal: [1.0, 0.0], ..Link::default() }
        }).collect();
        Sht { rooms, links }
    }

    #[test]
    fn in_one_area_the_way_is_straight_or_by_the_nodes_round_the_wall() {
        let nodes = vec![node(300.0, 900.0, &[(1, 400.0)]), node(700.0, 900.0, &[(0, 400.0)]), node(700.0, 100.0, &[])];
        let sht = level(vec![(nodes, vec![], vec![(500.0, 0.0, 700.0)])], &[]);
        assert_eq!(find(&sht, [100.0, 0.0, 100.0], [300.0, 0.0, 200.0]), Some(vec![[100.0, 0.0, 100.0], [300.0, 0.0, 200.0]]));
        assert_eq!(find(&sht, [300.0, 0.0, 200.0], [700.0, 0.0, 200.0]), Some(vec![[300.0, 0.0, 200.0], [300.0, 0.0, 900.0], [700.0, 0.0, 900.0], [700.0, 0.0, 200.0]]));
        // The same wall right across the room leaves no way
        let shut = level(vec![(vec![node(300.0, 900.0, &[]), node(700.0, 900.0, &[])], vec![], vec![(500.0, 0.0, 1000.0)])], &[]);
        assert_eq!(find(&shut, [300.0, 0.0, 200.0], [700.0, 0.0, 200.0]), None);
    }

    #[test]
    fn across_areas_the_way_goes_by_the_links_and_the_nodes_between_them() {
        let first = (vec![node(950.0, 500.0, &[])], vec![], vec![]);
        // The middle area's chain is stored from its second link to its first: it is walked the other way round
        let middle = (vec![node(1050.0, 500.0, &[]), node(1500.0, 800.0, &[]), node(1950.0, 500.0, &[])], vec![Chain { nodes: vec![2, 1, 0], cost: 1082.0, links: [1, 0] }], vec![]);
        let last = (vec![node(2050.0, 500.0, &[])], vec![], vec![]);
        let sht = level(vec![first, middle, last], &[[0, 0], [2, 0]]);
        let way = find(&sht, [100.0, 0.0, 500.0], [2900.0, 0.0, 500.0]).expect("a way");
        let x: Vec<f32> = way.iter().map(|p| p[0]).collect();
        assert_eq!(x, [100.0, 950.0, 1050.0, 1500.0, 1950.0, 2050.0, 2900.0]);
        // With no chain between its links the middle area is not gone through
        let mut cut = sht.clone();
        cut.rooms[1].areas[0].chains.clear();
        assert_eq!(find(&cut, [100.0, 0.0, 500.0], [2900.0, 0.0, 500.0]), None);
    }

    // Three men who stood for good: the squad's walking grid has no place at their feet or at the point they follow to
    #[test]
    fn the_levels_file_has_a_way_where_the_grid_has_none() {
        let cases: [(&str, V3, V3); 3] = [
            ("rm08", [34448.0, 31982.0, 32364.0], [34595.637, 31982.0, 32996.918]),
            ("uo02", [34919.0, 32167.0, 35278.0], [34929.574, 32242.152, 35402.73]),
            ("rm18", [26280.246, 31803.324, 32595.338], [26316.018, 31884.514, 32493.217]),
        ];
        for (name, from, to) in cases {
            let path = format!("data/map/{name}/{name}.map");
            let Ok(level) = crate::map::read(std::path::Path::new(&path)) else {
                eprintln!("SKIPPED: no {path}");
                continue;
            };
            let sht = crate::sht::read_with_planes(std::path::Path::new(&path), &level).unwrap();
            let way = find(&sht, from, to);
            println!("WAY {name} {:?} -> {:?}: {way:?}", sht.area_of(from), sht.area_of(to));
            assert!(way.is_some_and(|w| w.len() >= 2), "{name}");
        }
    }
}
