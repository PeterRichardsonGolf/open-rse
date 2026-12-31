//! Persistent cursors for bot queries. Static geometry is borrowed anew on each slice;
//! dynamic blockers are captured once and never read from the live world during a query.
use super::*;

#[derive(Clone, Debug)]
pub struct Blockers {
    panes: Vec<bool>,
    leaves: Vec<FrozenLeaf>,
    /// Doorway portals no way may cross, by portal index. Empty bars none; a portal past its end
    /// is not barred. Ours: a team's search bars the doors it will not open.
    barred: Vec<bool>,
    /// Whether no way may climb a ladder link. Ours: a team's search is not sent over ladders yet.
    no_ladders: bool,
    /// Grid links no way may cross, each the way it is barred: a team search's doorways it keeps off
    links: std::collections::HashSet<(u32, u32)>,
    /// Grid places a step onto costs more (`DANGER_TIMES`): a terrorist is known to see them. A way
    /// goes round them where it can, and no straight leg is drawn over one the way kept off.
    costly: std::sync::Arc<std::collections::HashSet<u32>>,
    /// Grid places another team is walking or about to: a step onto one costs `CROWD_TIMES` more
    crowded: std::sync::Arc<std::collections::HashSet<u32>>,
}

/// How many times its own length a step onto crowded ground costs on top: another way is taken
/// when it is up to half as long again
pub const CROWD_TIMES: f32 = 0.5;

/// How many times its own length a step onto a costly place costs on top
pub const DANGER_TIMES: f32 = 4.0;

/// A door leaf as a search saw it when it started.
#[derive(Clone, Copy, Debug)]
pub struct LeafState {
    pub door: usize,
    pub open: f32,
    pub opening: bool,
}

/// A leaf's bounds over its remaining motion, and its triangles if it was still.
#[derive(Clone, Debug)]
struct FrozenLeaf {
    door: usize,
    opening: bool,
    leaf: crate::collision::LeafSnapshot,
}

/// The node whose edges a flood is relaxing, and the next edge to try.
#[derive(Clone, Copy)]
struct Expanding {
    node: u32,
    cost: f32,
    edge: u32,
    end: u32,
}

impl Blockers {
    pub fn capture(
        world: &CollisionWorld,
        pane_count: usize,
        leaves: &[LeafState],
    ) -> Self {
        Self {
            panes: (0..pane_count as u32)
                .map(|p| world.pane_broken(p))
                .collect(),
            leaves: leaves
                .iter()
                .filter_map(|s| {
                    world
                        .freeze_leaf(s.door, s.open, if s.opening { 1.0 } else { 0.0 })
                        .map(|leaf| FrozenLeaf { door: s.door, opening: s.opening, leaf })
                })
                .collect(),
            barred: Vec::new(),
            no_ladders: false,
            links: Default::default(),
            costly: Default::default(),
            crowded: Default::default(),
        }
    }

    /// These blockers with ladder links closed to every way, or not
    pub fn forbid_ladders(mut self, forbid: bool) -> Self {
        self.no_ladders = forbid;
        self
    }

    /// These blockers with the doorway portals in `barred` (by portal index) closed to every way
    pub fn bar(mut self, barred: Vec<bool>) -> Self {
        self.barred = barred;
        self
    }

    /// These blockers with the grid links in `links` closed to every way
    pub fn bar_links(mut self, links: std::collections::HashSet<(u32, u32)>) -> Self {
        self.links = links;
        self
    }

    /// These blockers with the grid places in `costly` costing more to every way
    pub fn costly(mut self, costly: std::sync::Arc<std::collections::HashSet<u32>>) -> Self {
        self.costly = costly;
        self
    }

    /// These blockers with the grid places in `crowded` costing a little more to every way
    pub fn crowded(mut self, crowded: std::sync::Arc<std::collections::HashSet<u32>>) -> Self {
        self.crowded = crowded;
        self
    }

    /// Whether a way pays to step onto the grid place
    fn dear(&self, node: u32) -> bool {
        self.costly.contains(&node) || self.crowded.contains(&node)
    }

    pub fn changed(&self, other: &Self) -> bool {
        self.panes != other.panes
            || self.leaves.len() != other.leaves.len()
            || self
                .leaves
                .iter()
                .any(|a| !other.leaves.iter().any(|b| b.door == a.door && b.opening == a.opening))
    }

