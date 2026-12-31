//! A grenade at a spot, the plan's own throw with no doorway

use super::*;

/// Where the throwing team waits, and the spot: open floor of the box room, four metres on
const AT: V3 = [-300.0, 0.0, -100.0];
const SPOT: V3 = [-300.0, 0.0, 300.0];

fn throw(kind: Grenade, spot: V3) -> Step {
    Extra::Throw { grenade: kind, at: AT, spot }.step()
}

/// Team 1 of `n` walking to the point, throwing at `spot`, then walking on; no one carries anything yet
fn thrower_team(n: usize, kind: Grenade, spot: V3) -> (Sim, Squad) {
    let (mut sim, squad) = two_teams(0, n, (-300.0, -200.0), &[mv(AT[0], AT[2]), throw(kind, spot), mv(300.0, -200.0)]);
    for m in &squad.others[0].members {
        sim.players[m.slot].grenades_left = 0;
        sim.equip(m.slot, &[]);
    }
    (sim, squad)
}

fn give(sim: &mut Sim, squad: &Squad, k: usize, def: GrenadeDef) -> usize {
    let slot = squad.others[0].members[k].slot;
    carry(sim, slot, def, 2);
    slot
}

/// (when, where) of each burst
fn bursts(sim: &mut Sim, squad: &mut Squad, seconds: f32) -> Vec<(f32, V3)> {
    let mut out = Vec::new();
    for _ in 0..(seconds / TICK).round() as usize {
        let input = stand(sim);
        for e in squad.tick(sim, HUMAN, input) {
            if let Event::Flash { point, .. } | Event::Blast { point, .. } = e {
                out.push((sim.time, point));
            }
        }
    }
    out
}

fn walked_on(sim: &Sim, squad: &Squad) -> bool {
    flat(lead(sim, &squad.others[0]), [300.0, 0.0, -200.0]) < 150.0
}

fn skipped(squad: &Squad) -> Vec<String> {
    detail_of(squad, "skipped")
}

#[test]
fn a_flashbang_at_a_spot_is_thrown_from_the_point_and_the_team_goes_on_after_it_goes_off() {
    let (mut sim, mut squad) = thrower_team(2, Grenade::Flashbang, SPOT);
    let slot = give(&mut sim, &squad, 1, GrenadeDef::flashbang());
    let went = bursts(&mut sim, &mut squad, 4.0);
    assert!(!walked_on(&sim, &squad));
    let went: Vec<_> = went.into_iter().chain(bursts(&mut sim, &mut squad, 20.0)).collect();
    assert_eq!(went.len(), 1, "{went:?} {:?}", skipped(&squad));
    assert!(flat(went[0].1, SPOT) <= 150.0, "went off at {:?}", went[0].1);
    assert_eq!(sim.players[slot].grenades_left, 1, "the man who carries them threw one");
    assert!(!sim.players[slot].equipped_grenade, "and put the gun back");
    assert!(walked_on(&sim, &squad), "{:?}", told(&squad));
    let done = squad.events.iter().find_map(|e| match e { AiEvent::Team { t, step, what, .. } if step == "ThrowAt" && *what == "done" => Some(*t), _ => None });
    assert!(done.is_some_and(|t| t >= went[0].0), "the next step follows the burst: {done:?} {went:?}");
    assert!(detail_of(&squad, "info").iter().any(|d| d.contains("threw a flashbang at the spot")), "{:?}", detail_of(&squad, "info"));
}

#[test]
fn the_players_own_team_and_a_watched_team_throw_the_same_way() {
    for watched in [false, true] {
        let (mut sim, mut squad) = room(2);
        let at = sim.players[HUMAN].player.pos;
        let spot = [at[0], at[1], at[2] + 400.0];
        for m in &squad.members {
            sim.players[m.slot].grenades_left = 0;
            carry(&mut sim, m.slot, GrenadeDef::flashbang(), 1);
        }
        squad.set_plan(0, &[Step::MoveTo { at, flag: 0 }, Extra::Throw { grenade: Grenade::Flashbang, at, spot }.step()], !watched);
        if watched {
            assert!(squad.observe(&mut sim, HUMAN).is_some());
        }
        let went = bursts(&mut sim, &mut squad, 20.0);
        assert_eq!(went.len(), 1, "watched {watched}: {went:?} {:?}", told(&squad));
        assert!(flat(went[0].1, spot) <= 150.0, "watched {watched}: {:?}", went[0].1);
    }
}

