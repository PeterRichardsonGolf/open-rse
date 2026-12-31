//! Where a terrorist is known to have a line on a searching team: a man of any team was shot from
//! there, or a team has a living one in sight or has lately had. The places he can see cost more to
//! every way, a team whose way runs into his view stops short of it, and the stop always ends.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::search::{SweepMap, CONTACT_REACH};
use crate::sim::nav::Grid;
use crate::sim::Sim;

type V3 = [f32; 3];

fn dist(a: V3, b: V3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]) * (a[k] - b[k])).sum::<f32>().sqrt()
}

/// How long a fall or a sighting marks what it could see
pub const DANGER_FOR: f32 = 20.0;
/// How much of a way ahead is looked at for a terrorist's view of it
pub const STRETCH: f32 = 400.0;
/// ... and how far apart along it
pub const SAMPLE: f32 = 80.0;
/// How long a team stops for danger before it goes on by the best way it has
pub const PATIENCE: f32 = 30.0;
/// How long a new way past the danger is waited for, and then how long the man at the edge looks
/// before a grenade is thrown
pub const REPLAN: f32 = 1.0;
pub const EDGE_WAIT: f32 = 3.0;
/// How far the team must have come from where it first stopped for the stops to count afresh
pub const CAME_ON: f32 = 400.0;
/// The most lines of sight cast for the view in one tick
pub const CASTS: usize = 200;

/// A terrorist known to have a line: which one where that is known, where his feet are, and whether
/// he is one some team has seen (else only the place a man was shot from)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub npc: Option<usize>,
    pub feet: V3,
    pub seen: bool,
}

/// The eyes there are at `now`: the living terrorists lately seen, and where the lately fallen were
/// shot from (but by one who is dead since)
pub fn eyes(sim: &Sim, sweep: &SweepMap, now: f32) -> Vec<Eye> {
    let living = |n: usize| sim.npcs.get(n).is_some_and(|n| n.in_play() && !n.health.is_dead());
    let mut eyes: Vec<Eye> = sweep.sightings().iter()
        .filter(|s| now - s.2 < DANGER_FOR && living(s.0))
        .map(|s| Eye { npc: Some(s.0), feet: s.1, seen: true })
        .collect();
    for f in sweep.falls().iter().filter(|f| now - f.t < DANGER_FOR) {
        if let Some(from) = f.from.filter(|_| f.shooter.is_none_or(|n| living(n) && !eyes.iter().any(|e| e.npc == Some(n)))) {
            eyes.push(Eye { npc: f.shooter, feet: from, seen: false });
        }
    }
    eyes
}

/// Whether a man at `feet` is in the view of one whose feet are at `eye`, near enough to be shot
pub fn in_view(sim: &Sim, eye: V3, feet: V3) -> bool {
    let up = sim.world.params().body_height(true);
    let (a, b) = ([eye[0], eye[1] + up, eye[2]], [feet[0], feet[1] + up, feet[2]]);
    dist(a, b) <= CONTACT_REACH && super::search_run::sight_clear(sim, a, b)
}

/// The points every `SAMPLE` along the way from `feet` through `ahead`, `STRETCH` of it
pub fn stretch(feet: V3, ahead: impl Iterator<Item = V3>) -> Vec<V3> {
    let (mut points, mut from, mut walked, mut next) = (Vec::new(), feet, 0.0, SAMPLE);
    for to in ahead {
        let leg = dist(from, to);
        while next <= walked + leg && next <= STRETCH && leg > 0.0 {
            let t = (next - walked) / leg;
            points.push([0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * t));
            next += SAMPLE;
        }
        walked += leg;
        from = to;
        if next > STRETCH {
            break;
        }
    }
    points
}

/// The places of the walk grid the eyes see, kept: one look about for each eye where it stands,
/// shared by every team. A new look is worked a few casts a tick, and the one before it stands
/// until it is whole.
#[derive(Clone, Debug, Default)]
pub struct DangerMap {
    seen: HashMap<[i32; 3], Arc<Vec<u32>>>,
    keys: Vec<[i32; 3]>,
    /// The terrorists whose view is in `places`
    npcs: Vec<usize>,
    places: Arc<HashSet<u32>>,
    next: f32,
    job: Option<Job>,
    worked: f32,
}