    fn doors_clear(&self, world: &CollisionWorld, a: V3, b: V3) -> bool {
        self.leaves
            .iter()
            .all(|f| f.leaf.clear(*world.params(), a, b))
    }

    pub fn clear(&self, world: &CollisionWorld, a: V3, b: V3) -> bool {
        self.doors_clear(world, a, b)
            && world
                .panes_on_leg(a, b)
                .iter()
                .all(|&p| self.panes[p as usize])
    }

    pub fn attach(
        &self,
        grid: &Grid,
        world: &CollisionWorld,
        feet: V3,
        rooms: &[u32],
    ) -> Option<u32> {
        grid.nearest_where(feet, rooms, |i| self.connects(grid, world, feet, i, rooms))
    }

    pub fn connects(
        &self,
        grid: &Grid,
        world: &CollisionWorld,
        feet: V3,
        node: u32,
        rooms: &[u32],
    ) -> bool {
        self.clear(world, feet, grid.places[node as usize].at)
            && grid.attachment(world, feet, node, rooms)
    }
}

impl Grid {
    pub fn at(&self, node: u32) -> V3 {
        self.places[node as usize].at
    }

    pub fn joined(&self, a: u32, b: u32) -> bool {
        self.group[a as usize] == self.group[b as usize]
    }

    /// Work units for one complete flood: resets, heap pops and edge relaxations.
    pub fn flood_units(&self) -> usize {
        self.len() / RESET_PER_UNIT + self.len() + self.edges.len()
    }
}

/// One reusable workspace. Initialization, heap pops and individual edge relaxations
/// all consume work. A yield in a node preserves the exact neighbor order.
pub struct Flood {
    pub paths: Paths,
    open: BinaryHeap<(Reverse<Key>, Key, u32)>,
    active: Option<Expanding>,
    start: u32,
    /// A goal turns the flood into A*, which stops once the goal leaves the heap.
    goal: Option<(u32, V3)>,
    initialized: usize,
}

/// Places reset per unit of work. Resetting is far cheaper than relaxing an edge.
const RESET_PER_UNIT: usize = 64;

impl Flood {
    pub fn new() -> Self {
        Self {
            paths: Paths {
                cost: Vec::new(),
                came: Vec::new(),
                leaves: Vec::new(),
            },
            open: BinaryHeap::new(),
            active: None,
            start: 0,
            goal: None,
            initialized: 0,
        }
    }

    pub fn reset(&mut self, start: u32, goal: Option<(u32, V3)>) {
        self.start = start;
        self.goal = goal;
        self.initialized = 0;
        self.active = None;
        self.open.clear();
    }

    pub fn bytes(&self) -> usize {
        self.paths.cost.capacity() * std::mem::size_of::<f32>()
            + self.paths.came.capacity() * std::mem::size_of::<(u32, Option<u32>)>()
            + self.open.capacity() * std::mem::size_of::<(Reverse<Key>, Key, u32)>()
    }

    fn heuristic(&self, grid: &Grid, node: u32) -> f32 {
        self.goal.map_or(0.0, |(_, at)| dist(grid.places[node as usize].at, at))
    }

