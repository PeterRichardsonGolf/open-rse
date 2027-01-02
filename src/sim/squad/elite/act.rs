//! A member's decision turned into the keys he presses, as a player's hands would: turning,
//! walking by the route to where he goes, crouching, using doors and ladders, and being put
//! somewhere else when he is stuck. As the original bot's actuator does it, but a short move (a
//! step aside) goes straight to its point with no route searched.

use super::super::{Doing, LADDER_FACE, LADDER_PRESS, Order, RETRIES, Route, STUCK_AFTER, STUCK_FAR, STUCK_MOVED, Squad, TURN, alive, dist3, flat, relocation, seen_by, walk_keys};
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
/// What the log keeps of a member's shooting from one tick to the next
#[derive(Clone, Copy, Default)]
pub(super) struct ShotLog {
    ammo: u32,
    path: &'static str,
    range: f32,
    spread: f32,
    head_only: bool,
    stopped: bool,
}

/// The keys of a man who leans left (under 0) or right (over 0) round a frame, or not at all. He stands while he leans,
/// so he presses no sidestep: one pressed with a peek key down would count as a peek key itself and hold him in
/// the lean after it is over (`Sim::peek_rules`). A man who may walk as he leans (`Sim::lean_move`), and any man
/// without those rules, keeps his sidestep
fn lean_keys(input: &mut Input, peek: i8, sim: &Sim) {
    input.peek_left = peek < 0;
    input.peek_right = peek > 0;
    if peek != 0 && sim.peek_rules && !sim.lean_move {
        (input.left, input.right) = (false, false);
    }
}