#[test]
fn a_frag_that_would_hurt_a_man_of_rainbow_is_held_and_then_given_up() {
    // The player stands at the spot
    let (mut sim, mut squad) = thrower_team(1, Grenade::FragGrenade, SPOT);
    sim.god = false;
    give(&mut sim, &squad, 0, GrenadeDef::frag());
    sim.players[HUMAN].player.pos = SPOT;
    assert!(bursts(&mut sim, &mut squad, 6.0).is_empty());
    assert!(skipped(&squad).is_empty(), "it waits for him to move first");
    assert!(bursts(&mut sim, &mut squad, 20.0).is_empty());
    assert!(skipped(&squad).iter().any(|d| d.contains("would hurt slot 0")), "{:?}", told(&squad));
    assert!(walked_on(&sim, &squad));
}

#[test]
fn a_frag_held_for_a_man_is_thrown_once_it_would_hurt_no_one() {
    let (mut sim, mut squad) = thrower_team(1, Grenade::FragGrenade, [-300.0, 0.0, 400.0]);
    sim.god = false;
    give(&mut sim, &squad, 0, GrenadeDef::frag());
    sim.players[HUMAN].player.pos = [-300.0, 0.0, 400.0];
    assert!(bursts(&mut sim, &mut squad, 5.0).is_empty());
    // He steps aside, and nothing hurts him any more
    sim.god = true;
    sim.players[HUMAN].player.pos = [300.0, 0.0, -300.0];
    assert_eq!(bursts(&mut sim, &mut squad, 12.0).len(), 1, "{:?}", skipped(&squad));
}

#[test]
fn a_frag_is_not_thrown_on_a_hostage_the_team_can_see() {
    let (mut sim, mut squad) = thrower_team(1, Grenade::FragGrenade, SPOT);
    give(&mut sim, &squad, 0, GrenadeDef::frag());
    let first = sim.npcs.len();
    sim.npcs.push(terrorist_at([20000.0, 32767.0, 20000.0]));
    sim.npcs.push(crate::sim::Npc { pos: SPOT, floor: SPOT[1], name: "Hostage1".into(), ..crate::sim::Npc::default() });
    let mut roles = vec![crate::sim::rules::Role::Corpse; first];
    roles.extend([crate::sim::rules::Role::Terrorist, crate::sim::rules::Role::Hostage]);
    sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::Classic, crate::objectives::VicCond::parse(crate::objectives::KILL_ALL), roles, None));
    assert!(bursts(&mut sim, &mut squad, 25.0).is_empty());
    assert!(skipped(&squad).iter().any(|d| d.contains("hostage")), "{:?}", told(&squad));
    assert!(walked_on(&sim, &squad));
}

#[test]
fn a_throw_at_a_spot_with_no_one_to_carry_it_is_given_up_and_the_plan_goes_on() {
    let (mut sim, mut squad) = thrower_team(2, Grenade::Flashbang, SPOT);
    assert!(bursts(&mut sim, &mut squad, 30.0).is_empty());
    assert!(skipped(&squad).iter().any(|d| d.contains("no one carries a flashbang")), "{:?}", told(&squad));
    assert!(walked_on(&sim, &squad));
}

#[test]
fn a_throw_that_cannot_be_found_is_given_up_after_a_wait() {
    let (mut sim, mut squad) = thrower_team(1, Grenade::Flashbang, [-300.0, 0.0, 9000.0]);
    give(&mut sim, &squad, 0, GrenadeDef::flashbang());
    assert!(bursts(&mut sim, &mut squad, 40.0).is_empty());
    assert!(skipped(&squad).iter().any(|d| d.contains("no throw")), "{:?}", told(&squad));
    assert!(walked_on(&sim, &squad));
}

