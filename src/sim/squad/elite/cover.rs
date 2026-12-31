//! Taking cover from the terrorists a member knows of, and reloading. A member asks the lines of
//! sight how exposed he stands to the threats he knows of (`threat_known`), about four times a
//! second; wanting cover (`cover_score`), he asks the cover map for places near him, and takes the
//! best (`pick_cover`) with a short move; one who fights, with rounds in his gun, a terrorist who
//! is after another operative takes only a place he can fire from (`choose_place`). With no place
//! found (the cover scan has not reached the places near him yet) he crouches where he is, when
//! crouching hides him from more.
//!
//! Reloading (`brain::reload`): empty in a fight he takes out his other gun; once the fight has
//! cooled he tops up both; no two of the team reload at once, and the others turn to the
//! reloader's sector until he is done. A member who begins a reload calls it out on the radio.
//! He kneels to reload when he is not on the move.
//!
//! With the `cover` part off he takes no cover, and an empty gun that would go to cover first is
//! reloaded where he stands. With the `reload` part off the gunner reloads as the original bot
//! does.

use super::super::{LEASH, Order, Said, Squad, alive, direct_clear, flat};
use super::{Decision, known_threats};
use crate::net::bot::horizontal;
use crate::plan::RoeSpeed;
use crate::sim::brain::cover::{self, COVER_WALK, CoverCandidate, CoverSituation, DETOUR, WANTS, threat_known};
use crate::sim::brain::dominate::in_funnel;
use crate::sim::brain::reload::{self, GunState, ReloadChoice, ReloadSituation};
use crate::sim::brain::utility::Behaviour;
use crate::sim::characters::Gait;
use crate::sim::tactical::exposure::{Exposure, Threat};
use crate::sim::tactical::planner::{LineAnswer, LineQuery};
use crate::sim::{HIT_RADIUS, PlayerState, Sim};
use crate::voice::Line;

type V3 = [f32; 3];

/// Ours: a member asks how exposed he is every this many ticks (four times a second), each on a
/// tick of his own by his place in the team
pub(super) const EXPOSURE_EVERY: u64 = 15;

/// Ours: how many places the cover map offers a member at a time. The map ranks them by the walls
/// that face the threats before nearness, so a few more than a member takes leaves the near ones in.
pub(super) const OFFERED: usize = 16;

/// Ours: after an answer with no place, a member asks again this long after, seconds
const ASK_AGAIN: f32 = 1.0;

/// Ours: a place of cover is reached when the member is this near it (units)
pub(super) const REACHED: f32 = 30.0;

/// Ours: a place is given up when the member is this much farther from it than the walk to cover
/// (he was carried away from it)
const STRAYED: f32 = 1.5;

/// Ours: an empty gun waits for cover this long before it is reloaded where he stands, seconds:
/// about a run to a place of cover
const COVER_FIRST_FOR: f32 = 3.0;

/// Ours: how far ahead (units) the point is that marks the sector a reloader faced
const SECTOR_REACH: f32 = 1000.0;

/// Ours: the farthest walk for which a low man stands up to reach cover that hides him only low, units
/// par+: rainbow_ai
const STAND_WALK: f32 = COVER_WALK / 2.0;

/// What a member's use of cover keeps between ticks
#[derive(Default)]
pub(in crate::sim::squad) struct CoverState {
    /// The exposure question waiting, and the last answer
    exposure_ask: Option<u32>,
    exposure: Option<Exposure>,
    /// The cover question waiting, and when the last answer with no place came
    cover_ask: Option<u32>,
    none_at: Option<f32>,
    /// The place of cover he goes to (its feet), and the places on the way there
    pub(super) spot: Option<V3>,
    path: Vec<V3>,
    /// Crouching where he is: no place to go, and crouching hides him from more
    crouch_here: bool,
    /// The doors' state when the questions were asked
    doors: u64,
    /// Since when his empty gun waits for cover
    cover_first: Option<f32>,
    /// Whether his reload was under way at the last tick
    reloading: bool,
    /// The point marking the sector he faced when his reload began
    sector: Option<V3>,
}

/// A fingerprint of how far every door stands open: a door that moves changes it
fn doors_print(sim: &Sim) -> u64 {
    sim.door_states.iter().enumerate().fold(0xcbf2_9ce4_8422_2325u64, |h, (i, d)| (h ^ ((i as u64) << 32 | d.open.to_bits() as u64)).wrapping_mul(0x0100_0000_01b3))
}

