//! par+: elite_aim. Where an elite member aims at a terrorist (ours): the middle of his body and of his head as his
//! model stands now, found by shooting at it, not worked out from a height. A man kneeling, squatting,
//! cowering or sitting, or one scaled by his actor's height, has a body lower than a standing man's
//! and a head that may not show at all; a height taken from the player's stand put the round over
//! him. Without a model to shoot at (no game data) it is the height the stance gives, as before.
//! While a gesture or the reaction to a hit plays, and while he kneels with his gun up, his body is off
//! the column he stands on, and the points are the bones of the pose he is in.

use crate::combat::{self, BodyPart, NpcState};
use crate::mission::Stance;
use crate::sim::Sim;
use crate::sim::characters::{Characters, Npc};
use crate::sim::terrorist::kneels;
use std::cell::RefCell;
use std::collections::HashMap;

type V3 = [f32; 3];

/// Ours: how far apart the heights are that a terrorist is shot at to find his body, units. A
/// body part is at least a hand thick, so none is missed.
const STEP: f32 = 2.0;

/// Ours: the tallest a terrorist's body reaches above his floor that is looked for, units: the
/// tallest model, 194 at his own height, scaled up to a fifth taller
const TALLEST: f32 = 240.0;

/// Ours: how long a measure of a body stands, seconds: his pose changes, a slow look at his
/// idle at most
const FRESH: f32 = 3.0;

/// Ours: how far from the terrorist the measuring shots start, units
const BACK: f32 = 300.0;

/// Ours: how many ways round a terrorist he is shot at to find his body: his weapon up, an arm
/// hides his head from the side and from the front
const WAYS: usize = 8;

/// The ways he is shot at from, level: a unit vector for each eighth of a turn
fn ways() -> [V3; WAYS] {
    std::array::from_fn(|k| {
        let turn = (k as f32 * 360.0 / WAYS as f32).to_radians();
        [turn.sin(), 0.0, turn.cos()]
    })
}

/// Where a terrorist is aimed at: heights above his floor, and how far beside his place
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::sim::squad) struct Mark {
    /// The middle of his body (the torso and the belly), where the round goes by default
    pub chest: f32,
    /// The middle of his head, if a shot meets one (a man curled up has none to aim at)
    pub head: Option<f32>,
    /// A lower part of him, for when cover hides the rest
    pub low: f32,
    /// How far the chest, the head and the lower part are beside his place, along x and z: none
    /// but while a gesture or a reaction plays
    pub aside: [[f32; 2]; 3],
}

impl Mark {
    fn point(&self, n: &Npc, part: usize, height: f32) -> V3 {
        [n.pos[0] + self.aside[part][0], n.floor + height, n.pos[2] + self.aside[part][1]]
    }

    /// The middle of his body, in the level
    pub fn chest_at(&self, n: &Npc) -> V3 {
        self.point(n, 0, self.chest)
    }

    /// The middle of his head, if there is one to aim at
    pub fn head_at(&self, n: &Npc) -> Option<V3> {
        self.head.map(|y| self.point(n, 1, y))
    }

    /// Which of the three `aim` is nearest (the top of his head counts as his head)
    pub fn part_of(&self, n: &Npc, aim: V3) -> &'static str {
        let parts = [("chest", Some(self.chest_at(n))), ("head", self.head_at(n)), ("low", Some(self.low_at(n)))];
        parts.iter().filter_map(|&(name, at)| at.map(|at| (name, crate::sim::dist3(at, aim)))).min_by(|a, b| a.1.total_cmp(&b.1)).map_or("chest", |p| p.0)
    }

    /// The lower part of him
    pub fn low_at(&self, n: &Npc) -> V3 {
        self.point(n, 2, self.low)
    }
}

/// What a member's measuring remembers: the mark of each terrorist by who he is and how he stands
#[derive(Default)]
pub(in crate::sim::squad) struct Marks {
    kept: RefCell<HashMap<(usize, Option<Stance>, u32, bool), (f32, Mark)>>,
    /// The mark of a posed body (`posed`), for the tick it was posed in
    posed: RefCell<HashMap<usize, (u32, Mark)>>,
    /// For a test to show what the heights alone did: every mark by the height the stance gives
    #[cfg(test)]
    pub by_height_only: std::cell::Cell<bool>,
}

impl Marks {
    /// The mark of terrorist `i`: measured when none is kept or the kept one is stale
    pub fn of(&self, sim: &Sim, i: usize) -> Mark {
        let n = &sim.npcs[i];
        if off_the_column(n) {
            let now = sim.time.to_bits();
            if let Some(&(at, mark)) = self.posed.borrow().get(&i) {
                if at == now {
                    return mark;
                }
            }
            if let Some(mark) = posed(sim, i) {
                self.posed.borrow_mut().insert(i, (now, mark));
                return mark;
            }
        }
        let key = (i, n.stance, n.scale[1].to_bits(), n.aiming);
        if let Some(&(at, mark)) = self.kept.borrow().get(&key) {
            if sim.time - at < FRESH {
                return mark;
            }
        }
        #[cfg(test)]
        let measured = if self.by_height_only.get() { None } else { measure(sim, i) };
        #[cfg(not(test))]
        let measured = measure(sim, i);
        let mark = measured.unwrap_or_else(|| by_height(sim, i));
        self.kept.borrow_mut().insert(key, (sim.time, mark));
        mark
    }
}