pub(super) fn act(sq: &mut Squad, sim: &Sim, k: usize, d: &Decision) -> Input {
    let now = sim.time;
    let ups = sq.members.iter().filter(|m| alive(sim, m.slot)).count().max(1) as u64;
    let my_turn = (sq.ticks + k as u64) % ups == 0;
    let nav = sq.nav.clone();
    // A team that is searching does not open the doors that stand shut or locked: its door entry does
    let barred: Vec<bool> = sq.team.search.as_ref().map(|r| r.shut.clone()).unwrap_or_default();
    let barred_door = |k: usize| sim.doors[k].portal.is_some_and(|p| barred.get(p).copied().unwrap_or(false));
    // par+: rainbow_ai
    // The door of the entry the search handed over is that entry's to open (`searchentry`)
    let entry_door = sq.elite.as_ref().filter(|_| sq.switches.searchentry).and_then(|st| st.team.entry.running.as_ref()).and_then(|e| e.door);
    // A grenade in his hand (taken out, or being wound up), and whether a room step of the team's
    // has him throw one now
    let holds_grenade = {
        let p = &sim.players[sq.members[k].slot];
        p.equipped_grenade && p.throw.is_none()
    };
    let throws_for_step = sq.team.room_step().is_some_and(|r| r.thrower == Some(sq.members[k].slot));
    let snipe_shooter = sq.snipe_shooter(sq.members[k].slot);
    // The leader of a plan leg whose way is clear walks straight at the leg's point
    let straight = sq.go_straight.filter(|_| sq.members.iter().position(|m| alive(sim, m.slot)) == Some(k));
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
        Some(goal) if d.short => route = Route { heading: Some(yaw_of(sub(goal, feet))), look: None, door: None, direct: true, up: false, climb: false },
        Some(goal) => {
            let to_point = mind.moving.pace.as_ref().is_some_and(|p| p.point && p.at == goal);
            route = match straight.filter(|_| to_point && now >= m.no_direct_until) {
                Some(up) => m.straight_at(sim, goal, up),
                None => m.route(sim, nav.as_deref(), goal, my_turn, now),
            };
            if let (None, Some(map)) = (route.heading, nav.as_deref()) {
                route.heading = m.back_onto_grid(sim, map, now);
                route.direct |= route.heading.is_some();
            }
        }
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
    // par+: rainbow_ai
    // A look for a man of ours who was hit, not while his way works a door, a ladder or a ledge
    let glance = d.glance.filter(|_| !engaged && route.door.is_none() && mounting.is_none() && !route.up && on_ladder.is_none());
    if engaged {
        // The gun faces the target: the legs walk under it
        if let Some(heading) = route.heading {
            walk_keys(&mut input, mind.gunner.facing().0, heading);
        }
    } else if let Some(look) = glance {
        // The legs walk under the look, as under a target; the keys are for the way the body faces
        // once it has turned. Walking, he turns to the way nearest the look from which the eight
        // ways of his keys hold his route exactly
        let wanted = yaw_of(sub(look, eye));
        let wanted = route.heading.map_or(wanted, |heading| heading - (angle_between(wanted, heading) / 45.0).round() * 45.0);
        mind.gunner.turn(wanted, pitch_of(sub(look, eye)), TURN);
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
    let picking = (sim.locked_doors || sim.mission_objects) && sim.is_working(slot) && !engaged;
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
            if if locked { !engaged } else { m.nav.as_mut().is_some_and(|n| n.press_door(door, now)) } {
                input.use_key = true;
            }
        }
    }
    // A climbable ledge in the way of its route it climbs with the same use press as a player's,
    // where the level's file has its strip (`Sim::ai_presses_climb`), as every other member does
    if route.up && route.heading.is_some_and(|heading| angle_between(mind.gunner.facing().0, heading).abs() < LADDER_FACE) && sim.ai_presses_climb(slot) {
        input.use_key = true;
    }
    match d.door {
        Some(DoorAct::Use(door)) if !barred_door(door) && !(engaged && sim.locked_doors && sim.gadgets.locked.contains(&door)) => {
            let (yaw, pitch) = mind.gunner.facing();
            let f = movement::forward(yaw, pitch);
            if sim.usable_door(eye, [f[0], f[1], -f[2]]) == Some(door) && now - mind.moving.door_press >= DOOR_PRESS_EVERY {
                input.use_key = true;
                mind.moving.door_press = now;
            }
        }
        Some(DoorAct::Aim(door, amount)) if !barred_door(door) || entry_door == Some(door) => st.door_aims.push((slot, door, amount)),
        _ => {}
    }
    if let Some(LadderMove::Mount { index, busy, .. }) = mounting {
        let to = sim.ladders.get(index).map(|l| yaw_of(sub(l.mid, feet)));
        let facing = to.is_some_and(|yaw| angle_between(mind.gunner.facing().0, yaw).abs() < LADDER_FACE);
        if !busy && facing && (now - m.ladder_press >= LADDER_PRESS || sim.ladder_motions && !sim.players[slot].was_use) && sim.ladder_target(slot).is_some_and(|t| t.0 == index) {
            input.use_key = true;
            m.ladder_press = now;
        }
    }
    input.fire = d.fire;
    input.reload = d.reload;
    input.gun = d.gun;
    lean_keys(&mut input, d.peek, sim);
    // The fire mode it wants: one press a tick until the gun is in it. Under `Sim::fire_select` the mode is the pick for the
    // shot it fires, else the brain's own (auto, else burst, else single), and the key is pressed every second tick, as
    // the key's latch lets go of it between two presses
    if sim.fire_select {
        input.firemode = sim.fire_key_for(slot, d.mode, snipe_shooter);
        // The key is read only with the trigger up
        input.fire &= !input.firemode;
    } else if let (Some(want), Some(now_in)) = (d.mode, sim.players[slot].arms.mode()) {
        input.firemode = want != now_in;
    }
    if let Some(LadderMove::Mount { index, up, .. }) = mounting {
        super::super::press_on_to_the_ladder(sim, slot, index, up, mind.gunner.facing().0, &mut input);
    }
    if let Some(on) = on_ladder {
        // Up or down, facing the ladder from the moment he gets on, at the top as at the foot, as in the original; no gun, no sideways, no crouching
        if let Some(l) = sim.ladders.get(on.index) {
            mind.gunner.face_now(crate::ladder::face_yaw(l.out), 0.0);
        }
        // Under `ladder_motions` a team on hold leaves its man where he is on it
        let goes = !(sim.ladder_motions && sq.order == Order::Hold);
        input = Input { run: true, forward: on.going_up && goes, back: !on.going_up && goes, ..Input::default() };
        if super::super::gives_the_ladder_up(sim, slot, &mut m.no_room_since, now, &mut input)
            && let Some(nav) = m.nav.as_mut()
        {
            nav.abandon(sim, now);
        }
    } else {
        m.no_room_since = None;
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
            // While a doorway is kept off a man may stand for it: he is not put back, which could put him past it
            if !m.keep_off.is_empty() {
                m.retries = 0;
            }
            // Under `Sim::safe_put_back` not while the player sees him go: asked again the next second
            if m.retries > RETRIES && !(sim.safe_put_back && seen_by(sim, sq.viewer, feet)) {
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
        let walk = input;
        input = Input { run: true, grenade: sc.grenade, fire: sc.fire, gun: sc.gun, use_key: sc.use_key, peek_left: sc.lean < 0, peek_right: sc.lean > 0, back: sc.back, forward: sc.ahead, crouch: sc.as_he_is && sim.players[slot].player.crouched, ..Input::default() };
        // Walking back off a leaf he keeps the run and the crouch of his own walk
        if sc.keep_pace {
            (input.run, input.crouch) = (walk.run, walk.crouch);
        }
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
    // Only for a gun in hand: a trigger let go throws a grenade that is wound up, at the friend in the way
    let ours = (sq.switches.fire || sq.switches.shooter) && !sim.players[slot].equipped_grenade;
    // The rounds left of a burst are not sent into a wall that has come between
    if ours && (input.fire || bursting) && (super::muzzle::round_endangers(sim, slot, &input) || bursting && mind.engage.walled(sim, slot)) {
        input.fire = false;
        input.firemode |= bursting;
    }
    // Par+: the rainbow_ai setting. When the keys crouch or stand him up this tick, his fire rules (looked from the eye of the
    // stance he had) are looked over from the eye of the new stance, and a round that would meet a face before what he
    // aims at is held. It belongs to our own firing, as the last look does.
    if ours && input.fire && super::muzzle::stance_hides(sim, slot, input.crouch, d.target.map(|t| t.1).or(d.look)) {
        input.fire = false;
    }
    // A whole pane of glass met on his way he shoots out the way he faces, as the original's man does, but never at a friend:
    // with one behind it he goes on with his way
    let scripted = sq.scripts.iter().any(|sc| sc.slot == slot);
    if !engaged && !scripted && on_ladder.is_none() && route.heading.is_some() && super::super::pane_in_the_way(sim, slot) {
        let shot = Input { fire: true, use_key: false, forward: false, back: false, left: false, right: false, ..input };
        if !super::muzzle::round_endangers(sim, slot, &shot) {
            input = shot;
        }
    }
    // par+: rainbow_ai
    // No shot before a player is ready (`holdstart`)
    if sq.holds_fire && sq.switches.holdstart && !scripted {
        input.fire = false;
    }
    // For the log: the rounds gone since the last tick, under what the trigger was last pulled for, and what it is pulled for
    // now (a burst goes on after the trigger is let go)
    let ammo = sim.players[slot].ammo;
    let shots = &mut mind.shots;
    if ammo < shots.ammo {
        sq.events.push(AiEvent::Rounds { t: now, slot, rounds: shots.ammo - ammo, path: shots.path, range: shots.range, spread: shots.spread, head_only: shots.head_only, stopped: shots.stopped });
    }
    shots.ammo = ammo;
    if input.fire {
        let eye = sim.eye(slot);
        let range = d.target.map(|t| t.1).or(d.look).map_or(0.0, |p| dist3(p, eye));
        // A team's step and a pane on the way pull the trigger themselves
        let path = if scripted || !d.fire { "other" } else { d.path };
        (shots.path, shots.range, shots.spread, shots.head_only, shots.stopped) = (path, range, sim.players[slot].aim.angle * range, d.head_only, d.stop);
    }
    // The member's own gunner faces as the brain's does, for whoever reads where it looks
    let (yaw, pitch) = mind.gunner.facing();
    m.gunner.face_now(yaw, pitch);
    input
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::{HUMAN, level, map_file, run, stand};
    use super::super::super::AiEvent;
    use super::super::super::{LevelWay, Navigation, Order, RainbowAi, Squad, flat};
    use super::super::Switches;
    use crate::collision::Player;
    use crate::net::bot::sub;
    use crate::sim::{Input, Sim, TICK};

    /// `name` with the walking rules a game plays by, one elite man at `at` sent to `goal`, the player left at the level's
    /// first spawn; none if the data is not here
    fn sent_from(name: &str, at: [f32; 3], goal: [f32; 3]) -> Option<(Sim, Squad)> {
        sent_on(name, at, goal, |sim, file| Navigation::for_map(sim, file, None))
    }

    /// As `sent_from`, over the walk grid `grid` makes
    fn sent_on(name: &str, at: [f32; 3], goal: [f32; 3], grid: impl FnOnce(&Sim, &str) -> Navigation) -> Option<(Sim, Squad)> {
        let (mut sim, spawns) = level(name)?;
        sim.npcs.retain(|n| n.mind.is_none());
        let file = map_file(name);
        let path = std::path::Path::new(&file);
        let read = crate::map::read(path).unwrap();
        sim.sht = Some(crate::sht::read_with_planes(path, &read).unwrap());
        (sim.wall_strips, sim.squeeze_out, sim.floor_bound, sim.human_collision, sim.player_bodies) = (true, true, true, true, true);
        let mut squad = Squad::new(Some(grid(&sim, &file)));
        assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 1).len(), 1);
        squad.set_ai(RainbowAi::Elite, 1);
        squad.set_switches(Switches { entries: false, watch: false, ..Switches::default() });
        run(&mut sim, &mut squad, 0.1, stand, |_, _| {});
        let slot = squad.members()[0].slot;
        // On his feet from the first tick, as a man who walked there: one in the air is pushed out by the faces
        sim.players[slot].player = Player { on_ground: true, ..Player::new(at) };
        squad.elite = None;
        squad.send_to(&sim, HUMAN, goal);
        // As a man stuck a moment is: he keeps to the route, with the straight way not asked
        squad.members[0].no_direct_until = f32::MAX;
        Some((sim, squad))
    }

    #[test]
    fn an_elite_man_the_walk_grid_cannot_take_on_where_he_stands_is_walked_back_onto_it() {
        // cl07: feet against a wall, nearer than the grid's places keep, where six men of one hunt stood until the jump
        let at = [33568.5, 32867.0, 32551.5];
        let Some((mut sim, mut squad)) = sent_from("cl07", at, [33666.0, 32767.0, 33238.0]) else { return };
        let slot = squad.members()[0].slot;
        let attached = |sim: &Sim, squad: &Squad| {
            let feet = sim.players[slot].player.pos;
            squad.nav.as_ref().unwrap().grid.attached(&sim.world, feet, &sim.standing_rooms(feet, None).0)
        };
        assert!(!attached(&sim, &squad), "the grid takes him on where he stands");
        let nav = squad.nav.clone().unwrap();
        squad.members[0].lost = true;
        for k in 0..60 {
            let Some(heading) = squad.members[0].back_onto_grid(&sim, &nav, k as f32 * TICK) else { break };
            let mut inputs = vec![Input::default(); sim.players.len()];
            inputs[slot].forward = true;
            inputs[slot].set_look(heading, 0.0);
            sim.tick(&inputs, TICK);
        }
        assert!(attached(&sim, &squad), "still off the grid at {:?}", sim.players[slot].player.pos);
        assert_eq!(squad.members[0].back_onto_grid(&sim, &nav, 2.0), None, "on the grid he is left to his route");
    }

    /// rm15: a two-man elite team searching, the second held where he starts by nothing but the shut door ahead of him
    /// (the doorway of hunts where men stood pressed against the leaf), its leader held beyond it; none without the data
    fn either_side_of_a_shut_door() -> Option<(Sim, Squad)> {
        let (mut sim, spawns) = level("rm15")?;
        sim.npcs.retain(|n| n.mind.is_none());
        let file = map_file("rm15");
        let path = std::path::Path::new(&file);
        let read = crate::map::read(path).unwrap();
        sim.sht = Some(crate::sht::read_with_planes(path, &read).unwrap());
        (sim.wall_strips, sim.squeeze_out, sim.floor_bound, sim.human_collision, sim.player_bodies) = (true, true, true, true, true);
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, &file, None)));
        assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 2).len(), 2);
        squad.set_ai(RainbowAi::Elite, 1);
        squad.set_switches(Switches { entries: false, watch: false, ..Switches::default() });
        run(&mut sim, &mut squad, 0.1, stand, |_, _| {});
        sim.team_search = true;
        let said = squad.start_search(&sim, false);
        // Shut as the level has it, whatever the team did on its first ticks
        (sim.door_states[20].open, sim.door_states[20].opening) = (0.0, false);
        Some((sim, squad))
    }

    // The squad's way is smoothed a part at a time: it must not make straight again what its grid goes round
    #[test]
    fn an_elite_mans_way_is_not_made_straight_past_a_strips_end() {
        // rm05: a strip ends just west of here, and the line from here to the second place south passes its end
        let at = [38580.0, 32067.0, 32138.0];
        let Some((mut sim, mut squad)) = sent_on("rm05", at, [37660.0, 32317.0, 34871.0], |sim, file| Navigation::for_squad(sim, file, Some(at))) else { return };
        let slot = squad.members()[0].slot;
        run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
        let got = sim.players[slot].player.pos;
        assert!(flat(got, at) > 400.0, "held at the strip: {got:?}");
    }

    #[test]
    fn an_elite_man_the_player_is_looking_at_is_not_put_elsewhere() {
        // rm05: southward from here a wall strip stops him, and the grid's way goes south
        let at = [38580.0, 32067.0, 32138.0];
        let Some((mut sim, mut squad)) = sent_from("rm05", at, [37660.0, 32317.0, 34871.0]) else { return };
        sim.safe_put_back = true;
        sim.players[HUMAN].player = Player { on_ground: true, ..Player::new([38540.0, 32067.0, 32330.0]) };
        let looks = |yaw: f32| {
            move |_: &Sim| {
                let mut input = Input::default();
                input.set_look(yaw, 0.0);
                input
            }
        };
        run(&mut sim, &mut squad, 20.0, looks(180.0), |_, _| {});
        assert_eq!(squad.relocated, 0, "put elsewhere in front of the player");
        run(&mut sim, &mut squad, 10.0, looks(0.0), |_, _| {});
        assert!(squad.relocated > 0, "and still stuck once the player looks away");
    }

    #[test]
    fn a_searching_leader_brought_to_a_shut_door_by_the_levels_way_brings_the_entry() {
        let Some((mut sim, mut squad)) = either_side_of_a_shut_door() else { return };
        let (first, second) = (squad.members()[0].slot, squad.members()[1].slot);
        sim.players[first].player = Player { on_ground: true, ..Player::new([27446.0, 28767.0, 33936.0]) };
        sim.players[second].player = Player { on_ground: true, ..Player::new([27446.0, 28767.0, 33700.0]) };
        for _ in 0..(10.0 / TICK) as usize {
            // As where the grid has no way: the level's own file leads him, straight through the door
            if let Order::Go { point, .. } = squad.order {
                if crate::door::counts_shut(&sim.door_states[20]) {
                    // and the navigator, with no way of its own, waits at no door
                    if let Some(n) = squad.members[0].nav.as_mut() {
                        n.interrupt();
                    }
                    squad.members[0].way = Some(LevelWay { points: [[27447.0, 28767.0, 34027.0], [27540.0, 28767.0, 34740.0]].into(), goal: point, until: sim.time + 20.0 });
                }
            }
            let input = stand(&mut sim);
            squad.tick(&mut sim, HUMAN, input);
        }
        let said: Vec<String> = squad.events.iter().filter_map(|e| match e { AiEvent::Team { what, detail, .. } if *what == "entry" || *what == "barred" => Some(format!("{what} {detail}")), _ => None }).collect();
        assert!(said.iter().any(|d| d.contains("503_doorexttallswhingeknob02")), "no entry by that door: {said:?}");
    }
}

