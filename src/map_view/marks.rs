//! What the map marks: the watched character, the operators of every team, the characters the
//! heartbeat sensor finds, the mines a sensor in hand shows, and the route of the watched team's
//! plan. Only what is on the floors the map shows. Taken from what the local game knows.

use crate::equipment::{ChargeKind, DropKind, ItemKind};
use crate::mission::{Layout, Zone};
use crate::sim::{Sim, dequantize, squad::Squad};
use crate::waypoint::Waypoint;

use super::{levels_at, on_levels};

/// Who a character is to the watching team
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Enemy,
    Neutral,
    /// A decoy the side put down itself
    Ally,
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
    /// direction. `label` is his name as the map writes it beside him (`map_name`), none when the plan names no actor.
    Operator { at: [f32; 2], facing: [f32; 2], team: u32, down: bool, label: Option<String> },
    /// A terrorist or a hostage, or a decoy. `label` is the name a friend's decoy bears, of the man
    /// who set it; no one else has one.
    Character { at: [f32; 2], facing: [f32; 2], kind: Kind, down: bool, label: Option<String> },
    /// A placed proximity mine
    Mine { at: [f32; 2] },
    /// The team's plan from where the watched character stands, through each of its points on
    /// the floors shown
    Route { team: u32, points: Vec<[f32; 2]> },
    /// A zone's box as the mission gives its corners
    Zone { kind: ZoneKind, rect: [[f32; 2]; 2] },
    /// A mission object
    Objective { at: [f32; 2] },
}

/// What the maps mark of the mission's own file: its zones, and its objects but the switches
#[derive(Clone, Debug, Default)]
pub struct MissionMarks {
    zones: Vec<(ZoneKind, Zone)>,
    objects: Vec<[f32; 3]>,
}

impl MissionMarks {
    pub fn of(layout: &Layout) -> MissionMarks {
        // A zone of one point is the stand-in for a mission that has none
        let insertions = layout.insertions.iter().filter(|z| z.min != z.max).map(|&z| (ZoneKind::Insertion, z));
        let extraction = layout.extraction.map(|z| (ZoneKind::Extraction, z));
        let objects = layout.objects.iter().filter(|o| !o.action.eq_ignore_ascii_case("Switch")).map(|o| o.at);
        // The extraction zone is drawn first, so an insertion zone on it lies over it
        MissionMarks { zones: extraction.into_iter().chain(insertions).collect(), objects: objects.collect() }
    }
}

/// The characters (indices into `sim.npcs`) the side of player `me` knows of, each with whether one of its men sees it in full:
/// those its men see or glimpse (`Squad::known`; none without a squad), those its heartbeat sensors find, and, in a
/// mission under surveillance, every other one in play, as one only sensed
pub fn known_to(sim: &Sim, me: usize, squad: Option<&Squad>) -> Vec<(usize, bool)> {
    let mut known = squad.map_or_else(Vec::new, Squad::known);
    let watched = sim.surveillance.then(|| (0..sim.npcs.len()).filter(|&i| sim.npcs[i].in_play()));
    for i in sim.sensed(me).into_iter().chain(watched.into_iter().flatten()) {
        if !known.iter().any(|k| k.0 == i) {
            known.push((i, false));
        }
    }
    known
}

/// The marks of the map that follows player `me`: the route of the plan of `me`'s team (`route`,
/// as `waypoint::route` makes it), every team's operators, the characters in `known` (see
/// `known_to`), the decoys its side's sensors find, and, when a
/// heartbeat sensor (a remote one too) is in `me`'s hand, the proximity mines put down. On the hard
/// difficulty (`hard`) a terrorist no man sees in full is marked as neutral.
pub fn marks(sim: &Sim, me: usize, squad: Option<&Squad>, route: &[Waypoint], known: &[(usize, bool)], hard: bool) -> Vec<Mark> {
    let team = squad.map_or(0, |s| s.team.number);
    marks_watching(sim, me, me, squad, (team, route), known, hard)
}

