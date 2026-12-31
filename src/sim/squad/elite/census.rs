//! par+: rainbow_ai
//! A developer's count (`rrlab entries`): for each doorway an elite team walks through, whether its
//! entry planner began an entry there, and if not the first condition that said no. Read only:
//! nothing in the game uses it.

use std::collections::BTreeMap;

use super::super::{Order, Squad, alive};
use super::entry::{self, EntryState};
use crate::sim::Sim;

/// A man is at a doorway's level within this height of it
const LEVEL: f32 = 150.0;

/// One doorway as one team met it
#[derive(Clone, Debug, Default)]
struct Met {
    /// What said no when its first man first came near the doorway on the team's side
    why: Option<String>,
    /// The last step of an entry at it
    step: Option<String>,
    crossed: Option<(f32, String)>,
}

/// The count over one round
#[derive(Default)]
pub struct EntryCensus {
    /// By team number and door edge
    met: BTreeMap<(u32, usize), Met>,
    /// A doorway walked through before a later entry at it, kept apart
    past: Vec<((u32, usize), Met)>,
    /// How far each team's entry log has been read
    read: BTreeMap<u32, usize>,
    /// Where each man stood a tick ago, by slot
    was: BTreeMap<usize, [f32; 3]>,
    /// When each room first counted as looked into for a team, and whether a man of it stood in it then
    seen: BTreeMap<(u32, u32), (f32, Vec<[f32; 3]>)>,
}

/// One row: a doorway a team walked through
#[derive(Clone, Debug)]
pub struct Crossing {
    pub at: f32,
    pub team: u32,
    pub edge: usize,
    pub room: u32,
    pub centre: [f32; 3],
    /// `began` with the entry's last step, or the condition that said no
    pub what: String,
}

impl EntryCensus {
    /// Takes the tick in
    pub fn watch(&mut self, sim: &Sim, squad: &Squad) {
        for t in squad.teams() {
            let (Some(tactical), Some(st)) = (t.tactical(), t.elite.as_ref()) else { continue };
            let rooms = &tactical.maps.rooms;
            let es = &st.team.entry;
            let number = t.team.number;
            let read = self.read.insert(number, es.log.len()).unwrap_or(0);
            for &(_, edge, step) in es.log.iter().skip(read) {
                self.step((number, edge as usize), format!("{step:?}"));
            }
            let up: Vec<usize> = t.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect();
            for &room in &st.team.moving.looked_into {
                self.seen.entry((number, room)).or_insert_with(|| (sim.time, up.iter().map(|&s| sim.players[s].player.pos).filter(|&p| sim.standing_rooms(p, None).0.contains(&room)).collect()));
            }
            let Some(&lead) = up.first() else { continue };
            let feet = sim.players[lead].player.pos;
            for (i, e) in rooms.edges.iter().enumerate() {
                let near = |p: [f32; 3]| super::super::flat(p, e.frame.centre) <= entry::ENTRY_NEAR && (p[1] - e.frame.centre[1]).abs() < LEVEL;
                if near(feet) && e.frame.depth(feet) < 0.0 {
                    let why = self.detail(t, sim, why_not(t, sim, es, st.human, i), i);
                    self.met.entry((number, i)).or_default().why.get_or_insert(why);
                }
                for &slot in &up {
                    let now = sim.players[slot].player.pos;
                    let Some(&was) = self.was.get(&slot) else { continue };
                    let through = near(now) && e.frame.depth(was) < 0.0 && e.frame.depth(now) >= 0.0 && e.frame.across(now).abs() <= e.frame.width * 0.5 + crate::sim::HIT_RADIUS;
                    if !through {
                        continue;
                    }
                    let m = self.met.entry((number, i)).or_default();
                    if m.crossed.is_none() {
                        let what = match (&m.step, &m.why) {
                            (Some(_), _) => "began".to_string(),
                            (None, Some(why)) => why.clone(),
                            (None, None) => format!("the first man was never near it: {}", detail(&self.seen, t, sim, why_not(t, sim, es, st.human, i), i)),
                        };
                        m.crossed = Some((sim.time, what));
                    }
                }
            }
        }
        for (slot, p) in sim.players.iter().enumerate() {
            self.was.insert(slot, p.player.pos);
        }
    }

    /// An entry's step at a doorway. One begun where the team had walked through with none is
    /// another meeting of that doorway
    fn step(&mut self, key: (u32, usize), step: String) {
        let m = self.met.entry(key).or_default();
        if m.crossed.is_some() && m.step.is_none() {
            self.past.push((key, std::mem::take(m)));
        }
        m.step = Some(step);
    }

    fn detail(&self, sq: &Squad, sim: &Sim, why: String, i: usize) -> String {
        detail(&self.seen, sq, sim, why, i)
    }

    /// The doorways walked through, and the entries begun at doorways no one walked through, with
    /// `squad`'s maps for where each is
    pub fn rows(&self, squad: &Squad) -> Vec<Crossing> {
        let Some(tactical) = squad.teams().find_map(|t| t.tactical()) else { return Vec::new() };
        let rooms = &tactical.maps.rooms;
        self.past
            .iter()
            .map(|(k, m)| (k, m))
            .chain(&self.met)
            .filter(|(_, m)| m.crossed.is_some() || m.step.is_some())
            .filter_map(|(&(team, edge), m)| {
                let e = rooms.edges.get(edge)?;
                let what = match (&m.step, &m.crossed) {
                    (Some(step), Some(_)) => format!("began (to {step}) and walked through"),
                    (Some(step), None) => format!("began (to {step}), no one through"),
                    (None, Some((_, why))) => why.clone(),
                    (None, None) => return None,
                };
                Some(Crossing { at: m.crossed.as_ref().map_or(f32::NAN, |c| c.0), team, edge, room: e.room, centre: e.frame.centre, what })
            })
            .collect()
    }
}

