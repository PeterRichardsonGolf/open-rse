//! The way finder of the PLAN page's map: the finder over the level's `.sht` file that the AI's men
//! use (`sim::area_path`), as the original's planning does. Where it gives no way a team can walk (the
//! original could place no point there: its own bug, fixed by default) the walk grid over the level's
//! floors finds one (`sim::nav::Grid::path`). Both work on a copy of the level built the first time a
//! waypoint needs a route. A level file that misses a link between two areas sends its way far round:
//! where the grid's way is `FAR_LONGER` times shorter, and a team walks it, that one is taken.

use std::path::Path;

use crate::net::tactics::Navigation;
use crate::plan::edit::Router;
use crate::sim::nav::Grid;
use crate::sim::Sim;

type V3 = [f32; 3];

/// How many times the walk grid's way the level file's way must be for the grid's to be taken
const FAR_LONGER: f32 = 2.0;

pub struct SimRouter {
    sim: Sim,
    nav: Navigation,
}

impl SimRouter {
    /// The level at `map`, its walk grid reaching `starts` (where the teams begin) as well as the
    /// mission's own places. None when the level does not build.
    pub fn new(map: &Path, starts: &[V3]) -> Option<SimRouter> {
        let path = map.to_string_lossy().into_owned();
        let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).inspect_err(|e| eprintln!("the plan map's way finder could not build the level: {e:#}")).ok()?;
        // The level's ladder strips and `.sht`, and the floors it stands on, as a live game has them
        // when it builds its team's grid, so that the map's ways are the ones the teams walk
        sim.use_live_ladders(&[]);
        sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
        let step = sim.world.params().step_up;
        let seeds: Vec<V3> = starts.iter().filter_map(|p| sim.world.ground_at(p[0], p[2], p[1] + step).map(|y| [p[0], y, p[2]])).collect();
        let nav = Navigation::for_squad_from(&sim, &path, &seeds);
        Some(SimRouter { sim, nav })
    }

    /// The level as built, for the other things the PLAN tab works out on it, and the ways over it
    pub fn parts(&mut self) -> (&mut Sim, &Navigation) {
        (&mut self.sim, &self.nav)
    }

    /// Lock these doors (by their place in the simulation's list), as a mission's file does
    pub fn lock_doors(&mut self, doors: impl IntoIterator<Item = usize>) {
        self.sim.gadgets.locked.extend(doors);
    }

    /// The floor under a clicked point, none where there is none
    pub fn floor_under(&self, p: V3) -> Option<V3> {
        self.floored(p).map(|f| f.0)
    }

    /// The way the level's file gives from `a` to `b`, both on the floor, when a team walks every part of it
    fn file_way(&self, a: V3, b: V3) -> Option<Vec<V3>> {
        let way = crate::sim::area_path::find(self.sim.sht.as_ref()?, a, b)?;
        way.windows(2).all(|w| crate::sim::squad::team::leg_way(&self.sim, w[0], w[1]).is_some()).then_some(way)
    }

    /// The grid's way from `a` to `b`, both ends included, when a team walks every part of it. A part the level file's
    /// walls block is gone round by the file's way between its ends, as a team's leader goes in play
    fn grid_way(&self, a: V3, ra: &[u32], b: V3, rb: &[u32]) -> Option<Vec<V3>> {
        let way = self.nav.grid.path(&self.sim.world, a, ra, b, rb, &[])?;
        let mut points: Vec<V3> = way.into_iter().skip(1).map(|w| w.0).collect();
        points.pop();
        points.insert(0, a);
        points.push(b);
        let mut out = vec![a];
        for w in points.windows(2) {
            match crate::sim::squad::team::leg_way(&self.sim, w[0], w[1]) {
                Some(_) => out.push(w[1]),
                None => out.extend(self.file_way(w[0], w[1])?.into_iter().skip(1)),
            }
        }
        Some(out)
    }

    /// The way from `a` to `b`, its first and last places the ends' own: the level file's where a team walks it, unless
    /// the grid's is far shorter; else the grid's
    fn way(&self, a: V3, ra: &[u32], b: V3, rb: &[u32]) -> Option<Vec<V3>> {
        let Some(file) = self.file_way(a, b) else {
            return Some(self.nav.grid.path(&self.sim.world, a, ra, b, rb, &[])?.into_iter().map(|w| w.0).collect());
        };
        // No way is shorter than the straight line: the grid, which costs more, is asked only where it could win
        let far = length(&file);
        if far > FAR_LONGER * apart(a, b) {
            if let Some(grid) = self.grid_way(a, ra, b, rb).filter(|grid| far > FAR_LONGER * length(grid)) {
                return Some(grid);
            }
        }
        Some(file)
    }

    /// A clicked point on the floor under it, with the rooms it stands in
    fn floored(&self, p: V3) -> Option<(V3, Vec<u32>)> {
        let rooms = self.sim.standing_rooms(p, None).0;
        let at = Grid::floor(&self.sim.world, p, &rooms)?;
        Some((at, self.sim.standing_rooms(at, None).0))
    }
}

