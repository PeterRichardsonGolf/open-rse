//! Where a body can walk, for the characters to find their way: a grid of places across each
//! room's floors where a body fits among its walls, joined to the places beside them a step up
//! or down away, and from room to room through the doorways between. The rooms overlap (the
//! outside of a plane sits in its cabin), so each room's places are found among its own walls.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};

use crate::collision::HAIR;
use crate::collision::{CollisionWorld, Player};
use crate::ladder::{self, End, Ladder};
use crate::level::Level;
use crate::visibility::Visibility;

mod continuation;
pub mod store;
pub use continuation::{Blockers, Flood, LeafState, Route};

type V3 = [f32; 3];

/// How far apart the places are, across the floor
pub const CELL: f32 = 40.0;
/// The most a step goes up or down from one place to the next: the original's step-up, 61
pub const STEP: f32 = 61.0;
/// The most places a level has, in case one spreads out of hand
pub(crate) const MAX_PLACES: usize = 600_000;
/// How often along a straight leg a body is made sure to fit
pub const FIT_EVERY: f32 = 10.0;
const ATTACH_CANDIDATES: usize = 8;
/// How many places the flood takes between two words that it is at work (`preparing`)
const TELL_EVERY: u32 = 1024;
/// How much further a way may go to keep from opening a door (a guess: about as far as a
/// terrorist walks while a door opens)
pub(crate) const SHUT_DOOR: f32 = 400.0;

/// What a way's leg across a ladder carries where a doorway's portal would go: the high bit,
/// the ladder's index and whether it goes up
pub const LADDER_TAG: u32 = 0x8000_0000;
/// What getting up a ledge costs besides the walk, as a walk's length: a way over one is taken
/// only where the way round is longer than this
const LEDGE_COST: f32 = 600.0;

/// From how many places spread over the level the ways are looked at for shortcuts past wall strips (`Grid::thinned`)
const LANDMARKS: usize = 8;

/// The ladder and the direction (up if true) a leg's tag means, or none for a portal
pub fn ladder_of(tag: u32) -> Option<(usize, bool)> {
    (tag & LADDER_TAG != 0 && tag != u32::MAX).then(|| (((tag & !LADDER_TAG) >> 1) as usize, tag & 1 == 1))
}

/// A walk's length that a unit of climb costs: the ratio of the walk's pace to the climb's
const LADDER_COST: f32 = 300.0 / ladder::SPEED;
/// What getting on and off a ladder costs besides the climb
const LADDER_MOUNT: f32 = 150.0;

/// A place's room, column and floor height to 10
type Spot = (u32, i32, i32, i32);

struct Place {
    at: V3,
    room: u32,
    /// Every room that holds it, whose walls a body passing it must keep clear of
    walls: u32,
}

struct Edge {
    node: u32,
    cost: f32,
    /// Doorway portal, or u32::MAX for an edge within one room.
    door: u32,
}