    pub fn step(
        &mut self,
        grid: &Grid,
        world: &CollisionWorld,
        blockers: &Blockers,
        shut: &[bool],
        work: &mut usize,
    ) -> bool {
        while *work > 0 {
            *work -= 1;
            if self.initialized < grid.len() {
                let (from, to) = (self.initialized, (self.initialized + RESET_PER_UNIT).min(grid.len()));
                self.paths.cost.resize(self.paths.cost.len().max(to), f32::INFINITY);
                self.paths.came.resize(self.paths.came.len().max(to), (u32::MAX, None));
                self.paths.cost[from..to].fill(f32::INFINITY);
                self.paths.came[from..to].fill((u32::MAX, None));
                self.initialized = to;
                if self.initialized == grid.len() {
                    self.paths.cost.truncate(grid.len());
                    self.paths.came.truncate(grid.len());
                    self.paths.cost[self.start as usize] = 0.0;
                    let h = self.heuristic(grid, self.start);
                    self.open.push((Reverse(Key(h)), Key(0.0), self.start));
                }
                continue;
            }
            if let Some(Expanding { node: i, cost: here, edge, end }) = self.active {
                if edge == end {
                    self.active = None;
                    continue;
                }
                self.active = Some(Expanding { node: i, cost: here, edge: edge + 1, end });
                let e = &grid.edges[edge as usize];
                // Most maps have few glass legs and most searches no frozen leaves. Skip those
                // checks then: the hash and the extra place read cost more than the edge itself.
                if (!grid.pane_edges.is_empty() && grid
                    .pane_edges
                    .get(&(i, e.node))
                    .is_some_and(|p| p.iter().any(|&p| !blockers.panes[p as usize])))
                    || (!blockers.leaves.is_empty() && !blockers.doors_clear(
                        world,
                        grid.places[i as usize].at,
                        grid.places[e.node as usize].at,
                    ))
                {
                    continue;
                }
                let door = (e.door != u32::MAX).then_some(e.door);
                // A barred doorway is never crossed. A ladder's tag, which has its top bit set,
                // is past any portal's index.
                if !blockers.barred.is_empty() && door.is_some_and(|p| blockers.barred.get(p as usize).copied().unwrap_or(false)) {
                    continue;
                }
                if !blockers.links.is_empty() && blockers.links.contains(&(i, e.node)) {
                    continue;
                }
                if blockers.no_ladders && door.is_some_and(|p| ladder_of(p).is_some()) {
                    continue;
                }
                let c = here
                    + e.cost
                    + if !blockers.costly.is_empty() && blockers.costly.contains(&e.node) { e.cost * DANGER_TIMES } else { 0.0 }
                    + if !blockers.crowded.is_empty() && blockers.crowded.contains(&e.node) { e.cost * CROWD_TIMES } else { 0.0 }
                    + if door.is_some_and(|p| shut.get(p as usize).copied().unwrap_or(false)) {
                        SHUT_DOOR
                    } else {
                        0.0
                    };
                if c < self.paths.cost[e.node as usize] {
                    self.paths.cost[e.node as usize] = c;
                    self.paths.came[e.node as usize] = (i, door);
                    let h = self.heuristic(grid, e.node);
                    self.open.push((Reverse(Key(c + h)), Key(c), e.node));
                }
            } else {
                let Some((_, Key(here), i)) = self.open.pop() else {
                    return true;
                };
                if self.goal.is_some_and(|(g, _)| g == i) {
                    self.open.clear();
                    return true;
                }
                if here > self.paths.cost[i as usize] {
                    continue;
                }
                let (begin, end) = grid.links[i as usize];
                self.active = Some(Expanding { node: i, cost: here, edge: begin, end });
            }
        }
        false
    }
}

/// The floor and body-fit loops of one smoothing probe.
struct Fit {
    start: usize,
    end: usize,
    rooms: std::collections::HashSet<u32>,
    gather: usize,
    sample: usize,
    body: bool,
    with_body: bool,
    /// Whether a place of the way between is costly itself: then the leg may cross costly places
    hot: bool,
}

impl Fit {
    fn new(start: usize, end: usize, with_body: bool) -> Self {
        Self {
            start,
            end,
            rooms: std::collections::HashSet::new(),
            gather: start,
            sample: 1,
            body: false,
            with_body,
            hot: false,
        }
    }