/// A look being worked: the eyes it is of, and those still to be looked from
#[derive(Clone, Debug)]
struct Job {
    keys: Vec<[i32; 3]>,
    npcs: Vec<usize>,
    todo: Vec<([i32; 3], V3)>,
    cursor: u32,
    found: Vec<u32>,
}

impl DangerMap {
    /// The places as last looked over
    pub fn current(&self) -> Arc<HashSet<u32>> {
        self.places.clone()
    }

    /// Whether the view of the terrorist `npc` is in the places
    pub fn knows(&self, npc: usize) -> bool {
        self.npcs.contains(&npc)
    }

    #[cfg(test)]
    pub fn cells(&self) -> usize {
        self.seen.len()
    }

    /// The places in view of any of `eyes` as far as they are worked out: a new look is begun once
    /// a `REPLAN` at most, and every tick it is asked for it goes a step on
    pub fn places(&mut self, sim: &Sim, grid: &Grid, eyes: &[Eye], now: f32) -> Arc<HashSet<u32>> {
        if self.job.is_none() && now >= self.next {
            self.next = now + REPLAN;
            // (an eye is where it was until it has moved a body's width or more)
            let key = |e: &Eye| e.feet.map(|v| (v / SAMPLE).round() as i32);
            let mut keys: Vec<[i32; 3]> = eyes.iter().map(key).collect();
            keys.sort_unstable();
            keys.dedup();
            let npcs: Vec<usize> = eyes.iter().filter_map(|e| e.npc).collect();
            if keys == self.keys {
                self.npcs = npcs;
            } else {
                let mut todo: Vec<([i32; 3], V3)> = Vec::new();
                for e in eyes {
                    let k = key(e);
                    if !self.seen.contains_key(&k) && todo.iter().all(|t| t.0 != k) {
                        todo.push((k, e.feet));
                    }
                }
                self.job = Some(Job { keys, npcs, todo, cursor: 0, found: Vec::new() });
            }
        }
        if now > self.worked {
            self.worked = now;
            self.work(sim, grid);
        }
        self.places.clone()
    }

    fn work(&mut self, sim: &Sim, grid: &Grid) {
        let Some(mut job) = self.job.take() else { return };
        // (put together in a tick of its own, with no casting in it)
        if job.todo.is_empty() {
            self.seen.retain(|k, _| job.keys.contains(k));
            self.places = Arc::new(job.keys.iter().flat_map(|k| self.seen[k].iter().copied()).collect());
            self.keys = job.keys;
            self.npcs = job.npcs;
            return;
        }
        let mut casts = 0;
        while let Some(&(key, feet)) = job.todo.last() {
            while (job.cursor as usize) < grid.len() && casts < CASTS {
                let at = grid.at(job.cursor);
                // (the far ones are no cast)
                if dist(feet, at) <= CONTACT_REACH {
                    casts += 1;
                    if in_view(sim, feet, at) {
                        job.found.push(job.cursor);
                    }
                }
                job.cursor += 1;
            }
            if (job.cursor as usize) < grid.len() {
                break;
            }
            self.seen.insert(key, Arc::new(std::mem::take(&mut job.found)));
            job.todo.pop();
            job.cursor = 0;
        }
        self.job = Some(job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stretch_of_a_way_is_looked_at_every_so_far_and_no_farther_than_its_length() {
        let along = stretch([0.0; 3], [[100.0, 0.0, 0.0], [100.0, 0.0, 1000.0]].into_iter());
        assert_eq!(along.len(), (STRETCH / SAMPLE) as usize);
        assert_eq!(along[0], [SAMPLE, 0.0, 0.0]);
        assert_eq!(along[1], [100.0, 0.0, 2.0 * SAMPLE - 100.0]);
        assert_eq!(stretch([0.0; 3], [[SAMPLE * 1.5, 0.0, 0.0]].into_iter()).len(), 1);
        assert!(stretch([0.0; 3], std::iter::empty()).is_empty());
    }
}