#[cfg(test)]
thread_local! {
    /// How many sorted lists of places to try this thread has made
    pub static PLACES_SORTED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// How many walk grids this thread has made
    pub static GRIDS_MADE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// All that a walk grid without ladders takes from one of its seeds in one room with a floor by
/// it: the column, the room, and the floor under each column beside it, at the seed's height
pub type Seeded = (i32, i32, u32, [Option<u32>; 9]);

/// What `Grid::new` makes of `seeds`: two sets that give the same here give the same grid
pub fn seeded(world: &CollisionWorld, seeds: &[(V3, Vec<u32>)]) -> Vec<Seeded> {
    seeds.iter().flat_map(|(s, rooms)| {
        let (cx, cz) = column(s[0], s[2]);
        rooms.iter().filter_map(move |&room| {
            let floors = std::array::from_fn(|k| {
                let (x, z) = ((cx + k as i32 / 3 - 1) as f32, (cz + k as i32 % 3 - 1) as f32);
                floor_within(world, room, ((x + 0.5) * CELL, (z + 0.5) * CELL), (s[1] - STEP, s[1] + STEP), false).map(f32::to_bits)
            });
            // (a room with no floor under any of them gives the grid nothing)
            floors.iter().any(Option::is_some).then_some((cx, cz, room, floors))
        })
    }).collect()
}

pub struct Grid {
    places: Vec<Place>,
    /// Outgoing edge range for each place.
    links: Vec<(u32, u32)>,
    edges: Vec<Edge>,
    room_sets: Vec<Vec<u32>>,
    /// The places at each spot across the floor
    columns: HashMap<(i32, i32), Vec<u32>>,
    /// The places joined to each place share its group
    group: Vec<u32>,
    /// Only legs that touch panes need entries. Most edges have no glass requirement.
    pane_edges: HashMap<(u32, u32), Vec<u32>>,
    /// The squad's grid: a leg also needs a floor under each of its points (`floor_along`)
    floors: bool,
    /// The squad's own grid (`for_squad`): a hairline seam in the floor is no gap (`SEAM`)
    seams: bool,
    /// The squad's own grid: the level's file, for its wall strips no face need show (`strip_across`)
    strips: Option<std::sync::Arc<Strips>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathError {
    Start,
    Goal,
    Disconnected,
}

pub struct Paths {
    pub cost: Vec<f32>,
    came: Vec<(u32, Option<u32>)>,
    leaves: Vec<usize>,
}

impl Paths {
    /// Where each place was reached from, by place: the place before it and the doorway (or ladder
    /// tag) between; none before the start or a place not reached
    pub fn came(&self) -> &[(u32, Option<u32>)] {
        &self.came
    }
}

fn column(x: f32, z: f32) -> (i32, i32) {
    ((x / CELL).floor() as i32, (z / CELL).floor() as i32)
}

fn dist(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

impl Grid {
    /// Everything held, in an order that does not change from run to run, for comparing two builds of it
    #[cfg(test)]
    pub(crate) fn canon(&self) -> String {
        let places: Vec<_> = self.places.iter().map(|p| (p.at, p.room, p.walls)).collect();
        let edges: Vec<_> = self.edges.iter().map(|e| (e.node, e.cost, e.door)).collect();
        let columns: std::collections::BTreeMap<_, _> = self.columns.iter().collect();
        let panes: std::collections::BTreeMap<_, _> = self.pane_edges.iter().collect();
        format!("{:?}", (places, &self.links, edges, &self.room_sets, columns, &self.group, panes, self.floors, self.seams))
    }

    /// The places a body can walk to from `seeds` (where characters stand, and their rooms),
    /// spreading out from place to place: so the sea round a ship, and floors no one can reach,
    /// have none
    pub fn new(world: &CollisionWorld, map: &dyn Level, visibility: &Visibility, seeds: &[(V3, Vec<u32>)]) -> Grid {
        Grid::with_ladders(world, map, visibility, seeds, &[], false, None)
    }

    /// As `new`, with the ways up and down `ladders` too: a place beside a ladder's foot joins
    /// the place beside its top, each way, so that a way over a ladder is found. The edge
    /// carries a tag (`ladder_of`) where a doorway's portal would be, and the way stops at both
    /// ends.
    ///
    /// The squad's grid (the one that climbs ledges) also takes a ladder strip that no ladder line meets where nothing else joins
    /// the floors at its two ends, as the hatch of cl10's hold: no team comes down there, and none out, without it. The original's
    /// planner takes no waypoint in the hold: its own bug, fixed by default.
    pub fn with_ladders(world: &CollisionWorld, map: &dyn Level, visibility: &Visibility, seeds: &[(V3, Vec<u32>)], ladders: &[Ladder], climb_ledges: bool, sht: Option<&crate::sht::Sht>) -> Grid {
        Grid::grown(world, map, visibility, seeds, &[], ladders, climb_ledges, sht, false, false)
    }

    /// The hostages' grid with its ways up by the ledge strips, as the squad's has them (`Sim::hostage_strip_ways`)
    pub(crate) fn with_ladders_by_strips(world: &CollisionWorld, map: &dyn Level, visibility: &Visibility, seeds: &[(V3, Vec<u32>)], ladders: &[Ladder], sht: Option<&crate::sht::Sht>) -> Grid {
        Grid::grown(world, map, visibility, seeds, &[], ladders, true, sht, false, true)
    }

    fn grown(world: &CollisionWorld, map: &dyn Level, visibility: &Visibility, seeds: &[(V3, Vec<u32>)], own: &[(V3, Vec<u32>)], ladders: &[Ladder], climb_ledges: bool, sht: Option<&crate::sht::Sht>, team: bool, by_strip: bool) -> Grid {
        let mut ladders = ladders.to_vec();
        // The doorways opened for a far crossing, and the far links left out again (the squad's own grid)
        let mut opened: HashSet<usize> = HashSet::new();
        let mut barred: HashSet<(Spot, Spot)> = HashSet::new();
        // The steps over a wall strip taken all the same, as nothing else leads there (the squad's own grid)
        let mut passed: HashSet<(Spot, Spot)> = HashSet::new();
        let strips = sht.filter(|_| team).map(|sht| std::sync::Arc::new(Strips::new(sht)));
        // The feet of ledges nothing else leads to, grown from as well (the squad's own grid), and every one tried
        let mut own = own.to_vec();
        let given = own.len();
        let mut tried: HashSet<Spot> = HashSet::new();
        // The grid before the last feet, and how many starts it had: the one to keep when none of them stays
        let mut before: Option<(Grid, usize)> = None;
        // Each round links a strip, opens a doorway, bars a link, lets a step pass or tries new feet, none of which is undone,
        // so the rounds end
        loop {
            let (grid, far, cut) = Grid::spread(world, map, visibility, seeds, &own, &ladders, climb_ledges, sht, team, by_strip, strips.as_ref(), &opened, &barred, &passed);
            if !climb_ledges {
                return grid;
            }
            let apart: Vec<usize> = (0..ladders.len()).filter(|&k| !ladders[k].linked && grid.only_way(&ladders[k])).collect();
            if !apart.is_empty() {
                for k in apart {
                    ladders[k].linked = true;
                }
                continue;
            }
            if !team {
                return grid;
            }
            let dead = grid.one_way(&far);
            if !dead.is_empty() {
                barred.extend(dead);
                continue;
            }
            let apart = grid.apart_doorways(visibility, &opened);
            if !apart.is_empty() {
                opened.extend(apart);
                continue;
            }
            let mut needed = grid.no_way_round(&cut);
            // One no body gets through would only hold the men against the strip. But down a stair whose underside is a strip
            // up through its steps, as cl10's to its hold, there is no other way
            needed.retain(|&(from, to)| strips.as_ref().is_none_or(|s| {
                let at = |spot: Spot| grid.places_in((spot.1, spot.2)).iter().map(|&i| &grid.places[i as usize]).find(|p| grid.spot_of(p) == spot).map(|p| p.at);
                at(from).zip(at(to)).is_some_and(|(a, b)| from_below(&s.sht, a, b) || body_walks(world, &s.sht, a, b))
            }));
            if !needed.is_empty() {
                passed.extend(needed);
                continue;
            }
            // A foot stays only where a man who drops to it gets back to where a team starts
            let kept = grid.joined_feet(seeds, &own, given);
            if let Some((_, n)) = &before {
                if kept.len() == *n {
                    return before.take().unwrap().0.thinned(world, seeds.iter().chain(&kept)).without_held(world);
                }
            }
            if kept.len() < own.len() {
                own = kept;
                before = None;
                continue;
            }
            let feet = grid.ledge_feet(world, sht, &mut tried);
            if feet.is_empty() {
                return grid.thinned(world, seeds.iter().chain(&own)).without_held(world);
            }
            before = Some((grid, own.len()));
            own.extend(feet);
        }
    }

    /// What a place is known by from one build of the grid to the next
    fn key(&self, i: u32) -> Spot {
        self.spot_of(&self.places[i as usize])
    }

    /// `key` of a place itself
    fn spot_of(&self, p: &Place) -> Spot {
        let (cx, cz) = column(p.at[0], p.at[2]);
        (p.room, cx, cz, (p.at[1] / 10.0).round() as i32)
    }

    /// Which places reach each other both ways: each place's number is that of one of its part
    fn both_ways(&self) -> Vec<u32> {
        // Which places reach each other both ways (Kosaraju): the places in the order a walk is done with them, then the
        // walks back from the last done
        let n = self.places.len();
        let mut back: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut seen = vec![false; n];
        let mut order = Vec::with_capacity(n);
        for root in 0..n as u32 {
            if seen[root as usize] {
                continue;
            }
            seen[root as usize] = true;
            let mut stack = vec![(root, self.links[root as usize].0)];
            while let Some(top) = stack.last_mut() {
                let (i, next) = *top;
                if next < self.links[i as usize].1 {
                    top.1 += 1;
                    let j = self.edges[next as usize].node;
                    back[j as usize].push(i);
                    if !seen[j as usize] {
                        seen[j as usize] = true;
                        stack.push((j, self.links[j as usize].0));
                    }
                } else {
                    order.push(i);
                    stack.pop();
                }
            }
        }
        let mut both = vec![u32::MAX; n];
        for &root in order.iter().rev() {
            if both[root as usize] != u32::MAX {
                continue;
            }
            both[root as usize] = root;
            let mut stack = vec![root];
            while let Some(i) = stack.pop() {
                for &j in &back[i as usize] {
                    if both[j as usize] == u32::MAX {
                        both[j as usize] = root;
                        stack.push(j);
                    }
                }
            }
        }
        both
    }

    /// Of the steps left out for a wall strip (from, to), those whose end no other way leads to from their start
    fn no_way_round(&self, cut: &[(u32, u32)]) -> Vec<(Spot, Spot)> {
        if cut.is_empty() {
            return Vec::new();
        }
        let both = self.both_ways();
        let mut from: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
        for &(i, j) in cut {
            from.entry(both[i as usize]).or_default().push((i, j));
        }
        let mut needed = Vec::new();
        for (root, steps) in from {
            let mut seen = vec![false; self.places.len()];
            seen[root as usize] = true;
            let mut stack = vec![root];
            while let Some(i) = stack.pop() {
                let (begin, end) = self.links[i as usize];
                for e in &self.edges[begin as usize..end as usize] {
                    if !std::mem::replace(&mut seen[e.node as usize], true) {
                        stack.push(e.node);
                    }
                }
            }
            needed.extend(steps.into_iter().filter(|&(_, j)| !seen[j as usize]).map(|(i, j)| (self.key(i), self.key(j))));
        }
        needed
    }

    /// The grid without the steps a strip holds a man back from (`body_held`) where another way leads to their end. Who
    /// reaches what stays as it was: a step no other way goes round stays, so the places joined each way are the same
    fn without_held(mut self, world: &CollisionWorld) -> Grid {
        let Some(strips) = self.strips.clone() else { return self };
        let mut steps: Vec<(u32, u32)> = Vec::new();
        for i in 0..self.places.len() as u32 {
            if i % TELL_EVERY == 0 {
                crate::preparing::alive();
            }
            let (begin, end) = self.links[i as usize];
            let at = self.places[i as usize].at;
            // (No step is longer than a doorway's far crossing, nor goes down further than a ledge)
            if !strips.any_round(at, 3.0 * CELL + crate::sim::sweep::RADIUS) {
                continue;
            }
            steps.extend(self.edges[begin as usize..end as usize].iter()
                .filter(|e| ladder_of(e.door).is_none() && body_held(world, Some(&strips), at, self.places[e.node as usize].at))
                .map(|e| (i, e.node)));
        }
        if steps.is_empty() {
            return self;
        }
        let held: HashSet<(u32, u32)> = steps.iter().copied().collect();
        let (links, edges) = (std::mem::take(&mut self.links), std::mem::take(&mut self.edges));
        let leave_out = |grid: &mut Grid, out: &HashSet<(u32, u32)>| {
            grid.edges.clear();
            grid.links = links.iter().zip(0..).map(|(&(begin, end), i)| {
                let first = grid.edges.len() as u32;
                // One of `held` that stays is taken only where the way round is longer by more than a ledge's climb
                grid.edges.extend(edges[begin as usize..end as usize].iter().filter(|e| !out.contains(&(i, e.node)))
                    .map(|e| Edge { node: e.node, cost: e.cost + if held.contains(&(i, e.node)) { LEDGE_COST } else { 0.0 }, door: e.door }));
                (first, grid.edges.len() as u32)
            }).collect();
        };
        let mut out = held.clone();
        leave_out(&mut self, &out);
        for (from, to) in self.no_way_round(&steps) {
            out.retain(|&(i, j)| (self.key(i), self.key(j)) != (from, to));
        }
        leave_out(&mut self, &out);
        self.pane_edges.retain(|leg, _| !out.contains(leg));
        self
    }

    /// The floor at the foot of each ledge a man can drop down from a place and climb up again, where the grid has no place
    /// near it, with its room: those not in `tried` yet, which takes the ones given. Only where the walk sweep on the level's
    /// `.sht` passes the way down.
    fn ledge_feet(&self, world: &CollisionWorld, sht: Option<&crate::sht::Sht>, tried: &mut HashSet<Spot>) -> Vec<(V3, Vec<u32>)> {
        use crate::sim::sweep;
        let Some(sht) = sht else { return Vec::new() };
        let mut feet = Vec::new();
        for (i, p) in self.places.iter().enumerate() {
            let (cx, cz) = column(p.at[0], p.at[2]);
            for (dx, dz) in [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)] {
                let (x, z) = (((cx + dx) as f32 + 0.5) * CELL, ((cz + dz) as f32 + 0.5) * CELL);
                for y in world.floors_in(p.room, x, z) {
                    let (drop, foot) = (p.at[1] - y, [x, y, z]);
                    let spot = (p.room, cx + dx, cz + dz, (y / 10.0).round() as i32);
                    if drop <= STEP || drop > crate::ledge::MOST - crate::ledge::DROP || tried.contains(&spot) {
                        continue;
                    }
                    let rooms = vec![p.room];
                    if self.locate(foot, &rooms).is_none() && self.ledge_reaches(world, foot, i as u32)
                        && sht.area_of(p.at).is_some_and(|area| sweep::sweep_from(sht, Some(area), p.at, foot, sweep::RADIUS) != sweep::Sweep::Blocked) {
                        tried.insert(spot);
                        feet.push((foot, rooms));
                    }
                }
            }
        }
        feet
    }

    /// The starts `own`, of which those after the first `given` are ledges' feet, without the feet that no way joins with a
    /// start there and back
    fn joined_feet(&self, seeds: &[(V3, Vec<u32>)], own: &[(V3, Vec<u32>)], given: usize) -> Vec<(V3, Vec<u32>)> {
        if own.len() == given {
            return own.to_vec();
        }
        let both = self.both_ways();
        let part = |(at, rooms): &(V3, Vec<u32>)| self.locate(*at, rooms).map(|i| both[i as usize]);
        let starts: HashSet<u32> = seeds.iter().chain(&own[..given]).filter_map(part).collect();
        own.iter().enumerate().filter(|(k, s)| *k < given || part(s).is_some_and(|b| starts.contains(&b))).map(|(_, s)| s.clone()).collect()
    }

    /// The grid without the places a wall strip pushes a body off, which he never comes to and at worst never leaves. Those
    /// stay that the ways from `starts`, or back to them, and those from `LANDMARKS` places spread over the level cannot do
    /// without: the way round such a place is taken up to `LEDGE_COST` longer, and never through whole glass; and a doorway or
    /// ladder keeps its ends where each of its crossings one way has one, as a pane does its own
    fn thinned<'a>(self, world: &CollisionWorld, starts: impl Iterator<Item = &'a (V3, Vec<u32>)>) -> Grid {
        let Some(strips) = self.strips.clone() else { return self };
        let height = world.params().height;
        let pushed: Vec<bool> = self.places.iter()
            .map(|p| crate::sim::sweep::push_out(&strips.sht, p.at, p.at, crate::sim::sweep::RADIUS, height).is_some()).collect();
        if !pushed.contains(&true) {
            return self;
        }
        let starts: Vec<u32> = starts.filter_map(|(at, rooms)| self.locate(*at, rooms)).collect();
        let onward: Vec<Vec<(u32, f32)>> = (0..self.places.len()).map(|i| self.neighbors(i)
            .filter(|&(j, _, _)| !self.pane_edges.contains_key(&(i as u32, j))).map(|(j, cost, _)| (j, cost)).collect()).collect();
        let mut back: Vec<Vec<(u32, f32)>> = vec![Vec::new(); self.places.len()];
        for (i, to) in onward.iter().enumerate() {
            for &(j, cost) in to {
                back[j as usize].push((i as u32, cost));
            }
        }
        // The ends of the crossings to keep: of a doorway or ladder, each way on its own, with no crossing clear of the strips
        let mut crossings: HashMap<(u32, u32), Vec<(u32, u32)>> = HashMap::new();
        for (i, &(begin, end)) in self.links.iter().enumerate() {
            for e in self.edges[begin as usize..end as usize].iter().filter(|e| e.door != u32::MAX) {
                crossings.entry((e.door, self.places[i].room)).or_default().push((i as u32, e.node));
            }
        }
        let mut ends = vec![false; self.places.len()];
        for legs in crossings.values().filter(|legs| legs.iter().all(|&(i, j)| pushed[i as usize] || pushed[j as usize])) {
            for &(i, j) in legs {
                ends[i as usize] = true;
                ends[j as usize] = true;
            }
        }
        for &(i, j) in self.pane_edges.keys() {
            ends[i as usize] = true;
            ends[j as usize] = true;
        }
        let mut stays = ends.clone();
        // How near the nearest place walked from so far each one is: the next landmark is the farthest
        let mut nearest = vec![f32::INFINITY; self.places.len()];
        for round in 0..LANDMARKS + 2 {
            let links = if round == 1 { &back } else { &onward };
            let first = (round > 1).then(|| (0..self.places.len()).filter(|&i| !pushed[i] && nearest[i].is_finite()).max_by(|&a, &b| nearest[a].total_cmp(&nearest[b]))).flatten();
            let mut cost = vec![f32::INFINITY; self.places.len()];
            let mut from = vec![u32::MAX; self.places.len()];
            // From the first start, and from another only where that one does not lead: the way between two is one to keep
            for start in first.map(|i| i as u32).into_iter().chain(starts.iter().copied()) {
                if cost[start as usize].is_finite() {
                    continue;
                }
                cost[start as usize] = 0.0;
                let mut open = BinaryHeap::from([(Reverse(Key(0.0)), start)]);
                while let Some((Reverse(Key(so_far)), i)) = open.pop() {
                    if so_far > cost[i as usize] {
                        continue;
                    }
                    for &(j, leg) in &links[i as usize] {
                        let to = so_far + leg + if pushed[j as usize] { LEDGE_COST } else { 0.0 };
                        if to < cost[j as usize] {
                            cost[j as usize] = to;
                            from[j as usize] = i;
                            open.push((Reverse(Key(to)), j));
                        }
                    }
                }
            }
            let mut walked = vec![false; self.places.len()];
            for i in 0..self.places.len() {
                nearest[i] = nearest[i].min(cost[i]);
                // One the starts do not reach is not judged
                stays[i] |= round == 0 && cost[i].is_infinite();
                if pushed[i] && !ends[i] {
                    continue;
                }
                let mut at = from[i];
                while at != u32::MAX && !std::mem::replace(&mut walked[at as usize], true) {
                    stays[at as usize] = true;
                    at = from[at as usize];
                }
            }
        }
        self.keeping(|i| !pushed[i] || stays[i])
    }

    /// The grid with only the places `keep` holds, and the legs between them
    fn keeping(mut self, keep: impl Fn(usize) -> bool) -> Grid {
        let mut to = vec![u32::MAX; self.places.len()];
        let mut left = 0;
        for (i, to) in to.iter_mut().enumerate() {
            if keep(i) {
                *to = left;
                left += 1;
            }
        }
        let edges = std::mem::take(&mut self.edges);
        let mut links = Vec::with_capacity(left as usize);
        for (i, &(begin, end)) in self.links.iter().enumerate() {
            if to[i] != u32::MAX {
                let first = self.edges.len() as u32;
                self.edges.extend(edges[begin as usize..end as usize].iter().filter(|e| to[e.node as usize] != u32::MAX)
                    .map(|e| Edge { node: to[e.node as usize], cost: e.cost, door: e.door }));
                links.push((first, self.edges.len() as u32));
            }
        }
        self.links = links;
        let mut i = 0;
        self.places.retain(|_| {
            i += 1;
            to[i - 1] != u32::MAX
        });
        for column in self.columns.values_mut() {
            column.retain_mut(|i| {
                *i = to[*i as usize];
                *i != u32::MAX
            });
        }
        self.columns.retain(|_, column| !column.is_empty());
        self.pane_edges = std::mem::take(&mut self.pane_edges).into_iter()
            .map(|((i, j), panes)| ((to[i as usize], to[j as usize]), panes)).filter(|&((i, j), _)| i != u32::MAX && j != u32::MAX).collect();
        self.join();
        self
    }

    /// Of the links `far` (from, to), those with no way back from where they lead
    fn one_way(&self, far: &[(u32, u32)]) -> Vec<(Spot, Spot)> {
        if far.is_empty() {
            return Vec::new();
        }
        let both = self.both_ways();
        far.iter().filter(|&&(i, j)| both[i as usize] != both[j as usize]).map(|&(i, j)| (self.key(i), self.key(j))).collect()
    }

    /// The doorways not yet in `opened` whose two sides nothing joins: of the places of its two rooms near its opening,
    /// none of one side shares a group with one of the other
    fn apart_doorways(&self, visibility: &Visibility, opened: &HashSet<usize>) -> Vec<usize> {
        let rooms: BTreeSet<u32> = self.places.iter().map(|p| p.room).collect();
        let mut done = opened.clone();
        let mut apart = Vec::new();
        for &room in &rooms {
            for (door, other, middle) in visibility.doorways_of(room) {
                if !done.insert(door) {
                    continue;
                }
                let corners = visibility.polygon(door);
                let span = |k: usize| corners.iter().fold((f32::MAX, f32::MIN), |(lo, hi), c| (lo.min(c[k]), hi.max(c[k])));
                let ((x0, x1), (y0, y1), (z0, z1)) = (span(0), span(1), span(2));
                let ((cx0, cz0), (cx1, cz1)) = (column(x0 - 3.0 * CELL, z0 - 3.0 * CELL), column(x1 + 3.0 * CELL, z1 + 3.0 * CELL));
                let (mut here, mut there) = (Vec::new(), Vec::new());
                for cx in cx0..=cx1 {
                    for cz in cz0..=cz1 {
                        for &i in self.places_in((cx, cz)) {
                            let p = &self.places[i as usize];
                            let side = if p.room == room { &mut here } else if p.room == other { &mut there } else { continue };
                            // At the height a doorway is crossed (`Visibility::doorway`)
                            let y = p.at[1] + 80.0;
                            let near = (middle[0] - p.at[0]).hypot(middle[2] - p.at[2]) <= 3.0 * CELL || visibility.opening_distance(door, p.at[0], p.at[2]) <= 3.0 * CELL;
                            if near && y >= y0 - STEP && y <= y1 + STEP {
                                side.push(self.group[i as usize]);
                            }
                        }
                    }
                }
                let there: HashSet<u32> = there.into_iter().collect();
                if !(here.is_empty() && there.is_empty()) && !here.iter().any(|g| there.contains(g)) {
                    apart.push(door);
                }
            }
        }
        apart
    }

    /// The squad's own grid: as `with_ladders` with ledges climbed, and two things more that the hostages' and terrorists'
    /// grids do not take, as those move people that recordings hold. Where nothing else joins the two sides of a doorway it
    /// steps through it from near any point of its opening, not only near its middle (never by a link with no way back), and takes a floor with a hairline seam for a whole one.
    pub fn for_squad(world: &CollisionWorld, map: &dyn Level, visibility: &Visibility, seeds: &[(V3, Vec<u32>)], ladders: &[Ladder], sht: Option<&crate::sht::Sht>) -> Grid {
        Grid::for_squad_with(world, map, visibility, seeds, &[], ladders, sht)
    }

    /// `for_squad` over the level's own starting places (`seeds`), with the places a game's
    /// teams start (`own`) added only where they stand on ground those do not reach. The places
    /// and their order then come out the same wherever the teams start, so that the level has one
    /// prepared map (`tactical::cache`).
    pub fn for_squad_with(world: &CollisionWorld, map: &dyn Level, visibility: &Visibility, seeds: &[(V3, Vec<u32>)], own: &[(V3, Vec<u32>)], ladders: &[Ladder], sht: Option<&crate::sht::Sht>) -> Grid {
        Grid::grown(world, map, visibility, seeds, own, ladders, true, sht, true, true)
    }

    /// Whether the places stand at one end of `ladder` and no way of theirs leads to its other end
    fn only_way(&self, ladder: &Ladder) -> bool {
        let at_end = |end: End| {
            let at = ladder.exit(end, 0.0);
            self.places.iter().zip(&self.group).filter(move |(p, _)| (p.at[1] - at[1]).abs() <= STEP && (p.at[0] - at[0]).powi(2) + (p.at[2] - at[2]).powi(2) <= (1.5 * CELL).powi(2))
                .map(|(_, &g)| g).collect::<Vec<u32>>()
        };
        let (foot, land) = (at_end(End::Bottom), at_end(End::Top));
        !(foot.is_empty() && land.is_empty()) && !foot.iter().any(|g| land.contains(g))
    }

    fn spread(world: &CollisionWorld, map: &dyn Level, visibility: &Visibility, seeds: &[(V3, Vec<u32>)], own: &[(V3, Vec<u32>)], ladders: &[Ladder], climb_ledges: bool, sht: Option<&crate::sht::Sht>, team: bool, by_strip: bool, strips: Option<&std::sync::Arc<Strips>>, opened: &HashSet<usize>, barred: &HashSet<(Spot, Spot)>, passed: &HashSet<(Spot, Spot)>) -> (Grid, Vec<(u32, u32)>, Vec<(u32, u32)>) {
        #[cfg(test)]
        GRIDS_MADE.with(|n| n.set(n.get() + 1));
        // The squad's grid (the one that climbs ledges) also keeps to floor a body can step on
        // (`floor_along`); the terrorists' grid is unchanged
        let squad = climb_ledges;
        // By `by_strip` a way up more than a step is a climb only at a ledge's strip (`way_up`)
        let mut grid = Grid { places: Vec::new(), links: Vec::new(), edges: Vec::new(), room_sets: Vec::new(), columns: HashMap::new(), group: Vec::new(), pane_edges: HashMap::new(), floors: false, seams: false, strips: None };
        grid.floors = squad;
        // The steps left out for a wall strip across them
        let mut cut: Vec<(u32, u32)> = Vec::new();
        grid.seams = team;
        grid.strips = strips.cloned();
        let mut index: HashMap<(u32, i32, i32, i32), u32> = HashMap::new();
        let mut room_sets = HashMap::new();
        // A place in `room` over a column, a floor near `near` in height, if a body fits there
        let mut place = |grid: &mut Grid, room: u32, (cx, cz): (i32, i32), low: f32, high: f32, keep: &dyn Fn(&Grid, u32) -> bool| -> Option<u32> {
            let (x, z) = ((cx as f32 + 0.5) * CELL, (cz as f32 + 0.5) * CELL);
            // A tread can lie just above the floor below it. The body steps onto the highest
            // reachable surface, rather than walking under that tread on the lower floor.
            let y = floor_within(world, room, (x, z), (low, high), grid.seams)?;
            let key = (room, cx, cz, (y / 10.0).round() as i32);
            if let Some(&i) = index.get(&key) {
                return Some(i).filter(|&i| keep(grid, i));
            }
            if grid.places.len() >= MAX_PLACES || world.structural_clearance_in(&Player::new([x, y, z]), room) < 0.0 {
                return None;
            }
            // Clear of the walls of the other rooms that hold it too, as a room inside another
            let mut walls: Vec<u32> = held_by(map, [x, y, z]).into_iter()
                // The squad's: only of those whose walls stop a body in this one, as the outside of a ship does not in its hall
                .filter(|&r| !team || visibility.walls_count(room, r)).collect();
            if !walls.contains(&room) {
                walls.push(room);
            }
            if walls.iter().any(|&r| world.structural_clearance_in(&Player::new([x, y, z]), r) < 0.0) || !head_room(world, &walls, [x, y, z]) {
                return None;
            }
            let i = grid.places.len() as u32;
            index.insert(key, i);
            let walls = *room_sets.entry(walls.clone()).or_insert_with(|| {
                let id = grid.room_sets.len() as u32;
                grid.room_sets.push(walls);
                id
            });
            grid.places.push(Place { at: [x, y, z], room, walls });
            grid.links.push((0, 0));
            grid.columns.entry((cx, cz)).or_default().push(i);
            // One not kept leaves no place behind: none that nothing leads to
            if !keep(grid, i) {
                index.remove(&key);
                grid.places.pop();
                grid.links.pop();
                grid.columns.entry((cx, cz)).or_default().pop();
                return None;
            }
            Some(i)
        };
        let mut todo: Vec<u32> = Vec::new();
        // The links through a doorway's opening far from its middle (from, to)
        let mut far: Vec<(u32, u32)> = Vec::new();
        // The way down from each place a ledge through a doorway leads up to (the place above, the
        // place below, the doorway), added once every place has its own ways
        let mut downs: Vec<(u32, u32, u32)> = Vec::new();
        for (s, rooms) in seeds {
            let (cx, cz) = column(s[0], s[2]);
            for &room in rooms {
                // The column it stands in, or one beside it when that is too near a wall
                let found = (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (cx + dx, cz + dz)))
                    .find_map(|c| place(&mut grid, room, c, s[1] - STEP, s[1] + STEP, &|_, _| true));
                todo.extend(found);
            }
        }
        let mut seen = vec![false; 0];
        // The teams' own places, taken one at a time once all that the others reach is found
        let mut late = own.iter().flat_map(|(s, rooms)| rooms.iter().map(move |&room| (*s, rooms, room)));
        loop {
            let Some(i) = todo.pop() else {
                let found = late.by_ref().find_map(|(s, rooms, room)| {
                    if grid.attached(world, s, rooms) {
                        return None;
                    }
                    let (cx, cz) = column(s[0], s[2]);
                    (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (cx + dx, cz + dz))).find_map(|c| place(&mut grid, room, c, s[1] - STEP, s[1] + STEP, &|_, _| true))
                });
                let Some(found) = found else { break };
                todo.push(found);
                continue;
            };
            // (A large level's flood takes seconds: the window is kept answering)
            if i % TELL_EVERY == 0 {
                crate::preparing::alive();
            }
            if seen.len() <= i as usize {
                seen.resize(i as usize + 1, false);
            }
            if std::mem::replace(&mut seen[i as usize], true) {
                continue;
            }
            let (at, room) = (grid.places[i as usize].at, grid.places[i as usize].room);
            let (cx, cz) = column(at[0], at[2]);
            let mut next = Vec::new();
            // Beside it in its room
            for (dx, dz) in [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)] {
                let column = (cx + dx, cz + dz);
                if let Some(j) = place(&mut grid, room, column, at[1] - STEP, at[1] + STEP, &|_, _| true) {
                    // A step across a corner only where a body fits halfway
                    let to = grid.places[j as usize].at;
                    let half = Player::new([0, 1, 2].map(|k| (at[k] + to[k]) / 2.0));
                    if (dx == 0 || dz == 0 || grid.room_sets[grid.places[i as usize].walls as usize].iter().all(|&r| world.structural_clearance_in(&half, r) >= 0.0))
                        && (!squad || floor_along(world, at, to, team)) {
                        if strip_across(grid.strips.as_deref(), at, to) && !passed.contains(&(grid.key(i), grid.key(j))) {
                            cut.push((i, j));
                            continue;
                        }
                        next.push((j, None, Vec::new()));
                    }
                } else if squad {
                    // Where the room's floor ends and another room's floor goes on with no
                    // doorway between them (a hall made of several rooms), a body walks on
                    // across: the squad's way does too, into a room that overlaps this one here,
                    // where a body fits the whole step and the step crosses no doorway (a
                    // doorway's way carries its door)
                    let (x, z) = ((column.0 as f32 + 0.5) * CELL, (column.1 as f32 + 0.5) * CELL);
                    let overlapping = held_by(map, at);
                    for other in world.floor_rooms([x, at[1], z]) {
                        // Only into a room that holds this place too: rooms that overlap, not ones that touch
                        if other == room || !overlapping.contains(&other) { continue }
                        let Some(j) = place(&mut grid, other, column, at[1] - STEP, at[1] + STEP, &|_, _| true) else { continue };
                        let to = grid.places[j as usize].at;
                        let through_doorway = visibility.doorways_of(room).iter().any(|&(_, o, _)| visibility.doorway(room, o, at, to).is_some())
                            || visibility.doorways_of(other).iter().any(|&(_, o, _)| visibility.doorway(other, o, to, at).is_some());
                        if through_doorway || !floor_along(world, at, to, team) { continue }
                        if let Some(panes) = grid.portal_fit(world, map, team.then_some(visibility), i, j) {
                            if strip_across(grid.strips.as_deref(), at, to) && !passed.contains(&(grid.key(i), grid.key(j))) {
                                cut.push((i, j));
                                continue;
                            }
                            next.push((j, None, panes));
                        }
                    }
                }
            }
            // Through a doorway near it, into the room beyond; and, through a doorway opened for it (`apart_doorways`),
            // from near any point of the opening
            for (door, other, middle) in visibility.doorways_of(room) {
                let near = ((middle[0] - at[0]).powi(2) + (middle[2] - at[2]).powi(2)).sqrt() <= 3.0 * CELL;
                let wide = !near && opened.contains(&door) && visibility.opening_distance(door, at[0], at[2]) <= 3.0 * CELL;
                if !near && !wide {
                    continue;
                }
                let from = grid.key(i);
                // A far crossing leaves no place behind that it does not link, nor takes a link left out
                let kept = |grid: &Grid, j: u32| {
                    !wide || visibility.doorway(room, other, at, grid.places[j as usize].at) == Some(door) && !barred.contains(&(from, grid.key(j)))
                        && grid.portal_fit(world, map, team.then_some(visibility), i, j).is_some()
                };
                for dx in -2..=2 {
                    for dz in -2..=2 {
                        // A far crossing down a drop too high to step is one a climb may come back from, or `one_way` bars it
                        let Some(j) = place(&mut grid, other, (cx + dx, cz + dz), at[1] - 2.0 * STEP, at[1] + STEP, &kept) else { continue };
                        if visibility.doorway(room, other, at, grid.places[j as usize].at) == Some(door) {
                            // The portal test takes the leg as a line, which can graze a doorway's
                            // frame or cross a sill too high to step over: a body has to fit the
                            // whole leg, through glass or not
                            if let Some(panes) = grid.portal_fit(world, map, team.then_some(visibility), i, j) {
                                next.push((j, Some(door as u32), panes));
                                if wide {
                                    far.push((i, j));
                                }
                            }
                        }
                    }
                }
                // A closed-in room a ledge above its doorway, as the back of a trailer over a
                // yard: the squad climbs in, so its places are found from the ground below
                if !squad { continue }
                for dx in -2..=2 {
                    for dz in -2..=2 {
                        let climbs = |grid: &Grid, j: u32| {
                            let to = grid.places[j as usize].at;
                            to[1] - at[1] > STEP && visibility.doorway(room, other, at, to) == Some(door) && !(wide && barred.contains(&(from, grid.key(j))))
                                && grid.way_up(world, sht, at, j, by_strip).is_some()
                        };
                        let Some(j) = place(&mut grid, other, (cx + dx, cz + dz), at[1] + STEP, at[1] + crate::ledge::MOST - crate::ledge::DROP, &climbs) else { continue };
                        next.push((j, Some(door as u32), Vec::new()));
                        downs.push((j, i, door as u32));
                    }
                }
            }
            // Up or down a ladder, from a place at its foot or beside its top to the place at the
            // other end. The way's cost is the time the climb takes, as a walk's length.
            for (k, l) in ladders.iter().enumerate() {
                // A wall strip is crossed only where a ladder line of the level's list meets it, or where the squad has no other way
                if !l.linked {
                    continue;
                }
                let (foot, land) = (l.exit(End::Bottom, 0.0), l.exit(End::Top, 0.0));
                for (this, other, up) in [(foot, land, true), (land, foot, false)] {
                    let (_, off) = l.offsets(at);
                    let on_its_side = if up { off > 10.0 } else { off < -10.0 };
                    let near = ((at[0] - this[0]).powi(2) + (at[2] - this[2]).powi(2)).sqrt() <= 1.5 * CELL && (at[1] - this[1]).abs() <= STEP;
                    if !(on_its_side && near) {
                        continue;
                    }
                    let (cx, cz) = column(other[0], other[2]);
                    let target = world.floor_rooms(other).into_iter().find_map(|r| {
                        (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (cx + dx, cz + dz))).find_map(|c| place(&mut grid, r, c, other[1] - STEP, other[1] + STEP, &|_, _| true))
                    });
                    if let Some(j) = target {
                        next.push((j, Some(LADDER_TAG | ((k as u32) << 1) | up as u32), Vec::new()));
                    }
                }
            }
            let begin = grid.edges.len() as u32;
            for (j, door, extra) in next {
                let to = grid.places[j as usize].at;
                let by_ladder = door.is_some_and(|d| ladder_of(d).is_some());
                let mut panes = if by_ladder { Vec::new() } else { world.panes_on_leg(at, to) };
                panes.extend(extra);
                panes.sort_unstable();
                panes.dedup();
                if !panes.is_empty() { grid.pane_edges.insert((i, j), panes); }
                let climbed = squad && to[1] - at[1] > STEP && !(by_strip && grid.way_up(world, sht, at, j, by_strip) == Some(false));
                let d = if by_ladder { (to[1] - at[1]).abs() * LADDER_COST + LADDER_MOUNT } else if climbed { dist(at, to) + LEDGE_COST } else { dist(at, to) };
                grid.edges.push(Edge { node: j, cost: d, door: door.unwrap_or(u32::MAX) });
                todo.push(j);
            }
            grid.links[i as usize] = (begin, grid.edges.len() as u32);
        }
        if climb_ledges {
            grid.add_ledge_ways(world, &index, sht, &downs, by_strip);
        }
        grid.join();
        grid.places.shrink_to_fit();
        grid.links.shrink_to_fit();
        grid.edges.shrink_to_fit();
        grid.pane_edges.shrink_to_fit();
        grid.room_sets.shrink_to_fit();
        for column in grid.columns.values_mut() { column.shrink_to_fit(); }
        (grid, far, cut)
    }

    /// The ways over a ledge from a place to one of the places already there, beside it in its room
    /// and more than a step and no more than 175 higher or lower, where the walk sweep on the
    /// level's `.sht` (`sweep::sweep`) finds the way not blocked; up and down alike, as the sweep
    /// has no direction. A way up is one the body can climb or walk (`way_up`; `by_strip` says which
    /// rule tells them apart). Without the `.sht` only climbs are made, and none down. A way down is walked
    /// off, a step across a corner only where a body fits halfway, as on a walk. No place is made
    /// for a ledge's top or foot that nothing else reaches, so the places the grid holds, and what a
    /// search sweeps, are as without ledges.
    fn add_ledge_ways(&mut self, world: &CollisionWorld, index: &HashMap<(u32, i32, i32, i32), u32>, sht: Option<&crate::sht::Sht>, downs: &[(u32, u32, u32)], by_strip: bool) {
        use crate::sim::sweep;
        let mut more: Vec<Vec<Edge>> = (0..self.places.len()).map(|_| Vec::new()).collect();
        for (i, p) in self.places.iter().enumerate() {
            let at = p.at;
            let (cx, cz) = column(at[0], at[2]);
            for (dx, dz) in [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)] {
                let (x, z) = (((cx + dx) as f32 + 0.5) * CELL, ((cz + dz) as f32 + 0.5) * CELL);
                for y in world.floors_in(p.room, x, z) {
                    let rise = y - at[1];
                    if rise.abs() <= STEP || rise.abs() > sweep::LEDGE {
                        continue;
                    }
                    let Some(&j) = index.get(&(p.room, cx + dx, cz + dz, (y / 10.0).round() as i32)) else { continue };
                    let to = self.places[j as usize].at;
                    // Swept from the area under the place; a place over no area of the file has no
                    // way over a ledge
                    let passes = sht.map(|sht| sht.area_of(at).is_some_and(|area| sweep::sweep_from(sht, Some(area), at, to, sweep::RADIUS) != sweep::Sweep::Blocked));
                    if rise > 0.0 {
                        if y > at[1] + crate::ledge::MOST - crate::ledge::DROP {
                            continue;
                        }
                        if let Some(climb) = self.way_up(world, sht, at, j, by_strip) {
                            let cost = dist(at, to) + if climb { LEDGE_COST } else { 0.0 };
                            more[i].push(Edge { node: j, cost, door: u32::MAX });
                        }
                    } else if passes == Some(true) {
                        let half = Player::new([0, 1, 2].map(|k| (at[k] + to[k]) / 2.0));
                        let fits = dx == 0 || dz == 0 || self.room_sets[p.walls as usize].iter().all(|&r| world.structural_clearance_in(&half, r) >= 0.0);
                        if fits && floor_along(world, at, to, self.seams) {
                            more[i].push(Edge { node: j, cost: dist(at, to), door: u32::MAX });
                        }
                    }
                }
            }
        }
        for &(from, to, door) in downs {
            more[from as usize].push(Edge { node: to, cost: dist(self.places[from as usize].at, self.places[to as usize].at), door });
        }
        let old = std::mem::take(&mut self.edges);
        for (i, extra) in more.into_iter().enumerate() {
            let (begin, end) = self.links[i];
            let from = self.edges.len() as u32;
            self.edges.extend(old[begin as usize..end as usize].iter().map(|e| Edge { node: e.node, cost: e.cost, door: e.door }));
            self.edges.extend(extra);
            self.links[i] = (from, self.edges.len() as u32);
        }
    }

    /// Whether a body at `at` can climb to place `j`: the top is a ledge to climb by its height
    /// over the feet, and a body fits at the top and halfway to it
    fn ledge_reaches(&self, world: &CollisionWorld, at: V3, j: u32) -> bool {
        let to = self.places[j as usize].at;
        let h = to[1] - (at[1] - crate::ledge::DROP);
        let halfway = Player::new([(at[0] + to[0]) / 2.0, to[1], (at[2] + to[2]) / 2.0]);
        crate::ledge::Band::of(h, true).is_some()
            && self.room_sets[self.places[j as usize].walls as usize].iter()
                .all(|&r| world.structural_clearance_in(&halfway, r) >= 0.0 && world.structural_clearance_in(&Player::new(to), r) >= 0.0)
    }

    /// The way up from a place at `at` to place `j`, more than a step higher: a climb (true), a walk (false) or none.
    /// Where the walk sweep on the level's `.sht` is blocked there is none. By the strips' rule (`by_strip`) it is a climb
    /// only where the sweep finds a ledge, as a man presses nowhere else; with nothing in the way a body walks up it, or
    /// there is no way. A climb is to a ledge by its height over the feet, with room for a body (`ledge_reaches`)
    fn way_up(&self, world: &CollisionWorld, sht: Option<&crate::sht::Sht>, at: V3, j: u32, by_strip: bool) -> Option<bool> {
        use crate::sim::sweep::{self, Sweep};
        let to = self.places[j as usize].at;
        let swept = sht.map(|sht| sht.area_of(at).map_or(Sweep::Blocked, |area| sweep::sweep_from(sht, Some(area), at, to, sweep::RADIUS)));
        match swept {
            Some(Sweep::Blocked) => None,
            Some(Sweep::Clear) if by_strip => arrives(world, sht, at, to).then_some(false),
            _ => self.ledge_reaches(world, at, j).then_some(true),
        }
    }

    fn portal_fit(&self, world: &CollisionWorld, map: &dyn Level, team: Option<&Visibility>, a: u32, b: u32) -> Option<Vec<u32>> {
        let (a, b) = (&self.places[a as usize], &self.places[b as usize]);
        let mut rooms = self.room_sets[a.walls as usize].clone();
        for &r in &self.room_sets[b.walls as usize] {
            if !rooms.contains(&r) { rooms.push(r); }
        }
        let steps = (dist(a.at, b.at) / FIT_EVERY).ceil().max(1.0) as usize;
        let mut height = a.at[1];
        let mut previous = a.at;
        let mut panes = Vec::new();
        let fits = (0..=steps).all(|i| {
            let mut at = [0, 1, 2].map(|k| a.at[k] + (b.at[k] - a.at[k]) * i as f32 / steps as f32);
            let mut walls = rooms.clone();
            for r in held_by(map, at) {
                if !walls.contains(&r) && team.is_none_or(|v| v.walls_count(a.room, r) || v.walls_count(b.room, r)) { walls.push(r); }
            }
            let floor = walls.iter().filter_map(|&r| floor_within(world, r, (at[0], at[2]), (height - 2.0 * STEP, height + STEP), self.seams))
                .max_by(f32::total_cmp);
            let Some(y) = floor else { return false };
            height = y;
            // Stay above the lower floor while crossing a drop. Snapping down at the edge puts
            // the body's lower sphere into the face of the ledge it is leaving.
            at[1] = at[1].max(y);
            panes.extend(world.panes_on_leg(previous, at));
            previous = at;
            walls.iter().all(|&r| world.structural_clearance_in(&Player::new(at), r) >= -0.5)
                && head_room(world, &walls, at)
        }) && (height - b.at[1]).abs() <= STEP;
        panes.sort_unstable();
        panes.dedup();
        fits.then_some(panes)
    }

    fn edge_clear(&self, world: &CollisionWorld, i: u32, j: u32, leaves: &[usize]) -> bool {
        self.pane_edges.get(&(i, j)).is_none_or(|panes| panes.iter().all(|&p| world.pane_broken(p)))
            && leaves.iter().all(|&d| world.door_path_clear(self.places[i as usize].at, self.places[j as usize].at, d))
    }

    fn neighbors(&self, i: usize) -> impl Iterator<Item = (u32, f32, Option<u32>)> + '_ {
        let (begin, end) = self.links[i];
        self.edges[begin as usize..end as usize].iter().map(|e| (e.node, e.cost, (e.door != u32::MAX).then_some(e.door)))
    }

    /// Which places are joined to which, through doorways shut or open, so a way to somewhere
    /// nothing joins is found to be none at once
    fn join(&mut self) {
        let mut parent: Vec<u32> = (0..self.places.len() as u32).collect();
        fn root(parent: &mut [u32], mut i: u32) -> u32 {
            while parent[i as usize] != i {
                parent[i as usize] = parent[parent[i as usize] as usize];
                i = parent[i as usize];
            }
            i
        }
        for i in 0..self.links.len() {
            for (j, _, _) in self.neighbors(i) {
                let (a, b) = (root(&mut parent, i as u32), root(&mut parent, j));
                parent[a as usize] = b;
            }
        }
        self.group = (0..self.places.len() as u32).map(|i| root(&mut parent, i)).collect();
    }

    /// The places within `reach` of `at` across the floor and `band` of its height
    pub fn within(&self, at: V3, reach: f32, band: f32) -> impl Iterator<Item = u32> + '_ {
        let ((x0, z0), (x1, z1)) = (column(at[0] - reach, at[2] - reach), column(at[0] + reach, at[2] + reach));
        (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| (x, z)))
            .flat_map(move |c| self.columns.get(&c).map(Vec::as_slice).unwrap_or_default().iter().copied())
            .filter(move |&i| {
                let p = self.places[i as usize].at;
                (p[0] - at[0]).powi(2) + (p[2] - at[2]).powi(2) <= reach * reach && (p[1] - at[1]).abs() <= band
            })
    }

    pub fn len(&self) -> usize {
        self.places.len()
    }

    /// The room whose floor place `i` is on
    pub fn room_of(&self, i: u32) -> u32 {
        self.places[i as usize].room
    }

    /// Every room that holds place `i`, whose walls a body there keeps clear of
    pub fn walls_of(&self, i: u32) -> &[u32] {
        &self.room_sets[self.places[i as usize].walls as usize]
    }

    /// The places joined to place `i`, through doorways shut or open, share its group
    pub fn group_of(&self, i: u32) -> u32 {
        self.group[i as usize]
    }

    /// The edges out of place `i`: where each goes, its cost, and its doorway portal or ladder tag
    pub fn links_of(&self, i: u32) -> impl Iterator<Item = (u32, f32, Option<u32>)> + '_ {
        self.neighbors(i as usize)
    }

    /// The panes of glass on the edge from place `i` to `j`, which stay shut until they break
    pub fn panes_of(&self, i: u32, j: u32) -> &[u32] {
        self.pane_edges.get(&(i, j)).map(Vec::as_slice).unwrap_or_default()
    }

    /// The column across the floor that place `i` stands in
    pub fn column_of(&self, i: u32) -> (i32, i32) {
        let at = self.places[i as usize].at;
        column(at[0], at[2])
    }

    /// The places in `column`, on any floor and in any room
    pub fn places_in(&self, column: (i32, i32)) -> &[u32] {
        self.columns.get(&column).map(Vec::as_slice).unwrap_or_default()
    }

    /// FNV-1a over the places (where, their room and the rooms whose walls they keep clear of),
    /// each place's edges (where to, cost, doorway or ladder tag) and the panes on the edges, in
    /// order: what the maps built over the grid are a function of
    pub fn fingerprint(&self) -> u64 {
        let mut out: Vec<u8> = Vec::with_capacity(self.places.len() * 24 + self.edges.len() * 12);
        let mut put = |b: &[u8]| out.extend_from_slice(b);
        if self.floors {
            put(b"floors");
        }
        put(&(self.room_sets.len() as u32).to_le_bytes());
        for set in &self.room_sets {
            put(&(set.len() as u32).to_le_bytes());
            for r in set {
                put(&r.to_le_bytes());
            }
        }
        put(&(self.places.len() as u32).to_le_bytes());
        for (i, p) in self.places.iter().enumerate() {
            for v in p.at {
                put(&v.to_bits().to_le_bytes());
            }
            put(&p.room.to_le_bytes());
            put(&p.walls.to_le_bytes());
            let (begin, end) = self.links[i];
            put(&(end - begin).to_le_bytes());
            for e in &self.edges[begin as usize..end as usize] {
                put(&e.node.to_le_bytes());
                put(&e.cost.to_bits().to_le_bytes());
                put(&e.door.to_le_bytes());
            }
        }
        let mut panes: Vec<(&(u32, u32), &Vec<u32>)> = self.pane_edges.iter().collect();
        panes.sort_unstable_by_key(|(k, _)| **k);
        put(&(panes.len() as u32).to_le_bytes());
        for ((i, j), list) in panes {
            put(&i.to_le_bytes());
            put(&j.to_le_bytes());
            put(&(list.len() as u32).to_le_bytes());
            for p in list {
                put(&p.to_le_bytes());
            }
        }
        crate::buildid::fnv(&[&out])
    }

    /// Whether a body fits all along the straight leg from `a` to `b`: every `FIT_EVERY` units
    /// along it, there is a place of some room in the column below within `STEP` of the leg's
    /// height, and a body standing there on each such place's floor is clear of that place's
    /// walls with head room. The check a way's walk makes (`walkable` with the world), without
    /// a way's list of rooms. The leg is sampled at the same points whichever way it is asked
    /// (`leg_samples`), so the answer is the same both ways.
    pub fn leg_fits(&self, world: &CollisionWorld, a: V3, b: V3) -> bool {
        leg_samples(a, b).all(|at| self.point_fits(world, at)) && self.floor_under_leg(world, a, b) && !self.strip_on_leg(a, b)
    }

    /// Whether a body fits along parts `parts` of the straight leg from `a` to `b`, out of its
    /// `leg_parts`: part 0 is that the leg is clear of glass (`pane_path_clear`), part k the
    /// k-th of its points (`leg_samples`), checked as `leg_fits` checks it. The leg fits and is
    /// clear of glass when every part is, so the answer is the same asked a part at a time or
    /// whole, and a long leg can be checked over several slices of counted work.
    pub fn leg_part_fits(&self, world: &CollisionWorld, a: V3, b: V3, parts: std::ops::Range<u32>) -> bool {
        let (first, last, n) = leg_order(a, b);
        parts.into_iter().all(|k| {
            if k == 0 {
                body_checked();
                world.pane_path_clear(a, b) && self.floor_under_leg(world, a, b) && !self.strip_on_leg(a, b)
            } else {
                self.point_fits(world, leg_point(first, last, n, k as usize))
            }
        })
    }

    /// Whether a body fits at the point `at` of a leg (see `leg_fits`): one body check
    fn point_fits(&self, world: &CollisionWorld, at: V3) -> bool {
        body_checked();
        let mut any = false;
        // (Places of rooms that overlap share a floor and the walls they keep clear of: each
        // such body is made sure of once)
        let mut seen: Vec<(u32, u32)> = Vec::new();
        self.places_in(column(at[0], at[2])).iter().map(|&i| &self.places[i as usize])
            .filter(|s| (s.at[1] - at[1]).abs() <= STEP)
            .all(|s| {
                any = true;
                if seen.contains(&(s.walls, s.at[1].to_bits())) {
                    return true;
                }
                seen.push((s.walls, s.at[1].to_bits()));
                let feet = [at[0], s.at[1], at[2]];
                let walls = &self.room_sets[s.walls as usize];
                walls.iter().all(|&r| world.wall_clearance_in(&Player::new(feet), r) >= 0.0) && head_room(world, walls, feet)
            }) && any
    }

    /// On the squad's own grid, whether a wall strip stands across the straight leg, walked either way
    fn strip_on_leg(&self, a: V3, b: V3) -> bool {
        let strips = self.strips.as_deref();
        strip_across(strips, a, b) || strip_across(strips, b, a)
    }

    /// On the squad's grid, whether the straight leg from `a` to `b` has a floor under it all
    /// the way, looked for every `FLOOR_EVERY` (a gap at a ledge's lip can be narrower than the
    /// body checks are apart); always on other grids
    fn floor_under_leg(&self, world: &CollisionWorld, a: V3, b: V3) -> bool {
        if !self.floors {
            return true;
        }
        let n = ((b[0] - a[0]).hypot(b[2] - a[2]) / FLOOR_EVERY).ceil().max(1.0) as usize;
        (1..n).all(|k| {
            let f = k as f32 / n as f32;
            ground_under(world, a[0] + (b[0] - a[0]) * f, a[2] + (b[2] - a[2]) * f, a[1].max(b[1]) + FLOOR_PROBE, self.seams)
        })
    }

    /// For tests: where along a leg `leg_fits` refuses, and why
    #[cfg(test)]
    pub(crate) fn leg_misfit(&self, world: &CollisionWorld, a: V3, b: V3) -> String {
        let n = leg_samples(a, b).len() + 1;
        for (k, at) in (1..n).zip(leg_samples(a, b)) {
            let under: Vec<&Place> = self.places_in(column(at[0], at[2])).iter().map(|&i| &self.places[i as usize])
                .filter(|s| (s.at[1] - at[1]).abs() <= STEP).collect();
            if under.is_empty() {
                let column: Vec<(f32, u32)> = self.places_in(column(at[0], at[2])).iter().map(|&i| (self.places[i as usize].at[1], self.places[i as usize].room)).collect();
                return format!("sample {k}/{n} at {at:?}: no place under, the column has {column:?}");
            }
            for s in under {
                let feet = [at[0], s.at[1], at[2]];
                let walls = &self.room_sets[s.walls as usize];
                let clear: Vec<(u32, f32)> = walls.iter().map(|&r| (r, world.wall_clearance_in(&Player::new(feet), r))).collect();
                if clear.iter().any(|c| c.1 < 0.0) || !head_room(world, walls, feet) {
                    return format!("sample {k}/{n} at {at:?}: place {:?} of room {} walls {clear:?} head_room={}", s.at, s.room, head_room(world, walls, feet));
                }
            }
        }
        "fits".into()
    }

    /// The place feet at `feet` (in `rooms`) step onto, as a way's start or end does
    pub(crate) fn attach_place(&self, world: &CollisionWorld, feet: V3, rooms: &[u32]) -> Option<u32> {
        self.attach(world, feet, rooms, &[])
    }

    /// `attach_place` worked a body check at a time (`attach_step`): the places to try are
    /// found now, nearest first (a look through the columns round the feet, not counted)
    pub(crate) fn attaching(&self, feet: V3, rooms: Vec<u32>) -> Attaching {
        Attaching { tries: self.candidates(feet, &rooms), feet, rooms, next: 0, part: 0 }
    }

    /// Work on the attach `a`, no more than `budget` body checks (taken out of it): once it is
    /// done, the place `attach_place` gives for the same feet and rooms (none if none)
    pub(crate) fn attach_step(&self, world: &CollisionWorld, a: &mut Attaching, budget: &mut u32) -> Option<Option<u32>> {
        while let Some(&node) = a.tries.get(a.next) {
            let total = self.attach_parts(a.feet, node);
            let take = (total - a.part).min(*budget);
            if take == 0 {
                return None;
            }
            *budget -= take;
            if self.attach_part_fits(world, a.feet, node, &a.rooms, a.part..a.part + take) {
                a.part += take;
                if a.part == total {
                    return Some(Some(node));
                }
            } else {
                a.next += 1;
                a.part = 0;
            }
        }
        Some(None)
    }

    /// The body checks attaching feet at `feet` to place `node` takes: the line to it clear of
    /// glass, then each point of `attachment`
    fn attach_parts(&self, feet: V3, node: u32) -> u32 {
        2 + attachment_steps(feet, self.places[node as usize].at) as u32
    }

    /// Whether parts `parts` of attaching feet at `feet` (in `rooms`) to place `node` pass, out
    /// of its `attach_parts`: part 0 the glass (`clear_leg`), part k the point k - 1 of
    /// `attachment`. The feet attach there when every part passes.
    fn attach_part_fits(&self, world: &CollisionWorld, feet: V3, node: u32, rooms: &[u32], parts: std::ops::Range<u32>) -> bool {
        let points = parts.start.max(1) as usize - 1..parts.end.max(1) as usize - 1;
        (parts.start > 0 || {
            body_checked();
            clear_leg(world, feet, self.places[node as usize].at, &[])
        }) && self.attachment_points(world, feet, node, rooms, points)
    }

    /// A grid made by hand, for tests: places on their floors, each room's walls its own, and
    /// edges `(from, to, portal or tag)` costing their length
    #[cfg(test)]
    pub(crate) fn from_parts(places: &[(V3, u32)], links: &[(u32, u32, Option<u32>)]) -> Grid {
        let mut grid = Grid { places: Vec::new(), links: Vec::new(), edges: Vec::new(), room_sets: Vec::new(), columns: HashMap::new(), group: Vec::new(), pane_edges: HashMap::new(), floors: false, seams: false, strips: None };
        for (i, &(at, room)) in places.iter().enumerate() {
            let walls = match grid.room_sets.iter().position(|r| r == &[room]) {
                Some(k) => k as u32,
                None => { grid.room_sets.push(vec![room]); grid.room_sets.len() as u32 - 1 }
            };
            grid.places.push(Place { at, room, walls });
            grid.columns.entry(column(at[0], at[2])).or_default().push(i as u32);
        }
        for i in 0..places.len() as u32 {
            let begin = grid.edges.len() as u32;
            for &(_, j, door) in links.iter().filter(|l| l.0 == i) {
                let cost = dist(places[i as usize].0, places[j as usize].0);
                grid.edges.push(Edge { node: j, cost, door: door.unwrap_or(u32::MAX) });
            }
            grid.links.push((begin, grid.edges.len() as u32));
        }
        grid.join();
        grid
    }

    /// For tests: the cost of the edge from place `i` to `j` of a grid made by hand
    #[cfg(test)]
    pub(crate) fn set_cost(&mut self, i: u32, j: u32, cost: f32) {
        let (begin, end) = self.links[i as usize];
        for e in &mut self.edges[begin as usize..end as usize] {
            if e.node == j {
                e.cost = cost;
            }
        }
    }

    /// For tests: the panes of glass on the edge from place `i` to `j` of a grid made by hand
    #[cfg(test)]
    pub(crate) fn set_panes(&mut self, i: u32, j: u32, panes: Vec<u32>) {
        self.pane_edges.insert((i, j), panes);
    }

    pub fn points(&self) -> impl Iterator<Item = (u32, V3, u32)> + '_ {
        self.places.iter().enumerate().map(|(i, p)| (i as u32, p.at, p.room))
    }

    /// Whether a climb up a ledge (`way_up`: higher than a step, at `LEDGE_COST`) leaves from a
    /// place at the feet: in their column or one beside it, at their height within a step. On
    /// stairs, a ramp or a bank every way up is a walk.
    pub fn ledge_way_near(&self, feet: V3) -> bool {
        let (cx, cz) = column(feet[0], feet[2]);
        (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (cx + dx, cz + dz)))
            .filter_map(|c| self.columns.get(&c))
            .flatten()
            .filter(|&&i| (self.places[i as usize].at[1] - feet[1]).abs() <= STEP)
            .any(|&i| self.neighbors(i as usize).any(|(j, cost, door)| cost >= LEDGE_COST && door.and_then(ladder_of).is_none()
                && self.places[j as usize].at[1] > self.places[i as usize].at[1] + STEP))
    }

    pub fn transitions(&self) -> impl Iterator<Item = (V3, V3, Option<u32>)> + '_ {
        (0..self.links.len()).flat_map(move |i| self.neighbors(i).map(move |(j, _, p)| (self.places[i].at, self.places[j as usize].at, p)))
    }

    pub fn locate(&self, feet: V3, rooms: &[u32]) -> Option<u32> {
        self.nearest(feet, rooms)
    }

    /// Convert an above-floor sound or plan point to a walking destination in its rooms.
    pub fn floor(world: &CollisionWorld, at: V3, rooms: &[u32]) -> Option<V3> {
        rooms.iter().copied().chain(world.floor_rooms(at)).chain(world.floor_rooms([at[0], at[1] - STEP, at[2]])).flat_map(|r| world.floors_in(r, at[0], at[2]))
            .filter(|&y| y <= at[1] + STEP).max_by(f32::total_cmp)
            .map(|y| [at[0], y, at[2]])
    }

    /// Directed walking distances from a start, with an extra cost for shut doors.
    pub fn distances(&self, world: &CollisionWorld, feet: V3, rooms: &[u32], shut: &[bool]) -> Vec<f32> {
        self.routes(world, feet, rooms, shut).map(|p| p.cost).unwrap_or_else(|_| vec![f32::INFINITY; self.len()])
    }

    pub fn routes(&self, world: &CollisionWorld, feet: V3, rooms: &[u32], shut: &[bool]) -> Result<Paths, PathError> {
        self.routes_past_doors(world, feet, rooms, shut, &[])
    }

    pub fn routes_past_doors(&self, world: &CollisionWorld, feet: V3, rooms: &[u32], shut: &[bool], leaves: &[usize]) -> Result<Paths, PathError> {
        let a = self.attach(world, feet, rooms, leaves).ok_or(PathError::Start)?;
        let mut paths = self.flood_where(a, shut, |i, j| self.edge_clear(world, i, j, leaves));
        paths.leaves = leaves.to_vec();
        Ok(paths)
    }

    fn flood_where(&self, a: u32, shut: &[bool], clear: impl Fn(u32, u32) -> bool) -> Paths {
        let mut cost = vec![f32::INFINITY; self.len()];
        let mut came = vec![(u32::MAX, None); self.len()];
        let mut open = BinaryHeap::from([(Reverse(Key(0.0)), a)]);
        cost[a as usize] = 0.0;
        while let Some((Reverse(Key(here)), i)) = open.pop() {
            if here > cost[i as usize] { continue; }
            for (j, d, door) in self.neighbors(i as usize) {
                if !clear(i, j) { continue; }
                let c = here + d + if door.is_some_and(|p| shut.get(p as usize).copied().unwrap_or(false)) { SHUT_DOOR } else { 0.0 };
                if c < cost[j as usize] {
                    cost[j as usize] = c;
                    came[j as usize] = (i, door);
                    open.push((Reverse(Key(c)), j));
                }
            }
        }
        Paths { cost, came, leaves: Vec::new() }
    }

    pub fn path_from_tree(&self, world: &CollisionWorld, paths: &Paths, to: V3, rooms: &[u32]) -> Result<Vec<(V3, Option<u32>)>, PathError> {
        let b = self.attach(world, to, rooms, &paths.leaves).ok_or(PathError::Goal)?;
        if !paths.cost[b as usize].is_finite() { return Err(PathError::Disconnected); }
        self.way_back(world, &paths.came, b, to, &paths.leaves).ok_or(PathError::Disconnected)
    }

    /// Whether a way leads from `from` (in rooms `start`) to `to` (in rooms `end`) that crosses none
    /// of the doorway portals `barred`, from the place `from` attaches to or else the one nearest it
    pub fn reaches_past(&self, world: &CollisionWorld, from: V3, start: &[u32], to: V3, end: &[u32], barred: &[u32]) -> bool {
        // From the place the feet attach to, or else the nearest (a stuck body may attach to none)
        let a = self.attach(world, from, start, &[]).or_else(|| self.nearest(from, start));
        let (Some(a), Some(b)) = (a, self.attach(world, to, end, &[])) else { return false };
        self.group[a as usize] == self.group[b as usize] && self.reaches_between(world, a, b, barred)
    }

    /// Whether place `b` is reached from place `a` crossing none of the doorway portals `barred`
    fn reaches_between(&self, world: &CollisionWorld, a: u32, b: u32, barred: &[u32]) -> bool {
        let open = |i: u32, j: u32| self.neighbors(i as usize).filter(|e| e.0 == j).any(|(_, _, tag)| tag.is_none_or(|t| !barred.contains(&t)));
        self.flood_where(a, &[], |i, j| open(i, j) && self.edge_clear(world, i, j, &[])).cost[b as usize].is_finite()
    }

    /// Whether `from` (in rooms `start`) and `to` (in rooms `end`) are joined on the grid, but only
    /// by ways crossing one of the doorway portals `barred`. Places on parts the grid does not join
    /// are not "only past" anything.
    pub fn only_past(&self, world: &CollisionWorld, from: V3, start: &[u32], to: V3, end: &[u32], barred: &[u32]) -> bool {
        let (Some(a), Some(b)) = (self.attach(world, from, start, &[]).or_else(|| self.nearest(from, start)), self.attach(world, to, end, &[])) else { return false };
        self.group[a as usize] == self.group[b as usize] && !self.reaches_between(world, a, b, barred)
    }

    pub fn attached(&self, world: &CollisionWorld, feet: V3, rooms: &[u32]) -> bool {
        self.attach(world, feet, rooms, &[]).is_some()
    }

    fn attach(&self, world: &CollisionWorld, feet: V3, rooms: &[u32], leaves: &[usize]) -> Option<u32> {
        self.nearest_where(feet, rooms, |i| clear_leg(world, feet, self.places[i as usize].at, leaves) && self.attachment(world, feet, i, rooms))
    }

    /// An investigation may end beside a wall sound, on a nearby valid point of the same floor.
    pub fn investigate(&self, world: &CollisionWorld, from: V3, start: &[u32], sound: V3, rooms: &[u32], shut: &[bool]) -> Option<Vec<(V3, Option<u32>)>> {
        let floor = Self::floor(world, sound, rooms)?;
        let there = world.floor_rooms(floor);
        if let Some(path) = self.path(world, from, start, floor, &there, shut) { return Some(path); }
        let node = self.nearest(floor, &there)?;
        let goal = &self.places[node as usize];
        if !there.contains(&goal.room) { return None; }
        self.path(world, from, start, goal.at, &there, shut)
    }

    pub fn estimated_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.places.capacity() * std::mem::size_of::<Place>()
            + self.room_sets.capacity() * std::mem::size_of::<Vec<u32>>()
            + self.room_sets.iter().map(|r| r.capacity() * 4).sum::<usize>()
            + self.links.capacity() * std::mem::size_of::<(u32, u32)>()
            + self.edges.capacity() * std::mem::size_of::<Edge>()
            + self.columns.capacity() * (std::mem::size_of::<((i32, i32), Vec<u32>)>() + 1)
            + self.columns.values().map(|c| c.capacity() * 4).sum::<usize>() + self.group.capacity() * 4
            + self.pane_edges.capacity() * (std::mem::size_of::<((u32, u32), Vec<u32>)>() + 1)
            + self.pane_edges.values().map(|p| p.capacity() * 4).sum::<usize>()
    }

    #[cfg(test)]
    pub fn profile(&self) {
        let mut rooms = std::collections::BTreeMap::new();
        let mut heights = std::collections::BTreeMap::new();
        let mut components = std::collections::BTreeMap::new();
        for (i, p) in self.places.iter().enumerate() {
            *rooms.entry(p.room).or_insert(0usize) += 1;
            *heights.entry((p.at[1] / 500.0).floor() as i32 * 500).or_insert(0usize) += 1;
            *components.entry(self.group[i]).or_insert(0usize) += 1;
        }
        println!("rooms={rooms:?}\nheights={heights:?}\ncomponents={components:?}");
        println!("places={} links={} columns={} room_sets={} bytes={}", self.places.len(), self.edges.len(), self.columns.len(), self.room_sets.len(), self.estimated_bytes());
        println!("place allocation={} room allocation={} link allocation={}", self.places.capacity() * std::mem::size_of::<Place>(), self.room_sets.iter().map(|r| r.capacity() * 4).sum::<usize>(), self.links.capacity() * 8 + self.edges.capacity() * std::mem::size_of::<Edge>());
    }

    /// Where its places are, in their order
    #[cfg(test)]
    pub fn places_at(&self) -> Vec<V3> {
        self.places.iter().map(|p| p.at).collect()
    }

    /// The place nearest the feet at `at`, among the rooms `rooms` if any of
    /// them has one near, else in any: the first of `candidates`, found without making the list
    fn nearest(&self, at: V3, rooms: &[u32]) -> Option<u32> {
        self.about(at).map(|i| {
            let p = &self.places[i as usize];
            (!rooms.contains(&p.room), dist(p.at, at), i)
        }).min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))).map(|p| p.2)
    }

    /// The places within a step's height near the feet at `at`, as the columns about have them
    fn about(&self, at: V3) -> impl Iterator<Item = u32> + '_ {
        let (cx, cz) = column(at[0], at[2]);
        (-3..=3).flat_map(move |dx| (-3..=3).map(move |dz| (cx + dx, cz + dz)))
            .flat_map(|c| self.columns.get(&c).map(Vec::as_slice).unwrap_or_default().iter().copied())
            .filter(move |&i| (self.places[i as usize].at[1] - at[1]).abs() <= STEP)
    }

    fn nearest_where(&self, at: V3, rooms: &[u32], accept: impl Fn(u32) -> bool) -> Option<u32> {
        self.candidates(at, rooms).into_iter().find(|&i| accept(i))
    }

    /// The places within a step's height near the feet at `at` to try them on, nearest first:
    /// those of `rooms` before the others, `ATTACH_CANDIDATES` at most
    fn candidates(&self, at: V3, rooms: &[u32]) -> Vec<u32> {
        #[cfg(test)]
        PLACES_SORTED.with(|n| n.set(n.get() + 1));
        let mut candidates: Vec<_> = self.about(at).map(|i| {
            let p = &self.places[i as usize];
            (!rooms.contains(&p.room), dist(p.at, at), i)
        }).collect();
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        candidates.into_iter().take(ATTACH_CANDIDATES).map(|p| p.2).collect()
    }

    /// A way to walk from `from` (in the rooms `start`) to `to` (in `end`): the places to make
    /// for in turn, as few as a straight walk between them allows, `to` last, each with the
    /// doorway (a portal) its leg goes through, if it does. A way stops before each doorway,
    /// to open its door if it is shut; a door `shut` costs a little more walk than an open
    /// way, which it takes when it is not much longer. None when the grid has nowhere near
    /// either, or nothing joins them.
    pub fn path(&self, world: &CollisionWorld, from: V3, start: &[u32], to: V3, end: &[u32], shut: &[bool]) -> Option<Vec<(V3, Option<u32>)>> {
        self.path_past_doors(world, from, start, to, end, shut, &[]).ok()
    }

    /// Route around observed open leaves. Other doors remain optimistic opening opportunities.
    pub fn path_past_doors(&self, world: &CollisionWorld, from: V3, start: &[u32], to: V3, end: &[u32], shut: &[bool], leaves: &[usize]) -> Result<Vec<(V3, Option<u32>)>, PathError> {
        let a = self.attach(world, from, start, leaves).ok_or(PathError::Start)?;
        let b = self.attach(world, to, end, leaves).ok_or(PathError::Goal)?;
        if self.group[a as usize] != self.group[b as usize] {
            return Err(PathError::Disconnected);
        }
        let goal = self.places[b as usize].at;
        // A* across the places
        let mut came = vec![(u32::MAX, None); self.places.len()];
        let mut cost = vec![f32::INFINITY; self.places.len()];
        cost[a as usize] = 0.0;
        let mut open = BinaryHeap::from([(Reverse(Key(dist(self.places[a as usize].at, goal))), Key(0.0), a)]);
        while let Some((_, Key(here), i)) = open.pop() {
            if i == b {
                break;
            }
            // Already reached a shorter way
            if here > cost[i as usize] {
                continue;
            }
            for (j, d, door) in self.neighbors(i as usize) {
                if !self.edge_clear(world, i, j, leaves) { continue; }
                let opening = door.is_some_and(|p| shut.get(p as usize).copied().unwrap_or(false));
                let c = here + d + if opening { SHUT_DOOR } else { 0.0 };
                if c < cost[j as usize] {
                    cost[j as usize] = c;
                    came[j as usize] = (i, door);
                    open.push((Reverse(Key(c + dist(self.places[j as usize].at, goal))), Key(c), j));
                }
            }
        }
        if a != b && came[b as usize].0 == u32::MAX {
            return Err(PathError::Disconnected);
        }
        self.way_back(world, &came, b, to, leaves).ok_or(PathError::Disconnected)
    }

    /// The short connection from an exact floor point to its grid point must fit too.
    fn attachment(&self, world: &CollisionWorld, at: V3, node: u32, rooms: &[u32]) -> bool {
        let steps = attachment_steps(at, self.places[node as usize].at);
        self.attachment_points(world, at, node, rooms, 0..steps + 1)
    }

    /// `attachment` at its points `points` only (of 0 to `attachment_steps`): a body check each
    fn attachment_points(&self, world: &CollisionWorld, at: V3, node: u32, rooms: &[u32], points: std::ops::Range<usize>) -> bool {
        let place = &self.places[node as usize];
        let steps = attachment_steps(at, place.at);
        let mut floors = self.room_sets[place.walls as usize].clone();
        for &r in rooms {
            if !floors.contains(&r) { floors.push(r); }
        }
        points.into_iter().all(|i| {
            body_checked();
            let p = [0, 1, 2].map(|k| at[k] + (place.at[k] - at[k]) * i as f32 / steps as f32);
            // On the squad's grid a body standing at the point itself has room there, as it stands
            // (under a stair's underside, say), so only the rest of the step is made sure of. It holds
            // a little past a floor's edge too, at the lip of a slit between floors
            (floors.iter().any(|&room| floor_within(world, room, (p[0], p[2]), (p[1] - STEP, p[1] + STEP), self.seams).is_some())
                || (self.floors && i == 0 && [[HAIR, 0.0], [-HAIR, 0.0], [0.0, HAIR], [0.0, -HAIR]].iter().any(|o| {
                    floors.iter().any(|&room| floor_within(world, room, (p[0] + o[0], p[2] + o[1]), (p[1] - STEP, p[1] + STEP), self.seams).is_some())
                })))
                && floors.iter().all(|&r| world.wall_clearance_in(&Player::new(p), r) >= -0.5)
                && ((self.floors && i == 0) || head_room(world, &floors, p))
        })
    }

    /// A way from `from` (in the rooms `start`) to the place farthest from `threat` that is
    /// no more than `reach` of walking away, to run to; none when it is nowhere on the grid
    pub fn away(&self, world: &CollisionWorld, from: V3, start: &[u32], threat: V3, reach: f32, shut: &[bool]) -> Option<Vec<(V3, Option<u32>)>> {
        let a = self.attach(world, from, start, &[])?;
        let far = |i: u32| {
            let p = self.places[i as usize].at;
            (p[0] - threat[0]).powi(2) + (p[2] - threat[2]).powi(2)
        };
        let mut came = vec![(u32::MAX, None); self.places.len()];
        let mut cost = vec![f32::INFINITY; self.places.len()];
        cost[a as usize] = 0.0;
        let mut best = a;
        let mut open = BinaryHeap::from([(Reverse(Key(0.0)), a)]);
        while let Some((Reverse(Key(here)), i)) = open.pop() {
            if here > cost[i as usize] {
                continue;
            }
            if far(i) > far(best) {
                best = i;
            }
            for (j, d, door) in self.neighbors(i as usize) {
                if !self.edge_clear(world, i, j, &[]) { continue; }
                let opening = door.is_some_and(|p| shut.get(p as usize).copied().unwrap_or(false));
                let c = here + d + if opening { SHUT_DOOR } else { 0.0 };
                if c <= reach && c < cost[j as usize] {
                    cost[j as usize] = c;
                    came[j as usize] = (i, door);
                    open.push((Reverse(Key(c)), j));
                }
            }
        }
        self.way_back(world, &came, best, self.places[best as usize].at, &[])
    }

    /// The way to place `b` that `came` says each place was reached from, ending at `to`
    fn way_back(&self, world: &CollisionWorld, came: &[(u32, Option<u32>)], b: u32, to: V3, leaves: &[usize]) -> Option<Vec<(V3, Option<u32>)>> {
        // Back from the end: each place, and the doorway on the way into it
        let mut way = vec![(b, None)];
        loop {
            let (before, door) = came[way.last()?.0 as usize];
            if before == u32::MAX {
                break;
            }
            if !self.edge_clear(world, before, way.last()?.0, leaves) { return None; }
            way.last_mut()?.1 = door;
            way.push((before, None));
        }
        way.reverse();
        let places: Vec<u32> = way.iter().map(|w| w.0).collect();
        // Straight on as far as there is floor all the way, in the rooms the way goes through,
        // and up to each doorway, found by doubling the reach and then halving; then back,
        // until a body fits all along (only the last leg is made sure of, as that takes longer)
        let mut points = vec![(self.places[way[0].0 as usize].at, None)];
        let mut i = 0;
        while i + 1 < way.len() {
            let mut j = i + 1;
            if way[j].1.is_none() {
                let last = (i + 2..way.len()).find(|&k| way[k].1.is_some()).map_or(way.len() - 1, |k| k - 1);
                let floored = |k: usize| self.walkable(None, &places[i..=k]);
                let mut step = 1;
                while j + step <= last && floored(j + step) {
                    j += step;
                    step *= 2;
                }
                let mut beyond = (j + step).min(last + 1);
                while beyond - j > 1 {
                    let mid = (j + beyond) / 2;
                    if floored(mid) {
                        j = mid;
                    } else {
                        beyond = mid;
                    }
                }
                while j > i + 1 && (!self.walkable(Some(world), &places[i..=j])
                    || !clear_leg(world, self.places[way[i].0 as usize].at, self.places[way[j].0 as usize].at, leaves)) {
                    j -= 1;
                }
            }
            points.push((self.places[way[j].0 as usize].at, way[j].1));
            i = j;
        }
        points.push((to, None));
        points.windows(2).all(|p| clear_leg(world, p[0].0, p[1].0, leaves)).then_some(points)
    }

    /// Whether the straight line from the first of `way` to its last has a place of the rooms
    /// along the way under it all along, at about the height between; and with the `world`, a
    /// body fits all along it: places are only where a body fits at the middle of each column,
    /// and a line between them can cut the corner of a wall
    fn walkable(&self, world: Option<&CollisionWorld>, way: &[u32]) -> bool {
        let (p, q) = (self.places[way[0] as usize].at, self.places[*way.last().unwrap() as usize].at);
        let rooms: Vec<u32> = way.iter().map(|&i| self.places[i as usize].room).collect();
        let rooms = &rooms;
        // Those under the line at `t` of the way along it
        let under = |t: f32| {
            let at = [0, 1, 2].map(|c| p[c] + (q[c] - p[c]) * t);
            let there = self.columns.get(&column(at[0], at[2])).map(Vec::as_slice).unwrap_or_default();
            (at, there.iter().map(|&i| &self.places[i as usize]).filter(move |s| rooms.contains(&s.room) && (s.at[1] - at[1]).abs() <= STEP))
        };
        let n = (dist(p, q) / (CELL * 0.5)).ceil() as usize;
        if !(1..n).all(|k| under(k as f32 / n as f32).1.next().is_some()) {
            return false;
        }
        let Some(world) = world else { return true };
        if !self.floor_under_leg(world, p, q) || self.strip_on_leg(p, q) || body_held(world, self.strips.as_deref(), p, q) {
            return false;
        }
        let n = (dist(p, q) / FIT_EVERY).ceil() as usize;
        (1..n).all(|k| {
            let (at, places) = under(k as f32 / n as f32);
            let mut any = false;
            places.into_iter().all(|s| {
                any = true;
                let feet = [at[0], s.at[1], at[2]];
                let walls = &self.room_sets[s.walls as usize];
                walls.iter().all(|&r| world.wall_clearance_in(&Player::new(feet), r) >= 0.0) && head_room(world, walls, feet)
            }) && any
        })
    }
}

