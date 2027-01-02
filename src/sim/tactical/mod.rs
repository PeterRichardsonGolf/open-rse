//! What the team knows of the terrorists: a position's exposure and the store of what was sensed.

pub mod cache;
pub mod cover;
pub mod doorway;
pub mod exposure;
pub mod mesh;
pub mod planner;
pub mod probe;
pub mod rooms;
pub mod route;
pub mod sightings;

use std::rc::Rc;

use crate::net::tactics::Navigation;
use crate::sim::nav::Grid;
use crate::sim::Sim;

/// A level's maps for the team: the nav mesh over its walk grid, with the probed links, and its
/// door edges and room records. They come only from the level's own files as loaded.
pub struct Tactical {
    pub mesh: mesh::NavMesh,
    pub rooms: rooms::Rooms,
    /// How long the build took by the wall clock (ms): for reports only, nothing reads it
    pub built_ms: f64,
    /// Whether the mesh was read from the cache rather than built: for reports only
    pub cached: bool,
}

#[cfg(test)]
thread_local! {
    /// How many times this thread has built a level's tactical maps
    pub static MAPS_MADE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl Tactical {
    /// The mesh over `grid` with the probed links of the level `sim` holds, from the user's
    /// cache (`cache::dir`) when it is there, else built and kept there; then its rooms
    pub fn build(sim: &Sim, grid: &Grid) -> Tactical {
        Tactical::build_in(sim, grid, cache::dir().as_deref())
    }

    /// As `build`, with the cache's folder `dir`, or none to build without one
    pub fn build_in(sim: &Sim, grid: &Grid, dir: Option<&std::path::Path>) -> Tactical {
        #[cfg(test)]
        MAPS_MADE.with(|n| n.set(n.get() + 1));
        let began = std::time::Instant::now();
        let (mesh, cached) = cache::mesh_in(sim, grid, dir);
        let rooms = rooms::Rooms::build(sim, &mesh);
        Tactical { mesh, rooms, built_ms: began.elapsed().as_secs_f64() * 1000.0, cached }
    }

    /// FNV-1a over the mesh's and the rooms' fingerprints
    pub fn fingerprint(&self) -> u64 {
        let (a, b) = (self.mesh.fingerprint().to_le_bytes(), self.rooms.fingerprint().to_le_bytes());
        crate::buildid::fnv(&[&a, &b])
    }
}

/// The maps as the squad holds them: built once, the cover map scanned a slice a tick, and the
/// walk grid they were built over
pub struct TacticalState {
    pub maps: Rc<Tactical>,
    pub cover: cover::CoverMap,
    pub nav: Rc<Navigation>,
}