    fn step(
        &mut self,
        grid: &Grid,
        world: &CollisionWorld,
        blockers: &Blockers,
        chain: &[(u32, Option<u32>)],
        work: &mut usize,
    ) -> Option<bool> {
        while *work > 0 {
            *work -= 1;
            if self.gather <= self.end {
                self.rooms
                    .insert(grid.places[chain[self.gather].0 as usize].room);
                self.hot |= blockers.dear(chain[self.gather].0);
                self.gather += 1;
                continue;
            }
            let (p, q) = (
                grid.places[chain[self.start].0 as usize].at,
                grid.places[chain[self.end].0 as usize].at,
            );
            let n = (dist(p, q) / if self.body { FIT_EVERY } else { CELL * 0.5 }).ceil() as usize;
            if self.sample >= n {
                if self.body || !self.with_body {
                    // (the strips on the leg are walked for in one go, and charged as the points that walk looks at)
                    if self.with_body && grid.strips.is_some() {
                        *work = work.saturating_sub(2 * n);
                    }
                    return Some(grid.floor_under_leg(world, p, q)
                        && !(self.with_body && (grid.strip_on_leg(p, q) || super::body_held(world, grid.strips.as_deref(), p, q))));
                }
                self.body = true;
                self.sample = 1;
                continue;
            }
            let at = [0, 1, 2].map(|k| p[k] + (q[k] - p[k]) * self.sample as f32 / n as f32);
            self.sample += 1;
            let mut any = false;
            for &i in grid
                .columns
                .get(&column(at[0], at[2]))
                .map(Vec::as_slice)
                .unwrap_or_default()
            {
                let s = &grid.places[i as usize];
                if !self.rooms.contains(&s.room) || (s.at[1] - at[1]).abs() > STEP {
                    continue;
                }
                any = true;
                if !self.hot && blockers.dear(i) {
                    return Some(false);
                }
                if self.body {
                    let feet = [at[0], s.at[1], at[2]];
                    let walls = &grid.room_sets[s.walls as usize];
                    if !walls
                        .iter()
                        .all(|&r| world.structural_clearance_in(&Player::new(feet), r) >= 0.0)
                        || !head_room(world, walls, feet)
                        || !blockers.clear(world, feet, feet)
                    {
                        return Some(false);
                    }
                }
            }
            if !any {
                return Some(false);
            }
        }
        None
    }
}

enum Phase {
    Parents(u32),
    Reverse(usize),
    Begin,
    Double,
    Binary,
    Backoff,
    Emit,
    Validate(usize),
    Done,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_paused_flood_keeps_its_door_and_pane_snapshot() {
        if !std::path::Path::new("data/map/rm16/rm16.map").exists() { return; }
        let path = "data/map/rm16/rm16.map";
        let mut sim = crate::net::setup::build_sim(&crate::net::proto::Setup {
            map: path.into(), ..crate::net::lab::demo_setup()
        }).unwrap();
        sim.set_doors_open(1.0);
        let nav = crate::net::tactics::Navigation::for_map(&sim,path,None);
        let leaves: Vec<_> = (0..sim.doors.len()).map(|door| LeafState { door, open: 1.0, opening: true }).collect();
        let blockers = Blockers::capture(&sim.world,sim.panes.len(),&leaves);
        let mut reference = Flood::new(); reference.reset(0, None);
        assert!(reference.step(&nav.grid,&sim.world,&blockers,&[],&mut (usize::MAX/2)));
        let mut sliced = Flood::new(); sliced.reset(0, None);
        assert!(!sliced.step(&nav.grid,&sim.world,&blockers,&[],&mut 1));
        for k in 0..sim.doors.len() { sim.world.set_door_open(k,0.0); }
        for pane in &sim.panes { sim.world.switch_off(&pane.name); }
        while !sliced.step(&nav.grid,&sim.world,&blockers,&[],&mut 97) {}
        assert_eq!(sliced.paths.cost.iter().map(|v|v.to_bits()).collect::<Vec<_>>(),reference.paths.cost.iter().map(|v|v.to_bits()).collect::<Vec<_>>());
        assert_eq!(sliced.paths.came,reference.paths.came);
    }
    /// Three places in a line, the first two joined through doorway portal 3 and the last two by
    /// no door
    fn a_line_of_three() -> Grid {
        Grid::from_parts(
            &[([0.0, 0.0, 0.0], 1), ([100.0, 0.0, 0.0], 2), ([200.0, 0.0, 0.0], 2)],
            &[(0, 1, Some(3)), (1, 0, Some(3)), (1, 2, None), (2, 1, None)],
        )
    }

    fn flooded(grid: &Grid, sim: &crate::sim::Sim, blockers: &Blockers) -> Flood {
        let mut flood = Flood::new();
        flood.reset(0, None);
        while !flood.step(grid, &sim.world, blockers, &[], &mut 7) {}
        flood
    }

    #[test]
    fn a_barred_link_is_never_crossed_the_way_it_is_barred() {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let grid = a_line_of_three();
        let shut = flooded(&grid, &sim, &Blockers::capture(&sim.world, 0, &[]).bar_links([(1, 2)].into_iter().collect()));
        assert!(shut.paths.cost[1].is_finite() && shut.paths.cost[2].is_infinite(), "{:?}", shut.paths.cost);
        let other = flooded(&grid, &sim, &Blockers::capture(&sim.world, 0, &[]).bar_links([(2, 1)].into_iter().collect()));
        assert!(other.paths.cost[2].is_finite());
    }

