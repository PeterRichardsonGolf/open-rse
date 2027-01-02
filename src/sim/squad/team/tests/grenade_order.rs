//! The stock team's grenade order, step by step
use super::super::*;
use super::*;

const AT: V3 = [0.0, 0.0, 60.0];

/// A stock team of `n` with a shut wide door ahead, the men in `carriers` with one grenade of `kind`
fn order(n: usize, carriers: &[usize], kind: Grenade) -> (Sim, Squad, Vec<usize>) {
    let (mut sim, mut squad) = two_teams(0, n, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: kind, n: -1, at: AT }, mv(-300.0, 0.0)]);
    add_wide_door(&mut sim, 100.0);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for (k, &slot) in slots.iter().enumerate() {
        sim.players[slot].grenades_left = 0;
        if carriers.contains(&k) {
            let def = if kind == Grenade::Flashbang { GrenadeDef::flashbang() } else { GrenadeDef::frag() };
            carry(&mut sim, slot, def, 1);
        }
    }
    (sim, squad, slots)
}

fn running(squad: &Squad) -> &Running {
    squad.others[0].team.cur.as_ref().expect("a step under way")
}

/// Run until the doorway has been laid out
fn until_laid(sim: &mut Sim, squad: &mut Squad) {
    for _ in 0..(5.0 / TICK) as usize {
        go(sim, squad, TICK);
        if squad.others[0].team.cur.as_ref().is_some_and(|r| r.thrower.is_some()) {
            return;
        }
    }
    panic!("never laid out: {:?}", told(squad));
}

fn flashes(events: &[Event]) -> usize {
    events.iter().filter(|e| matches!(e, Event::Flash { .. })).count()
}

/// "Can't do that" is for the speaker's own team, so the team is heard as the player's own number
fn said_cant(squad: &Squad) -> bool {
    squad.said.iter().any(|s| s.line == Line::Cant)
}

fn hear(squad: &mut Squad) {
    squad.others[0].team.number = squad.team.number;
}

#[test]
fn the_opener_is_the_leader_and_the_next_man_when_the_leader_throws() {
    for (n, thrower, opener) in [(1, 0, 0), (2, 1, 0), (2, 0, 1), (3, 1, 0), (3, 0, 1), (4, 2, 0), (4, 3, 0)] {
        let (mut sim, mut squad, s) = order(n, &[thrower], Grenade::Flashbang);
        until_laid(&mut sim, &mut squad);
        let r = running(&squad);
        assert_eq!((r.thrower, r.opener), (Some(s[thrower]), Some(s[opener])), "{n} men, {thrower} throws");
    }
}

// An open door counts as no door: no one is the opener, and the thrower has the first place
#[test]
fn a_doorway_with_no_door_has_no_opener() {
    let (mut sim, mut squad, s) = order(3, &[1], Grenade::Flashbang);
    sim.door_states[0].open = 1.0;
    until_laid(&mut sim, &mut squad);
    let r = running(&squad);
    assert_eq!((r.thrower, r.opener), (Some(s[1]), None));
    assert_eq!(flashes(&go(&mut sim, &mut squad, 20.0)), 1, "{:?}", told(&squad));
}

#[test]
fn an_automatic_door_refuses_the_order_at_once() {
    let (mut sim, mut squad, _) = order(2, &[1], Grenade::Flashbang);
    hear(&mut squad);
    sim.auto_doors = true;
    sim.doors[0].auto = true;
    let events = go(&mut sim, &mut squad, 2.0);
    let skipped = detail_of(&squad, "skipped");
    assert!(skipped.iter().any(|d| d.contains("automatic")), "{skipped:?} {:?}", told(&squad));
    assert!(said_cant(&squad), "he says he can't");
    assert_eq!(flashes(&events), 0);
}

#[test]
fn a_thrower_down_while_the_team_stacks_hands_the_throw_to_another_carrier() {
    let (mut sim, mut squad, s) = order(3, &[1, 2], Grenade::Flashbang);
    sim.players[s[1]].grenades_skill = 90.0;
    sim.players[s[2]].grenades_skill = 50.0;
    until_laid(&mut sim, &mut squad);
    assert_eq!(running(&squad).thrower, Some(s[1]));
    put_down(&mut sim, s[1]);
    sim.god = true;
    go(&mut sim, &mut squad, 0.1);
    let r = running(&squad);
    assert_eq!((r.thrower, r.opener), (Some(s[2]), Some(s[0])));
    assert!(r.spots.iter().all(|p| p.slot != s[1]) && r.spots.len() == 2, "new places: {:?}", r.spots);
    assert_eq!(flashes(&go(&mut sim, &mut squad, 25.0)), 1, "{:?}", told(&squad));
}