/// How long a way is
fn length(way: &[V3]) -> f32 {
    way.windows(2).map(|w| apart(w[0], w[1])).sum()
}

fn apart(a: V3, b: V3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// Where the planner's way finder is made to reach: where each team of the plan can start, and the middle of
/// each insertion zone of the map at its planning level's height
pub fn router_starts(plan: &crate::plan::Plan, scene: Option<&super::plan_map::Scene>) -> Vec<V3> {
    let mut starts: Vec<V3> = plan.teams.iter().flat_map(|t| t.starts.iter().map(|s| s.0)).collect();
    if let Some(scene) = scene {
        let height = |z: &super::plan_map::Zone| z.level.and_then(|k| scene.levels.get(k)).map_or(0.0, |l| l.height);
        starts.extend(scene.insertions.iter().map(|z| [z.centre()[0], height(z), z.centre()[1]]));
    }
    starts
}

/// Move a clicked point out of nearby walls to a free spot (body radius and standing height)
pub fn free_spot_in(world: &crate::collision::CollisionWorld, at: V3) -> V3 {
    world.mover_push(at, at, crate::sim::sweep::RADIUS, crate::sim::sweep::HEIGHT).unwrap_or(at)
}

impl Router for SimRouter {
    fn free_spot(&self, p: V3) -> V3 {
        let at = self.floored(p).map_or(p, |(f, _)| f);
        let moved = free_spot_in(&self.sim.world, at);
        self.floored(moved).map_or(moved, |(f, _)| f)
    }

    fn route(&mut self, from: V3, to: V3) -> Option<Vec<V3>> {
        let (a, ra) = self.floored(from)?;
        let (b, rb) = self.floored(to)?;
        let way = self.way(a, &ra, b, &rb)?;
        // The way's own first place (beside the start) and its last (the end) are the waypoints
        let mut points: Vec<V3> = way.into_iter().skip(1).collect();
        points.pop();
        Some(points)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_spot_pushes_clicked_point_clear_of_wall_by_body_radius() {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        // Demo box room has walls at x/z = +-500; clicking 10 units inside the -500 wall pushes out clear of 36.25
        let pushed = free_spot_in(&sim.world, [0.0, 0.0, -490.0]);
        assert!(pushed[2] >= -500.0 + crate::sim::sweep::RADIUS, "expected >= {}, got {pushed:?}", -500.0 + crate::sim::sweep::RADIUS);
        // Already clear in the middle of the room -> stays put
        let clear = free_spot_in(&sim.world, [0.0, 0.0, 0.0]);
        assert_eq!(clear, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn on_tm01_the_plan_map_routes_off_the_start_platform_as_the_live_grid_does() {
        let map = Path::new("data/map/tm01/tm01.map");
        if !map.exists() { return; }
        // Team 0's start on its platform and its plan's first MoveTo point
        let start = [44575.0, 34264.0, 31173.0];
        let point = [44659.0, 34216.0, 32275.0];
        let mut router = SimRouter::new(map, &[start]).unwrap();
        assert!(router.sim.sht.is_some());
        assert!(router.route(start, point).is_some(), "no way off the platform");
    }

    // The route points are those of the finder the AI's men use, over the level's file; where it has no way they can
    // walk, the walk grid's way is kept
    #[test]
    fn on_cl01_a_leg_takes_the_level_files_way_where_it_can_be_walked_and_the_grids_where_not() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Ok(plan) = crate::plan::read(Path::new("data/plan/CL01_HRC.pln")).or_else(|_| crate::plan::read(Path::new("data/plan/cl01_hrc.pln"))) else {
            eprintln!("SKIPPED: no cl01 plan");
            return;
        };
        let mut router = SimRouter::new(map, &router_starts(&plan, None)).unwrap();
        let inner = |mut way: Vec<V3>| {
            way.remove(0);
            way.pop();
            way
        };
        let (mut own, mut kept) = (0, 0);
        let doc = crate::plan::orders::PlanDoc::from_plan(plan);
        for route in &doc.routes {
            let at: Vec<V3> = route.points.iter().filter(|p| !p.route).map(|p| p.at).collect();
            for w in at.windows(2) {
                let got = router.route(w[0], w[1]);
                let (Some((a, ra)), Some((b, rb))) = (router.floored(w[0]), router.floored(w[1])) else { continue };
                let sht = router.sim.sht.as_ref().unwrap();
                let walked = crate::sim::area_path::find(sht, a, b).filter(|way| way.windows(2).all(|s| crate::sim::squad::team::leg_way(&router.sim, s[0], s[1]).is_some()));
                let grid = router.nav.grid.path(&router.sim.world, a, &ra, b, &rb, &[]).map(|way| inner(way.into_iter().map(|p| p.0).collect()));
                match walked {
                    Some(way) => {
                        let way = inner(way);
                        own += usize::from(Some(&way) != grid.as_ref());
                        assert_eq!(got, Some(way), "{:?} to {:?}", w[0], w[1]);
                    }
                    None => {
                        kept += usize::from(grid.is_some());
                        assert_eq!(got, grid, "{:?} to {:?}", w[0], w[1]);
                    }
                }
            }
        }
        println!("cl01: {own} legs by the level's file, {kept} kept on the grid");
        assert!(own > 0, "no leg where the two differ");
    }

    // A level file that misses a link gives a way many times the walk grid's: the grid's is taken, every part of it
    // one a team walks
    #[test]
    fn a_leg_the_level_file_takes_far_round_goes_by_the_grids_way() {
        for (level, a, b, file_way) in [
            ("cl04", [31262.4, 32667.0, 32192.5], [31961.5, 32697.0, 31885.3], 8095.0),
            ("tm01", [43726.8, 32757.0, 30933.7], [43701.1, 32757.0, 31081.6], 1069.0),
        ] {
            let Some(mut router) = level_router(level, a) else { continue };
            let (a, b) = (router.floored(a).unwrap().0, router.floored(b).unwrap().0);
            let way: Vec<V3> = std::iter::once(a).chain(router.route(a, b).unwrap()).chain([b]).collect();
            assert!(length(&way) < file_way / 2.0, "{level}: {} of {way:?}", length(&way));
            all_walked(&router, &way);
        }
    }

    // The grid takes a body where the level file's walls let no team walk straight: that part goes round by the file's way
    #[test]
    fn a_part_of_the_grids_way_that_no_team_walks_goes_round_by_the_level_files_way() {
        let (a, b) = ([26871.5, 33336.895, 32263.5], [26632.4, 33336.895, 32061.4]);
        let Some(router) = level_router("cl01", a) else { return };
        let ((a, ra), (b, rb)) = (router.floored(a).unwrap(), router.floored(b).unwrap());
        let raw: Vec<V3> = router.nav.grid.path(&router.sim.world, a, &ra, b, &rb, &[]).unwrap().into_iter().map(|w| w.0).collect();
        assert!(raw.windows(2).any(|w| crate::sim::squad::team::leg_way(&router.sim, w[0], w[1]).is_none()), "nothing to go round: {raw:?}");
        all_walked(&router, &router.grid_way(a, &ra, b, &rb).unwrap());
    }

    fn level_router(level: &str, start: V3) -> Option<SimRouter> {
        let found = crate::util::find_named(Path::new("data/map"), level).and_then(|d| crate::util::find_named(&d, &format!("{level}.map")));
        let Some(map) = found else {
            eprintln!("SKIPPED: no {level}");
            return None;
        };
        SimRouter::new(&map, &[start])
    }

    fn all_walked(router: &SimRouter, way: &[V3]) {
        for w in way.windows(2) {
            assert!(crate::sim::squad::team::leg_way(&router.sim, w[0], w[1]).is_some(), "not walked {:?} to {:?}", w[0], w[1]);
        }
    }

    // The ship's hold joins the deck over it by a ladder's hatch alone, which no ladder line of the level meets
    #[test]
    fn on_cl10_the_plan_map_routes_into_the_hold_and_about_in_it() {
        let map = Path::new("data/map/cl10/cl10.map");
        if !map.exists() { return; }
        let (start, deck, ring, hold, far) =
            ([39761.0, 32797.0, 34052.0], [39860.0, 32317.0, 32740.0], [38580.0, 31887.0, 33460.0], [39479.0, 31427.0, 33306.0], [39908.0, 31427.0, 32774.0]);
        let mut router = SimRouter::new(map, &[start]).unwrap();
        assert!(router.route(start, deck).is_some(), "the deck over the hold");
        for (from, to, what) in [(deck, ring, "deck to ring"), (start, hold, "start to hold"), (ring, hold, "ring to hold"), (hold, far, "about in the hold"), (hold, deck, "hold to deck")] {
            let way = router.route(from, to);
            assert!(way.is_some(), "no way: {what}");
            let way = way.unwrap();
            assert!(!way.contains(&from) && !way.contains(&to), "{what}: the waypoints are not route points");
        }
    }
}

#[cfg(test)]
mod measure {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    /// Over every level of the installed game, the legs of the shipped plans asked of both finders
    #[test]
    #[ignore]
    fn the_two_finders_over_the_shipped_plans() {
        let mut levels: BTreeMap<PathBuf, Vec<crate::plan::Plan>> = BTreeMap::new();
        for path in crate::plan::orders::tests::installed() {
            let Ok(plan) = crate::plan::read(&path) else { continue };
            let Some(map) = crate::util::find_named(Path::new("data/map"), &plan.dir).and_then(|d| crate::util::find_named(&d, &plan.map)) else {
                println!("NOLEVEL {} {}", path.display(), plan.dir);
                continue;
            };
            levels.entry(map).or_default().push(plan);
        }
        let mut total = [0usize; 7];
        let (mut worst_grid, mut worst_own, mut worst_route) = (0.0f32, 0.0f32, 0.0f32);
        for (map, plans) in levels {
            let name = map.file_stem().unwrap().to_string_lossy().into_owned();
            let starts: Vec<V3> = plans.iter().flat_map(|p| router_starts(p, None)).collect();
            let Some(mut router) = SimRouter::new(&map, &starts) else {
                println!("NOBUILD {name}");
                continue;
            };
            let mut legs: Vec<(V3, V3)> = Vec::new();
            for plan in plans {
                let doc = crate::plan::orders::PlanDoc::from_plan(plan);
                for route in &doc.routes {
                    let at: Vec<V3> = route.points.iter().filter(|p| !p.route).map(|p| p.at).collect();
                    for w in at.windows(2) {
                        if !legs.contains(&(w[0], w[1])) {
                            legs.push((w[0], w[1]));
                        }
                    }
                }
            }
            // legs, off a floor, no way of either, grid only, the level's way not walked: a ladder's wall, else; fall back
            let mut n = [0usize; 7];
            for (from, to) in legs {
                n[0] += 1;
                let (Some((a, ra)), Some((b, rb))) = (router.floored(from), router.floored(to)) else {
                    n[1] += 1;
                    continue;
                };
                let began = std::time::Instant::now();
                let grid = router.nav.grid.path(&router.sim.world, a, &ra, b, &rb, &[]).is_some();
                worst_grid = worst_grid.max(began.elapsed().as_secs_f32() * 1000.0);
                let began = std::time::Instant::now();
                let _ = router.sim.sht.as_ref().and_then(|s| crate::sim::area_path::find(s, a, b)).map(|w| w.windows(2).all(|w| crate::sim::squad::team::leg_way(&router.sim, w[0], w[1]).is_some()));
                worst_own = worst_own.max(began.elapsed().as_secs_f32() * 1000.0);
                let began = std::time::Instant::now();
                let taken = router.way(a, &ra, b, &rb);
                worst_route = worst_route.max(began.elapsed().as_secs_f32() * 1000.0);
                // The legs where the grid's way is taken over a level file's far longer one
                if let (Some(file), Some(taken)) = (router.file_way(a, b), taken) {
                    if file != taken {
                        println!("FARROUND {name} {from:?} {to:?} level file {:.0} grid {:.0}", length(&file), length(&taken));
                    }
                }
                let sht = router.sim.sht.as_ref().expect("the level's file");
                match crate::sim::area_path::find(sht, a, b) {
                    None if grid => {
                        n[3] += 1;
                        n[6] += 1;
                        println!("GRIDONLY {name} {a:?} {b:?}");
                    }
                    None => n[2] += 1,
                    Some(way) => {
                        if let Some(w) = way.windows(2).find(|w| crate::sim::squad::team::leg_way(&router.sim, w[0], w[1]).is_none()) {
                            let ladder = sht.ladder_walls().any(|(_, l)| {
                                let (low, high) = (w[0][1].min(w[1][1]), w[0][1].max(w[1][1]));
                                high - low > router.sim.world.params().step_up && l.bottom < high && l.top > low
                            });
                            n[if ladder { 4 } else { 5 }] += 1;
                            n[6] += 1;
                            println!("NOWALK {name} ladder={ladder} {a:?} {b:?} at {:?} {:?}", w[0], w[1]);
                        }
                    }
                }
            }
            println!("LEVEL {name} legs {} offfloor {} neither {} gridonly {} nowalk_climb {} nowalk_other {} fallback {}", n[0], n[1], n[2], n[3], n[4], n[5], n[6]);
            for k in 0..7 {
                total[k] += n[k];
            }
        }
        println!("WORST ms grid {worst_grid:.2} level file {worst_own:.2} route {worst_route:.2}");
        println!("TOTAL legs {} offfloor {} neither {} gridonly {} nowalk_climb {} nowalk_other {} fallback {}", total[0], total[1], total[2], total[3], total[4], total[5], total[6]);
    }
}