    #[test]
    fn a_costly_place_is_gone_round_and_still_crossed_where_it_is_the_only_way() {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        // Two ways from 0 to 3: straight by 1, or longer by 2
        let grid = Grid::from_parts(
            &[([0.0, 0.0, 0.0], 1), ([100.0, 0.0, 0.0], 1), ([100.0, 0.0, 100.0], 1), ([200.0, 0.0, 0.0], 1)],
            &[(0, 1, None), (0, 2, None), (1, 3, None), (2, 3, None)],
        );
        let held = |places: &[u32]| Blockers::capture(&sim.world, 0, &[]).costly(std::sync::Arc::new(places.iter().copied().collect()));
        let plain = flooded(&grid, &sim, &held(&[]));
        assert_eq!(plain.paths.came[3].0, 1);
        let round = flooded(&grid, &sim, &held(&[1]));
        assert_eq!(round.paths.came[3].0, 2);
        let only = flooded(&grid, &sim, &held(&[1, 2]));
        assert!(only.paths.cost[3].is_finite() && only.paths.cost[3] > plain.paths.cost[3], "{:?}", only.paths.cost);
    }

    #[test]
    fn crowded_ground_is_gone_round_only_when_the_way_round_is_not_much_longer() {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        // From 0 to 3: straight by 1, or by 2 off to the side
        let way = |side: f32| {
            let grid = Grid::from_parts(
                &[([0.0, 0.0, 0.0], 1), ([100.0, 0.0, 0.0], 1), ([100.0, 0.0, side], 1), ([200.0, 0.0, 0.0], 1)],
                &[(0, 1, None), (0, 2, None), (1, 3, None), (2, 3, None)],
            );
            let held = Blockers::capture(&sim.world, 0, &[]).crowded(std::sync::Arc::new([1].into_iter().collect()));
            flooded(&grid, &sim, &held).paths.came[3].0
        };
        assert_eq!(way(50.0), 2);
        assert_eq!(way(200.0), 1);
    }

    #[test]
    fn a_barred_portal_is_never_crossed() {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let grid = a_line_of_three();
        let open = flooded(&grid, &sim, &Blockers::capture(&sim.world, 0, &[]));
        assert_eq!(open.paths.cost, vec![0.0, 100.0, 200.0]);
        // Barring portal 3 cuts the line after its first place, and only that portal
        let shut = flooded(&grid, &sim, &Blockers::capture(&sim.world, 0, &[]).bar(vec![false, false, false, true]));
        assert_eq!(shut.paths.cost[0], 0.0);
        assert!(shut.paths.cost[1].is_infinite() && shut.paths.cost[2].is_infinite());
        let other = flooded(&grid, &sim, &Blockers::capture(&sim.world, 0, &[]).bar(vec![true, true, true, false]));
        assert_eq!(other.paths.cost, open.paths.cost);
        // A list that stops short of the portal bars nothing
        let short = flooded(&grid, &sim, &Blockers::capture(&sim.world, 0, &[]).bar(vec![true]));
        assert_eq!(short.paths.cost, open.paths.cost);
    }

    #[test]
    fn an_empty_barred_list_floods_exactly_as_before() {
        for path in ["demo", "data/map/rm06/rm06.map"] {
            if path != "demo" && !std::path::Path::new(path).exists() { continue; }
            let sim = crate::net::setup::build_sim(&crate::net::proto::Setup { map: path.into(), ..crate::net::lab::demo_setup() }).unwrap();
            let nav = crate::net::tactics::Navigation::for_map(&sim, path, None);
            let grid = &nav.grid;
            let feet = grid.places[0].at;
            let rooms = sim.standing_rooms(feet, None).0;
            let blockers = Blockers::capture(&sim.world, sim.panes.len(), &[]);
            let start = blockers.attach(grid, &sim.world, feet, &rooms).unwrap();
            let reference = grid.routes(&sim.world, feet, &rooms, &[]).unwrap();
            let none = vec![false; sim.level.portals().len()];
            for barred in [Vec::new(), none] {
                let mut flood = Flood::new();
                flood.reset(start, None);
                let held = Blockers::capture(&sim.world, sim.panes.len(), &[]).bar(barred);
                while !flood.step(grid, &sim.world, &held, &[], &mut 4093) {}
                let bits = |v: &[f32]| v.iter().map(|c| c.to_bits()).collect::<Vec<_>>();
                assert_eq!(bits(&flood.paths.cost), bits(&reference.cost), "{path}");
                assert_eq!(flood.paths.came, reference.came, "{path}");
            }
        }
    }