#[test]
fn a_thrower_down_with_no_other_carrier_ends_the_order() {
    let (mut sim, mut squad, s) = order(3, &[1], Grenade::Flashbang);
    hear(&mut squad);
    until_laid(&mut sim, &mut squad);
    put_down(&mut sim, s[1]);
    sim.god = true;
    let events = go(&mut sim, &mut squad, 1.0);
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("the thrower is down")), "{:?}", told(&squad));
    assert!(said_cant(&squad));
    assert_eq!(flashes(&events), 0);
}

#[test]
fn an_opener_down_is_replaced_by_the_same_rule_with_new_places() {
    let (mut sim, mut squad, s) = order(3, &[1], Grenade::Flashbang);
    until_laid(&mut sim, &mut squad);
    put_down(&mut sim, s[0]);
    sim.god = true;
    go(&mut sim, &mut squad, 0.1);
    // The thrower leads now, and is not the last man: the next man opens
    let r = running(&squad);
    assert_eq!((r.thrower, r.opener), (Some(s[1]), Some(s[2])));
    assert!(r.spots.iter().all(|p| p.slot != s[0]) && r.spots.len() == 2, "new places: {:?}", r.spots);
}

/// A floor map of two rooms side by side along z, the first under z = 0 and the second over it, a link between them
/// along z = 0, each with its own strips
fn floor_map(first: Vec<crate::sht::Wall>, second: Vec<crate::sht::Wall>) -> crate::sht::Sht {
    use crate::sht::{Area, Grid, Link, Room, Sht};
    let room = |name: &str, z0: f32, walls: Vec<crate::sht::Wall>| {
        let bounds = [-2500.0, -10.0, z0, 2500.0, 600.0, z0 + 2500.0];
        let floor_tris = crate::sht::tests::square(-2500.0, z0, 2500.0, z0 + 2500.0, 0.0).to_vec();
        let grid = Grid { min: [-2500.0, z0], max: [2500.0, z0 + 2500.0], cells: [1, 1], cover: vec![vec![]], walls: vec![(0..walls.len() as u16).collect()], floors: vec![] };
        let area = Area { name: "a".into(), bounds, links: vec![0], floor_tris: vec![0, 1], grid, ..Area::default() };
        Room { name: name.into(), floor_tris, walls, areas: vec![area], floors: vec![], bounds, cells: [1; 3] }
    };
    let link = Link { ends: [(0, 0), (1, 0)], line: [[-2500.0, 0.0], [2500.0, 0.0]], normal: [0.0, 1.0], ..Default::default() };
    Sht { rooms: vec![room("1", -2500.0, first), room("2", 0.0, second)], links: vec![link] }
}

/// A strip along x at `z`, from `bottom` to `top`
fn strip(z: f32, bottom: f32, top: f32) -> crate::sht::Wall {
    crate::sht::Wall { flags: 0, bottom, top, from: [-300.0, z], to: [300.0, z], normal: [0.0, -1.0] }
}

/// A stock thrower at z = -400, a mate, a man of another team, and where the frag would land: z = 600
fn frag_scene() -> (Sim, Vec<usize>, V3) {
    let (mut sim, _) = room(3);
    open_ground(&mut sim);
    let team: Vec<usize> = (1..4).collect();
    for (slot, at) in [(1, [0.0, 0.0, -400.0]), (2, [0.0, 0.0, 1000.0]), (3, [-2000.0, 0.0, -2000.0]), (HUMAN, [0.0, 0.0, 590.0])] {
        sim.players[slot].player.pos = at;
    }
    sim.sht = Some(floor_map(vec![], vec![]));
    (sim, team, [0.0, 0.0, 600.0])
}