fn clear_leg(world: &CollisionWorld, from: V3, to: V3, leaves: &[usize]) -> bool {
    world.pane_path_clear(from, to) && leaves.iter().all(|&d| world.door_path_clear(from, to, d))
}

/// The points along the straight leg between `a` and `b` that `leg_fits` checks: every
/// `FIT_EVERY` units, the ends left out. They are taken from the end that sorts first (by x, then
/// y, then z), so the leg gives the same points, bit for bit, whichever way it is asked.
pub(crate) fn leg_samples(a: V3, b: V3) -> impl ExactSizeIterator<Item = V3> {
    let (a, b, n) = leg_order(a, b);
    (1..n.max(1)).map(move |k| leg_point(a, b, n, k))
}

/// How far above the feet a body looks for the floor under its next step
const FLOOR_PROBE: f32 = 175.0;
/// How far apart the squad's grid looks for floor along a leg
const FLOOR_EVERY: f32 = 5.0;

/// Whether a wall strip of the level's own file, which no face need show, stands across the way from `a` to `b` and is
/// no ledge a man climbs. A strip stops him by the floor he stands on as he meets it, not by the height the straight line
/// has there (beside a ramp he is still below), so the way is walked where a strip is near it
fn strip_across(strips: Option<&Strips>, a: V3, b: V3) -> bool {
    strips.is_some_and(|s| s.near(a, b, STRIP_REACH) && strip_walked(&s.sht, a, b))
}