#[test]
fn a_thrower_who_falls_is_followed_by_the_next_man_who_carries_one() {
    let (mut sim, mut squad) = thrower_team(3, Grenade::Flashbang, SPOT);
    let slots = [give(&mut sim, &squad, 1, GrenadeDef::flashbang()), give(&mut sim, &squad, 2, GrenadeDef::flashbang())];
    // Run until one of them has it in hand
    let mut first = None;
    for _ in 0..600 {
        go(&mut sim, &mut squad, TICK);
        first = slots.iter().copied().find(|&s| sim.players[s].equipped_grenade);
        if first.is_some() {
            break;
        }
    }
    let first = first.expect("one took a grenade out");
    sim.god = false;
    sim.players[first].hp = 0.0;
    let went = bursts(&mut sim, &mut squad, 25.0);
    assert_eq!(went.len(), 1, "{:?}", told(&squad));
    let other = slots.into_iter().find(|&s| s != first).unwrap();
    assert_eq!(sim.players[other].grenades_left, 1);
}

/// Runs till a man of `slots` winds up a throw
fn wound_up(sim: &mut Sim, squad: &mut Squad, slots: &[usize]) -> usize {
    for _ in 0..900 {
        go(sim, squad, TICK);
        if let Some(&s) = slots.iter().find(|&&s| sim.players[s].charge_from.is_some()) {
            return s;
        }
    }
    panic!("no one wound up: {:?}", told(squad));
}

#[test]
fn a_hold_while_the_throw_is_wound_up_puts_the_grenade_away_and_it_is_thrown_later_once() {
    let (mut sim, mut squad) = thrower_team(2, Grenade::Flashbang, SPOT);
    let slot = give(&mut sim, &squad, 1, GrenadeDef::flashbang());
    wound_up(&mut sim, &mut squad, &[slot]);
    squad.others[0].order = Order::Hold;
    assert!(bursts(&mut sim, &mut squad, 8.0).is_empty(), "it is never let go");
    assert_eq!((sim.players[slot].grenades_left, sim.players[slot].equipped_grenade), (2, false));
    squad.others[0].order = Order::Follow;
    assert_eq!(bursts(&mut sim, &mut squad, 25.0).len(), 1, "{:?}", told(&squad));
    assert_eq!(sim.players[slot].grenades_left, 1);
}

#[test]
fn an_order_while_the_throw_is_wound_up_puts_the_grenade_away() {
    let (mut sim, mut squad) = thrower_team(2, Grenade::Flashbang, SPOT);
    let slot = give(&mut sim, &squad, 1, GrenadeDef::flashbang());
    wound_up(&mut sim, &mut squad, &[slot]);
    squad.others[0].push_front(mv(-300.0, -250.0));
    go(&mut sim, &mut squad, 0.5);
    assert_eq!((sim.players[slot].grenades_left, sim.players[slot].throw.is_some()), (2, false), "not let go");
    let went = bursts(&mut sim, &mut squad, 30.0);
    assert_eq!(went.len(), 1, "{went:?} {:?}", told(&squad));
    assert!(flat(went[0].1, SPOT) <= 150.0, "the one thrown is the step's own: {:?}", went[0].1);
    assert_eq!(sim.players[slot].grenades_left, 1);
}

#[test]
fn a_swing_cut_off_is_thrown_again() {
    let (mut sim, mut squad) = thrower_team(1, Grenade::Flashbang, SPOT);
    let slot = give(&mut sim, &squad, 0, GrenadeDef::flashbang());
    for _ in 0..900 {
        go(&mut sim, &mut squad, TICK);
        if sim.players[slot].throw.is_some_and(|t| !t.thrown) {
            break;
        }
    }
    go(&mut sim, &mut squad, TICK);
    assert!(sim.players[slot].throw.is_some_and(|t| !t.thrown));
    assert!(sim.players[slot].throw.take().is_some(), "{:?}", told(&squad));
    sim.players[slot].charge_from = None;
    assert_eq!(bursts(&mut sim, &mut squad, 20.0).len(), 1, "{:?} {:?}", told(&squad), skipped(&squad));
}