// Only the men of the thrower's own team count, the line is from the thrower, and anyone within 200 counts
#[test]
fn a_frag_is_barred_by_the_throwers_own_team_seen_from_the_thrower() {
    let (mut sim, team, landing) = frag_scene();
    let (thrower, mate) = (1, 2);
    sim.sht = Some(floor_map(vec![strip(-100.0, 0.0, 400.0)], vec![]));
    // 400 off the landing, but the thrower's own line to it is walled off; the other team's man does not count
    assert_eq!(own_team_frag_bars(&sim, thrower, &team, landing), None, "a man of another team counted");
    // Within 200, whatever stands between
    sim.players[mate].player.pos = [0.0, 0.0, 700.0];
    assert!(own_team_frag_bars(&sim, thrower, &team, landing).is_some_and(|w| w.contains(&format!("slot {mate} "))));
    // Without the wall the thrower sees the landing, and the man 400 off it is in danger
    sim.players[mate].player.pos = [0.0, 0.0, 1000.0];
    sim.sht = Some(floor_map(vec![], vec![]));
    assert!(own_team_frag_bars(&sim, thrower, &team, landing).is_some());
    // The thrower himself
    sim.players[mate].player.pos = [-2000.0, 0.0, -2000.0];
    sim.players[thrower].player.pos = [0.0, 0.0, 100.0];
    assert!(own_team_frag_bars(&sim, thrower, &team, landing).is_some_and(|w| w.contains(&format!("slot {thrower} "))));
}

#[test]
fn a_frags_men_are_measured_where_they_stand_not_at_their_eyes() {
    let (mut sim, team, landing) = frag_scene();
    let (thrower, mate) = (1, 2);
    // Standing 590 off; his eye, 165 up, is over 600 off
    sim.players[mate].player.pos = [0.0, 0.0, 1190.0];
    assert!(dist3(sim.eye(mate), landing) > 600.0);
    assert!(own_team_frag_bars(&sim, thrower, &team, landing).is_some());
    // Standing 620 off under the landing's floor; his eye is under 600 off
    sim.players[mate].player.pos = [0.0, -150.0, 600.0 + 602.0];
    assert!(dist3(sim.eye(mate), landing) < 605.0 && dist3(sim.players[mate].player.pos, landing) > 620.0);
    assert_eq!(own_team_frag_bars(&sim, thrower, &team, landing), None);
}

#[test]
fn a_frags_line_is_stopped_by_the_floor_maps_walls_and_nothing_else() {
    let (mut sim, team, landing) = frag_scene();
    let thrower = 1;
    let barred = |sim: &Sim| own_team_frag_bars(sim, thrower, &team, landing).is_some();
    // A shut door and a solid box are no walls of the floor map
    add_wide_door(&mut sim, 100.0);
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-300.0, 0.0, 200.0], [300.0, 400.0, 220.0])]);
    assert!(barred(&sim));
    // In the second room, reached by the link: heights from the thrower's feet
    for (wall, stops) in [(strip(300.0, 0.0, 60.0), false), (strip(300.0, 181.0, 500.0), false), (strip(300.0, 0.0, 400.0), true), (crate::sht::Wall { flags: 1, ..strip(300.0, 0.0, 20.0) }, true)] {
        sim.sht = Some(floor_map(vec![], vec![wall.clone()]));
        assert_eq!(!barred(&sim), stops, "{wall:?}");
    }
}

#[test]
fn a_frags_landing_point_is_at_the_throwers_height_and_turns_at_the_floor_maps_walls() {
    let (mut sim, _, _) = frag_scene();
    sim.players[1].player.pos = [0.0, 30.0, -400.0];
    let eye = sim.eye(1);
    // Level with his eye, the box in the way being no wall of the floor map
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-300.0, 0.0, 200.0], [300.0, 400.0, 220.0])]);
    let land = own_team_frag_line_end(&sim, 1, eye, [0.0, eye[1], 0.0]);
    assert!((land[1] - 30.0).abs() < 1e-3 && (land[2] - 1600.0).abs() < 1.0, "{land:?}");
    sim.sht = Some(floor_map(vec![], vec![strip(500.0, 0.0, 400.0)]));
    let land = own_team_frag_line_end(&sim, 1, eye, [0.0, eye[1], 0.0]);
    // 900 to the wall, then 0.09 of the 1100 left back from it
    assert!((land[2] - (500.0 - 1.0 - 99.0)).abs() < 2.0, "{land:?}");
}