/// Whether a body that walks at `b` from `a` gets past the strips between them, moved as a man on his feet is in a game with
/// the wall strips (`Sim::wall_strips`): one that faces him stops him or has him slide along it. This walk, which makes the
/// grid, keeps to `sweep::push`: a man walks out of a squeeze (`Sim::squeeze_out`) but no way is made through one, and the
/// grids and meshes are as they were
fn body_walks(world: &CollisionWorld, sht: &crate::sht::Sht, a: V3, b: V3) -> bool {
    let (radius, height) = (world.params().radius, world.params().height);
    let walls = |from: V3, to: V3| crate::sim::sweep::push(sht, from, to, crate::sim::sweep::RADIUS, height).map_or(to, |q| [q[0], to[1], q[2]]);
    let mut body = Player::new(a);
    // He stands on the place's floor from the first step, or the strips would not hold that one
    body.on_ground = true;
    // Twice the steps the straight way takes: time enough to slide round a strip's end
    let steps = 2 * ((b[0] - a[0]).hypot(b[2] - a[2]) / FLOOR_EVERY).ceil() as usize;
    for _ in 0..steps {
        let (x, z) = (b[0] - body.pos[0], b[2] - body.pos[2]);
        let left = x.hypot(z);
        if left <= FLOOR_EVERY || !strip_walked(sht, body.pos, b) {
            return true;
        }
        let step = [x / left * FLOOR_EVERY, z / left * FLOOR_EVERY];
        if body.on_ground && sht.area_of(body.pos).is_some() {
            world.step_body_walled(&mut body, step, crate::sim::TICK, radius, walls);
        } else {
            world.step(&mut body, step, crate::sim::TICK);
        }
    }
    false
}