/// The eyes of the threats member `slot` knows of: within the operative's memory, and not one the
/// team knows is down
fn threat_eyes(sq: &Squad, sim: &Sim, slot: usize) -> Vec<V3> {
    let up = sim.world.params().eye(false);
    known_threats(sq, slot, sim.time)
        .into_iter()
        .filter(|k| threat_known(k.age) && !k.npc.is_some_and(|n| sim.npcs.get(n).is_none_or(|x| x.health.is_dead())))
        .map(|k| [k.at[0], k.at[1] + up, k.at[2]])
        .collect()
}

/// Whether `at` is in the funnel of a doorway of the level's
fn in_a_funnel(sq: &Squad, at: V3) -> bool {
    sq.tactical.as_ref().is_some_and(|t| t.maps.rooms.edges.iter().any(|e| (at[1] - e.frame.centre[1]).abs() <= cover::OTHER_FLOOR && in_funnel(&e.frame, at, HIT_RADIUS)))
}

/// Whether member `k` is at the place of cover he went to
pub(super) fn at_spot(sq: &Squad, sim: &Sim, k: usize) -> bool {
    let feet = sim.players[sq.members[k].slot].player.pos;
    sq.elite.as_ref().and_then(|st| st.minds[k].cover.spot).is_some_and(|s| flat(feet, s) < REACHED)
}

/// Drop member `k`'s questions still waiting: the cover question, and with `exposure` the
/// exposure question too
pub(super) fn cancel(sq: &mut Squad, k: usize, exposure: bool) {
    let Some(st) = sq.elite.as_mut() else { return };
    // (a team not yet stepped by this brain has no minds)
    let Some(mind) = st.minds.get_mut(k) else { return };
    let c = &mut mind.cover;
    let asked = if exposure { c.exposure_ask.take() } else { None };
    for id in [asked, c.cover_ask.take()].into_iter().flatten() {
        sq.lines.cancel(id);
    }
}

/// The way from `feet` to `to`: straight when a straight walk reaches it, else the grid's, cut at
/// the first door. None when there is no way.
fn way_to(sq: &Squad, sim: &Sim, feet: V3, to: V3) -> Option<Vec<V3>> {
    if direct_clear(sim, feet, to) {
        return Some(vec![to]);
    }
    let nav = sq.nav.as_deref()?;
    let (from_rooms, to_rooms) = (sim.standing_rooms(feet, None).0, sim.standing_rooms(to, None).0);
    let way = nav.grid.path(&sim.world, feet, &from_rooms, to, &to_rooms, &[])?;
    let cut: Vec<V3> = way.iter().take_while(|(_, door)| door.is_none()).map(|(at, _)| *at).collect();
    (cut.len() == way.len()).then_some(cut)
}

/// The places the cover map offered member `k` at `feet`, as the rule weighs them
fn candidates(sq: &Squad, sim: &Sim, feet: V3, picks: &[crate::sim::tactical::cover::CoverPick]) -> Vec<(CoverCandidate, V3)> {
    let Some(t) = sq.tactical.as_ref() else { return Vec::new() };
    picks
        .iter()
        .filter_map(|p| {
            let c = t.cover.points.get(p.point as usize)?;
            let d = flat(c.at, feet);
            let walk = if direct_clear(sim, feet, c.at) { d } else { d * DETOUR };
            let cand = CoverCandidate {
                point: p.point,
                walk,
                dy: c.at[1] - feet[1],
                hidden_crouched: p.hidden_crouched,
                hidden_standing: p.hidden_standing,
                doorway_place: c.doorway.is_some(),
                in_funnel: in_a_funnel(sq, c.at),
                crosses_lane: false,
            };
            Some((cand, c.at))
        })
        .collect()
}

/// Of the places the cover map offered a member at `feet`, the one he takes (`pick_cover`, peek
/// cover first when he fights) that he can walk to, and the way there. One who must keep firing
/// (`shoots`) takes only a place he can fire from: one that hides him all ways ends his fight.
fn choose_place(sq: &Squad, sim: &Sim, feet: V3, picks: &[crate::sim::tactical::cover::CoverPick], fights: bool, shoots: bool) -> Option<(V3, Vec<V3>)> {
    let mut offered = candidates(sq, sim, feet, picks);
    if shoots {
        offered.retain(|o| !o.0.hidden_standing);
    }
    while let Some(i) = cover::pick_cover(&offered.iter().map(|o| o.0).collect::<Vec<_>>(), fights) {
        let at = offered[i].1;
        if let Some(path) = way_to(sq, sim, feet, at) {
            return Some((at, path));
        }
        offered.remove(i);
    }
    None
}

