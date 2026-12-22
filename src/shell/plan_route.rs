//! The way finder of the PLAN page's map: the same path finder the AI teams walk by (the walk grid
//! over the level's floors and the links between its rooms and floors, `sim::nav::Grid::path`),
//! over a copy of the level built the first time a waypoint needs a route.

use std::path::Path;

use crate::net::tactics::Navigation;
use crate::plan::edit::Router;
use crate::sim::nav::Grid;
use crate::sim::Sim;

type V3 = [f32; 3];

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
        sim.use_live_ladders(map, &[]);
        sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
        let step = sim.world.params().step_up;
        let seeds: Vec<V3> = starts.iter().filter_map(|p| sim.world.ground_at(p[0], p[2], p[1] + step).map(|y| [p[0], y, p[2]])).collect();
        let nav = Navigation::for_squad_from(&sim, &path, &seeds);
        Some(SimRouter { sim, nav })
    }

    /// A clicked point on the floor under it, with the rooms it stands in
    fn floored(&self, p: V3) -> Option<(V3, Vec<u32>)> {
        let rooms = self.sim.standing_rooms(p, None).0;
        let at = Grid::floor(&self.sim.world, p, &rooms)?;
        Some((at, self.sim.standing_rooms(at, None).0))
    }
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
        let way = self.nav.grid.path(&self.sim.world, a, &ra, b, &rb, &[])?;
        // The way's own first place (beside the start) and its last (the end) are the waypoints
        let mut points: Vec<V3> = way.into_iter().skip(1).map(|w| w.0).collect();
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
}