/// Whether the strips hold back a man who walks straight at `b` from `a` where the line between them may cross none: the
/// mover holds his whole body off a strip, its ends too. He is walked only where a strip stops one of the straight way's
/// steps, and held only where he would get there without the strips
fn body_held(world: &CollisionWorld, strips: Option<&Strips>, a: V3, b: V3) -> bool {
    let Some(s) = strips else { return false };
    let (radius, height) = (crate::sim::sweep::RADIUS, world.params().height);
    let walls = s.round(a, b);
    if walls.is_empty() {
        return false;
    }
    let flat = (b[0] - a[0]).hypot(b[2] - a[2]);
    let n = (flat / FLOOR_EVERY).ceil().max(1.0) as usize;
    let on = |k: usize| -> V3 { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k as f32 / n as f32) };
    // (From the last step on he is as near as counts)
    (1..=n).take_while(|&k| flat * (n + 1 - k) as f32 / n as f32 >= crate::net::tactics::ARRIVE)
        // (He is on the floor he left or on the one he makes for, not on the line between them)
        .any(|k| walls.iter().any(|w| [a[1], b[1]].iter().any(|&y| {
            let (from, to) = (on(k - 1), on(k));
            crate::sim::sweep::stops(w, [from[0], y, from[2]], [to[0], y, to[2]], radius, height).is_some()
        })))
        && !arrives(world, Some(&s.sht), a, b) && arrives(world, None, a, b)
}

/// Whether a body that walks at `b` from `a` comes as near it as counts for a way's point, moved as a man on his feet is
/// in a game played alone, by the wall strips of `sht` where given
pub(crate) fn arrives(world: &CollisionWorld, sht: Option<&crate::sht::Sht>, a: V3, b: V3) -> bool {
    use crate::net::tactics::{ARRIVE, ARRIVE_Y};
    let (radius, height) = (world.params().radius, world.params().height);
    let mut body = Player::new(a);
    body.on_ground = true;
    // Twice the steps the straight way takes: time enough to slide round a strip's end
    let steps = 2 * ((b[0] - a[0]).hypot(b[2] - a[2]) / FLOOR_EVERY).ceil() as usize;
    for _ in 0..steps {
        let (x, z) = (b[0] - body.pos[0], b[2] - body.pos[2]);
        let left = x.hypot(z);
        if left < ARRIVE && (body.pos[1] - b[1]).abs() < ARRIVE_Y {
            return true;
        }
        let step = [x / left.max(FLOOR_EVERY) * FLOOR_EVERY, z / left.max(FLOOR_EVERY) * FLOOR_EVERY];
        match sht.filter(|s| body.on_ground && s.area_of(body.pos).is_some()) {
            Some(s) => {
                let walls = |from: V3, to: V3| crate::sim::sweep::walk_push(s, from, to, crate::sim::sweep::RADIUS, height, true).map_or(to, |q| [q[0], to[1], q[2]]);
                world.step_body_walled(&mut body, step, crate::sim::TICK, radius, walls);
            }
            None => {
                world.step(&mut body, step, crate::sim::TICK);
            }
        }
    }
    false
}

/// Whether there are strips across the leg from `a` to `b` in the way of a body, and each starts more than a step below its floors
fn from_below(sht: &crate::sht::Sht, a: V3, b: V3) -> bool {
    let (low, high) = (a[1].min(b[1]), a[1].max(b[1]));
    let mut across = sht.area_of(a).into_iter().flat_map(|(room, _)| &sht.rooms[room].walls)
        .filter(|w| w.top > low + STEP && w.bottom < high && crate::sim::sweep::crossing([a[0], a[2]], [b[0], b[2]], w.from, w.to).is_some()).peekable();
    across.peek().is_some() && across.all(|w| w.bottom < low - STEP)
}

/// The squad's grid's copy of the level's file, with where its wall strips lie across the floor
struct Strips {
    sht: std::sync::Arc<crate::sht::Sht>,
    /// The lines (ends as x, z) of the strips that can stop a walk, the ladders apart, by the
    /// squares of the floor their boxes reach
    near: HashMap<(i32, i32), Vec<[[f32; 2]; 2]>>,
    /// Those strips themselves, by the same squares
    walls: HashMap<(i32, i32), Vec<crate::sht::Wall>>,
}

/// How wide the squares are that the wall strips are looked up by: a few cells, so a step's
/// leg lies in one or two
const STRIP_SQUARE: f32 = 4.0 * CELL;
/// How far past a leg a strip still counts as near it, well over what rounding moves a point of
/// the leg off its line
const STRIP_REACH: f32 = 1.0;

/// The squares of the floor the box round `a` and `b` (x, z), grown by `reach`, reaches
fn strip_squares(a: [f32; 2], b: [f32; 2], reach: f32) -> impl Iterator<Item = (i32, i32)> {
    let square = |v: f32| (v / STRIP_SQUARE).floor() as i32;
    let across = |k: usize| square(a[k].min(b[k]) - reach)..=square(a[k].max(b[k]) + reach);
    let z = across(1);
    across(0).flat_map(move |x| z.clone().map(move |z| (x, z)))
}

/// Whether the lines from `a` to `b` and from `c` to `d` cross or come within `reach`
fn lines_near(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2], reach: f32) -> bool {
    let side = |o: [f32; 2], p: [f32; 2], q: [f32; 2]| (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0]);
    // Whether point `p` comes that near the line from `q` to `r`
    let close = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        let (x, z) = (r[0] - q[0], r[1] - q[1]);
        let t = (((p[0] - q[0]) * x + (p[1] - q[1]) * z) / (x * x + z * z).max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
        (q[0] + x * t - p[0]).hypot(q[1] + z * t - p[1]) <= reach
    };
    side(a, b, c) * side(a, b, d) <= 0.0 && side(c, d, a) * side(c, d, b) <= 0.0 && (side(a, b, c) != 0.0 || side(a, b, d) != 0.0)
        || close(a, c, d) || close(b, c, d) || close(c, a, b) || close(d, a, b)
}

impl Strips {
    fn new(sht: &crate::sht::Sht) -> Strips {
        let mut near: HashMap<(i32, i32), Vec<[[f32; 2]; 2]>> = HashMap::new();
        let mut walls: HashMap<(i32, i32), Vec<crate::sht::Wall>> = HashMap::new();
        for w in sht.rooms.iter().flat_map(|r| &r.walls).filter(|w| w.flags & crate::sht::LADDER_FLAG == 0) {
            for square in strip_squares(w.from, w.to, STRIP_REACH) {
                near.entry(square).or_default().push([w.from, w.to]);
                walls.entry(square).or_default().push(w.clone());
            }
        }
        Strips { sht: std::sync::Arc::new(sht.clone()), near, walls }
    }

    /// The strips within a body's reach of the straight leg from `a` to `b` whose heights can stop a man on it (one that
    /// lies in several squares more than once)
    fn round(&self, a: V3, b: V3) -> Vec<&crate::sht::Wall> {
        let (from, to, reach) = ([a[0], a[2]], [b[0], b[2]], crate::sim::sweep::RADIUS + STRIP_REACH);
        let low = a[1].min(b[1]) + STEP;
        strip_squares(from, to, reach).filter_map(|square| self.walls.get(&square)).flatten()
            .filter(|w| w.top > low && lines_near(from, to, w.from, w.to, reach)).collect()
    }

    /// Whether a strip in the squares within `reach` of `at` can stop a man there or a ledge below
    fn any_round(&self, at: V3, reach: f32) -> bool {
        let here = [at[0], at[2]];
        strip_squares(here, here, reach).any(|square| self.walls.get(&square).is_some_and(|v| v.iter().any(|w| w.top > at[1] - crate::ledge::MOST)))
    }

    /// Whether a wall strip comes within `reach` of the straight leg from `a` to `b`, across the
    /// floor: by `STRIP_REACH`, near enough to be crossed by it or by a stretch of it
    fn near(&self, a: V3, b: V3, reach: f32) -> bool {
        let (a, b) = ([a[0], a[2]], [b[0], b[2]]);
        strip_squares(a, b, reach).any(|square| self.near.get(&square).is_some_and(|lines| lines.iter().any(|l| lines_near(a, b, l[0], l[1], reach))))
    }
}

/// `strip_across` as the level's file answers it, walked area by area
fn strip_walked(sht: &crate::sht::Sht, a: V3, b: V3) -> bool {
    let on = |k: u32, n: u32| -> V3 { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k as f32 / n as f32) };
    let (low, high) = (a[1].min(b[1]), a[1].max(b[1]));
    let area = |p: V3| sht.area_of([p[0], p[1] + STEP, p[2]]);
    let n = leg_parts(a, b).max(1);
    if !(0..n).any(|k| area(on(k, n)).is_some_and(|at| crate::sim::sweep::strip_between(sht, at, on(k, n), on(k + 1, n), low, high))) {
        return false;
    }
    let (mut feet, mut at) = (a, area(a));
    let n = ((b[0] - a[0]).hypot(b[2] - a[2]) / FLOOR_EVERY).ceil().max(1.0) as u32;
    (1..=n).any(|k| {
        let next = on(k, n);
        let Some(here) = at.or_else(|| area(on(k - 1, n))) else { return false };
        if crate::sim::sweep::strip_between(sht, here, feet, next, feet[1], feet[1]) {
            return true;
        }
        let floor = sht.mover_floor(here, feet, [next[0], feet[1], next[2]], true);
        at = floor.map(|f| f.0);
        feet = [next[0], floor.map_or(next[1], |f| f.1), next[2]];
        false
    })
}

/// Whether there is a floor under a body's step from `a` to `b` all the way: a body's move to
/// a place with no floor under it at all is refused (one with a floor far below falls), so a
/// way does not cross such a gap (at a ledge's lip) either
fn floor_along(world: &CollisionWorld, a: V3, b: V3, seams: bool) -> bool {
    (1..4).all(|k| {
        let f = k as f32 / 4.0;
        let (x, z) = (a[0] + (b[0] - a[0]) * f, a[2] + (b[2] - a[2]) * f);
        ground_under(world, x, z, a[1].max(b[1]) + FLOOR_PROBE, seams)
    })
}

/// How far to each side of a point the squad's grid looks for floor when the point itself has none: faces that miss each
/// other by less than twice this leave a seam no body falls into
const SEAM: f32 = 2.0;
/// The two ways across a seam
const ACROSS: [(f32, f32); 2] = [(SEAM, 0.0), (0.0, SEAM)];

/// The highest floor of `room` at (x, z) from `low` to `high`; with `seams`, at a point with none, the floor that goes
/// on from one side of it to the other
fn floor_within(world: &CollisionWorld, room: u32, (x, z): (f32, f32), (low, high): (f32, f32), seams: bool) -> Option<f32> {
    let at = |x: f32, z: f32| world.floors_in(room, x, z).into_iter().filter(|y| *y <= high && *y >= low).max_by(f32::total_cmp);
    at(x, z).or_else(|| {
        if !seams {
            return None;
        }
        ACROSS.iter().filter_map(|&(dx, dz)| Some(at(x - dx, z - dz)?.max(at(x + dx, z + dz)?))).max_by(f32::total_cmp)
    })
}

/// Whether any floor is at or below `max_y` at (x, z); with `seams`, or on both sides of it
fn ground_under(world: &CollisionWorld, x: f32, z: f32, max_y: f32, seams: bool) -> bool {
    let at = |x: f32, z: f32| world.ground_at(x, z, max_y).is_some();
    at(x, z) || seams && ACROSS.iter().any(|&(dx, dz)| at(x - dx, z - dz) && at(x + dx, z + dz))
}

/// The body checks `Grid::leg_part_fits` makes of the straight leg from `a` to `b`, one for
/// each of its points (`leg_samples`) and one for its glass: the leg's work, in proportion to
/// its length
pub fn leg_parts(a: V3, b: V3) -> u32 {
    1 + leg_samples(a, b).len() as u32
}

/// A leg's ends in the order its points are taken from (see `leg_samples`), and how many
/// stretches of `FIT_EVERY` or less they split it into
fn leg_order(a: V3, b: V3) -> (V3, V3, usize) {
    let first = |p: V3, q: V3| p[0].total_cmp(&q[0]).then(p[1].total_cmp(&q[1])).then(p[2].total_cmp(&q[2])).is_le();
    let (a, b) = if first(a, b) { (a, b) } else { (b, a) };
    (a, b, (dist(a, b) / FIT_EVERY).ceil() as usize)
}

/// The point `k` stretches of `n` along from `a` to `b`
fn leg_point(a: V3, b: V3, n: usize, k: usize) -> V3 {
    [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * k as f32 / n as f32)
}

/// How many stretches the short walk from feet at `at` to a place at `place` is checked in
/// (`attachment`): every `FIT_EVERY` at most, and one at least
fn attachment_steps(at: V3, place: V3) -> usize {
    (dist(at, place) / FIT_EVERY).ceil().max(1.0) as usize
}

/// Feet being attached to the grid a body check at a time (`Grid::attaching`, `attach_step`):
/// the places to try in turn, the one being tried, and how many of its checks have passed
pub(crate) struct Attaching {
    feet: V3,
    rooms: Vec<u32>,
    tries: Vec<u32>,
    next: usize,
    part: u32,
}