/// The way from `feet` to the nearest place offered that hides him from the threat, if he can walk to one
pub(super) fn way_out(sq: &Squad, sim: &Sim, feet: V3, picks: &[crate::sim::tactical::cover::CoverPick], low: bool) -> Option<Vec<V3>> {
    nearest_hidden(candidates(sq, sim, feet, picks), low).into_iter().find_map(|at| way_to(sq, sim, feet, at))
}

/// The places of `offered` that hide him, nearest walk first. A `low` man stands up to go only to a place
/// that hides him standing, or one near
fn nearest_hidden(mut offered: Vec<(CoverCandidate, V3)>, low: bool) -> Vec<V3> {
    offered.retain(|o| o.0.hidden_standing || (o.0.hidden_crouched && (!low || o.0.walk <= STAND_WALK)));
    offered.sort_by(|a, b| a.0.walk.total_cmp(&b.0.walk));
    offered.into_iter().map(|o| o.1).collect()
}

/// How much member `k` (in the squad's order) wants to go to cover, or to crouch where he is.
/// Asks the lines of sight his questions, takes their answers, and plans his place.
pub(super) fn score(sq: &mut Squad, sim: &Sim, k: usize) -> Option<(Behaviour, f32)> {
    let now = sim.time;
    let slot = sq.members[k].slot;
    let feet = sim.players[slot].player.pos;
    let eye = sim.eye(slot);
    let lines_on = sq.tactical.is_some();
    // A door that moved makes the answers still to come mix two worlds: they are asked again
    let doors = doors_print(sim);
    if sq.elite.as_ref()?.minds[k].cover.doors != doors {
        cancel(sq, k, true);
        sq.elite.as_mut()?.minds[k].cover.doors = doors;
    }
    let threats = threat_eyes(sq, sim, slot);
    // The answers come in
    {
        let st = sq.elite.as_mut()?;
        let c = &mut st.minds[k].cover;
        if let Some(id) = c.exposure_ask {
            if let Some(LineAnswer::Exposure(e)) = sq.lines.take(id) {
                c.exposure = Some(e);
                c.exposure_ask = None;
            }
        }
        if threats.is_empty() {
            c.exposure = None;
        }
    }
    // How exposed he is, asked about four times a second
    if lines_on && !threats.is_empty() && (sq.ticks + k as u64) % EXPOSURE_EVERY == 0 && sq.elite.as_ref()?.minds[k].cover.exposure_ask.is_none() {
        let params = sim.world.params();
        let q = LineQuery::Exposure { feet, eyes: [params.eye(true), params.eye(false)], threats: threats.iter().map(|&eye| Threat { eye, firsthand: false }).collect() };
        let id = sq.lines.ask(q);
        sq.elite.as_mut()?.minds[k].cover.exposure_ask = Some(id);
    }

    let m = &sq.members[k];
    let mind = &sq.elite.as_ref()?.minds[k];
    let c = &mind.cover;
    let e = c.exposure.unwrap_or_default();
    let crouched = sim.players[slot].player.crouched;
    // Crouched where he is for cover, he is in cover: without this his own crouch hid him, he wanted
    // no cover, stood up, was seen and crouched again, every tick
    let in_cover = c.crouch_here || c.spot.is_some_and(|s| flat(feet, s) < REACHED);
    let s = CoverSituation {
        engaged: m.target.is_some(),
        target_dist: m.target.map_or(f32::MAX, |t| super::super::dist3(t.aim, eye)),
        exposed_to: if crouched { e.crouched } else { e.standing },
        sectors: e.sectors,
        in_cover,
        must_reload: c.cover_first.is_some(),
        threat_known: !threats.is_empty(),
        blitz_flow: sq.team.speed == RoeSpeed::Blitz && in_a_funnel(sq, feet),
    };
    // Whether the terrorist he fights is after another operative (the player too): then he keeps
    // firing, as hiding all ways would leave that one alone under his fire
    let for_mate = m.target.and_then(|t| sim.npcs.get(t.npc)).and_then(|n| n.mind.as_ref()).and_then(|mi| mi.target).is_some_and(|p| p != slot);
    // The player's orders win: under a hold, a go or a regroup, or at a step's spot, no one leaves
    // his place for cover; nor does one left far behind the one he follows
    // A plan's leg is no order of the player's: held on it by fire (`pinned`), a man may take cover
    let free = (sq.order == Order::Follow && now >= sq.hurry_until || mind.pinned.held) && !sq.spots.iter().any(|p| p.slot == slot) && mind.moving.dist <= LEASH + COVER_WALK && !super::moving::comes(sq, sim, k);
    let want = if free { cover::cover_score(&s, mind.skill.nerve) } else { 0.0 };
    if want <= 0.0 {
        cancel(sq, k, false);
        let c = &mut sq.elite.as_mut()?.minds[k].cover;
        (c.spot, c.crouch_here, c.none_at) = (None, false, None);
        c.path.clear();
        return None;
    }
    // A place he was carried far from is given up
    if sq.elite.as_ref()?.minds[k].cover.spot.is_some_and(|p| flat(p, feet) > STRAYED * COVER_WALK) {
        let c = &mut sq.elite.as_mut()?.minds[k].cover;
        c.spot = None;
        c.path.clear();
    }
    let c = &sq.elite.as_ref()?.minds[k].cover;
    let (spot, asked, none_at) = (c.spot, c.cover_ask, c.none_at);
    // A place is asked for when he wants one and has none
    if want > WANTS && spot.is_none() && asked.is_none() && lines_on && none_at.is_none_or(|t| now - t >= ASK_AGAIN) {
        let id = sq.lines.ask(LineQuery::Cover { near: feet, within: COVER_WALK, threats: threats.clone(), k: OFFERED });
        sq.elite.as_mut()?.minds[k].cover.cover_ask = Some(id);
    }
    // The places offered: the best he can walk to
    if let Some(id) = sq.elite.as_ref()?.minds[k].cover.cover_ask {
        if let Some(LineAnswer::Cover(picks)) = sq.lines.take(id) {
            let found = choose_place(sq, sim, feet, &picks, s.engaged, s.engaged && !s.must_reload && for_mate);
            let c = &mut sq.elite.as_mut()?.minds[k].cover;
            c.cover_ask = None;
            match found {
                Some((at, path)) => (c.spot, c.path, c.crouch_here, c.none_at) = (Some(at), path, false, None),
                None => c.none_at = Some(now),
            }
        }
    }
    // With no place, he crouches where he is when that hides him from more
    let c = &mut sq.elite.as_mut()?.minds[k].cover;
    c.crouch_here = c.spot.is_none() && c.exposure.is_some_and(|e| e.crouched < e.standing);
    (c.spot.is_some() || c.crouch_here).then_some((Behaviour::TakeCover, want))
}