/// `why` with what lies behind it, for the conditions that need it
fn detail(seen: &BTreeMap<(u32, u32), (f32, Vec<[f32; 3]>)>, sq: &Squad, sim: &Sim, why: String, i: usize) -> String {
    let Some(tactical) = sq.tactical() else { return why };
    let e = &tactical.maps.rooms.edges[i];
    if why.ends_with("open ground") {
        let area = tactical.maps.rooms.room(e.room).map_or(0.0, |r| r.area) / 10_000.0;
        let sky = sq.outdoors(sim, &[e.frame.inside(150.0)])[0];
        let size = if area >= 200.0 { "200 m2 up" } else if area >= 80.0 { "80 to 200 m2" } else { "40 to 80 m2" };
        return format!("{why} ({}, {size})", if sky { "under the sky" } else { "roofed" });
    }
    if why.ends_with("looked into") {
        let Some((at, stood)) = seen.get(&(sq.team.number, e.room)) else { return why };
        let age = sim.time - *at;
        let age = if age <= 5.0 { "within 5 s" } else if age <= 30.0 { "5 to 30 s before" } else { "over 30 s before" };
        // How far past this doorway the deepest of the men who counted as standing in it was
        let deep = stood.iter().map(|&p| e.frame.depth(p)).reduce(f32::max);
        let how = match deep {
            None => "only seen from outside",
            Some(d) if d > 40.0 => "a man was well inside",
            Some(d) if d > 0.0 => "a man was at the frame",
            Some(_) => "a man counted as in it from before this doorway, or came by another",
        };
        return format!("{why} ({how}, {age})");
    }
    if why.ends_with("(goal near or none)") {
        let up = sq.members.iter().position(|m| alive(sim, m.slot));
        let dist = up.and_then(|k| sq.elite.as_ref().map(|st| st.minds[k].moving.dist));
        let order = match sq.order {
            Order::Follow => "follow",
            Order::Go { reached: false, .. } => "go",
            Order::Go { .. } => "go, reached",
            Order::Stack { .. } => "stack",
            Order::Hold => "hold",
        };
        let goal = if dist.is_some_and(|d| d > 250.0) { "goal far" } else { "goal within 250" };
        return format!("{why} (order {order}, {goal})");
    }
    why
}

/// The first of the planner's conditions that says no to an entry at door edge `i` this tick, in
/// the planner's order (`entry::step` and `entry::begin`). A search is named first and what would
/// say no without it after.
fn why_not(sq: &Squad, sim: &Sim, es: &EntryState, human: usize, i: usize) -> String {
    let search = if sq.team.search.is_some() { "searching; then " } else { "" };
    format!("{search}{}", why(sq, sim, es, human, i))
}

fn why(sq: &Squad, sim: &Sim, es: &EntryState, human: usize, i: usize) -> &'static str {
    let (Some(tactical), Some(st)) = (sq.tactical(), sq.elite.as_ref()) else { return "no maps" };
    let rooms = &tactical.maps.rooms;
    let edge = &rooms.edges[i];
    let tm = &st.team.moving;
    if entry::walks_through(sq, sim, rooms, edge) {
        return "the far side is open ground";
    }
    if es.running.as_ref().is_some_and(|e| e.edge as usize != i) {
        return "an entry at another doorway is under way";
    }
    if let Some(rs) = sq.team.room_step() {
        return if rs.order { "the player's room order" } else { "a plan's room step" };
    }
    if sq.order == Order::Hold {
        return "the team holds";
    }
    if matches!(sq.order, Order::Stack { .. }) {
        return "a stack order not yet reached";
    }
    if tm.looked_into.contains(&edge.room) {
        return "the room counts as looked into";
    }
    if es.done.contains(&(i as u32)) {
        return "this doorway was entered before";
    }
    let feet = sq.members.iter().map(|m| m.slot).find(|&s| alive(sim, s)).map(|s| sim.players[s].player.pos);
    match tm.edges.iter().flatten().next() {
        Some(&first) => {
            let way = &rooms.edges[first as usize];
            if way.portal != edge.portal || way.doors != edge.doors {
                return "the way's next doorway is another";
            }
        }
        None => {
            let ahead = feet.filter(|_| entry::plan_drill(sq, sim)).and_then(|f| entry::doorway_ahead(rooms, f, &sq.points_ahead()));
            match ahead {
                Some(a) if a as usize == i => {}
                Some(_) => return "the plan's next doorway is another",
                None if tm.route.is_none() => return "no way asked of the planner (goal near or none)",
                None if tm.points.is_empty() => return "the way is not answered",
                None => return "the way has no doorway on it",
            }
        }
    }
    if sim.players.get(human).filter(|p| p.active).is_some_and(|p| sim.standing_rooms(p.player.pos, None).0.contains(&edge.room)) {
        return "the player is in the room";
    }
    "nothing: all conditions held"
}

#[cfg(test)]
mod split_tests {
    use super::*;

    #[test]
    fn a_crossing_and_a_later_entry_at_its_doorway_are_two_rows() {
        let mut c = EntryCensus::default();
        c.met.entry((0, 3)).or_default().crossed = Some((1.0, "why not".into()));
        c.step((0, 3), "Stack".into());
        c.step((0, 3), "Flow".into());
        assert_eq!(c.past.len(), 1);
        assert!(c.met[&(0, 3)].crossed.is_none() && c.met[&(0, 3)].step.as_deref() == Some("Flow"));
    }
}