    #[test]
    fn sliced_flood_preserves_cost_bits_parents_and_portals() {
        for path in ["demo", "data/map/rm06/rm06.map"] {
            if path != "demo" && !std::path::Path::new(path).exists() { continue; }
            let sim = crate::net::setup::build_sim(&crate::net::proto::Setup {
                map: path.into(),
                ..crate::net::lab::demo_setup()
            })
            .unwrap();
            let nav = crate::net::tactics::Navigation::for_map(&sim, path, None);
            let grid = &nav.grid;
            let feet = grid.places[0].at;
            let rooms = sim.standing_rooms(feet, None).0;
            let blockers = Blockers::capture(&sim.world, sim.panes.len(), &[]);
            let start = blockers.attach(grid, &sim.world, feet, &rooms).unwrap();
            let reference = grid.routes(&sim.world, feet, &rooms, &[]).unwrap();
            for budget in [1, 97, 65536] {
                let mut flood = Flood::new();
                flood.reset(start, None);
                while !flood.step(grid, &sim.world, &blockers, &[], &mut { budget }) {}
                assert_eq!(
                    flood
                        .paths
                        .cost
                        .iter()
                        .map(|v| v.to_bits())
                        .collect::<Vec<_>>(),
                    reference
                        .cost
                        .iter()
                        .map(|v| v.to_bits())
                        .collect::<Vec<_>>()
                );
                assert_eq!(flood.paths.came, reference.came);
                for goal in (0..grid.len()).step_by((grid.len() / 8).max(1)) {
                    if !reference.cost[goal].is_finite() {
                        continue;
                    }
                    let to = grid.places[goal].at;
                    let mut route = Route::new(goal as u32, to);
                    let result = loop {
                        if let Some(result) =
                            route.step(grid, &sim.world, &blockers, &flood.paths, &mut { budget })
                        {
                            break result;
                        }
                    };
                    let expected = grid
                        .way_back(&sim.world, &reference.came, goal as u32, to, &[])
                        .ok_or(PathError::Disconnected);
                    assert_eq!(result, expected, "{path}, goal={goal}, budget={budget}");
                }
            }
        }
    }
}

/// Reconstruction and smoothing preserve the synchronous doubling, binary search and
/// backoff order. Long parent chains and fit probes can yield independently.
pub struct Route {
    stop: Option<u32>,
    chain: Vec<(u32, Option<u32>)>,
    points: Vec<(V3, Option<u32>)>,
    to: V3,
    phase: Phase,
    i: usize,
    j: usize,
    last: usize,
    stride: usize,
    beyond: usize,
    fit: Option<Fit>,
}

impl Route {
    pub fn new(goal: u32, to: V3) -> Self {
        Self {
            stop: None,
            chain: vec![(goal, None)],
            points: Vec::new(),
            to,
            phase: Phase::Parents(goal),
            i: 0,
            j: 0,
            last: 0,
            stride: 1,
            beyond: 0,
            fit: None,
        }
    }

    pub fn node(&self, index: usize) -> Option<u32> {
        self.chain.get(index).map(|p| p.0)
    }
    pub fn suffix(&self, start: u32) -> Self {
        let mut route = Self::new(self.chain.last().unwrap().0, self.to);
        route.stop = Some(start);
        route
    }

