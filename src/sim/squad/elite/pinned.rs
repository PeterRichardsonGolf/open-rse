//! A team held on its plan by fire from afar (ours): the glue of `sim::brain::pinned` to the game.
//! par+: rainbow_ai

use super::super::{Order, Squad, alive};
use super::{Decision, farstop};
use super::shooter::ORIGIN_HOLD;
use crate::sim::Sim;
use crate::sim::brain::pinned;
use crate::plan::RoeSpeed;
use crate::sim::brain::utility::Behaviour;
use crate::telemetry::AiEvent;

type V3 = [f32; 3];

/// What each member keeps of the fire on him
#[derive(Default)]
pub(in crate::sim::squad) struct PinState {
    /// When a terrorist's round last came near him
    pub(super) near: Option<f32>,
    /// When a shot from afar was last at him
    pub at: Option<f32>,
    /// Where the last shot at him left its gun, from any distance
    pub from: Option<V3>,
    /// When a shot from a man he does not see last passed him or hit him, in the open
    pub unseen_at: Option<f32>,
    /// Whether he holds this tick
    pub held: bool,
    /// His way out of a far terrorist's line (`farstop`)
    pub away: farstop::Away,
    /// Whether he was on his feet when the team last decided, so that one felled since still counts
    pub up: bool,
}

/// What the team keeps of the fire on any of its men
#[derive(Default)]
pub(in crate::sim::squad) struct TeamPin {
    hold: pinned::Hold,
    /// Its stops for far terrorists, which count against the same hold
    pub far: farstop::Watch,
    /// When a shot from afar was last at one of them, and where it left its gun
    pub fire: Option<(f32, V3)>,
}

/// Before the members score what to do: who holds where he is for the fire on the team. Only on a
/// leg of the plan (`Squad::plan_leg_under_way`), with no throw, breach or entry under way for him.
/// Fire from afar at any man, one it felled too, holds the man shot at and every other who has no
/// one to fight
pub(super) fn step(sq: &mut Squad, sim: &Sim) {
    let now = sim.time;
    let leg = sq.plan_leg_under_way(sim);
    let busy: Vec<usize> = sq.spots.iter().map(|s| s.slot).chain(sq.scripts.iter().map(|s| s.slot)).collect();
    let towing = towing(sq, sim);
    let leg = leg && !towing && sq.elite.as_ref().is_some_and(|st| st.team.entry.running.is_none());
    let far = farstop::watch(sq, sim, leg);
    let Some(st) = sq.elite.as_mut() else { return };
    let live = leg && pinned::under_fire(st.pin.fire.map(|f| f.0), now, ORIGIN_HOLD);
    let holds = st.pin.hold.step(live || far.is_some(), now);
    let far = farstop::settle(sq, sim, far, holds);
    let Some(st) = sq.elite.as_mut() else { return };
    for (m, mind) in sq.members.iter().zip(&mut st.minds) {
        mind.pinned.up = alive(sim, m.slot);
        let own = pinned::under_fire(mind.pinned.at, now, ORIGIN_HOLD);
        // (a far stop holds the man fighting a far terrorist too: he has nobody to fight nearer)
        let free = |npc: usize| far.is_some_and(|f| f.npc == npc) || far.is_some() && mind.sense.far_target == Some(npc);
        let held = holds && mind.pinned.up && !busy.contains(&m.slot) && (own || m.target.is_none_or(|t| free(t.npc)));
        if held {
            sq.team.note_held(now);
        }
        if held != mind.pinned.held {
            mind.pinned.held = held;
            sq.events.push(AiEvent::Behaviour { t: now, slot: m.slot, what: if held { "pinned" } else { "unpinned" } });
        }
    }
    farstop::leave(sq, sim);
}

/// Whether a hostage follows the team: a team with one goes on, rather than leave him standing
/// where the fire comes
fn towing(sq: &Squad, sim: &Sim) -> bool {
    let members: Vec<usize> = sq.members.iter().map(|m| m.slot).collect();
    !sim.hostages_following(sq.team.number, &members).is_empty()
}

/// Over the members' decisions, after the others: a held man is still and crouched and fires from
/// there. His way out of a line of fire or from a grenade, his step aside from a friend, his walk to
/// cover and the one move toward a shooter go before the hold. For `HOLD_CAP` after the last shot from afar a man on a leg of the
/// plan who is not held still goes crouched, unless he runs from a grenade, his team goes at Blitz (the
/// plan's speed is not changed) or a hostage follows it
pub(super) fn apply(sq: &mut Squad, sim: &Sim, decisions: &mut [Decision]) {
    let grenade: Vec<bool> = (0..sq.members.len()).map(|k| super::react::from_grenade(sq, k)).collect();
    let leg = sq.plan_leg_under_way(sim);
    let Some(st) = sq.elite.as_ref() else { return };
    let fire = st.pin.fire;
    let at_far = farstop::look(sq, sim);
    let low = leg && sq.team.speed != RoeSpeed::Blitz && !towing(sq, sim) && pinned::under_fire(fire.map(|f| f.0), sim.time, pinned::HOLD_CAP);
    for (k, mind) in st.minds.iter().enumerate() {
        let d = &mut decisions[k];
        // (a reaction or a cover with nowhere to walk to is no move)
        let walking = matches!(d.legs, Behaviour::Evade | Behaviour::TakeCover) && d.goal.is_some() && !d.stop;
        let moving = walking || mind.shooter.closing() || d.aside;
        if low && !grenade[k] {
            d.crouch = true;
        }
        // (nor a man on his way out of a doorway, to a spot of its stack)
        if !mind.pinned.held || grenade[k] || sq.order == Order::Hold || mind.moving.guard.is_some() {
            continue;
        }
        if !d.aside && farstop::walk(&mind.pinned.away, d) {
            continue;
        }
        if moving {
            continue;
        }
        if !(d.stop && d.crouch) {
            (d.stop, d.crouch, d.goal) = (true, true, None);
        }
        if d.target.is_none() && !d.fire {
            d.look = mind.pinned.from.filter(|_| pinned::under_fire(mind.pinned.at, sim.time, ORIGIN_HOLD)).or(at_far).or(fire.map(|f| f.1));
        }
    }
}