#[cfg(test)]
mod lean_tests {
    use super::*;

    // Steering sideways through a lean and after it: once the lean is over he comes out of it and walks. With the
    // sidestep pressed as well he would be held in it
    #[test]
    fn a_man_who_steers_sideways_as_he_leans_comes_out_of_the_lean() {
        let left_leaning = |guarded: bool| {
            let mut sim = crate::sim::tests::demo();
            sim.peek_rules = true;
            // A man who may walk as he leans keeps his sidestep
            let mut walking = crate::sim::tests::demo();
            (walking.peek_rules, walking.lean_move) = (true, true);
            for tick in 0..120 {
                let peek = if tick < 60 { -1 } else { 0 };
                let mut input = Input { left: tick > 0, ..Input::default() };
                lean_keys(&mut input, peek, if guarded { &sim } else { &walking });
                sim.tick(&[input], crate::sim::TICK);
                if tick == 59 {
                    assert!(sim.players[0].peek.is_some(), "he leans");
                }
            }
            sim.players[0].peek.is_some()
        };
        assert!(left_leaning(false), "both keys hold him");
        assert!(!left_leaning(true), "he is out of it again");
    }

    // Without the peek rules a sidestep is no peek key, and a man who leans presses it as he did
    #[test]
    fn without_the_peek_rules_a_leaning_man_keeps_his_sidestep() {
        let mut sim = crate::sim::tests::demo();
        let mut input = Input { left: true, ..Input::default() };
        lean_keys(&mut input, -1, &sim);
        assert!(input.left && input.peek_left);
        sim.peek_rules = true;
        lean_keys(&mut input, -1, &sim);
        assert!(!input.left && input.peek_left);
    }
}