    pub fn step(
        &mut self,
        grid: &Grid,
        world: &CollisionWorld,
        blockers: &Blockers,
        paths: &Paths,
        work: &mut usize,
    ) -> Option<Result<Vec<(V3, Option<u32>)>, PathError>> {
        while *work > 0 {
            *work -= 1;
            match self.phase {
                Phase::Parents(node) => {
                    let (before, door) = paths.came[node as usize];
                    if before == u32::MAX || self.stop == Some(node) {
                        self.phase = Phase::Reverse(0);
                        continue;
                    }
                    if !blockers.clear(
                        world,
                        grid.places[before as usize].at,
                        grid.places[node as usize].at,
                    ) {
                        return Some(Err(PathError::Disconnected));
                    }
                    self.chain.last_mut().unwrap().1 = door;
                    self.chain.push((before, None));
                    self.phase = Phase::Parents(before);
                }
                Phase::Reverse(k) => {
                    if k < self.chain.len() / 2 {
                        let end = self.chain.len() - 1 - k;
                        self.chain.swap(k, end);
                        self.phase = Phase::Reverse(k + 1);
                    } else {
                        self.points
                            .push((grid.places[self.chain[0].0 as usize].at, None));
                        self.phase = Phase::Begin;
                    }
                }
                Phase::Begin => {
                    if self.i + 1 >= self.chain.len() {
                        self.points.push((self.to, None));
                        self.phase = Phase::Validate(0);
                        continue;
                    }
                    self.j = self.i + 1;
                    if self.chain[self.j].1.is_some() {
                        self.phase = Phase::Emit;
                        continue;
                    }
                    self.last = self.j;
                    self.phase = Phase::Double;
                    self.stride = 1;
                    // Find the next portal incrementally, using beyond as a cursor.
                    self.beyond = self.i + 2;
                }
                Phase::Double => {
                    if self.beyond < self.chain.len() {
                        if self.chain[self.beyond].1.is_some() {
                            self.last = self.beyond - 1;
                            self.beyond = self.chain.len();
                        } else {
                            self.last = self.beyond;
                            self.beyond += 1;
                        }
                        continue;
                    }
                    if self.j + self.stride > self.last {
                        self.beyond = (self.j + self.stride).min(self.last + 1);
                        self.phase = Phase::Binary;
                        continue;
                    }
                    let fit = self
                        .fit
                        .get_or_insert_with(|| Fit::new(self.i, self.j + self.stride, false));
                    *work += 1; // The nested cursor charges this unit itself.
                    match fit.step(grid, world, blockers, &self.chain, work) {
                        None => return None,
                        Some(true) => {
                            self.fit = None;
                            self.j += self.stride;
                            self.stride *= 2;
                        }
                        Some(false) => {
                            self.fit = None;
                            self.beyond = (self.j + self.stride).min(self.last + 1);
                            self.phase = Phase::Binary;
                        }
                    }
                }
                Phase::Binary => {
                    if self.beyond - self.j <= 1 {
                        self.phase = Phase::Backoff;
                        continue;
                    }
                    let mid = (self.j + self.beyond) / 2;
                    let fit = self.fit.get_or_insert_with(|| Fit::new(self.i, mid, false));
                    *work += 1;
                    match fit.step(grid, world, blockers, &self.chain, work) {
                        None => return None,
                        Some(ok) => {
                            self.fit = None;
                            if ok {
                                self.j = mid;
                            } else {
                                self.beyond = mid;
                            }
                        }
                    }
                }
                Phase::Backoff => {
                    if self.j <= self.i + 1 {
                        self.phase = Phase::Emit;
                        continue;
                    }
                    let fit = self
                        .fit
                        .get_or_insert_with(|| Fit::new(self.i, self.j, true));
                    *work += 1;
                    match fit.step(grid, world, blockers, &self.chain, work) {
                        None => return None,
                        Some(ok) => {
                            self.fit = None;
                            if ok
                                && blockers.clear(
                                    world,
                                    grid.places[self.chain[self.i].0 as usize].at,
                                    grid.places[self.chain[self.j].0 as usize].at,
                                )
                            {
                                self.phase = Phase::Emit;
                            } else {
                                self.j -= 1;
                            }
                        }
                    }
                }
                Phase::Emit => {
                    self.points.push((
                        grid.places[self.chain[self.j].0 as usize].at,
                        self.chain[self.j].1,
                    ));
                    self.i = self.j;
                    self.phase = Phase::Begin;
                }
                Phase::Validate(k) => {
                    if k + 1 >= self.points.len() {
                        self.phase = Phase::Done;
                        return Some(Ok(std::mem::take(&mut self.points)));
                    }
                    if !blockers.clear(world, self.points[k].0, self.points[k + 1].0) {
                        return Some(Err(PathError::Disconnected));
                    }
                    self.phase = Phase::Validate(k + 1);
                }
                Phase::Done => panic!("completed route polled again"),
            }
        }
        None
    }
}