#[test]
fn a_throw_given_up_does_not_leave_the_grenade_in_the_hand() {
    let (mut sim, mut squad) = thrower_team(1, Grenade::Flashbang, [-300.0, 0.0, 9000.0]);
    let slot = give(&mut sim, &squad, 0, GrenadeDef::flashbang());
    sim.players[slot].equipped_grenade = true;
    sim.players[slot].reload_until = Some(1e9);
    go(&mut sim, &mut squad, 40.0);
    assert!(skipped(&squad).iter().any(|d| d.contains("no throw")), "{:?}", told(&squad));
    assert!(!sim.players[slot].equipped_grenade);
}

#[test]
fn a_thrower_taken_from_the_team_is_followed_by_the_next_man_who_carries_one() {
    let (mut sim, mut squad) = thrower_team(3, Grenade::Flashbang, SPOT);
    let slots = [give(&mut sim, &squad, 1, GrenadeDef::flashbang()), give(&mut sim, &squad, 2, GrenadeDef::flashbang())];
    let first = wound_up(&mut sim, &mut squad, &slots);
    squad.others[0].members.retain(|m| m.slot != first);
    // He walks off with the player who took him, out of the throw's way
    sim.players[first].player.pos = [300.0, 0.0, -300.0];
    let went = bursts(&mut sim, &mut squad, 25.0);
    assert_eq!(went.len(), 1, "{went:?} {:?} {:?}", told(&squad), skipped(&squad));
    assert_eq!((sim.players[first].grenades_left, sim.players[first].equipped_grenade), (2, false));
}

#[test]
fn a_man_of_rainbow_in_the_way_of_the_throw_holds_a_flashbang_and_a_frag() {
    for (kind, def) in [(Grenade::Flashbang, GrenadeDef::flashbang()), (Grenade::FragGrenade, GrenadeDef::frag())] {
        let (mut sim, mut squad) = thrower_team(1, kind, SPOT);
        give(&mut sim, &squad, 0, def);
        // Where it comes down on its way
        sim.players[HUMAN].player.pos = [SPOT[0], 0.0, SPOT[2] - 20.0];
        assert!(bursts(&mut sim, &mut squad, 25.0).is_empty(), "{kind:?}");
        assert!(skipped(&squad).iter().any(|d| d.contains("in the way")), "{kind:?} {:?}", skipped(&squad));
    }
}

#[test]
fn a_frag_is_not_thrown_on_a_hostage_following_the_player() {
    let (mut sim, mut squad) = thrower_team(1, Grenade::FragGrenade, SPOT);
    give(&mut sim, &squad, 0, GrenadeDef::frag());
    let first = sim.npcs.len();
    sim.npcs.push(terrorist_at([20000.0, 32767.0, 20000.0]));
    sim.npcs.push(crate::sim::Npc { pos: SPOT, floor: SPOT[1], name: "Hostage1".into(), ..crate::sim::Npc::default() });
    let mut roles = vec![crate::sim::rules::Role::Corpse; first];
    roles.extend([crate::sim::rules::Role::Terrorist, crate::sim::rules::Role::Hostage]);
    sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::Classic, crate::objectives::VicCond::parse(crate::objectives::KILL_ALL), roles, None));
    sim.rules.as_mut().unwrap().hostages.iter_mut().for_each(|h| h.care = crate::sim::rules::Care::Following(HUMAN));
    // Out of the thrower's sight
    let slot = squad.others[0].members[0].slot;
    sim.players[slot].player.pos = AT;
    let eye = sim.eye(slot);
    let (lob, _) = super::super::spot::solve_spot(&mut sim.world, &[], eye, SPOT, grenade::ORIGINAL_FRAG_FUSE, false).expect("a throw");
    let barred = super::super::spot::barred(&sim, Grenade::FragGrenade, slot, &[], &lob);
    assert!(barred.is_some_and(|w| w.contains("hostage")));
}

#[test]
fn a_locked_door_is_not_one_a_throw_opens() {
    let (mut sim, _) = room(0);
    add_door(&mut sim, [0.0, 0.0, 100.0]);
    assert_eq!(super::super::spot::doors_to_open(&sim, [0.0, 0.0, 0.0]).len(), 1);
    sim.gadgets.locked.push(0);
    assert!(super::super::spot::doors_to_open(&sim, [0.0, 0.0, 0.0]).is_empty());
}
