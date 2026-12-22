//! A member's decision turned into the keys he presses, as a player's hands would: turning,
//! walking by the route to where he goes, crouching, using doors and ladders, and being put
//! somewhere else when he is stuck. As the original bot's actuator does it, but a short move (a
//! step aside) goes straight to its point with no route searched.

use super::super::{Doing, LADDER_FACE, LADDER_PRESS, RETRIES, Route, STUCK_AFTER, STUCK_FAR, STUCK_MOVED, Squad, TURN, alive, flat, relocation, walk_keys};
use super::{Decision, DoorAct};
use crate::net::bot::{angle_between, pitch_of, sub, yaw_of};
use crate::net::tactics::LadderMove;
use crate::sim::characters::Gait;
use crate::sim::{Input, Sim, movement};
use crate::telemetry::AiEvent;

/// Ours: the least time between two presses of use on a door a decision names, seconds, so a
/// press is not taken back by the next
const DOOR_PRESS_EVERY: f32 = 0.5;

/// The keys member `k` (in the squad's order) presses this tick for `d`
pub(super) fn act(sq: &mut Squad, sim: &Sim, k: usize, d: &Decision) -> Input {
    let now = sim.time;
    let ups = sq.members.iter().filter(|m| alive(sim, m.slot)).count().max(1) as u64;
    let my_turn = (sq.ticks + k as u64) % ups == 0;
    let nav = sq.nav.clone();
    // A team that is searching does not open the doors that stand shut or locked: its door entry does
    let barred: Vec<bool> = sq.team.search.as_ref().map(|r| r.shut.clone()).unwrap_or_default();
    let barred_door = |k: usize| sim.doors[k].portal.is_some_and(|p| barred.get(p).copied().unwrap_or(false));
    // A grenade in his hand (taken out, or being wound up), and whether a room step of the team's
    // has him throw one now
    let holds_grenade = {
        let p = &sim.players[sq.members[k].slot];
        p.equipped_grenade && p.throw.is_none()
    };
    let throws_for_step = sq.team.room_step().is_some_and(|r| r.thrower == Some(sq.members[k].slot));
    let snipe_shooter = sq.snipe_shooter(sq.members[k].slot);
    let Some(st) = sq.elite.as_mut() else { return Input::default() };
    let human = st.human;
    let m = &mut sq.members[k];
    let mind = &mut st.minds[k];
    let slot = m.slot;
    let feet = sim.players[slot].player.pos;
    let eye = sim.eye(slot);
    let engaged = d.target.is_some();
    // Under the elite reload the decision presses reload; else the gunner tops up as the original bot's
    let gunner_reloads = !sq.switches.reload;

    // On a ladder it climbs the way it came on (nothing else is done there: the route waits, as
    // the member's gun would, until it is off)
    let on_ladder = sim.players[slot].ladder;
    let mut route = Route::none();
    match d.goal.filter(|_| !d.stop && on_ladder.is_none()) {
        Some(goal) if d.short => route = Route { heading: Some(yaw_of(sub(goal, feet))), look: None, door: None, direct: true, up: false },
        Some(goal) => route = m.route(sim, nav.as_deref(), goal, my_turn, now),
        None => {
            if let (Some(n), Some(_)) = (m.nav.as_mut(), m.pursuit) {
                n.interrupt();
                m.pursuit = None;
            }
        }
    }
    let mut input = Input { run: d.gait == Gait::Run, crouch: d.crouch, ..Input::default() };

    // At the end of a ladder its way climbs: it faces the ladder and presses use
    let mounting = m.nav.as_ref().and_then(|n| n.ladder).filter(|_| on_ladder.is_none());
    if engaged {
        // The gun faces the target: the legs walk under it
        if let Some(heading) = route.heading {
            walk_keys(&mut input, mind.gunner.facing().0, heading);
        }
    } else {
        let facing = mind.gunner.facing();
        let (yaw, pitch) = match (route.heading, route.look) {
            (Some(heading), _) if !(d.strafe && d.look.is_some()) => (heading, 0.0),
            (None, Some(look)) if mounting.is_some() => (yaw_of(sub(look, eye)), 0.0),
            (None, Some(look)) if route.door.is_some() => {
                let to = sub(look, eye);
                (yaw_of(to), pitch_of(to))
            }
            _ => match d.look {
                Some(look) => (yaw_of(sub(look, eye)), pitch_of(sub(look, eye))),
                None => facing,
            },
        };
        mind.gunner.turn(yaw, pitch, TURN);
        if let Some(heading) = route.heading {
            if d.short {
                walk_keys(&mut input, facing.0, heading);
            } else if angle_between(facing.0, heading).abs() < 50.0 {
                input.forward = true;
            }
        }
    }
    // A door on its route it opens as it comes to it (or holds use while picking a locked door)
    let picking = (sim.locked_doors || sim.mission_objects) && sim.is_working(slot);
    if picking {
        if let Some(n) = m.nav.as_mut() {
            n.keep_door_wait(now);
        }
        input.use_key = true;
        (input.forward, input.back, input.left, input.right) = (false, false, false, false);
    } else if let Some(door) = route.door.filter(|&k| !barred_door(k)) {
        let (yaw, pitch) = mind.gunner.facing();
        let f = movement::forward(yaw, pitch);
        if sim.usable_door(eye, [f[0], f[1], -f[2]]) == Some(door) {
            let locked = sim.locked_doors && sim.gadgets.locked.contains(&door) && !sim.gadgets.blown.contains(&door);
            if locked || m.nav.as_mut().is_some_and(|n| n.press_door(door, now)) {
                input.use_key = true;
            }
        }
    }
    // A climbable ledge in the way of its route it climbs with the same use press as a player's,
    // measured the same way (`Sim::ledge_in_front`), as every other member does
    if route.up && route.heading.is_some_and(|heading| angle_between(mind.gunner.facing().0, heading).abs() < LADDER_FACE) && sim.ledge_in_front(slot) {
        input.use_key = true;
    }
    match d.door {
        Some(DoorAct::Use(door)) if !barred_door(door) => {
            let (yaw, pitch) = mind.gunner.facing();
            let f = movement::forward(yaw, pitch);
            if sim.usable_door(eye, [f[0], f[1], -f[2]]) == Some(door) && now - mind.moving.door_press >= DOOR_PRESS_EVERY {
                input.use_key = true;
                mind.moving.door_press = now;
            }
        }
        Some(DoorAct::Aim(door, amount)) if !barred_door(door) => st.door_aims.push((slot, door, amount)),
        _ => {}
    }
    if let Some(LadderMove::Mount { index, busy, .. }) = mounting {
        let to = sim.ladders.get(index).map(|l| yaw_of(sub(l.mid, feet)));
        let facing = to.is_some_and(|yaw| angle_between(mind.gunner.facing().0, yaw).abs() < LADDER_FACE);
        if !busy && facing && now - m.ladder_press >= LADDER_PRESS && sim.ladder_target(slot).is_some_and(|t| t.0 == index) {
            input.use_key = true;
            m.ladder_press = now;
        }
    }
    input.fire = d.fire;
    input.reload = d.reload;
    input.gun = d.gun;
    input.peek_left = d.peek < 0;
    input.peek_right = d.peek > 0;
    // The fire mode it wants: one press a tick until the gun is in it. Under `Sim::fire_select` the mode is the pick for the
    // shot it fires, else the brain's own (auto, else burst, else single), and the key is pressed every second tick, as
    // the key's latch lets go of it between two presses
    if sim.fire_select {
        input.firemode = sim.fire_key_for(slot, d.mode, snipe_shooter);
    } else if let (Some(want), Some(now_in)) = (d.mode, sim.players[slot].arms.mode()) {
        input.firemode = want != now_in;
    }
    if let Some(on) = on_ladder {
        // Up or down, looking where it was; no gun, no sideways, no crouching
        input = Input { run: true, forward: on.going_up, back: !on.going_up, ..Input::default() };
    }
    m.doing = if engaged { Doing::Fighting } else if route.heading.is_some() { Doing::Following } else { Doing::Waiting };
    let (look_yaw, look_pitch) = mind.gunner.facing();
    input.set_look(look_yaw, look_pitch);
    if gunner_reloads {
        mind.gunner.top_up(sim, slot, &mut input);
    }

    // Stuck: it means to move, and has not
    if m.check.0 == f32::NEG_INFINITY {
        m.check = (now, feet);
    }
    let dist = d.goal.map_or(0.0, |g| flat(feet, g));
    if now - m.check.0 >= 1.0 {
        let wants = !d.stop && d.goal.is_some() && on_ladder.is_none() && mounting.is_none();
        if wants && flat(feet, m.check.1) < STUCK_MOVED {
            m.stuck += 1;
        } else {
            m.stuck = 0;
            m.retries = 0;
        }
        m.check = (now, feet);
        if m.stuck == STUCK_AFTER && dist > STUCK_FAR {
            sq.events.push(AiEvent::MemberStuck { t: now, slot, at: feet, secs: m.stuck as f32, put_back: false });
        }
        if m.stuck >= 3 {
            m.no_direct_until = now + 3.0;
        }
        if let (true, Some(p)) = (m.stuck >= STUCK_AFTER && dist > STUCK_FAR, mind.moving.pace) {
            m.retries += 1;
            if let Some(n) = m.nav.as_mut() {
                n.interrupt();
            }
            m.pursuit = None;
            m.path_wait = 0.0;
            if m.retries > RETRIES {
                if let Some(spot) = relocation(sim, nav.as_deref(), human, &p, slot) {
                    sq.events.push(AiEvent::MemberStuck { t: now, slot, at: feet, secs: m.stuck as f32, put_back: true });
                    st.moves.push((slot, spot));
                    m.check = (now, spot);
                    m.stuck = 0;
                    m.retries = 0;
                }
            }
        }
    }
    // Throwing a grenade for a step of the team's, it does nothing else
    if let Some(sc) = sq.scripts.iter().find(|sc| sc.slot == slot) {
        mind.gunner.face_now(sc.yaw, sc.pitch);
        input = Input { run: true, grenade: sc.grenade, fire: sc.fire, gun: sc.gun, use_key: sc.use_key, ..Input::default() };
        input.set_look(sc.yaw, sc.pitch);
    } else if holds_grenade && !throws_for_step {
        // A member throws a grenade only for a step of the team's. One left in his hand when the
        // step ended without its throw (called off, given up, or cut short by an order) is put
        // away, so that the trigger he pulls at a target fires the gun, not the grenade.
        input.gun = true;
        input.fire = false;
    }
    // The last look before a round: none goes while a friend or a hostage is near the way the
    // gun faces now, as wide as its spread, and a burst under way is cut short. It belongs to our
    // own firing (the `fire` and `shooter` parts): with both off he fires as the original bot does.
    let bursting = sim.players[slot].arms.burst > 0;
    let ours = sq.switches.fire || sq.switches.shooter;
    if ours && (input.fire || bursting) && super::muzzle::round_endangers(sim, slot, &input) {
        input.fire = false;
        input.firemode |= bursting;
    }
    // Par+: the rainbow_ai setting. When the keys crouch or stand him up this tick, his fire rules (looked from the eye of the
    // stance he had) are looked over from the eye of the new stance, and a round that would meet a face before what he
    // aims at is held. It belongs to our own firing, as the last look does.
    if ours && input.fire && super::muzzle::stance_hides(sim, slot, input.crouch, d.target.map(|t| t.1).or(d.look)) {
        input.fire = false;
    }
    // The member's own gunner faces as the brain's does, for whoever reads where it looks
    let (yaw, pitch) = mind.gunner.facing();
    m.gunner.face_now(yaw, pitch);
    input
}