#[cfg(test)]
thread_local! {
    /// The body checks made on this thread (a point of a leg or an attach, or its glass), for
    /// tests that count work without the planner's word for it
    static BODY_CHECKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// One body check made (counted in tests only)
#[inline]
fn body_checked() {
    #[cfg(test)]
    BODY_CHECKS.with(|c| c.set(c.get() + 1));
}

/// The body checks made on this thread so far
#[cfg(test)]
pub(crate) fn body_checks_made() -> u64 {
    BODY_CHECKS.with(std::cell::Cell::get)
}

/// The rooms whose volumes hold someone standing at `feet`
fn held_by(map: &dyn Level, feet: V3) -> Vec<u32> {
    map.rooms().containing([feet[0], feet[1] + 50.0, feet[2]]).into_iter().filter_map(|r| map.rooms().rooms[r].section_name.parse().ok()).collect()
}

/// Whether nothing that faces up, as a table's top, is over a body standing at `feet` in any of
/// `rooms`: such a face counts as floor, so no wall keeps a body out from under it
pub(crate) fn head_room(world: &CollisionWorld, rooms: &[u32], feet: V3) -> bool {
    let (r, top) = (world.params().radius, feet[1] + world.params().height);
    [(0.0, 0.0), (r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r)].iter().all(|&(dx, dz)| {
        rooms.iter().all(|&room| world.floors_in(room, feet[0] + dx, feet[2] + dz).iter().all(|&f| f <= feet[1] + STEP || f >= top))
    })
}

/// A cost that orders as a float does, for the heap
#[derive(Clone, Copy, PartialEq)]
struct Key(f32);

impl Eq for Key {}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::Map;
    use crate::collision::Params;

    /// The nearest place is found without sorting every place about, and is the first of that sorted list
    #[test]
    fn the_nearest_place_is_found_without_a_sorted_list() {
        let level = crate::demo::map();
        let world = CollisionWorld::from_map(&level, crate::collision::Params::default());
        let visibility = Visibility::new(&level);
        let rooms = |p: V3| world.floor_rooms(p);
        let grid = Grid::new(&world, &level, &visibility, &[([0.0, 0.0, 0.0], rooms([0.0, 0.0, 0.0]))]);
        let sorted = || PLACES_SORTED.with(|n| n.get());
        for k in 0..50 {
            let at = [(k * 17 % 400) as f32 - 200.0, 0.0, (k * 29 % 400) as f32 - 200.0];
            let first = grid.candidates(at, &rooms(at)).first().copied();
            let before = sorted();
            assert_eq!(grid.locate(at, &rooms(at)), first);
            assert_eq!(sorted() - before, 0);
        }
    }

    // A body's clearance among a room's walls leaves out the faces that cannot be the nearest: the clearance is the
    // same number, at each place of a level's grid and about it, and fewer faces are measured
    #[test]
    fn a_clearance_leaving_out_far_faces_is_the_same_number() {
        let map = "data/map/bt02/bt02.map";
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if !std::path::Path::new(map).exists() || !std::path::Path::new(model).exists() { return; }
        let Some(mission) = crate::mission::find(std::path::Path::new(map), crate::mission::Difficulty::Medium) else { return };
        let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: Some(mission.display().to_string()), respawn: false, ..crate::net::lab::demo_setup() };
        let Ok(mut sim) = crate::net::setup::build_sim(&setup) else { return };
        let spawns = crate::levels::find_mission_spawns(std::path::Path::new(map));
        let Some(p) = spawns.first().copied() else { return };
        let floor = sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
        sim.add_player([p[0], floor, p[2]]);
        let seeds: Vec<(V3, Vec<u32>)> = sim.npcs.iter().filter(|n| n.mind.is_some()).map(|n| [n.pos[0], n.floor, n.pos[2]]).chain(sim.players.iter().filter(|p| p.active).map(|p| p.player.pos)).map(|f| (f, sim.rooms_at(f, None))).collect();
        let grid = Grid::new(&sim.world, &sim.level, &sim.visibility, &seeds);
        assert!(grid.len() > 1000);
        let measured = |f: &dyn Fn() -> f32| {
            let before = crate::collision::CLOSEST_TESTS.with(|n| n.get());
            let value = f();
            (value, crate::collision::CLOSEST_TESTS.with(|n| n.get()) - before)
        };
        let (mut all, mut left) = (0u64, 0u64);
        for (k, place) in grid.places.iter().enumerate().step_by(7) {
            // Where it is, and a little to each side, as the corner steps are
            for (dx, dz) in [(0.0, 0.0), (CELL / 2.0, 0.0), (0.0, -CELL / 2.0), (CELL / 2.0, CELL / 2.0)] {
                let mut body = Player::new([place.at[0] + dx, place.at[1], place.at[2] + dz]);
                for crouched in [false, true] {
                    body.crouched = crouched;
                    let (a, tested_a) = measured(&|| sim.world.structural_clearance_in(&body, place.room));
                    let (b, tested_b) = measured(&|| sim.world.structural_clearance_in_every_face(&body, place.room));
                    assert_eq!(a.to_bits(), b.to_bits(), "place {k} offset {dx},{dz} crouched {crouched}: {a} against {b}");
                    (left, all) = (left + tested_a, all + tested_b);
                }
            }
        }
        assert!(all > 10_000, "only {all} faces measured in all");
        assert!(left * 10 < all * 8, "{left} faces measured, {all} measuring every one");
    }

    #[test]
    fn glass_routes_follow_the_clients_pane_state() {
        if !std::path::Path::new("data/map/rm06/rm06.map").exists() { return; }
        let path = "data/map/rm06/rm06.map";
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let mut server = crate::net::setup::build_sim(&setup).unwrap();
        let mut client = crate::net::setup::build_sim(&setup).unwrap();
        let nav = crate::net::tactics::Navigation::for_map(&client, path, None);
        let grid = &nav.grid;
        let pane = client.panes.iter().position(|p| p.name == "15_glass02").unwrap();
        let tagged: Vec<_> = grid.pane_edges.iter().filter(|(_, panes)| panes.contains(&(pane as u32))).collect();
        assert!(!tagged.is_empty(), "the low window must remain in the structural graph");
        assert!(tagged.iter().any(|((i, j), _)| grid.neighbors(*i as usize).any(|(k, _, p)| k == *j && p == Some(69))));
        for &(&(i, j), _) in &tagged { assert!(!grid.edge_clear(&client.world, i, j, &[])); }
        let (from, to) = ([33220.0, 32767.0, 31460.0], [33220.0, 32767.0, 31620.0]);
        let (start, end) = (client.standing_rooms(from, None).0, client.standing_rooms(to, None).0);
        let (eye, aim) = ([from[0], from[1] + 150.0, from[2]], [to[0], to[1] + 120.0, to[2]]);
        // The pane stops a bullet's line until it breaks; a terrorist sees through it
        assert!(!client.line_clear(eye, &start, aim, &end));
        assert!(client.sight_clear(eye, &start, aim, &end), "terrorists see through unbroken glass");
        let touching = [33220.0, 32767.0, 31525.0];
        let touching_rooms = client.standing_rooms(touching, None).0;
        assert!(!grid.attached(&client.world, touching, &touching_rooms));
        let length = |way: &[(V3, Option<u32>)]| way.windows(2).map(|w| dist(w[0].0, w[1].0)).sum::<f32>();
        let closed = grid.path(&client.world, from, &start, to, &end, &[]).unwrap();
        assert!(closed.windows(2).all(|w| client.world.pane_path_clear(w[0].0, w[1].0)));
        let sound = [to[0], to[1] + 50.0, to[2]];
        let investigate = grid.investigate(&client.world, from, &start, sound, &end, &[]).unwrap();
        assert!(investigate.windows(2).all(|w| client.world.pane_path_clear(w[0].0, w[1].0)));
        let threat = [33220.0, 32767.0, 31000.0];
        let away = grid.away(&client.world, from, &start, threat, 250.0, &[]).unwrap();
        assert!(away.windows(2).all(|w| client.world.pane_path_clear(w[0].0, w[1].0)));
        server.broken_at[pane] = Some(1.0);
        server.world.switch_off("15_glass02");
        // A distant break does not change a client until its snapshot arrives.
        for &(&(i, j), _) in &tagged { assert!(!grid.edge_clear(&client.world, i, j, &[])); }
        crate::net::proto::Snapshot::capture(&server, 60, 0, 0).apply(&mut client, 0);
        for &(&(i, j), _) in &tagged { assert!(grid.edge_clear(&client.world, i, j, &[])); }
        assert!(client.line_clear(eye, &start, aim, &end));
        assert!(grid.attached(&client.world, touching, &touching_rooms));
        let open = grid.path(&client.world, from, &start, to, &end, &[]).unwrap();
        assert!(length(&open) + 100.0 < length(&closed), "closed={closed:?}, open={open:?}");
        assert!(open.windows(2).any(|w| client.world.panes_on_leg(w[0].0, w[1].0).contains(&(pane as u32))));
        let tree = grid.routes(&client.world, from, &start, &[]).unwrap();
        assert!(grid.path_from_tree(&client.world, &tree, to, &end).is_ok());
        let investigate = grid.investigate(&client.world, from, &start, sound, &end, &[]).unwrap();
        assert!(investigate.windows(2).any(|w| client.world.panes_on_leg(w[0].0, w[1].0).contains(&(pane as u32))));
        let away = grid.away(&client.world, from, &start, threat, 250.0, &[]).unwrap();
        assert!(away.windows(2).any(|w| client.world.panes_on_leg(w[0].0, w[1].0).contains(&(pane as u32))), "{away:?}");
        server.new_round(7);
        crate::net::proto::Snapshot::capture(&server, 120, 0, 0).apply(&mut client, 0);
        for &(&(i, j), _) in &tagged { assert!(!grid.edge_clear(&client.world, i, j, &[])); }
        // A tree made before the reset cannot publish its old path through the pane.
        assert!(grid.path_from_tree(&client.world, &tree, to, &end).is_err());
        let reset = grid.path(&client.world, from, &start, to, &end, &[]).unwrap();
        assert!((length(&reset) - length(&closed)).abs() < 1.0);
        println!("glass detour={:.1}, broken={:.1}, tagged={}", length(&closed), length(&open), tagged.len());
    }

    #[test]
    fn breaking_glass_does_not_change_the_structural_graph_or_open_a_high_sill() {
        if !std::path::Path::new("data/map/m00/citystreet_large.map").exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let path = "data/map/m00/citystreet_large.map";
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        let pane = sim.panes.iter().position(|p| p.name == "02_glass").unwrap() as u32;
        let intact = crate::net::tactics::Navigation::for_map(&sim, path, None);
        assert!(!intact.grid.pane_edges.values().any(|p| p.contains(&pane)), "this window's sill is 60 units high");
        for (i, pane) in sim.panes.iter().enumerate() {
            sim.broken_at[i] = Some(1.0);
            sim.world.switch_off(&pane.name);
        }
        let broken = crate::net::tactics::Navigation::for_map(&sim, path, None);
        assert!(intact.grid.points().eq(broken.grid.points()));
        assert!(intact.grid.transitions().eq(broken.grid.transitions()));
        assert_eq!(intact.grid.pane_edges, broken.grid.pane_edges);
    }

    #[test]
    #[ignore = "manual survey of every installed level"]
    fn survey_glass_navigation_on_all_levels() {
        let levels = crate::levels::list_levels();
        assert!(!levels.is_empty());
        for (_, name, path) in levels {
            let path = path.to_string_lossy().into_owned();
            let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
            let mut sim = match crate::net::setup::build_sim(&setup) {
                Ok(sim) => sim,
                Err(error) => { println!("{name}: UNREADABLE {error:#}"); continue; }
            };
            let mut names = std::collections::BTreeSet::new();
            for pane in &sim.panes { assert!(names.insert(&pane.name), "{name}: duplicate pane name {}", pane.name); }
            let nav = crate::net::tactics::Navigation::for_map(&sim, &path, None);
            let grid = &nav.grid;
            assert!(sim.panes.is_empty() || grid.len() > 0, "{name}: panes need a seeded graph for this survey");
            let mut panes = std::collections::BTreeSet::new();
            let mut portals = std::collections::BTreeSet::new();
            let mut legs = 0;
            for i in 0..grid.len() {
                for (j, _, portal) in grid.neighbors(i) {
                    let required = sim.world.panes_on_leg(grid.places[i].at, grid.places[j as usize].at);
                    assert_eq!(sim.world.pane_path_clear(grid.places[i].at, grid.places[j as usize].at), required.is_empty());
                    let stored = grid.pane_edges.get(&(i as u32, j)).map(Vec::as_slice).unwrap_or_default();
                    assert!(required.iter().all(|p| stored.contains(p)), "{name} edge {i}->{j}");
                    assert!(portal.is_some() || stored == required.as_slice());
                    assert_eq!(grid.edge_clear(&sim.world, i as u32, j, &[]), stored.is_empty());
                    if !stored.is_empty() {
                        legs += 1;
                        panes.extend(stored.iter().map(|&p| sim.panes[p as usize].name.clone()));
                        portals.insert(portal);
                    }
                }
            }
            let sample: Vec<_> = grid.points().step_by((grid.len() / 16).max(1)).take(16).map(|(_, at, _)| at).collect();
            for (&from, &to) in sample.iter().zip(sample.iter().rev()) {
                assert_eq!(sim.world.pane_path_clear(from, to), sim.world.panes_on_leg(from, to).is_empty());
            }
            for pane in &sim.panes { sim.world.switch_off(&pane.name); }
            for &(i, j) in grid.pane_edges.keys() {
                assert!(grid.edge_clear(&sim.world, i, j, &[]));
                assert!(sim.world.pane_path_clear(grid.places[i as usize].at, grid.places[j as usize].at));
            }
            println!("{name}: panes={} nodes={} edges={} bytes={} affected={legs} portals={portals:?} names={panes:?}", sim.panes.len(), grid.len(), grid.edges.len(), nav.estimated_bytes());
        }
    }

    #[test]
    fn endpoints_must_be_on_the_right_floor_and_clear_of_walls() {
        let map = crate::demo::map();
        let world = CollisionWorld::from_map(&map, Params::default());
        let vis = Visibility::new(&map);
        let from = [0.0; 3];
        let rooms = world.floor_rooms(from);
        let grid = Grid::new(&world, &map, &vis, &[(from, rooms.clone())]);
        assert!(grid.path(&world, from, &rooms, [200.0, 0.0, 200.0], &rooms, &[]).is_some());
        for to in [[200.0, 300.0, 200.0], [499.0, 0.0, 200.0], [700.0, 0.0, 200.0]] {
            assert!(grid.path(&world, from, &rooms, to, &rooms, &[]).is_none(), "accepted {to:?}");
            assert!(grid.path(&world, to, &rooms, from, &rooms, &[]).is_none(), "accepted start {to:?}");
        }
    }

    // Rm01 has ledge strips by the hundred: the squad's grid goes up them
    #[test]
    fn a_squad_grid_has_ways_up_climbable_ledges_on_rm01() {
        let path = "data/map/rm01/rm01.map";
        if !std::path::Path::new(path).exists() {
            eprintln!("SKIPPED: no {path}");
            return;
        }
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        sim.use_live_ladders(&[]);
        sim.set_original_slopes(crate::recording::live_original_slopes());
        sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
        assert!(sim.sht.is_some(), "the level's strips");
        let grid = crate::net::tactics::Navigation::for_squad(&sim, path, None).grid;
        let climbed = grid.transitions().any(|(from, to, door)| to[1] - from[1] > STEP && door.and_then(ladder_of).is_none());
        assert!(climbed, "the squad route grid has no ways up a climbable ledge");
    }

    #[test]
    fn a_ledge_way_starts_near_the_feet_only_at_a_ledge_not_on_stairs() {
        let world = CollisionWorld::from_map(&crate::demo::map(), Params::default());
        let room = world.floor_rooms([20.0, 0.0, 20.0])[0];
        // Places a column apart: a stair (40 up a column, walks) then a ledge (100 up, a climb)
        let mut grid = Grid { places: vec![
            Place { at: [20.0, 0.0, 20.0], room, walls: 0 },
            Place { at: [60.0, 40.0, 20.0], room, walls: 0 },
            Place { at: [100.0, 80.0, 20.0], room, walls: 0 },
            Place { at: [140.0, 180.0, 20.0], room, walls: 0 }],
            links: vec![(0, 1), (1, 2), (2, 3), (3, 3)],
            edges: vec![Edge { node: 1, cost: 40.0, door: u32::MAX }, Edge { node: 2, cost: 40.0, door: u32::MAX }, Edge { node: 3, cost: 640.0, door: u32::MAX }],
            room_sets: vec![vec![room]],
            columns: HashMap::from([((0, 0), vec![0]), ((1, 0), vec![1]), ((2, 0), vec![2]), ((3, 0), vec![3])]), group: vec![], pane_edges: HashMap::new(), floors: false, seams: false, strips: None };
        grid.join();
        // On the stair: its ways up are walks
        assert!(!grid.ledge_way_near([20.0, 0.0, 20.0]));
        // At the foot of the ledge, and a step short of it
        assert!(grid.ledge_way_near([100.0, 80.0, 20.0]));
        assert!(grid.ledge_way_near([75.0, 60.0, 20.0]));
        // On the ledge's top: nothing higher to climb to
        assert!(!grid.ledge_way_near([140.0, 180.0, 20.0]));
    }

    #[test]
    fn the_steep_stairs_of_bt09_have_no_ledge_to_climb() {
        let path = "data/map/BT09/BT09.map";
        if !std::path::Path::new(path).exists() { return; }
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        let grid = crate::net::tactics::Navigation::for_squad(&sim, path, None);
        // Feet of a man going up the hall stairs (they rise about 62 for every 71 across)
        for feet in [[32494.7, 33125.9, 31699.9], [32424.0, 33187.6, 31699.9], [32320.8, 33244.0, 31700.0], [32192.5, 33331.2, 31700.0]] {
            assert!(!grid.grid.ledge_way_near(feet), "{feet:?}");
        }
    }

    #[test]
    fn a_directed_link_does_not_grant_a_path_back() {
        let world = CollisionWorld::from_map(&crate::demo::map(), Params::default());
        let room = world.floor_rooms([20.0, 0.0, 20.0])[0];
        let mut grid = Grid { places: vec![
            Place { at: [20.0, 0.0, 20.0], room, walls: 0 },
            Place { at: [60.0, 0.0, 20.0], room, walls: 0 }],
            links: vec![(0, 1), (1, 1)], edges: vec![Edge { node: 1, cost: 40.0, door: u32::MAX }], room_sets: vec![vec![room]],
            columns: HashMap::from([((0, 0), vec![0]), ((1, 0), vec![1])]), group: vec![], pane_edges: HashMap::new(), floors: false, seams: false, strips: None };
        grid.join();
        let (a, b) = (grid.places[0].at, grid.places[1].at);
        assert!(grid.path(&world, a, &[room], b, &[room], &[]).is_some());
        assert!(grid.path(&world, b, &[room], a, &[room], &[]).is_none());
        assert!(!grid.distances(&world, b, &[room], &[])[0].is_finite());
    }

    #[test]
    fn a_way_past_doorways_is_found_only_where_it_crosses_none_barred() {
        let world = CollisionWorld::from_map(&crate::demo::map(), Params::default());
        let room = world.floor_rooms([20.0, 0.0, 20.0])[0];
        // Two places joined through doorway 7 each way, a third beside the first with no doorway
        let mut grid = Grid { places: vec![
            Place { at: [20.0, 0.0, 20.0], room, walls: 0 },
            Place { at: [60.0, 0.0, 20.0], room, walls: 0 },
            Place { at: [20.0, 0.0, 60.0], room, walls: 0 },
            Place { at: [100.0, 0.0, 100.0], room, walls: 0 }],
            links: vec![(0, 2), (2, 3), (3, 4), (4, 4)],
            edges: vec![Edge { node: 1, cost: 40.0, door: 7 }, Edge { node: 2, cost: 40.0, door: u32::MAX }, Edge { node: 0, cost: 40.0, door: 7 }, Edge { node: 0, cost: 40.0, door: u32::MAX }],
            room_sets: vec![vec![room]], columns: HashMap::from([((0, 0), vec![0]), ((1, 0), vec![1]), ((0, 1), vec![2]), ((2, 2), vec![3])]), group: vec![], pane_edges: HashMap::new(), floors: false, seams: false, strips: None };
        grid.join();
        let at = |k: usize| grid.places[k].at;
        assert!(grid.reaches_past(&world, at(0), &[room], at(1), &[room], &[]));
        assert!(!grid.reaches_past(&world, at(0), &[room], at(1), &[room], &[7]));
        assert!(!grid.reaches_past(&world, at(2), &[room], at(1), &[room], &[7]));
        assert!(grid.reaches_past(&world, at(0), &[room], at(2), &[room], &[7]));
        // Joined only through the barred doorway: only past it. A place on a part of its own (an
        // island) is joined to none, so nothing about it is only past a doorway
        assert!(grid.only_past(&world, at(2), &[room], at(1), &[room], &[7]));
        assert!(!grid.only_past(&world, at(2), &[room], at(1), &[room], &[]));
        assert!(!grid.only_past(&world, at(0), &[room], at(2), &[room], &[7]));
        assert!(!grid.only_past(&world, at(3), &[room], at(1), &[room], &[7]));
    }

    #[test]
    fn citystreet_bases_are_connected_in_both_directions() {
        let path = std::path::Path::new("data/map/m00/citystreet_large.map");
        let Ok(level) = crate::map::read(path) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let vis = Visibility::new(&level);
        let bases = crate::levels::find_bases(path);
        let pair = &bases[0];
        let feet = |at: V3| [at[0], world.ground_at(at[0], at[2], at[1] + STEP).unwrap(), at[2]];
        let (blue, gold) = (feet(pair.blue.starts()[0]), feet(pair.gold.starts()[0]));
        let rooms = |p: V3| vis.rooms_holding(&level, [p[0], p[1] + 50.0, p[2]], None);
        for starts in [vec![blue], vec![gold], vec![blue, gold]] {
            let seeds: Vec<_> = starts.iter().map(|&p| (p, rooms(p))).collect();
            let grid = Grid::new(&world, &level, &vis, &seeds);
            for (from, to) in [(blue, gold), (gold, blue)] {
                let way = grid.path(&world, from, &rooms(from), to, &rooms(to), &[]);
                assert!(way.is_some(), "no path from {from:?} to {to:?}, seeded from {starts:?}");
                let way = way.unwrap();
                let last = way.iter().rev().nth(1).map_or(from, |p| p.0);
                assert!((last[1] - to[1]).abs() <= STEP, "wrong-floor attachment: {last:?} -> {to:?}");
            }
        }
    }

    #[test]
    fn no_way_goes_under_a_table() {
        // rm02's room 100 has a block about 280 units square whose top (45 to 61 over the
        // floor) counts as floor, so no wall kept a body from walking through it
        let path = std::path::Path::new("data/map/rm02/rm02.map");
        let Ok(level) = crate::map::read(path) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let vis = Visibility::new(&level);
        let rooms = |p: V3| vis.rooms_holding(&level, [p[0], p[1] + 50.0, p[2]], None);
        let (from, to) = ([29300.0, 32767.0, 32900.0], [29960.0, 32767.0, 32720.0]);
        let grid = Grid::new(&world, &level, &vis, &[(from, rooms(from))]);
        let height = world.params().height;
        let under = |at: V3, f: f32| f > at[1] + STEP && f < at[1] + height;
        for p in &grid.places {
            for &r in &grid.room_sets[p.walls as usize] {
                let over = world.floors_in(r, p.at[0], p.at[2]).into_iter().find(|&f| under(p.at, f));
                assert!(over.is_none(), "a place at {:?} under a top of room {r} at {over:?}", p.at);
            }
        }
        // From beside the block to past it: a straight line would cross it
        let way = grid.path(&world, from, &rooms(from), to, &rooms(to), &[]).expect("a way across");
        let mut prev = from;
        for &(p, _) in &way {
            let n = (dist(prev, p) / 5.0).ceil() as usize;
            for k in 1..n {
                let t = k as f32 / n as f32;
                let at = [0, 1, 2].map(|c| prev[c] + (p[c] - prev[c]) * t);
                let Some(y) = world.ground_at(at[0], at[2], at[1] + STEP) else { continue };
                for r in rooms([at[0], y, at[2]]) {
                    let over = world.floors_in(r, at[0], at[2]).into_iter().find(|&f| under([at[0], y, at[2]], f));
                    assert!(over.is_none(), "{prev:?} -> {p:?} under a top of room {r} at {over:?}, at {at:?}");
                }
            }
            prev = p;
        }
    }

    #[test]
    fn a_leg_is_sampled_at_the_same_points_either_way() {
        // Ends whose differences do not divide evenly, so sampling from either end would round
        // differently
        for (a, b) in [([10.3, 0.7, -33.1], [517.9, 31.3, 211.7]), ([-1.0e4 / 3.0, 32767.0, 0.1], [-1.0e4 / 7.0, 32730.5, 999.9]),
            ([40.0, 0.0, 40.0], [40.0, 0.0, 300.0])] {
            let (mut forth, mut back): (Vec<[u32; 3]>, Vec<[u32; 3]>) = (leg_samples(a, b).map(|p| p.map(f32::to_bits)).collect(), leg_samples(b, a).map(|p| p.map(f32::to_bits)).collect());
            assert!(!forth.is_empty());
            forth.sort_unstable();
            back.sort_unstable();
            assert_eq!(forth, back, "{a:?} {b:?}");
        }
        // The ends are left out
        assert_eq!(leg_samples([0.0; 3], [5.0, 0.0, 0.0]).len(), 0);
        assert_eq!(leg_samples([0.0; 3], [20.0, 0.0, 0.0]).collect::<Vec<_>>(), vec![[10.0, 0.0, 0.0]]);
    }

    #[test]
    fn leg_fits_gives_one_answer_both_ways() {
        let map = crate::demo::map();
        let world = CollisionWorld::from_map(&map, Params::default());
        let vis = Visibility::new(&map);
        let from = [0.0; 3];
        let grid = Grid::new(&world, &map, &vis, &[(from, world.floor_rooms(from))]);
        let ends: Vec<V3> = grid.places.iter().step_by(37).map(|p| p.at).chain([[477.3, 0.0, 13.9], [-480.1, 0.0, -2.5]]).collect();
        let (mut fits, mut not) = (0, 0);
        for &a in &ends {
            for &b in &ends {
                let f = grid.leg_fits(&world, a, b);
                assert_eq!(f, grid.leg_fits(&world, b, a), "{a:?} {b:?}");
                if f { fits += 1 } else { not += 1 }
            }
        }
        assert!(fits > 0 && not > 0, "both answers are tried: {fits} fit, {not} do not");
    }

    #[test]
    fn a_leg_checked_in_parts_gives_the_whole_answer() {
        let map = crate::demo::map();
        let world = CollisionWorld::from_map(&map, Params::default());
        let vis = Visibility::new(&map);
        let from = [0.0; 3];
        let grid = Grid::new(&world, &map, &vis, &[(from, world.floor_rooms(from))]);
        let ends: Vec<V3> = grid.places.iter().step_by(29).map(|p| p.at).chain([[477.3, 0.0, 13.9], [-480.1, 0.0, -2.5]]).collect();
        let (mut fits, mut not, mut cut) = (0, 0, 7u32);
        for &a in &ends {
            for &b in &ends {
                let whole = grid.leg_fits(&world, a, b) && world.pane_path_clear(a, b);
                let n = leg_parts(a, b);
                // A part a body check: the glass, then each of its points
                assert_eq!(n as usize, 1 + leg_samples(a, b).len());
                let before = body_checks_made();
                assert_eq!(grid.leg_part_fits(&world, a, b, 0..n), whole, "{a:?} {b:?}");
                assert!(body_checks_made() - before <= n as u64);
                // Cut into pieces anywhere: the same answer
                cut = cut.wrapping_mul(31).wrapping_add(17);
                let k = cut % (n + 1);
                assert_eq!(grid.leg_part_fits(&world, a, b, 0..k) && grid.leg_part_fits(&world, a, b, k..n), whole, "{a:?} {b:?} cut at {k}");
                assert_eq!((0..n).all(|k| grid.leg_part_fits(&world, a, b, k..k + 1)), whole, "{a:?} {b:?} a part at a time");
                if whole { fits += 1 } else { not += 1 }
            }
        }
        assert!(fits > 0 && not > 0, "both answers are tried: {fits} fit, {not} do not");
        // The work is in proportion to the leg's length: a part for each FIT_EVERY, and the glass
        assert_eq!(leg_parts([0.0; 3], [5.0, 0.0, 0.0]), 1);
        assert_eq!(leg_parts([0.0; 3], [100.0, 0.0, 0.0]), 10);
        assert_eq!(leg_parts([0.0; 3], [1000.0, 0.0, 0.0]), 100);
    }

    #[test]
    fn an_attach_worked_a_body_check_at_a_time_is_the_attach() {
        let map = crate::demo::map();
        let world = CollisionWorld::from_map(&map, Params::default());
        let vis = Visibility::new(&map);
        let from = [0.0; 3];
        let grid = Grid::new(&world, &map, &vis, &[(from, world.floor_rooms(from))]);
        // Feet on places, between them, and by and past the walls (some attach nowhere)
        let mut feet: Vec<V3> = grid.places.iter().step_by(23).map(|p| [p.at[0] + 13.7, p.at[1], p.at[2] - 21.1]).collect();
        feet.extend([[477.3, 0.0, 13.9], [-480.1, 0.0, -2.5], [505.0, 0.0, 505.0], [2000.0, 0.0, 0.0], [0.0, 200.0, 0.0]]);
        let (mut placed, mut nowhere) = (0, 0);
        for &at in &feet {
            let rooms = world.floor_rooms(at);
            let want = grid.attach_place(&world, at, &rooms);
            for budget in [1u32, 2, 5, 1000] {
                let mut a = grid.attaching(at, rooms.clone());
                let mut steps = 0;
                let got = loop {
                    let mut left = budget;
                    let before = body_checks_made();
                    let done = grid.attach_step(&world, &mut a, &mut left);
                    let made = body_checks_made() - before;
                    assert!(made <= (budget - left) as u64, "{at:?}: {made} body checks made, {} counted", budget - left);
                    steps += 1;
                    assert!(steps < 10_000, "{at:?}: never done");
                    if let Some(place) = done {
                        break place;
                    }
                    assert_eq!(left, 0, "{at:?}: a step stops short only when its budget is spent");
                };
                assert_eq!(got, want, "{at:?} given {budget} a step");
            }
            if want.is_some() { placed += 1 } else { nowhere += 1 }
        }
        assert!(placed > 0 && nowhere > 0, "both answers are tried: {placed} placed, {nowhere} nowhere");
    }

    #[test]
    fn two_builds_of_a_grid_have_one_fingerprint() {
        let map = crate::demo::map();
        let world = CollisionWorld::from_map(&map, Params::default());
        let vis = Visibility::new(&map);
        let from = [0.0; 3];
        let build = |seed: V3| Grid::new(&world, &map, &vis, &[(seed, world.floor_rooms(seed))]);
        let (a, b) = (build(from), build(from));
        assert_eq!(a.fingerprint(), b.fingerprint());
        // A place moved, an edge's cost changed or a pane added changes it
        let mut moved = build(from);
        moved.places[3].at[1] += 1.0;
        assert_ne!(moved.fingerprint(), a.fingerprint());
        let mut cost = build(from);
        cost.edges[0].cost += 1.0;
        assert_ne!(cost.fingerprint(), a.fingerprint());
        let mut glass = build(from);
        glass.pane_edges.insert((0, 1), vec![4]);
        assert_ne!(glass.fingerprint(), a.fingerprint());
    }

    /// A floor with a platform `height` high on it (z from -250 to -50, x from -300 to 300, a wall
    /// under its back edge, open at its other edges), its `.sht` of one area with both floors and
    /// the platform's edges as strips, and where a man stands on it
    fn platform(height: f32) -> (CollisionWorld, Map, Visibility, crate::sht::Sht, V3, Vec<u32>) {
        use crate::sht::Wall;
        let mut world = CollisionWorld::flat_floor(0.0, 1000.0);
        world.add_ledge(-250.0, height, 300.0, 200.0);
        let map = crate::demo::map();
        let vis = Visibility::new(&map);
        let strip = |from: [f32; 2], to: [f32; 2], normal: [f32; 2]| Wall { flags: 0, bottom: 0.0, top: height, from, to, normal };
        let walls = vec![strip([-300.0, -50.0], [300.0, -50.0], [0.0, 1.0]), strip([-300.0, -250.0], [300.0, -250.0], [0.0, -1.0]),
            strip([-300.0, -250.0], [-300.0, -50.0], [-1.0, 0.0]), strip([300.0, -250.0], [300.0, -50.0], [1.0, 0.0])];
        let sht = crate::sim::sweep::tests::area_over([-1000.0, -1000.0, 1000.0, 1000.0], &[[-1000.0, -1000.0, 1000.0, 1000.0, 0.0], [-300.0, -250.0, 300.0, -50.0, height]], walls);
        (world, map, vis, sht, [0.0, height, -150.0], vec![u32::MAX])
    }

    const BELOW: V3 = [0.0, 0.0, 200.0];

    #[test]
    fn the_squads_grid_walks_off_a_ledge_the_sweep_passes_and_climbs_back_up_it() {
        let (world, map, vis, sht, top, rooms) = platform(96.0);
        let grid = Grid::with_ladders(&world, &map, &vis, &[(top, rooms.clone()), (BELOW, rooms.clone())], &[], true, Some(&sht));
        assert!(grid.path(&world, top, &rooms, BELOW, &rooms, &[]).is_some(), "no way down a drop of 96");
        // Back up it by the ledge climb, which costs its own
        let up = grid.distances(&world, BELOW, &rooms, &[]);
        let on_top = grid.attach_place(&world, top, &rooms).unwrap();
        assert!(up[on_top as usize].is_finite() && up[on_top as usize] >= LEDGE_COST, "the way back up: {}", up[on_top as usize]);
    }

    /// `platform` with no strip in its `.sht`: the sweep finds nothing, and no body steps the jump
    #[test]
    fn the_squads_grid_has_no_way_up_a_jump_with_no_strip() {
        let (world, map, vis, mut sht, top, rooms) = platform(96.0);
        sht.rooms[0].walls.clear();
        sht.rooms[0].areas[0].grid.walls = vec![Vec::new()];
        let grid = Grid::for_squad(&world, &map, &vis, &[(top, rooms.clone()), (BELOW, rooms.clone())], &[], Some(&sht));
        assert!(grid.path(&world, BELOW, &rooms, top, &rooms, &[]).is_none(), "a way up a jump of 96 nobody presses at");
    }

    // A way up more than a step that a body walks is no climb: no man is sent to press at it
    #[test]
    fn a_way_a_man_walks_up_is_no_ledge_way_however_far_it_rises() {
        let world = CollisionWorld::from_map(&crate::demo::map(), Params::default());
        let room = world.floor_rooms([20.0, 0.0, 20.0])[0];
        let mut grid = Grid { places: vec![
            Place { at: [20.0, 0.0, 20.0], room, walls: 0 },
            Place { at: [60.0, 70.0, 20.0], room, walls: 0 }],
            links: vec![(0, 1), (1, 1)], edges: vec![Edge { node: 1, cost: 81.0, door: u32::MAX }], room_sets: vec![vec![room]],
            columns: HashMap::from([((0, 0), vec![0]), ((1, 0), vec![1])]), group: vec![], pane_edges: HashMap::new(), floors: false, seams: false, strips: None };
        grid.join();
        assert!(!grid.ledge_way_near([20.0, 0.0, 20.0]));
    }

    // Every way up more than a step on the squad's grid is one a man presses at or walks
    #[test]
    fn no_way_up_is_left_that_nobody_presses_at_or_walks() {
        for name in ["sp02", "td07", "mint", "CL13"] {
            let path = format!("data/map/{name}/{name}.map");
            if !std::path::Path::new(&path).exists() {
                eprintln!("SKIPPED: no {path}");
                continue;
            }
            let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
            let mut sim = crate::net::setup::build_sim(&setup).unwrap();
            sim.use_live_ladders(&[]);
            sim.set_original_slopes(crate::recording::live_original_slopes());
            sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
            let sht = sim.sht.as_ref().expect("the level's strips");
            let grid = crate::net::tactics::Navigation::for_squad(&sim, &path, None).grid;
            let left: Vec<(V3, V3)> = grid.transitions().filter(|&(at, to, door)| {
                to[1] - at[1] > STEP && door.and_then(ladder_of).is_none()
                    && sht.area_of(at).is_some_and(|area| crate::sim::sweep::sweep_from(sht, Some(area), at, to, crate::sim::sweep::RADIUS) == crate::sim::sweep::Sweep::Clear)
                    && !arrives(&sim.world, Some(sht), at, to)
            }).map(|(at, to, _)| (at, to)).collect();
            assert!(left.is_empty(), "{name}: {} ways up nobody takes, as {:?}", left.len(), &left[..left.len().min(3)]);
            // A way up the sweep finds a ledge on: the man's own look for the strip, from its foot and facing its top, finds it
            let unseen: Vec<(V3, V3)> = grid.transitions().filter(|&(at, to, door)| {
                let (dx, dz) = (to[0] - at[0], to[2] - at[2]);
                let far = dx.hypot(dz);
                to[1] - at[1] > STEP && door.and_then(ladder_of).is_none() && far > 0.0
                    && sht.area_of(at).is_some_and(|area| crate::sim::sweep::sweep_from(sht, Some(area), at, to, crate::sim::sweep::RADIUS) == crate::sim::sweep::Sweep::Ledge)
                    && !sim.ledge_strip_ahead(None, at, [dx / far, dz / far], at[1], 0.9 * crate::sim::sweep::RADIUS)
            }).map(|(at, to, _)| (at, to)).collect();
            assert!(unseen.is_empty(), "{name}: {} ledge ways nobody sees, as {:?}", unseen.len(), &unseen[..unseen.len().min(3)]);
        }
    }

    // The floor below a ledge is on the squad's grid though every start is above it, as a flooded cave below a walkway,
    // when a man who drops down can climb back; below a drop with no way back it is not
    #[test]
    fn the_squads_grid_grows_down_a_ledge_a_man_can_climb_back_up() {
        for (height, back) in [(96.0, true), (170.0, false)] {
            let (world, map, vis, sht, top, rooms) = platform(height);
            let grid = Grid::for_squad(&world, &map, &vis, &[(top, rooms.clone())], &[], Some(&sht));
            assert_eq!(grid.path(&world, top, &rooms, BELOW, &rooms, &[]).is_some(), back, "down {height}");
            assert_eq!(grid.path(&world, BELOW, &rooms, top, &rooms, &[]).is_some(), back, "up {height}");
            // The terrorists' and hostages' grid is as it was
            let theirs = Grid::new(&world, &map, &vis, &[(top, rooms.clone())]);
            assert!(theirs.locate(BELOW, &rooms).is_none());
        }
    }

    // CL05: the hostages sit past a flooded cave, whose only ways in are ledges down from the walkways: a leader who dropped
    // in stood on no place, and his team's search never started
    #[test]
    fn on_cl05_the_squads_grid_reaches_the_flooded_cave_from_the_teams_start() {
        let map = "data/map/cl05/CL05.map";
        if !std::path::Path::new(map).exists() { return; }
        let mission = crate::mission::find(std::path::Path::new(map), crate::mission::Difficulty::Hard).unwrap();
        let setup = crate::net::proto::Setup { map: map.to_string(), mission: Some(mission.display().to_string()), respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        sim.use_live_ladders(&[]);
        sim.set_stair_floor_fix(true);
        sim.set_original_slopes(true);
        let rooms = |p: V3| sim.standing_rooms(p, None).0;
        let start = [25260.5, 32858.348, 37144.8];
        let grid = Grid::for_squad(&sim.world, &sim.level, &sim.visibility, &[(start, rooms(start))], &sim.ladders, sim.sht.as_ref());
        let cave = [29550.0, 32767.0, 36648.0];
        assert!(grid.attach_place(&sim.world, cave, &rooms(cave)).is_some(), "no place in the cave ({} places)", grid.len());
        assert!(grid.path(&sim.world, cave, &rooms(cave), start, &rooms(start), &[]).is_some(), "no way out of it");
    }

    #[test]
    fn a_drop_the_sweep_blocks_is_no_way() {
        // More than 175
        let (world, map, vis, sht, top, rooms) = platform(200.0);
        let grid = Grid::with_ladders(&world, &map, &vis, &[(top, rooms.clone()), (BELOW, rooms.clone())], &[], true, Some(&sht));
        assert!(grid.path(&world, top, &rooms, BELOW, &rooms, &[]).is_none());
        // 96, where the `.sht` has no floor beyond the platform's edge: the sweep, not the height, says
        let (world, map, vis, mut sht, top, rooms) = platform(96.0);
        let room = &mut sht.rooms[0];
        room.floor_tris.drain(0..2);
        room.areas[0].floor_tris = vec![0, 1];
        let grid = Grid::with_ladders(&world, &map, &vis, &[(top, rooms.clone()), (BELOW, rooms.clone())], &[], true, Some(&sht));
        assert!(grid.path(&world, top, &rooms, BELOW, &rooms, &[]).is_none());
        // And with no `.sht` there is no sweep to pass it
        let (world, map, vis, _, top, rooms) = platform(96.0);
        let grid = Grid::with_ladders(&world, &map, &vis, &[(top, rooms.clone()), (BELOW, rooms.clone())], &[], true, None);
        assert!(grid.path(&world, top, &rooms, BELOW, &rooms, &[]).is_none());
    }

    #[test]
    fn a_wall_strip_no_face_shows_is_no_way_across() {
        // Flat floor with a strip along z = 0 from x = -1000 to 500: the way across is round its end
        let world = CollisionWorld::flat_floor(0.0, 1000.0);
        let map = crate::demo::map();
        let vis = Visibility::new(&map);
        let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [-1000.0, 0.0], to: [500.0, 0.0], normal: [0.0, 1.0] };
        let sht = crate::sim::sweep::tests::area_over([-1000.0, -1000.0, 1000.0, 1000.0], &[[-1000.0, -1000.0, 1000.0, 1000.0, 0.0]], vec![wall]);
        let (a, b, rooms) = ([0.0, 0.0, 200.0], [0.0, 0.0, -200.0], vec![u32::MAX]);
        let far = |sht: Option<&crate::sht::Sht>| {
            let grid = Grid::for_squad(&world, &map, &vis, &[(a, rooms.clone()), (b, rooms.clone())], &[], sht);
            assert_eq!(grid.leg_fits(&world, a, b), sht.is_none(), "the straight leg through the strip");
            let way = grid.path(&world, a, &rooms, b, &rooms, &[]).unwrap();
            assert!(way.windows(2).all(|w| grid.leg_fits(&world, w[0].0, w[1].0)), "a way made straight across the strip: {way:?}");
            // The search spread over ticks, which the men of a game ask, gives the same way
            use crate::sim::nav::continuation::{Blockers, Flood, Route};
            let blockers = Blockers::capture(&world, 0, &[]);
            let (from, goal) = (blockers.attach(&grid, &world, a, &rooms).unwrap(), blockers.attach(&grid, &world, b, &rooms).unwrap());
            let mut flood = Flood::new();
            flood.reset(from, None);
            while !flood.step(&grid, &world, &blockers, &[], &mut 65536) {}
            let mut route = Route::new(goal, b);
            let spread = loop {
                if let Some(r) = route.step(&grid, &world, &blockers, &flood.paths, &mut 97) { break r; }
            };
            assert_eq!(spread.unwrap(), way);
            grid.distances(&world, a, &rooms, &[])[grid.attach_place(&world, b, &rooms).unwrap() as usize]
        };
        assert!(far(None) < 600.0, "{}", far(None));
        assert!(far(Some(&sht)) > 900.0, "straight through the strip: {}", far(Some(&sht)));
    }

    // Places a strip pushes a body off held the men who walked for them, and one between two strips held them for good
    #[test]
    fn no_place_is_nearer_a_strip_than_a_body_fits_but_where_nothing_else_leads_on() {
        let world = CollisionWorld::flat_floor(0.0, 1000.0);
        let map = crate::demo::map();
        let vis = Visibility::new(&map);
        let strip = |from: [f32; 2], to: [f32; 2], normal: [f32; 2]| crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from, to, normal };
        // Two halls, their walls at z = -200 and 200 with one gap each, and a way 80 wide from gap to gap
        let mut walls = vec![strip([0.0, -200.0], [0.0, 200.0], [1.0, 0.0]), strip([80.0, -200.0], [80.0, 200.0], [-1.0, 0.0])];
        for (x0, x1) in [(-1000.0, 0.0), (80.0, 1000.0)] {
            walls.push(strip([x0, -200.0], [x1, -200.0], [0.0, -1.0]));
            walls.push(strip([x0, 200.0], [x1, 200.0], [0.0, 1.0]));
        }
        let sht = crate::sim::sweep::tests::area_over([-1000.0, -1000.0, 1000.0, 1000.0], &[[-1000.0, -1000.0, 1000.0, 1000.0, 0.0]], walls);
        let (south, north, rooms) = ([40.0, 0.0, -500.0], [40.0, 0.0, 500.0], vec![u32::MAX]);
        let grid = Grid::for_squad(&world, &map, &vis, &[(south, rooms.clone())], &[], Some(&sht));
        assert!(grid.path(&world, south, &rooms, north, &rooms, &[]).is_some(), "the narrow way is lost");
        let near = |p: &&Place| crate::sim::sweep::push_out(&sht, p.at, p.at, crate::sim::sweep::RADIUS, world.params().height).is_some();
        let wide: Vec<V3> = grid.places.iter().filter(near).map(|p| p.at).filter(|at| at[2].abs() > 300.0 || !(-40.0..=120.0).contains(&at[0])).collect();
        assert!(wide.is_empty(), "too near a strip: {wide:?}");
    }

    // A strip holds a man's whole body off it, its ends too: on RM05 a step that passed a strip's end held every man who took it
    #[test]
    fn no_step_of_a_way_is_one_a_strips_end_holds_a_body_from() {
        let world = CollisionWorld::flat_floor(0.0, 1000.0);
        let map = crate::demo::map();
        let vis = Visibility::new(&map);
        // It faces north and ends at x = 10: the line straight south at x = 20 passes it, a body does not
        let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [-600.0, -18.0], to: [10.0, -18.0], normal: [0.0, 1.0] };
        let sht = crate::sim::sweep::tests::area_over([-1000.0, -1000.0, 1000.0, 1000.0], &[[-1000.0, -1000.0, 1000.0, 1000.0, 0.0]], vec![wall]);
        let (north, south, rooms) = ([20.0, 0.0, 180.0], [20.0, 0.0, -20.0], vec![u32::MAX]);
        let grid = Grid::for_squad(&world, &map, &vis, &[(north, rooms.clone())], &[], Some(&sht));
        // A man on the strips walks every step from one place to another
        let walks = |a: V3, b: V3| {
            let mut body = Player::new(a);
            body.on_ground = true;
            (0..100).any(|_| {
                let (x, z) = (b[0] - body.pos[0], b[2] - body.pos[2]);
                let left = x.hypot(z);
                if left < crate::net::tactics::ARRIVE {
                    return true;
                }
                let walls = |from: V3, to: V3| crate::sim::sweep::walk_push(&sht, from, to, crate::sim::sweep::RADIUS, world.params().height, true).map_or(to, |q| [q[0], to[1], q[2]]);
                world.step_body_walled(&mut body, [x / left * 5.0, z / left * 5.0], crate::sim::TICK, world.params().radius, walls);
                false
            })
        };
        let held: Vec<(V3, V3)> = (0..grid.places.len()).flat_map(|i| grid.neighbors(i).map(move |n| (i, n.0 as usize)))
            .map(|(i, j)| (grid.places[i].at, grid.places[j].at)).filter(|&(a, b)| !walks(a, b)).collect();
        assert!(held.is_empty(), "steps a man cannot walk: {} such as {:?}", held.len(), &held[..held.len().min(4)]);
        let way: Vec<V3> = grid.path(&world, north, &rooms, south, &rooms, &[]).expect("a way round the end").iter().map(|w| w.0).collect();
        assert!(way.windows(2).all(|w| walks(w[0], w[1])), "a way made straight past the end: {way:?}");
    }

    // On CL09 two places a few steps apart through a gap were 17000 apart, as the ways from the start met at the gap from both sides
    #[test]
    fn a_narrow_gap_the_start_has_no_use_for_stays_where_the_way_round_is_long() {
        let world = CollisionWorld::flat_floor(0.0, 3000.0);
        let map = crate::demo::map();
        let vis = Visibility::new(&map);
        // One wall, its faces 80 apart, with a wide opening at the start and a gap 80 wide at the far end
        let strip = |from: [f32; 2], to: [f32; 2], normal: [f32; 2]| crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from, to, normal };
        let mut walls = Vec::new();
        for (x0, x1) in [(-3000.0, -2800.0), (-2720.0, 2600.0)] {
            walls.push(strip([x0, -40.0], [x1, -40.0], [0.0, -1.0]));
            walls.push(strip([x0, 40.0], [x1, 40.0], [0.0, 1.0]));
        }
        walls.push(strip([-2800.0, -40.0], [-2800.0, 40.0], [1.0, 0.0]));
        walls.push(strip([-2720.0, -40.0], [-2720.0, 40.0], [-1.0, 0.0]));
        let around = [-3000.0, -3000.0, 3000.0, 3000.0];
        let sht = crate::sim::sweep::tests::area_over(around, &[[-3000.0, -3000.0, 3000.0, 3000.0, 0.0]], walls);
        let (start, rooms) = ([2800.0, 0.0, 0.0], vec![u32::MAX]);
        let grid = Grid::for_squad(&world, &map, &vis, &[(start, rooms.clone())], &[], Some(&sht));
        let (south, north) = ([-2760.0, 0.0, -300.0], [-2760.0, 0.0, 300.0]);
        let far = grid.distances(&world, south, &rooms, &[])[grid.attach_place(&world, north, &rooms).unwrap() as usize];
        assert!(far < 1000.0, "round by the start: {far}");
    }

    // CL05's cave: the ways through strips no other way led round sent the men against them, where they stood for good
    #[test]
    fn a_strip_from_wall_to_wall_is_crossed_only_by_a_step_the_body_gets_through() {
        let world = CollisionWorld::flat_floor(0.0, 1000.0);
        let map = crate::demo::map();
        let vis = Visibility::new(&map);
        // It stops a man only from the side it faces
        let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [-1000.0, 0.0], to: [1000.0, 0.0], normal: [0.0, 1.0] };
        let sht = crate::sim::sweep::tests::area_over([-1000.0, -1000.0, 1000.0, 1000.0], &[[-1000.0, -1000.0, 1000.0, 1000.0, 0.0]], vec![wall]);
        let (before, behind, rooms) = ([0.0, 0.0, 200.0], [0.0, 0.0, -200.0], vec![u32::MAX]);
        let grid = Grid::for_squad(&world, &map, &vis, &[(before, rooms.clone()), (behind, rooms.clone())], &[], Some(&sht));
        assert!(grid.path(&world, before, &rooms, behind, &rooms, &[]).is_none(), "a way against the strip");
        assert!(grid.path(&world, behind, &rooms, before, &rooms, &[]).is_some(), "no way from behind it");
    }

    #[test]
    fn a_body_that_starts_against_a_strip_does_not_get_through_it() {
        let world = CollisionWorld::flat_floor(0.0, 1000.0);
        let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [22.0, -1000.0], to: [22.0, 1000.0], normal: [-1.0, 0.0] };
        let sht = crate::sim::sweep::tests::area_over([-1000.0, -1000.0, 1000.0, 1000.0], &[[-1000.0, -1000.0, 1000.0, 1000.0, 0.0]], vec![wall]);
        assert!(!body_walks(&world, &sht, [20.0, 0.0, 0.0], [60.0, 0.0, 0.0]));
        assert!(body_walks(&world, &sht, [60.0, 0.0, 0.0], [20.0, 0.0, 0.0]), "from behind it");
    }

    /// The grid `parts` (`Grid::from_parts`) thinned from place 0, with a strip along x = 0 that pushes a body off the places near it
    fn thinned_beside_a_strip(places: &[(V3, u32)], links: &[(u32, u32, Option<u32>)], panes: &[(u32, u32)]) -> Grid {
        let world = CollisionWorld::flat_floor(0.0, 1000.0);
        let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [0.0, -1000.0], to: [0.0, 1000.0], normal: [1.0, 0.0] };
        let sht = crate::sim::sweep::tests::area_over([-1000.0, -1000.0, 1000.0, 1000.0], &[[-1000.0, -1000.0, 1000.0, 1000.0, 0.0]], vec![wall]);
        let mut grid = Grid::from_parts(places, links);
        grid.strips = Some(std::sync::Arc::new(Strips::new(&sht)));
        for &leg in panes {
            grid.pane_edges.insert(leg, vec![0]);
        }
        grid.thinned(&world, [(places[0].0, vec![places[0].1])].iter())
    }

    #[test]
    fn a_way_through_whole_glass_is_not_the_way_round_a_place_against_a_strip() {
        // Down from 0 to 1, back up through a pane, or by place 2, which stands against the strip
        let places = [([200.0, 0.0, 0.0], 1), ([200.0, 0.0, 200.0], 1), ([20.0, 0.0, 100.0], 1)];
        let links = [(0, 1, None), (1, 0, None), (1, 2, None), (2, 0, None)];
        assert_eq!(thinned_beside_a_strip(&places, &links, &[(1, 0)]).len(), 3);
        // Without the glass there is a way round it
        assert_eq!(thinned_beside_a_strip(&places, &links, &[]).len(), 2);
    }

    #[test]
    fn a_doorway_keeps_its_way_back_where_only_its_way_in_is_clear_of_the_strips() {
        // Doorway 7 goes from 0 to 1, and back only by place 2 against the strip; doorway 8 also leads back
        let places = [([200.0, 0.0, 0.0], 1), ([200.0, 0.0, 200.0], 2), ([20.0, 0.0, 200.0], 2)];
        let links = [(0, 1, Some(7)), (1, 2, None), (2, 0, Some(7)), (1, 0, Some(8))];
        assert_eq!(thinned_beside_a_strip(&places, &links, &[]).len(), 3);
    }

    #[test]
    fn a_place_against_a_strip_that_nothing_leads_out_of_goes() {
        let places = [([200.0, 0.0, 0.0], 1), ([20.0, 0.0, 0.0], 1)];
        assert_eq!(thinned_beside_a_strip(&places, &[(0, 1, None)], &[]).len(), 1);
        // One the start does not lead to either is not judged
        assert_eq!(thinned_beside_a_strip(&places, &[], &[]).len(), 2);
    }

    #[test]
    fn a_strip_up_the_side_of_a_ramp_stands_across_a_leg_from_beside_its_foot() {
        // A ramp of steps from x = 400 at 0 up to x = 0 at 100, south of z = 0, and along its side a strip as high as its top.
        // The straight leg from beside the foot meets the side where a man halfway up would step over it, but he who walks
        // the leg is still on the floor below
        let mut floors = vec![[-1000.0, 0.0, 1000.0, 1000.0, 0.0], [400.0, -1000.0, 1000.0, 0.0, 0.0]];
        floors.extend((0..10).map(|k| [360.0 - 40.0 * k as f32, -200.0, 400.0 - 40.0 * k as f32, 0.0, 10.0 * (k + 1) as f32]));
        let side = crate::sht::Wall { flags: 0, bottom: 0.0, top: 100.0, from: [0.0, 0.0], to: [400.0, 0.0], normal: [0.0, 1.0] };
        let sht = crate::sim::sweep::tests::area_over([-1000.0, -1000.0, 1000.0, 1000.0], &floors, vec![side]);
        assert!(strip_across(Some(&Strips::new(&sht)), [420.0, 0.0, 23.0], [20.0, 100.0, -17.0]));
        // From the foot itself there is nothing across the way
        assert!(!strip_across(Some(&Strips::new(&sht)), [420.0, 0.0, -20.0], [20.0, 100.0, -20.0]));
    }

    #[test]
    fn the_terrorists_grid_keeps_its_ways_as_they_were() {
        let (world, map, vis, _, top, rooms) = platform(96.0);
        let grid = Grid::new(&world, &map, &vis, &[(top, rooms.clone()), (BELOW, rooms.clone())]);
        assert!(grid.path(&world, top, &rooms, BELOW, &rooms, &[]).is_none());
    }

    #[test]
    fn on_tm01_the_squads_grid_reaches_the_first_point_off_the_start_platform() {
        let path = "data/map/tm01/tm01.map";
        if !std::path::Path::new(path).exists() { return; }
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        // As a game played alone loads it before the squad's grid is built
        sim.use_live_ladders(&[]);
        assert!(sim.sht.is_some());
        // Team 0's start on the platform in room 400, and its plan's first MoveTo point
        let start = [44575.0, 34264.0, 31173.0];
        let point = [44659.0, 34216.0, 32275.0];
        let goal = [point[0], sim.world.ground_at(point[0], point[2], point[1] + 100.0).unwrap(), point[2]];
        let nav = crate::net::tactics::Navigation::for_squad_from(&sim, path, &[start]);
        let rooms = |p: V3| sim.standing_rooms(p, None).0;
        assert!(nav.grid.path(&sim.world, start, &rooms(start), goal, &rooms(goal), &[]).is_some(), "no way from {start:?} to {goal:?}");
    }

    /// Floors of rooms 1 and 2 meeting along z = 0 in one portal from x = -500 to 2000, its middle 750 from x = 0, with
    /// no floor under them that a body could reach
    fn wide_doorway() -> (CollisionWorld, Map, Visibility) {
        let mut world = CollisionWorld::flat_floor(5000.0, 3000.0);
        world.add_room_floor(1, 0.0, -1000.0, 0.0);
        world.add_room_floor(2, 0.0, 0.0, 1000.0);
        let mut map = crate::demo::map();
        let v = |x, y| crate::map::Vertex { x, y, z: 0.0 };
        map.portals.portals.push(crate::map::Portal { id: 1, name: "wide".into(), coordinates: vec![v(-500.0, 0.0), v(2000.0, 0.0), v(2000.0, 400.0), v(-500.0, 400.0)], room: 1, opposite_room: 2 });
        let visibility = Visibility::new(&map);
        (world, map, visibility)
    }

    // A man or a goal in the air past an upper floor's edge is not on that floor, however far down the next one lies
    #[test]
    fn a_point_past_a_ledge_over_a_floor_far_below_is_not_on_the_upper_floors_grid() {
        let mut world = CollisionWorld::flat_floor(-500.0, 3000.0);
        world.add_room_floor(1, 0.0, -1000.0, 0.0);
        let map = crate::demo::map();
        let vis = Visibility::new(&map);
        let grid = Grid::for_squad(&world, &map, &vis, &[(NEAR, vec![1])], &[], None);
        assert!(grid.attach_place(&world, [0.0, 0.0, -30.0], &[1]).is_some());
        assert_eq!(grid.attach_place(&world, [0.0, 0.0, 5.0], &[1]), None);
    }

    /// One room's floor along z with no face between `from` and `to`, and no floor under it
    fn split_floor(from: f32, to: f32) -> (CollisionWorld, Map, Visibility) {
        let mut world = CollisionWorld::flat_floor(5000.0, 3000.0);
        world.add_room_floor(1, 0.0, -1000.0, from);
        world.add_room_floor(1, 0.0, to, 1000.0);
        let map = crate::demo::map();
        let visibility = Visibility::new(&map);
        (world, map, visibility)
    }

    const NEAR: V3 = [0.0, 0.0, -500.0];
    const FAR: V3 = [0.0, 0.0, 500.0];

    fn way(world: &CollisionWorld, grid: &Grid, from: (V3, u32), to: (V3, u32)) -> bool {
        grid.path(world, from.0, &[from.1], to.0, &[to.1], &[]).is_some()
    }

    #[test]
    fn the_squads_grid_steps_through_a_wide_doorway_far_from_its_middle() {
        let (world, map, vis) = wide_doorway();
        let grid = Grid::for_squad(&world, &map, &vis, &[(NEAR, vec![1])], &[], None);
        assert!(way(&world, &grid, (NEAR, 1), (FAR, 2)), "no way through the doorway: {} places", grid.len());
    }

    #[test]
    fn the_squads_grid_crosses_a_hairline_seam_in_the_floor() {
        // The column centre at z = 20 has no face
        let (world, map, vis) = split_floor(19.5, 20.5);
        let grid = Grid::for_squad(&world, &map, &vis, &[(NEAR, vec![1])], &[], None);
        assert!(way(&world, &grid, (NEAR, 1), (FAR, 1)), "the seam cuts the floor: {} places", grid.len());
        let z = [-500.0, 500.0].map(|z| [0.0, 0.0, z]);
        assert!(grid.leg_fits(&world, [0.0, 0.0, -100.0], [0.0, 0.0, 100.0]), "no leg straight over the seam between {z:?}");
    }

    #[test]
    fn the_squads_grid_does_not_bridge_a_gap_a_body_could_fall_into() {
        let (world, map, vis) = split_floor(0.0, 40.0);
        let grid = Grid::for_squad(&world, &map, &vis, &[(NEAR, vec![1])], &[], None);
        assert!(!way(&world, &grid, (NEAR, 1), (FAR, 1)));
    }

    /// The links of `grid` tagged with `portal`
    fn links_through(grid: &Grid, portal: usize) -> usize {
        (0..grid.len() as u32).map(|i| grid.links_of(i).filter(|l| l.2 == Some(portal as u32)).count()).sum()
    }

    #[test]
    fn a_wide_doorway_between_sides_already_joined_gets_no_far_crossing() {
        let (world, mut map, _) = wide_doorway();
        let wide = map.portals.portals.pop().unwrap();
        let v = |x, y| crate::map::Vertex { x, y, z: 0.0 };
        map.portals.portals.push(crate::map::Portal { id: 2, name: "narrow".into(), coordinates: vec![v(-400.0, 0.0), v(-200.0, 0.0), v(-200.0, 400.0), v(-400.0, 400.0)], room: 1, opposite_room: 2 });
        map.portals.portals.push(wide);
        let vis = Visibility::new(&map);
        let grid = Grid::for_squad(&world, &map, &vis, &[(NEAR, vec![1])], &[], None);
        assert!(way(&world, &grid, (NEAR, 1), (FAR, 2)), "no way through the narrow doorway");
        assert_eq!(links_through(&grid, map.portals.portals.len() - 1), 0, "the wide doorway was crossed far from its middle");
    }

    /// `wide_doorway` with room 2's floor 90 below room 1's: more than a step
    fn wide_drop() -> (CollisionWorld, Map, Visibility) {
        let (_, mut map, _) = wide_doorway();
        let mut world = CollisionWorld::flat_floor(5000.0, 3000.0);
        world.add_room_floor(1, 0.0, -1000.0, 0.0);
        world.add_room_floor(2, -90.0, 0.0, 1000.0);
        for c in &mut map.portals.portals.last_mut().unwrap().coordinates[..2] {
            c.y = -90.0;
        }
        let visibility = Visibility::new(&map);
        (world, map, visibility)
    }

    #[test]
    fn a_far_crossing_with_no_way_back_is_left_out() {
        let (world, map, vis) = wide_drop();
        // A `.sht` with no area here: nothing is climbed back up
        let sht = crate::sim::sweep::tests::area_over([5000.0, 5000.0, 6000.0, 6000.0], &[[5000.0, 5000.0, 6000.0, 6000.0, 0.0]], vec![]);
        let grid = Grid::for_squad(&world, &map, &vis, &[(NEAR, vec![1])], &[], Some(&sht));
        assert_eq!(links_through(&grid, map.portals.portals.len() - 1), 0, "a link leads where there is no way out");
        assert!((0..grid.len() as u32).all(|i| grid.room_of(i) == 1), "places are left that nothing leads to");
    }

    #[test]
    fn a_far_crossing_a_man_climbs_back_from_is_kept() {
        let (world, map, vis) = wide_drop();
        let grid = Grid::for_squad(&world, &map, &vis, &[(NEAR, vec![1])], &[], None);
        assert!(way(&world, &grid, (NEAR, 1), ([0.0, -90.0, 500.0], 2)), "no way down");
        assert!(way(&world, &grid, ([0.0, -90.0, 500.0], 2), (NEAR, 1)), "no way back up");
    }

    // Hostages and terrorists are in recordings: their grids are as they were
    #[test]
    fn the_other_grids_keep_to_the_doorways_middle_and_the_column_centre() {
        let (world, map, vis) = wide_doorway();
        let (split, plain, plain_vis) = split_floor(19.5, 20.5);
        for climbs in [false, true] {
            let grid = Grid::with_ladders(&world, &map, &vis, &[(NEAR, vec![1])], &[], climbs, None);
            assert!(!way(&world, &grid, (NEAR, 1), (FAR, 2)), "climbs {climbs}");
            let grid = Grid::with_ladders(&split, &plain, &plain_vis, &[(NEAR, vec![1])], &[], climbs, None);
            assert!(!way(&split, &grid, (NEAR, 1), (FAR, 1)), "climbs {climbs}");
        }
    }

    #[test]
    fn a_leg_is_searched_in_the_file_only_where_a_strip_is_near_and_answers_the_same() {
        let mut checked = 0;
        for name in ["cl08", "cl04", "m01"] {
            let path = format!("data/map/{name}/{name}.map");
            if !std::path::Path::new(&path).exists() {
                eprintln!("SKIPPED: no {path}");
                continue;
            }
            let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
            let mut sim = crate::net::setup::build_sim(&setup).unwrap();
            sim.use_live_ladders(&[]);
            let sht = sim.sht.as_ref().expect("the level's .sht");
            let strips = Strips::new(sht);
            let grid = crate::net::tactics::Navigation::for_squad(&sim, &path, None).grid;
            let (mut legs, mut near, mut across) = (0, 0, 0);
            for i in (0..grid.len() as u32).step_by(17) {
                let a = grid.at(i);
                // To the place beside it, and a long leg to one far along the grid's list
                let far = grid.at((i + 977) % grid.len() as u32);
                for b in grid.links_of(i).map(|(j, _, _)| grid.at(j)).chain([far, [a[0] + 41.0, a[1], a[2] - 37.0]]) {
                    let walked = strip_walked(sht, a, b);
                    assert_eq!(strip_across(Some(&strips), a, b), walked, "{name}: {a:?} {b:?}");
                    legs += 1;
                    near += usize::from(strips.near(a, b, STRIP_REACH));
                    across += usize::from(walked);
                }
            }
            println!("{name}: legs={legs} searched={near} across={across}");
            assert!(across > 0, "{name}: no leg of the sample crosses a strip");
            assert!(near * 4 < legs, "{name}: {near} of {legs} legs are searched for in the file");
            checked += 1;
        }
        println!("levels checked: {checked}");
    }
}