#[test]
fn an_elite_teams_frag_test_still_looks_from_eye_to_eye_through_the_level() {
    let (mut sim, _, _) = frag_scene();
    let (thrower, feet) = (1, [0.0, 0.0, -400.0]);
    for slot in [2, 3, HUMAN] {
        sim.players[slot].player.pos = [-2000.0, 0.0, -2000.0];
    }
    let eye = sim.eye(thrower);
    let land = frag_line_end(&sim, eye, [0.0, eye[1], 0.0]);
    assert_eq!(land[1], eye[1]);
    // A floor map's wall is nothing to it
    sim.sht = Some(floor_map(vec![], vec![strip(500.0, 0.0, 400.0)]));
    assert_eq!(frag_line_end(&sim, eye, [0.0, eye[1], 0.0]), land);
    sim.players[2].player.pos = [0.0, 0.0, land[2] + 400.0];
    assert!(frag_bars(&sim, thrower, eye, [0.0, eye[1], 0.0], feet).is_some());
}

/// A lone man's frag with the player's man put where it will land, once the thrower has his aim
fn frag_with_the_player_where_it_lands(ai: RainbowAi) -> (usize, Vec<String>, bool) {
    let (mut sim, mut squad, s) = order(1, &[0], Grenade::FragGrenade);
    (sim.blast_rules, sim.god) = (true, false);
    open_ground(&mut sim);
    squad.set_ai(ai, 7);
    let mut events = Vec::new();
    let mut would_hurt = false;
    let mut put: Option<V3> = None;
    for _ in 0..(20.0 / TICK) as usize {
        if let Some(at) = put {
            sim.players[HUMAN].player.pos = at;
        }
        events.extend(go(&mut sim, &mut squad, TICK));
        if put.is_none()
            && sim.players[s[0]].equipped_grenade
            && let Some(aim) = squad.others[0].team.cur.as_ref().and_then(|r| r.aim)
        {
            let eye = thrown_from(&sim, s[0], &aim);
            let burst = frag_bursts(&sim, s[0], eye, aim.at, aim.power)[0];
            let at = [burst[0], 0.0, burst[2]];
            sim.players[HUMAN].player.pos = at;
            would_hurt = frag_would_hurt(&sim, s[0], eye, aim.at, sim.players[s[0]].player.pos).is_some();
            put = Some(at);
        }
    }
    let blasts = events.iter().filter(|e| matches!(e, Event::Blast { .. })).count();
    (blasts, detail_of(&squad, "skipped"), would_hurt)
}

#[test]
fn a_stock_team_throws_the_frag_our_own_check_would_keep_in_the_hand() {
    let (blasts, skipped, would_hurt) = frag_with_the_player_where_it_lands(RainbowAi::Original);
    assert!(would_hurt, "the scene does not try the rule");
    assert_eq!(blasts, 1, "{skipped:?}");
    let (blasts, skipped, _) = frag_with_the_player_where_it_lands(RainbowAi::Elite);
    assert_eq!(blasts, 0, "an elite team calls it off: {skipped:?}");
}

#[test]
fn the_stock_thrower_always_leans_toward_the_doorway() {
    let mut sides = Vec::new();
    for x in [-200.0, -120.0, -30.0, 30.0, 120.0, 200.0] {
        let (sim, d) = at_a_doorway(x, &[]);
        let aim = throw_aim(&sim, &d, HUMAN, Grenade::FragGrenade, true);
        assert_ne!(aim.lean, 0, "{x}");
        assert!(d.across(thrown_from(&sim, HUMAN, &aim)).abs() < d.across(sim.eye(HUMAN)).abs(), "{x}: away from the doorway");
        sides.push(aim.lean);
    }
    assert!(sides[..3].iter().all(|&l| l == sides[0]) && sides[3..].iter().all(|&l| l == -sides[0]), "{sides:?}");
}