/// The members whose legs are in `TakeCover` go to their place, or crouch where they are; then
/// each member's reload, over whatever his legs do. Runs after the gun's decision and before the
/// reactions, which win over both.
pub(super) fn apply(sq: &mut Squad, sim: &Sim, decisions: &mut [Decision]) {
    let up: Vec<usize> = (0..sq.members.len()).filter(|&k| alive(sim, sq.members[k].slot)).collect();
    if sq.switches.cover {
        for &k in &up {
            if decisions[k].legs != Behaviour::TakeCover {
                continue;
            }
            let feet = sim.players[sq.members[k].slot].player.pos;
            let Some(c) = sq.elite.as_mut().map(|st| &mut st.minds[k].cover) else { return };
            while c.path.first().is_some_and(|p| flat(*p, feet) < REACHED) {
                c.path.remove(0);
            }
            let d = &mut decisions[k];
            match c.path.first() {
                Some(&at) => {
                    d.goal = Some(at);
                    d.short = true;
                    d.stop = false;
                    d.gait = Gait::Run;
                    d.crouch = false;
                }
                None => {
                    d.goal = None;
                    d.stop = true;
                    d.crouch |= c.crouch_here;
                }
            }
        }
    }
    if sq.switches.reload {
        reloads(sq, sim, &up, decisions);
    }
}

/// Gun `i` of what player `p` carries, as the reload rule sees it; the one in the hand from the
/// player's own count
fn gun_state(p: &PlayerState, default_magazine: u32, i: usize) -> GunState {
    let hand = i == p.arms.current;
    match p.arms.held.get(i) {
        Some(h) => {
            let (rounds, reserve) = if hand { (p.ammo, p.reserve) } else { (h.ammo, h.reserve) };
            GunState { rounds, magazine: h.weapon.magazine, spare: reserve > 0, shotgun: h.weapon.reload_class == "shotgun" }
        }
        None => GunState { rounds: p.ammo, magazine: default_magazine, spare: p.reserve > 0, shotgun: false },
    }
}

