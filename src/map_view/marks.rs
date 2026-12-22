//! What the map marks: the watched character, the operators of every team, the characters the
//! heartbeat sensor finds, the mines a sensor in hand shows, and the route of the watched team's
//! plan. Only what is on the floors the map shows. Taken from what the local game knows.

use crate::equipment::{ChargeKind, ItemKind};
use crate::sim::{Sim, dequantize, squad::Squad};
use crate::waypoint::Waypoint;

use super::{levels_at, on_levels};

/// Who a character is to the watching team
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Enemy,
    Neutral,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneKind {
    Insertion,
    Extraction,
}

/// One thing on the map, at world (x, z) points
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// An operator of a team, by the plan's team number. `facing` is a unit world (x, z)
    /// direction. No label is given: when the map writes names is not known.
    Operator { at: [f32; 2], facing: [f32; 2], team: u32, down: bool, label: Option<String> },
    /// A terrorist or a hostage
    Character { at: [f32; 2], facing: [f32; 2], kind: Kind, down: bool },
    /// A placed proximity mine
    Mine { at: [f32; 2] },
    /// The team's plan from where the watched character stands, through each of its points on
    /// the floors shown
    Route { team: u32, points: Vec<[f32; 2]> },
    /// A zone's box as the mission gives its corners. Not made yet: when the map shows one is not
    /// known.
    Zone { kind: ZoneKind, rect: [[f32; 2]; 2] },
    /// A mission objective. Not made yet: which objects the map marks is not known.
    Objective { at: [f32; 2] },
}

/// The marks of the map that follows player `me`: the route of the plan of `me`'s team (`route`,
/// as `waypoint::route` makes it), every team's operators, the characters in `sensed` (indices
/// into `sim.npcs`: those the heartbeat sensor finds), and, when the sensor is in `me`'s hand,
/// the proximity mines put down. On the hard difficulty (`hard`) a terrorist known only by the
/// sensor is marked as neutral.
///
/// The original also marks characters its side has seen, but what makes a character seen is not
/// known: until it is, only the sensor's finds are marked, which is not the original's whole rule.
pub fn marks(sim: &Sim, me: usize, squad: Option<&Squad>, route: &[Waypoint], sensed: &[usize], hard: bool) -> Vec<Mark> {
    let team = squad.map_or(0, |s| s.team.number);
    marks_watching(sim, me, me, squad, (team, route), sensed, hard)
}

/// As `marks`, for a map that watches player `watched` (one of any team's members, `me` being the
/// player whose squad `squad` is) and shows the route of the team numbered `route.0`
pub fn marks_watching(sim: &Sim, me: usize, watched: usize, squad: Option<&Squad>, route: (u32, &[Waypoint]), sensed: &[usize], hard: bool) -> Vec<Mark> {
    let Some(p) = sim.players.get(watched).filter(|p| p.active) else { return Vec::new() };
    let map = &sim.level;
    let feet = p.player.pos;
    let shown = levels_at(map, feet);
    let on_floor = |at: [f32; 3]| on_levels(&shown, &levels_at(map, at));
    let flat = |v: [f32; 3]| [v[0], v[2]];
    let mut out = Vec::new();

    let (route_team, route) = route;
    let points: Vec<[f32; 2]> = route.iter().filter(|w| on_floor(w.at)).map(|w| flat(w.at)).collect();
    if !points.is_empty() {
        out.push(Mark::Route { team: route_team, points: std::iter::once(flat(feet)).chain(points).collect() });
    }

    let operator = |slot: usize, team: u32| -> Option<Mark> {
        let q = sim.players.get(slot).filter(|q| q.active)?;
        let yaw = dequantize(q.look.0).to_radians();
        let down = q.respawn_at.is_some() || q.hp <= 0.0;
        Some(Mark::Operator { at: flat(q.player.pos), facing: [-yaw.sin(), yaw.cos()], team, down, label: None })
    };
    // Every team's members, by team number: the player's team (him and his squad's), then the others
    let teams: Vec<(u32, Vec<usize>)> = squad.map_or_else(|| vec![(0, vec![me])], |squad| {
        squad.teams().enumerate().map(|(k, team)| (team.team.number, if k == 0 { team.team_slots(me) } else { team.members().iter().map(|m| m.slot).collect() })).collect()
    });
    let watched_team = teams.iter().find(|(_, slots)| slots.contains(&watched)).map_or(0, |(n, _)| *n);
    out.extend(operator(watched, watched_team));
    // Every operator of the player's side is marked, in his team's colour, as the original's
    // pictures show them. The rule by which the original lets a map show another member is not
    // known; this follows the pictures.
    for (number, slots) in &teams {
        for &slot in slots.iter().filter(|&&s| s != watched) {
            if sim.players.get(slot).is_some_and(|q| on_floor(q.player.pos)) {
                out.extend(operator(slot, *number));
            }
        }
    }

    for &i in sensed {
        let Some(n) = sim.npcs.get(i) else { continue };
        if !on_floor([n.pos[0], n.floor, n.pos[2]]) {
            continue;
        }
        let kind = if n.terrorist && !hard { Kind::Enemy } else { Kind::Neutral };
        let yaw = n.yaw.to_radians();
        out.push(Mark::Character { at: flat(n.pos), facing: [yaw.sin(), yaw.cos()], kind, down: n.health.is_dead() });
    }

    if sim.gadgets.loadout_of(watched).and_then(|l| l.kind()) == Some(ItemKind::HeartbeatSensor) {
        for m in sim.gadgets.placed.iter().filter(|m| m.kind == ChargeKind::Proximity && on_floor(m.pos)) {
            out.push(Mark::Mine { at: flat(m.pos) });
        }
    }
    out
}