/// Watch the thrower of a flashbang order to its release, with `post` put against his shoulder once he is at his place.
/// The lean's frame on the tick the grenade left his hand, the full lean's, and whether anyone else ever leaned
fn lean_at_the_throw(post: bool) -> (f32, f32, bool) {
    let (mut sim, mut squad, s) = order(3, &[1], Grenade::Flashbang);
    let (mut released, mut others, mut blocked) = (None, false, false);
    let mut before: Option<crate::sim::peek::Peek> = None;
    for _ in 0..(20.0 / TICK) as usize {
        let p = &sim.players[s[1]];
        if post && !blocked && p.equipped_grenade && p.charge_from.is_none() && p.throw.is_none()
            && let Some(aim) = squad.others[0].team.cur.as_ref().and_then(|r| r.aim)
        {
            // A post beside him on the side he leans to, past his shoulder and short of where his head goes
            let out = sub(thrown_from(&sim, s[1], &aim), sim.eye(s[1]));
            let far = out[0].hypot(out[2]);
            let c = [p.player.pos[0] + out[0] / far * 56.0, p.player.pos[2] + out[2] / far * 56.0];
            sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([c[0] - 5.0, 0.0, c[1] - 5.0], [c[0] + 5.0, 400.0, c[1] + 5.0])]);
            blocked = true;
        }
        go(&mut sim, &mut squad, TICK);
        let p = &sim.players[s[1]];
        others |= [s[0], s[2]].iter().any(|&o| sim.players[o].peek.is_some());
        let thrown = p.throw.is_some_and(|t| t.thrown);
        if p.charge_from.is_none() && p.throw.is_none() && released.is_none() {
            assert!(p.peek.is_none(), "leaning before he holds the throw, at {}", sim.time);
        }
        if thrown {
            assert!(p.peek.is_some_and(|k| !k.returning), "comes back before the motion is over, at {}", sim.time);
            released.get_or_insert((before.expect("leaned as he let go"), p.peek.expect("a lean")));
        }
        before = p.peek;
    }
    let (was, then) = released.expect("thrown");
    assert_eq!(was.frame, then.frame, "let go while the lean still moved");
    assert!(sim.players[s[1]].peek.is_none(), "he stays leaned");
    (then.frame, crate::sim::peek::Peek::held(then.right, then.crouched).frame, others)
}

#[test]
fn the_grenade_leaves_the_hand_once_the_lean_is_at_rest() {
    let (frame, full, others) = lean_at_the_throw(false);
    assert_eq!(frame, full);
    assert!(!others, "the men waiting lean");
    let (frame, full, _) = lean_at_the_throw(true);
    assert!(frame > 0.0 && frame < full, "stopped by the post at {frame} of {full}");
}

// A code given during a hold ends the stack's wait then and there, and the team goes on when the hold ends
#[test]
fn a_code_given_during_a_hold_ends_the_stacks_wait() {
    let (mut sim, mut squad) = two_teams(0, 2, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: 1, at: AT }]);
    add_wide_door(&mut sim, 100.0);
    let slot = squad.others[0].members[0].slot;
    carry(&mut sim, slot, GrenadeDef::flashbang(), 1);
    go(&mut sim, &mut squad, 12.0);
    squad.others[0].order = Order::Hold;
    go(&mut sim, &mut squad, 0.2);
    squad.give_go_code(&sim, 1);
    assert_eq!(flashes(&go(&mut sim, &mut squad, 7.0)), 0, "held");
    assert!(!sim.door_states[0].opening);
    squad.others[0].order = Order::Follow;
    assert_eq!(flashes(&go(&mut sim, &mut squad, 20.0)), 1, "the code was lost: {:?}", told(&squad));
}

// The Elite team's order is its own: nothing of the above is its
#[test]
fn an_elite_teams_grenade_order_is_as_it_was() {
    let (mut sim, mut squad, s) = order(3, &[1], Grenade::Flashbang);
    squad.set_ai(RainbowAi::Elite, 7);
    sim.players[s[2]].player.pos = [-600.0, 0.0, -600.0];
    go(&mut sim, &mut squad, TICK);
    let r = running(&squad);
    assert_eq!((r.thrower, r.opener), (Some(s[1]), Some(s[2])), "no gathering, and the man behind the thrower opens");
    put_down(&mut sim, s[1]);
    sim.god = true;
    go(&mut sim, &mut squad, 1.0);
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.starts_with("the thrower is down") && !d.contains("carries")), "{:?}", told(&squad));
}

