//! The team working as one: its roles, covering a teammate who is down or crossing, and never
//! crossing a teammate's line of fire. Not yet: each member fights and follows for himself, as
//! the original bot does.

use super::super::Squad;
use super::Decision;
use crate::sim::Sim;
use crate::sim::brain::utility::Behaviour;

/// What the team's roles keep between ticks
#[derive(Default)]
pub(in crate::sim::squad) struct TeamworkState {}

/// The team's roles this tick: none yet
pub(super) fn roles(sq: &mut Squad, sim: &Sim) {
    let _ = (sq, sim);
}

/// How much member `k` (in the squad's order) wants to cover a teammate: nothing yet
pub(super) fn score(sq: &Squad, sim: &Sim, k: usize) -> Option<(Behaviour, f32)> {
    let _ = (sq, sim, k);
    None
}

/// The guards over every member's decision, last before the keys (a move across a teammate's
/// line of fire waits): none yet
pub(super) fn guard(sq: &Squad, sim: &Sim, decisions: &mut [Decision]) {
    let _ = (sq, sim, decisions);
}