/// Each member's reload this tick. A reload under way keeps its turn; then the members choose in
/// the squad's order, an empty gun first, and only one may begin a reload while no one else is
/// reloading.
fn reloads(sq: &mut Squad, sim: &Sim, up: &[usize], decisions: &mut [Decision]) {
    let now = sim.time;
    let cover_on = sq.switches.cover;
    let reloading: Vec<usize> = up.iter().copied().filter(|&k| sim.players[sq.members[k].slot].reload_until.is_some()).collect();
    let team_fights = up.iter().any(|&k| decisions[k].target.is_some());
    // Newly begun reloads are called out while the fight is still on (as the rule sees it: a
    // teammate fights, or a threat is known to him); a top-up once it has cooled goes unsaid. The
    // sector the reloader faced is kept either way.
    for &k in up {
        let slot = sq.members[k].slot;
        let now_reloading = reloading.contains(&k);
        let fight_on = now_reloading && (team_fights || !threat_eyes(sq, sim, slot).is_empty());
        let facing = sq.elite.as_ref().map_or((0.0, 0.0), |st| st.minds[k].gunner.facing());
        let eye = sim.eye(slot);
        let Some(c) = sq.elite.as_mut().map(|st| &mut st.minds[k].cover) else { return };
        if now_reloading && !c.reloading {
            let w = horizontal(facing.0);
            c.sector = Some([eye[0] + w[0] * SECTOR_REACH, eye[1], eye[2] + w[2] * SECTOR_REACH]);
            if fight_on {
                let roll = (now * 100.0) as u32;
                sq.said.push(Said { line: Line::Kind(RELOAD_CALL), speaker: slot, roll, then: None, due: 0.0, idle: false });
            }
        }
        if !now_reloading {
            c.sector = None;
        }
        c.reloading = now_reloading;
    }
    let mut busy = !reloading.is_empty();
    let mut order: Vec<usize> = up.iter().copied().filter(|k| !reloading.contains(k)).collect();
    order.sort_by_key(|&k| (sim.players[sq.members[k].slot].ammo > 0, k));
    for k in order {
        let slot = sq.members[k].slot;
        let p = &sim.players[slot];
        if p.equipped_grenade || p.throw.is_some() || sq.scripts.iter().any(|s| s.slot == slot) {
            continue;
        }
        let hand = gun_state(p, sim.magazine, p.arms.current);
        let other = (p.arms.held.len() > 1).then(|| gun_state(p, sim.magazine, (p.arms.current + 1) % p.arms.held.len()));
        let threats = !threat_eyes(sq, sim, slot).is_empty();
        let engaged = decisions[k].target.is_some();
        let Some(c) = sq.elite.as_ref().map(|st| &st.minds[k].cover) else { return };
        let exposed = c.exposure.map_or(engaged, |e| if p.player.crouched { e.crouched > 0 } else { e.standing > 0 });
        let s = ReloadSituation {
            hand,
            other,
            hand_is_primary: p.arms.current == 0,
            engaged,
            fight_on: team_fights || threats,
            exposed,
            in_cover: at_spot(sq, sim, k),
            mate_reloading: busy,
        };
        let mut choice = reload::reload(&s);
        let Some(c) = sq.elite.as_mut().map(|st| &mut st.minds[k].cover) else { return };
        if choice == ReloadChoice::CoverFirst {
            let since = *c.cover_first.get_or_insert(now);
            // With no cover to go to, or none reached in time, he reloads where he stands
            let nowhere = c.spot.is_none() && c.cover_ask.is_none() && !c.crouch_here && now > since;
            if !cover_on || nowhere || now - since >= COVER_FIRST_FOR {
                choice = if busy { ReloadChoice::NotYet } else { ReloadChoice::Now };
            }
        } else {
            c.cover_first = None;
        }
        let d = &mut decisions[k];
        match choice {
            ReloadChoice::Now => {
                d.reload = true;
                busy = true;
            }
            ReloadChoice::Sidearm | ReloadChoice::Primary => d.gun = true,
            ReloadChoice::CoverFirst | ReloadChoice::NotYet => {}
        }
    }
    // A reloader kneels when he is not on the move; the others not fighting face his sector
    let sector = up.iter().find_map(|&k| sq.elite.as_ref().and_then(|st| st.minds[k].cover.sector).map(|p| (k, p)));
    for &k in up {
        let d = &mut decisions[k];
        if reloading.contains(&k) || d.reload {
            if d.stop || d.goal.is_none() {
                d.crouch = true;
            }
        } else if let Some((_, at)) = sector.filter(|(r, _)| *r != k) {
            if d.target.is_none() {
                d.look = Some(at);
            }
        }
    }
}

/// The radio line a member says as he begins a reload while the fight is on: the team's "dry" call
/// from the original's table of radio lines
const RELOAD_CALL: u8 = 44;

#[cfg(test)]
mod tests;