// In the player's own team the player's man is one of the thrower's team
#[test]
fn a_frag_of_the_players_team_is_barred_by_the_players_man() {
    for near in [true, false] {
        let (mut sim, mut squad) = room(1);
        sim.blast_rules = true;
        open_ground(&mut sim);
        add_wide_door(&mut sim, 100.0);
        sim.door_states[0].open = 1.0;
        squad.set_plan(0, &[Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at: AT }], false);
        let mate = squad.members[0].slot;
        sim.players[mate].player.pos = [-150.0, 0.0, 0.0];
        sim.equip(mate, &[(Rc::new(GrenadeDef::frag()), 1)]);
        sim.players[HUMAN].player.pos = [-2000.0, 0.0, -2000.0];
        let mut events = Vec::new();
        for _ in 0..(20.0 / TICK) as usize {
            if near
                && sim.players[mate].equipped_grenade
                && let Some((aim, eye)) = squad.team.cur.as_ref().and_then(|r| r.aim).map(|a| (a, thrown_from(&sim, mate, &a)))
            {
                let land = own_team_frag_line_end(&sim, mate, eye, aim.at);
                sim.players[HUMAN].player.pos = [land[0], 0.0, land[2]];
            }
            events.extend(go(&mut sim, &mut squad, TICK));
        }
        let thrown = events.iter().any(|e| matches!(e, Event::Blast { .. }));
        assert_eq!(thrown, !near, "{near}: {:?}", detail_of(&squad, "skipped"));
        if near {
            assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains(&format!("slot {HUMAN} "))), "{:?}", detail_of(&squad, "skipped"));
        }
    }
}

// The order waits for its men however long they take
#[test]
fn the_gathering_has_no_time_limit() {
    let (mut sim, mut squad) = room(2);
    sim.original_brain = true;
    sim.blast_rules = true;
    open_ground(&mut sim);
    add_wide_door(&mut sim, 100.0);
    squad.set_plan(0, &[Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at: AT }], false);
    let (first, second) = (squad.members[0].slot, squad.members[1].slot);
    sim.players[HUMAN].player.pos = [-2000.0, 0.0, -2000.0];
    sim.players[first].player.pos = [-150.0, 0.0, 0.0];
    let far = [-150.0, 0.0, -1500.0];
    sim.equip(first, &[(Rc::new(GrenadeDef::frag()), 1)]);
    for _ in 0..(20.0 / TICK) as usize {
        // Something keeps him where he is
        sim.players[second].player.pos = far;
        go(&mut sim, &mut squad, TICK);
    }
    assert!(squad.team.cur.as_ref().is_some_and(|r| r.doorway.is_none()), "still gathering: {:?}", told(&squad));
    let near = sim.players[first].player.pos;
    sim.players[second].player.pos = [near[0], 0.0, near[2] - 80.0];
    go(&mut sim, &mut squad, 1.0);
    assert!(squad.team.cur.as_ref().is_some_and(|r| r.doorway.is_some()), "gathered, it goes on: {:?}", told(&squad));
}

// A man held up by another on the way to his place: after a while his collision is off and he gets through
#[test]
fn a_man_held_up_by_another_on_the_gathering_gets_through() {
    let (mut sim, mut squad) = room(2);
    sim.original_brain = true;
    (sim.human_collision, sim.player_bodies) = (true, true);
    squad.walk_through = false;
    sim.blast_rules = true;
    // A passage one man wide, behind the leader
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[
        ([-900.0, 0.0, 95.0], [-45.0, 400.0, 105.0]),
        ([45.0, 0.0, 95.0], [900.0, 400.0, 105.0]),
        ([-900.0, 0.0, -350.0], [-190.0, 400.0, -250.0]),
        ([-110.0, 0.0, -350.0], [900.0, 400.0, -250.0]),
    ]);
    add_wide_door(&mut sim, 100.0);
    squad.set_plan(0, &[Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at: AT }], false);
    let (first, second) = (squad.members[0].slot, squad.members[1].slot);
    sim.players[first].player.pos = [-150.0, 0.0, 0.0];
    sim.players[second].player.pos = [-150.0, 0.0, -500.0];
    // The player stands in the passage and does not move
    sim.players[HUMAN].player.pos = [-150.0, 0.0, -300.0];
    sim.equip(first, &[(Rc::new(GrenadeDef::frag()), 1)]);
    let mut off = false;
    for _ in 0..(20.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        off |= !sim.players[second].people.collides;
    }
    assert!(off, "his collision went off: {:?}", sim.players[second].player.pos);
    assert!(squad.team.cur.as_ref().is_none_or(|r| r.doorway.is_some()), "the order went on: {:?} {:?}", sim.players[second].player.pos, told(&squad));
}