/// As `marks`, for a map that watches player `watched` (one of any team's members, `me` being the
/// player whose squad `squad` is) and shows the route of the team numbered `route.0`
pub fn marks_watching(sim: &Sim, me: usize, watched: usize, squad: Option<&Squad>, route: (u32, &[Waypoint]), known: &[(usize, bool)], hard: bool) -> Vec<Mark> {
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

    // A zone lies on the floor of the room at its middle
    for (kind, zone) in sim.map_marks.zones.iter().filter(|(_, z)| on_floor(z.center())) {
        out.push(Mark::Zone { kind: *kind, rect: [flat(zone.min), flat(zone.max)] });
    }
    out.extend(sim.map_marks.objects.iter().filter(|&&at| on_floor(at)).map(|&at| Mark::Objective { at: flat(at) }));

    // A man's name as the maps write it, none when the plan names no actor
    let label_of = |slot: usize| squad.and_then(|s| s.card_of(slot)).map(|c| map_name(&c.name)).filter(|n| !n.is_empty());
    let operator = |slot: usize, team: u32| -> Option<Mark> {
        let q = sim.players.get(slot).filter(|q| q.active)?;
        let yaw = dequantize(q.look.0).to_radians();
        let down = q.respawn_at.is_some() || q.hp <= 0.0;
        let label = label_of(slot);
        Some(Mark::Operator { at: flat(q.player.pos), facing: [-yaw.sin(), yaw.cos()], team, down, label })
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

    for &(i, in_full) in known {
        let Some(n) = sim.npcs.get(i) else { continue };
        if !on_floor([n.pos[0], n.floor, n.pos[2]]) {
            continue;
        }
        let kind = if n.terrorist && (in_full || !hard) { Kind::Enemy } else { Kind::Neutral };
        let yaw = n.yaw.to_radians();
        out.push(Mark::Character { at: flat(n.pos), facing: [yaw.sin(), yaw.cos()], kind, down: n.health.is_dead(), label: None });
    }

    // A decoy looks like a man on the map: his size, facing the world's +z. A friend's bears the
    // name of the man who set it, as the original does.
    for i in sim.sensed_decoys(watched) {
        let d = &sim.gadgets.pucks[i];
        if on_floor(d.pos) {
            let own = sim.players.get(d.by).is_some_and(|q| q.side == p.side);
            let kind = if own { Kind::Ally } else { Kind::Enemy };
            out.push(Mark::Character { at: flat(d.pos), facing: [0.0, 1.0], kind, down: false, label: own.then(|| label_of(d.by)).flatten() });
        }
    }

    let in_hand = sim.gadgets.loadout_of(watched).and_then(|l| l.in_hand());
    if in_hand.is_some_and(|i| i.def.kind == ItemKind::HeartbeatSensor || i.def.drop_kind() == Some(DropKind::Sensor)) {
        for m in sim.gadgets.placed.iter().filter(|m| m.kind == ChargeKind::Proximity && on_floor(m.pos)) {
            out.push(Mark::Mine { at: flat(m.pos) });
        }
    }
    out
}

/// A man's name as the maps write it: what follows a leading `*`, else what follows the first space, up to a comma
/// ("RESERVE RECON" is "RECON")
pub fn map_name(name: &str) -> String {
    let surname = crate::strip::page::shown_name(name);
    surname.split(',').next().unwrap_or_default().to_string()
}

/// The name cut to the length the map's scale gives room for, in world units to a pixel: under 5 at most 20
/// letters, under 10 five, under 25 three, else one. The three letters ASS are written ASL
pub fn name_at_scale(name: &str, units_per_pixel: f32) -> String {
    let most = match units_per_pixel {
        u if u < 5.0 => 20,
        u if u < 10.0 => 5,
        u if u < 25.0 => 3,
        _ => 1,
    };
    let cut: String = name.chars().take(most).collect();
    if cut.eq_ignore_ascii_case("ass") { "ASL".to_string() } else { cut }
}