/// Whether he is in a pose whose head or chest is not found on the column he stands on: a gesture or
/// the reaction to a hit carries his body about, and on his knees with his gun up his head is beside
/// the column and his chest below the mark a measure finds
fn off_the_column(n: &Npc) -> bool {
    let idle = matches!(n.health.state, NpcState::Idle) && !n.walking;
    let kneeling_aim = n.aiming && kneels(n.stance);
    idle && (n.gesture.is_some() || kneeling_aim) || matches!(n.health.state, NpcState::Reacting { .. })
}

/// The mark of terrorist `i` in a pose off the column (`off_the_column`): the bones of his chest and
/// head as he is posed now, and half way from his hips to his chest. None without a skeleton to pose
fn posed(sim: &Sim, i: usize) -> Option<Mark> {
    let n = &sim.npcs[i];
    #[cfg(test)]
    POSED.with(|p| p.set(p.get() + 1));
    let chars = sim.characters.as_ref()?;
    let skeleton = &chars.body(n).1?.skeleton;
    let bones = chars.bones(n, sim.time, sim.fall_clock(), Characters::idle_frame(n, sim.time))?;
    let place = chars.placement(n);
    let at = |name: &str| Some(place.to_world(bones.get(skeleton.bones.iter().position(|b| b.name == name)?)?.pos));
    let (chest, head, hips) = (at("Chest")?, at("Head")?, at("Hips")?);
    let low: V3 = [0, 1, 2].map(|k| (chest[k] + hips[k]) / 2.0);
    let aside = |p: V3| [p[0] - n.pos[0], p[2] - n.pos[2]];
    Some(Mark { chest: chest[1] - n.floor, head: Some(head[1] - n.floor), low: low[1] - n.floor, aside: [aside(chest), aside(head), aside(low)] })
}

#[cfg(test)]
thread_local! {
    /// The bodies posed for a mark on this thread
    pub(super) static POSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The mark by the height the stance gives (the player's stand or crouch), his actor's scale
/// taken for the head: the way it was worked out before it was measured
fn by_height(sim: &Sim, i: usize) -> Mark {
    let n = &sim.npcs[i];
    let height = sim.world.params().body_height(kneels(n.stance));
    Mark { chest: 0.65 * height, head: Some(super::super::HEAD_AT * height * n.scale[1]), low: 0.3 * height, aside: [[0.0; 2]; 3] }
}

/// The mark of terrorist `i` found by shooting at his body, level, at every `STEP` from his floor
/// up, from the side and from the front (a round from the side meets his arm where his torso is).
/// Each point of the mark stays where the height gave it (`by_height`) while a round there strikes
/// the part it is for (a man standing has been aimed at the same, and the drills and the cover the
/// team judges go by it); where it does not, as the stance's height is not the pose's, it is the
/// middle of what was struck as that part: the torso (the belly where no torso is struck) for the
/// chest, the head for the head (none where none shows), and a lower part of the body for the low
/// mark. If nothing of the torso is struck (a man curled up) the middle, and the lower sixth, of all
/// that was struck. None without a model to shoot at, or if none was struck.
fn measure(sim: &Sim, i: usize) -> Option<Mark> {
    measure_by(sim, i, true)
}

/// `measure`, with the shots listed by height (`fast`) or each tested against every triangle of him
fn measure_by(sim: &Sim, i: usize, fast: bool) -> Option<Mark> {
    let chars = sim.characters.as_ref()?;
    let n = &sim.npcs[i];
    let (model, rig) = chars.body(n);
    let rig = rig?;
    // He is posed once, and shot at from every way round at each height
    let verts = chars.pose(n, sim.time, sim.fall_clock(), Characters::idle_frame(n, sim.time));
    let place = chars.placement(n);
    let listed = fast.then(|| combat::LevelShots::new(model, &verts));
    let strike = |y: f32| {
        ways().map(|dir: V3| {
            let origin = [n.pos[0] - dir[0] * BACK, n.floor + y, n.pos[2] - dir[2] * BACK];
            match &listed {
                Some(shots) => combat::raycast_character_level(shots, model, &rig.skeleton, &rig.skin, &verts, &place, origin, dir),
                None => combat::raycast_character(model, &rig.skeleton, &rig.skin, &verts, &place, origin, dir),
            }.map(|h| h.part)
        })
    };
    let mut struck: Vec<(f32, [Option<BodyPart>; WAYS])> = Vec::new();
    let mut h = 0.0;
    while h <= TALLEST {
        let parts = strike(h);
        if parts.iter().any(Option::is_some) {
            struck.push((h, parts));
        }
        h += STEP;
    }
    if struck.is_empty() {
        return None;
    }
    let is = |parts: [Option<BodyPart>; WAYS], of: &[BodyPart]| parts.iter().flatten().any(|p| of.contains(p));
    let middle = |of: &[BodyPart]| {
        let mut at = struck.iter().filter(|(_, p)| is(*p, of)).map(|&(y, _)| y);
        let first = at.next()?;
        let last = at.last().unwrap_or(first);
        Some((first + last) / 2.0)
    };
    let old = by_height(sim, i);
    let on = |y: f32, of: &[BodyPart]| is(strike(y), of);
    let body = [BodyPart::Torso, BodyPart::Abdomen];
    let chest = if on(old.chest, &body) {
        old.chest
    } else {
        middle(&[BodyPart::Torso]).or_else(|| middle(&[BodyPart::Abdomen])).unwrap_or(struck[struck.len() / 2].0)
    };
    let head = match old.head {
        Some(y) if on(y, &[BodyPart::Head]) => Some(y),
        _ => middle(&[BodyPart::Head]),
    };
    let low = if strike(old.low).iter().any(Option::is_some) { old.low } else { struck[struck.len() / 6].0 };
    Some(Mark { chest, head, low, aside: [[0.0; 2]; 3] })
}

#[cfg(test)]
mod tests;
