//! Tests of a team's search: the box room (no data needed) and the campaign's first mission.

use super::super::tests::{HUMAN, level, map_file, room, stand};
use std::path::Path;
use super::*;
use crate::collision::Player;
use crate::plan::{RoeMode, RoeSpeed};
use crate::sim::{TICK, door_target};
use std::collections::BTreeMap;

/// The box room with the player and `mates` beside them, the rule on, the team following
fn on(mates: usize) -> (Sim, Squad) {
    let (mut sim, mut squad) = room(mates);
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    squad.set_plan(0, &[], true);
    (sim, squad)
}

/// cl01's pocket of rooms 106 and 107 (data needed) with the team at its far corner: a search
/// of a few sectors that takes some seconds, where the box room's four are all in view at the
/// first tick. Empty without the game's data.
fn slow() -> Option<(Sim, Squad)> {
    cl01_pocket_at([24540.0, 32768.0, 33940.0], 90.0)
}

/// As `slow`, with the sectors the rooms of the real game
fn slow_rooms() -> Option<(Sim, Squad)> {
    let (sim, mut squad) = cl01_pocket_at([24540.0, 32768.0, 33940.0], 90.0)?;
    squad.search_as_before = false;
    Some((sim, squad))
}

/// The search is to cover cl01's pocket alone: the sectors of every other room count as swept already,
/// so that no way leads out of it (the doors to other rooms are the door tests' subject)
fn pocket_only(squad: &mut Squad, now: f32) {
    let sweep = squad.sweep.as_mut().expect("a search was ordered");
    for s in 0..sweep.len() {
        if !matches!(sweep.sector(s).room, 106 | 107) {
            sweep.walked(s, now, 99);
        }
    }
}

fn spend(sim: &mut Sim, squad: &mut Squad, seconds: f32) {
    for _ in 0..(seconds / TICK).round() as usize {
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
    }
}

fn pos(sim: &Sim, slot: usize) -> V3 {
    sim.players[slot].player.pos
}

/// What the telemetry said of the search: (what, detail)
fn told(squad: &Squad) -> Vec<(&'static str, String)> {
    squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { step, what, detail, .. } if step == "Search" => Some((*what, detail.clone())),
        _ => None,
    }).collect()
}

fn count(squad: &Squad, what: &str) -> usize {
    told(squad).iter().filter(|(w, _)| *w == what).count()
}

fn ended_for(squad: &Squad) -> Vec<String> {
    told(squad).into_iter().filter(|(w, _)| *w == "end").map(|(_, d)| d).collect()
}

#[test]
fn search_sends_the_first_member_and_the_rest_follow_and_the_player_stays() {
    let Some((mut sim, mut squad)) = slow() else { return };
    let me = pos(&sim, HUMAN);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "Search");
    assert_eq!(squad.searching(), Some(false));
    assert_eq!(squad.search_state(), "searching");
    // Forced assault while it searches
    assert_eq!(squad.team.mode, RoeMode::Engage);
    let first = squad.members[0].slot;
    let from = pos(&sim, first);
    // The pick is made, and the order is to go to a sector
    spend(&mut sim, &mut squad, 1.0);
    assert!(matches!(squad.order(), Order::Go { reached: false, .. }), "{:?}", squad.order());
    assert!(count(&squad, "pick") >= 1, "{:?}", told(&squad));
    // The first member goes to it; the rest come after him, and the player has not moved
    let mut led = 0.0f32;
    for _ in 0..(8.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        led = led.max(flat(pos(&sim, first), from));
        if squad.searching().is_none() {
            break;
        }
    }
    assert!(led > 150.0, "the first member only went {led:.0}");
    assert_eq!(pos(&sim, HUMAN), me, "the player stays");
    for m in &squad.members[1..] {
        assert!(flat(pos(&sim, m.slot), pos(&sim, first)) < 700.0, "member {} is far from the first", m.slot);
    }
}

#[test]
fn a_search_with_the_rule_off_or_nobody_up_is_refused_and_changes_nothing() {
    let (mut sim, mut squad) = on(2);
    sim.team_search = false;
    for c in [Command::TeamSearch, Command::TeamSearchCareful] {
        assert_eq!(squad.command(&mut sim, HUMAN, c), "Search is off");
    }
    assert_eq!((squad.searching(), squad.sectors(), squad.order()), (None, None, Order::Follow));
    assert!(told(&squad).is_empty());
    // With the rule on and no one on his feet
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    for m in &squad.members {
        sim.players[m.slot].hp = 0.0;
    }
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "No team");
    assert_eq!(squad.searching(), None);
    // Stopping what is not searching is refused too
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearchStop), "Not searching");
}

#[test]
fn the_demo_room_is_swept_and_the_team_says_the_area_is_secure() {
    let (mut sim, mut squad) = on(3);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    squad.take_said();
    let mut at = None;
    for _ in 0..(90.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.searching().is_none() {
            at = Some(sim.time);
            break;
        }
    }
    let at = at.expect("the demo room was never swept");
    println!("the demo room was swept {at:.1} s in: {:?}", told(&squad));
    assert_eq!(squad.search_state(), "swept");
    assert_eq!(sim.players[HUMAN].message.0, "Area secure");
    assert_eq!(squad.order_caption(sim.time), Some("AREA SECURE"));
    let said = squad.take_said();
    assert!(said.iter().any(|s| s.line == Line::Kind(voice::K_CLEAR) && s.speaker == squad.members[0].slot), "{said:?}");
    assert!(!said.iter().any(|s| s.line == Line::Kind(sec1())), "the security system line is not the end of a search: {said:?}");
    // They hold where the leader finished, and the mode and speed are back
    let lead = pos(&sim, squad.members[0].slot);
    let Order::Go { point, reached: true } = squad.order() else { panic!("{:?}", squad.order()) };
    assert!(flat(point, lead) < 40.0);
    assert_eq!((squad.team.mode, squad.team.speed), (RoeMode::Engage, RoeSpeed::Normal));
    assert_eq!(squad.sectors_swept(), squad.sectors());
    assert_eq!(ended_for(&squad).len(), 1);
    assert!(ended_for(&squad)[0].starts_with("why=swept"));
}

/// The box room's search with one corner, outside its wall where no eye sees it, stood for at `stand`
/// (none: the grid's place nearest it): the search's log and how it ended
fn searched_with_a_hidden_corner(stand: Option<V3>) -> (Vec<(&'static str, String)>, &'static str) {
    let (mut sim, mut squad) = on(3);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let nav = squad.nav.clone().expect("a grid");
    let inside = nav.grid.points().map(|(_, at, _)| at).max_by(|a, b| a[0].total_cmp(&b[0])).unwrap();
    let corner = [inside[0] + 100_000.0, inside[1], inside[2]];
    let room = nav.patches[0].room;
    squad.sweep.as_mut().unwrap().set_corners(&nav.patches, &[(corner, room, inside)], |_, _, _| stand.or(Some(inside)));
    for _ in 0..(120.0 / TICK) as usize {
        let input = self::stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.searching().is_none() {
            break;
        }
    }
    assert_eq!(squad.searching(), None, "the search never ended: {:?}", told(&squad));
    (told(&squad), squad.search_state())
}

#[test]
fn a_corner_no_one_can_see_is_given_up_and_the_search_still_ends() {
    let (told, state) = searched_with_a_hidden_corner(None);
    assert_eq!(state, "swept", "{told:?}");
    assert!(told.iter().any(|(w, d)| *w == "corner_given_up" && d.contains("why=unseen")), "{told:?}");
    assert!(told.iter().any(|(w, d)| *w == "sector_swept" && d.ends_with("corners=1")), "{told:?}");
}

#[test]
fn a_corner_whose_place_no_one_gets_to_is_given_up_and_the_search_still_ends() {
    let (told, state) = searched_with_a_hidden_corner(Some([1.0e6, 0.0, 1.0e6]));
    assert_eq!(state, "swept", "{told:?}");
    assert!(told.iter().any(|(w, d)| *w == "corner_given_up" && !d.contains("why=unseen")), "{told:?}");
}

#[test]
fn a_search_of_real_rooms_has_their_corners() {
    let Some((mut sim, mut squad)) = slow_rooms() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let sweep = squad.sweep.as_ref().unwrap();
    let corners: usize = (0..sweep.len()).map(|s| sweep.corners_of(s)).sum();
    println!("corners: {corners} in {} sectors", sweep.len());
    assert!(corners > 0);
}

#[test]
fn a_corner_is_looked_into_from_the_place_nearest_its_doorway_that_sees_it() {
    let Some((mut sim, mut squad)) = slow_rooms() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let edges = crate::sim::tactical::rooms::door_edges(&sim);
    let grid: Vec<V3> = squad.nav.clone().unwrap().grid.points().map(|(_, at, _)| at).collect();
    let eye = sim.world.params().eye_height;
    let places = squad.sweep.as_ref().unwrap().corner_places();
    assert!(!places.is_empty());
    let flat = |a: V3, b: V3| ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    let mut deeper = Vec::new();
    for &(at, from, reach) in &places {
        let top = [at[0], at[1] + LOOK_UP, at[2]];
        let sees: Vec<V3> = grid.iter().copied()
            .filter(|&p| (p[1] - at[1]).abs() < crate::net::tactics::FLOOR && flat(p, at) <= reach && sight_clear(&sim, [p[0], p[1] + eye, p[2]], top))
            .collect();
        // (a corner beside two doorways may be taken from either)
        let nearest_to_a_door = edges.iter().filter(|e| e.corners.contains(&at))
            .any(|e| sees.iter().all(|&p| flat(p, e.frame.centre) >= flat(from, e.frame.centre) - 1.0));
        if !nearest_to_a_door {
            deeper.push((at, from));
        }
    }
    assert!(deeper.is_empty(), "{} of {} corners are looked into from deeper in the room than need be, first {:?}", deeper.len(), places.len(), deeper.first());
}

#[test]
fn the_terrorists_left_up_in_swept_sectors_are_counted() {
    let Some((mut sim, _)) = level("cl01") else { return };
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    let at = [24540.0, 32768.0, 33940.0];
    sim.players[HUMAN].player = Player::new(at);
    let mut squad = Squad::new(Some(Navigation::for_squad_from(&sim, "data/map/cl01/cl01.map", &[at])));
    squad.enlist_at(&mut sim, HUMAN, &[[at[0] - 100.0, at[1], at[2] - 90.0]], 1);
    assert_eq!(squad.up_in_swept(&sim), 0, "no search, nothing swept");
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    assert_eq!(squad.up_in_swept(&sim), 0);
    let sweep = squad.sweep.as_mut().unwrap();
    for s in 0..sweep.len() {
        sweep.walked(s, sim.time, 99);
    }
    let up = (0..sim.npcs.len()).filter(|&i| terrorist_up(&sim, i)).count();
    let counted = squad.up_in_swept(&sim);
    assert!(counted > 0 && counted <= up, "{counted} of {up}");
}

#[test]
fn stop_search_holds_where_they_stand_and_gives_mode_and_speed_back() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.team.mode = RoeMode::Recon;
    squad.team.speed = RoeSpeed::Blitz;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    assert_eq!((squad.team.mode, squad.team.speed), (RoeMode::Recon, RoeSpeed::Blitz), "the search goes by the team's own rules");
    spend(&mut sim, &mut squad, 2.0);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearchStop), "Search stopped");
    assert_eq!(squad.searching(), None);
    assert_eq!(squad.search_state(), "stopped");
    assert_eq!((squad.team.mode, squad.team.speed), (RoeMode::Recon, RoeSpeed::Blitz));
    let lead = pos(&sim, squad.members[0].slot);
    let Order::Go { point, reached: true } = squad.order() else { panic!("{:?}", squad.order()) };
    assert!(flat(point, lead) < 5.0);
    // They stand there, and nothing sends them on
    spend(&mut sim, &mut squad, 4.0);
    assert!(flat(pos(&sim, squad.members[0].slot), lead) < 60.0);
    assert_eq!(ended_for(&squad).len(), 1);
    assert!(ended_for(&squad)[0].starts_with("why=stop"));
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearchStop), "Not searching");
}

#[test]
fn any_other_order_ends_the_search_when_it_is_given_and_not_when_it_is_refused() {
    let mut ended = Vec::new();
    for command in [Command::Hold, Command::FallIn, Command::Regroup, Command::Go, Command::TeamFlash, Command::TeamFrag, Command::TeamFollow] {
        let Some((mut sim, mut squad)) = slow() else { return };
        squad.command(&mut sim, HUMAN, Command::TeamSearch);
        spend(&mut sim, &mut squad, 2.0);
        assert_eq!(squad.searching(), Some(false), "{command:?}");
        // Aimed at the sky, so that the orders that need a floor point or a door under the crosshair find none
        let text = squad.command_aimed(&mut sim, HUMAN, command, Some((0.0, 85.0)), None);
        let refused = squad.events.iter().rev().find_map(|e| match e {
            AiEvent::Order { refused, .. } => Some(*refused),
            _ => None,
        }).unwrap();
        assert_eq!(squad.searching().is_none(), !refused, "{command:?}: {text}");
        if refused {
            // It goes on, and the order changed nothing
            assert_eq!(squad.team.mode, RoeMode::Engage);
            assert!(ended_for(&squad).is_empty(), "{command:?}");
            continue;
        }
        ended.push(command);
        assert_eq!(squad.search_state(), "none", "{command:?}: ended by an order is not stopped");
        let e = ended_for(&squad);
        assert!(e.len() == 1 && e[0].starts_with("why=order"), "{command:?}: {e:?}");
        assert_eq!(squad.team.mode, RoeMode::Engage);
        // Nothing of the search is left in the next ticks, and the order stands as it set it
        let picks = count(&squad, "pick");
        let order = squad.order();
        spend(&mut sim, &mut squad, 2.0);
        assert_eq!(count(&squad, "pick"), picks, "{command:?}");
        if command == Command::Hold {
            assert_eq!(order, Order::Hold);
        }
    }
    // The plain orders are always given
    for c in [Command::Hold, Command::FallIn, Command::Regroup, Command::TeamFollow] {
        assert!(ended.contains(&c), "{c:?} was refused");
    }
}

#[test]
fn a_refused_order_leaves_the_search_going() {
    // The box room has no door: a breach order has none to go to, and is refused
    let (mut sim, mut squad) = on(3);
    let rules = squad.team.mode;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    assert_eq!(squad.searching(), Some(false));
    let text = squad.command(&mut sim, HUMAN, Command::TeamBreach);
    assert_eq!(text, "No door");
    assert_eq!(squad.searching(), Some(false), "a refusal is no order");
    assert!(ended_for(&squad).is_empty());
    assert_eq!(squad.team.mode, rules, "the team still has its rules");
    // The same order, given, ends it
    let (mut sim, mut squad) = on(3);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    squad.command(&mut sim, HUMAN, Command::Hold);
    assert_eq!(squad.searching(), None);
    assert_eq!(squad.order(), Order::Hold);
}

#[test]
fn a_team_that_ran_its_plan_stays_held_when_the_search_ends_until_it_is_ordered() {
    use crate::plan::Step;
    for how in ["stop", "ended"] {
        let Some((mut sim, mut squad)) = slow() else { return };
        // The case as it was set up: at the pace ours moved at before `Sim::motion_clock`
        sim.motion_clock = false;
        // The doors all locked, so that the search ends in the pocket
        if how == "ended" {
            lock_all(&mut sim);
        }
        // A team on its own plan with a step waiting to run, as a team that does not follow
        squad.set_plan(0, &[Step::MoveTo { at: [24540.0, 32768.0, 33100.0], flag: 1 }], false);
        squad.command(&mut sim, HUMAN, Command::TeamSearch);
        if how == "stop" {
            spend(&mut sim, &mut squad, 1.5);
            squad.command(&mut sim, HUMAN, Command::TeamSearchStop);
        } else {
            for _ in 0..(30.0 / TICK) as usize {
                let input = stand(&sim);
                squad.tick(&mut sim, HUMAN, input);
                if squad.searching().is_none() {
                    break;
                }
            }
        }
        assert_eq!(squad.searching(), None, "{how}");
        let at = pos(&sim, squad.members[0].slot);
        spend(&mut sim, &mut squad, 6.0);
        assert!(!squad.team.stepping() && squad.team.queue.len() == 1, "{how}: the plan began a step after the search ({:?})", squad.team.current());
        assert!(flat(pos(&sim, squad.members[0].slot), at) < 60.0, "{how}: they walked on");
        assert!(matches!(squad.order(), Order::Go { reached: true, .. }), "{how}: {:?}", squad.order());
        // The next order lets the plan go on
        squad.command(&mut sim, HUMAN, Command::TeamFollow);
        squad.command(&mut sim, HUMAN, Command::TeamFollow);
        assert!(!squad.team.search_hold, "{how}");
    }
}

#[test]
fn a_member_who_fights_for_ever_does_not_freeze_the_search() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let first = squad.members[0].slot;
    // The first member holds a target every tick, which never clears; he stands and fights
    let mut stalled_at = None;
    for _ in 0..(60.0 / TICK) as usize {
        squad.members[0].target = Some(Held { npc: 0, aim: sim.eye(first), seen_at: sim.time });
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if stalled_at.is_none() && count(&squad, "stall") > 0 {
            stalled_at = Some(sim.time);
        }
    }
    let at = stalled_at.expect("no stall in 60 s: the busy time was not capped");
    assert!(at >= search::BUSY_CAP, "stalled at {at:.1} s, before the cap");
}

#[test]
fn a_leader_that_cannot_move_stalls_gives_each_sector_up_twice_and_the_search_ends_gave_up() {
    // Members are not stopped by one another's bodies (only the player's own body keeps out of
    // others), so a leader that cannot get on is made by holding him where he stands each tick, as
    // a snag in the level would, with sight off so that only walking sweeps
    let Some((mut sim, mut squad)) = cl01_pocket_at([24540.0, 32768.0, 33940.0], 90.0) else { return };
    squad.search_blind = true;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    pocket_only(&mut squad, sim.time);
    squad.take_said();
    let first = squad.members[0].slot;
    let held = pos(&sim, first);
    let mut said = Vec::new();
    for _ in 0..(400.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        sim.players[first].player = Player::new(held);
        said.extend(squad.take_said());
        if squad.searching().is_none() {
            break;
        }
    }
    println!("gave up: {:?}", told(&squad));
    assert_eq!(squad.searching(), None, "{:?}", told(&squad));
    let e = ended_for(&squad);
    assert!(e.len() == 1 && e[0].starts_with("why=gave_up"), "{e:?}");
    assert_eq!(squad.search_state(), "none", "not swept, not stopped");
    assert!(sim.players[HUMAN].message.0.starts_with("Search ended: "), "{:?}", sim.players[HUMAN].message);
    assert!(sim.players[HUMAN].message.0.ends_with("not reached"));
    assert_eq!(squad.order_caption(sim.time), Some("SEARCH ENDED"));
    assert!(said.iter().all(|s| s.line != Line::Kind(voice::K_CLEAR) && s.line != Line::Kind(sec1())), "no clear call: {said:?}");
    assert!(squad.team.search_hold, "they hold where they finished");
    // Each stall comes before a different pick, and no sector was stalled on more than twice
    let events = told(&squad);
    let sector_of = |d: &str| d.split_whitespace().next().unwrap().trim_start_matches("sector=").to_string();
    let stalls: Vec<(usize, String)> = events.iter().enumerate().filter(|(_, (w, _))| *w == "stall").map(|(i, (_, d))| (i, sector_of(d))).collect();
    assert!(stalls.len() >= 2, "{events:?}");
    assert!(stalls.iter().all(|(_, s)| stalls.iter().filter(|(_, t)| t == s).count() <= 2), "{stalls:?}");
    let sectors = squad.sectors().unwrap();
    assert!(stalls.len() <= 2 * sectors);
    assert!(events.iter().any(|(w, d)| *w == "gave_up" && d.contains("left=") && d.contains(":given_up")), "the log names what was given up: {events:?}");
    assert!(squad.relocated <= 12, "{} put somewhere else", squad.relocated);
}

#[test]
fn a_portals_bar_follows_its_doors_state() {
    let Some((mut sim, _)) = level("cl01") else { return };
    // Start with unlocked doors so door `a` tests the open/shut transitions before this test locks it
    sim.gadgets.locked.clear();
    let portals = sim.level.portals().len();
    // A door that sits in a portal
    let a = sim.doors.iter().position(|d| d.portal.is_some_and(|p| p < portals)).expect("cl01 has doors in doorways");
    let p = sim.doors[a].portal.unwrap();
    let set = |sim: &mut Sim, d: usize, open: f32| {
        sim.door_states[d].open = open;
        sim.door_states[d].head(open > 0.5);
    };
    set(&mut sim, a, 0.0);
    assert!(shut_portals(&sim)[p], "shut");
    set(&mut sim, a, 0.49);
    assert!(shut_portals(&sim)[p], "less than half open counts shut");
    set(&mut sim, a, 1.0);
    assert!(!shut_portals(&sim)[p], "open past half");
    sim.gadgets.locked.push(a);
    assert!(shut_portals(&sim)[p], "locked, however far open");
    sim.gadgets.locked.clear();
    // A blown door stays open, and is not barred
    sim.gadgets.blown.push(a);
    assert!(!shut_portals(&sim)[p], "blown open");
    sim.gadgets.blown.clear();
    // A double door: a second leaf in the same portal; one leaf open is a way through
    let b = (0..sim.doors.len()).find(|&d| d != a && sim.doors[d].portal != Some(p)).unwrap();
    let other = sim.doors[b].portal;
    sim.doors[b].portal = Some(p);
    set(&mut sim, a, 0.0);
    set(&mut sim, b, 1.0);
    assert!(!shut_portals(&sim)[p], "one leaf open");
    // One leaf open and the other locked: still a way through, by the open leaf
    sim.gadgets.locked.push(a);
    assert!(!shut_portals(&sim)[p], "one leaf open, the other locked");
    // Open but locked is not a way through, and nor is shut
    sim.gadgets.locked.clear();
    sim.gadgets.locked.push(b);
    assert!(shut_portals(&sim)[p], "the open leaf is locked, the other shut");
    sim.gadgets.locked.clear();
    set(&mut sim, b, 0.0);
    assert!(shut_portals(&sim)[p], "both leaves shut");
    sim.doors[b].portal = other;
}

#[test]
fn a_go_code_a_status_and_a_rules_change_do_not_end_the_search() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.team.mode = RoeMode::Recon;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    spend(&mut sim, &mut squad, 2.0);
    for c in [Command::GoCode(0), Command::TeamStatus, Command::TeamHoldControl, Command::TeamSniperControl, Command::Select] {
        squad.command(&mut sim, HUMAN, c);
        assert_eq!(squad.searching(), Some(false), "{c:?}");
    }
    // The mode a player cycles to while it searches takes at once, and stays after it
    squad.command(&mut sim, HUMAN, Command::TeamRoe);
    assert_eq!(squad.team.mode, RoeMode::Escort);
    squad.command(&mut sim, HUMAN, Command::TeamSearchStop);
    assert_eq!(squad.team.mode, RoeMode::Escort, "recon cycles to escort");
    assert!(ended_for(&squad).len() == 1);
}

#[test]
fn asked_again_a_search_keeps_going_and_only_changes_how_carefully() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    spend(&mut sim, &mut squad, 1.0);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearchCareful), "Search carefully");
    assert_eq!((squad.searching(), squad.search_state()), (Some(true), "careful"));
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "Search");
    assert_eq!(squad.searching(), Some(false));
    assert_eq!(count(&squad, "start"), 1, "one search, not three");
    assert!(ended_for(&squad).is_empty());
}

#[test]
fn the_run_team_tail_never_sends_a_searching_team_back_to_follow() {
    // A team that runs its own plan, with a step waiting
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.set_plan(0, &[crate::plan::Step::MoveTo { at: [-300.0, 0.0, 300.0], flag: 1 }], false);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    for _ in 0..(20.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.searching().is_some() {
            assert!(matches!(squad.order(), Order::Go { .. }), "{:?}", squad.order());
            assert!(!matches!(squad.team.current(), Some(crate::plan::Step::MoveTo { .. })), "the plan began a step under the search");
            assert_eq!(squad.team.queue.iter().filter(|q| !q.order).count(), 1, "the plan's step waits");
        }
    }
    assert!(!said(&squad, "entered").is_empty(), "the team went through a door in that time");
}

#[test]
fn two_runs_of_a_search_end_in_the_same_place() {
    let run = || {
        let (mut sim, mut squad) = slow()?;
        squad.command(&mut sim, HUMAN, Command::TeamSearch);
        spend(&mut sim, &mut squad, 40.0);
        let places: Vec<V3> = squad.members.iter().map(|m| pos(&sim, m.slot)).collect();
        Some((places, squad.search_state(), told(&squad), sim.checksum()))
    };
    let (a, b) = (run(), run());
    assert_eq!(a, b);
    assert!(a.is_none_or(|a| !a.2.is_empty()));
}

#[test]
fn a_search_runs_under_the_elite_team_too() {
    let Some((mut sim, mut squad)) = slow() else { return };
    sim.free_doors = true;
    squad.set_ai(RainbowAi::Elite, 7);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let first = squad.members[0].slot;
    let from = pos(&sim, first);
    let mut led = 0.0f32;
    // Through its doors: the elite team's door entry (its own opener, its own press filter)
    let seen = drive(&mut sim, &mut squad, 60.0, |sim, squad| {
        let _ = (sim, squad);
        false
    });
    led = led.max(flat(pos(&sim, first), from));
    println!("elite: {:?}", told(&squad));
    assert!(led > 150.0, "the elite team's first member only went {led:.0}");
    let entries = said(&squad, "entry");
    assert!(entries.len() >= 2, "{entries:?}");
    assert!(said(&squad, "entered").iter().all(|(_, d)| field(d, "opened") == "true"), "{:?}", said(&squad, "entered"));
    assert_eq!(seen.stray_press, None);
    assert!(!seen.overlap);
    assert!(said(&squad, "stall").is_empty() && said(&squad, "barred").is_empty(), "{:?}", told(&squad));
    assert_eq!(squad.searching(), Some(false));
}

#[test]
fn a_search_with_everyone_down_retires_and_gives_the_rules_back() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.team.speed = RoeSpeed::Cautious;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    spend(&mut sim, &mut squad, 1.0);
    for m in &squad.members {
        sim.players[m.slot].hp = 0.0;
    }
    spend(&mut sim, &mut squad, 0.5);
    assert_eq!(squad.searching(), None);
    assert_eq!((squad.team.mode, squad.team.speed), (RoeMode::Engage, RoeSpeed::Cautious));
    assert!(ended_for(&squad).iter().any(|d| d.starts_with("why=retired")), "{:?}", told(&squad));
}

#[test]
fn a_takeover_of_a_searching_team_ends_its_search() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    spend(&mut sim, &mut squad, 1.0);
    squad.switch(&mut sim, HUMAN);
    assert_eq!(squad.searching(), None);
    assert!(ended_for(&squad).iter().any(|d| d.starts_with("why=takeover")), "{:?}", told(&squad));
}

#[test]
fn a_door_in_no_doorway_bars_no_portal() {
    let (mut sim, _squad) = on(2);
    let portals = sim.level.portals().len();
    assert_eq!(shut_portals(&sim), vec![false; portals]);
    super::super::tests::add_door(&mut sim, [0.0, 0.0, 0.0]);
    assert_eq!(shut_portals(&sim), vec![false; portals]);
}

// ---- cl01

/// cl01 with no terrorists and the team at `at` facing `yaw`, with three teammates beside the
/// player; rooms 106 and 107 hold six sectors that the open doorways join, and the shut doors cut
/// the rest off
fn cl01_pocket_at(at: V3, yaw: f32) -> Option<(Sim, Squad)> {
    let (mut sim, _) = level("cl01")?;
    // These search fixtures assume unlocked doors and lock specific doors themselves when testing bars
    sim.gadgets.locked.clear();
    sim.npcs.retain(|n| n.mind.is_none());
    // As a card's `terrorists none`: the mission's rules go with its terrorists
    sim.rules = None;
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    let floor = sim.world.ground_at(at[0], at[2], at[1] + 100.0).unwrap_or(at[1]);
    let feet = [at[0], floor, at[2]];
    sim.players[HUMAN].player = Player::new(feet);
    sim.players[HUMAN].look.0 = crate::sim::quantize(yaw);
    let nav = Navigation::for_squad_from(&sim, "data/map/cl01/cl01.map", &[feet]);
    let mut squad = Squad::new(Some(nav));
    squad.search_as_before = true;
    squad.walk_sweeps_blind = true;
    let near: Vec<V3> = (0..3).map(|k| [feet[0] - 100.0 - 60.0 * k as f32, feet[1], feet[2] - 90.0]).collect();
    assert_eq!(squad.enlist_at(&mut sim, HUMAN, &near, 3).len(), 3);
    squad.place_team(&mut sim, HUMAN);
    squad.set_plan(0, &[], true);
    Some((sim, squad))
}

#[test]
fn on_cl01_a_search_sweeps_the_open_rooms_and_ends_swept_holding() {
    let Some((mut sim, mut squad)) = slow() else { return };
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "Search");
    // The pocket alone: with doors to go through, the whole level is a long search (see the door tests)
    pocket_only(&mut squad, sim.time);
    squad.take_said();
    let mut done = None;
    for _ in 0..(120.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.searching().is_none() {
            done = Some(sim.time);
            break;
        }
    }
    let at = done.unwrap_or_else(|| panic!("never ended: {} of {:?} swept, {:?}", squad.sectors_swept().unwrap_or(0), squad.sectors(), told(&squad)));
    println!("cl01: swept {} of {:?} sectors, ended {at:.1} s in: {:?}", squad.sectors_swept().unwrap_or(0), squad.sectors(), told(&squad));
    assert_eq!(squad.search_state(), "swept", "{:?}", told(&squad));
    assert!(squad.sectors_swept().unwrap_or(0) > 3);
    let Order::Go { reached: true, .. } = squad.order() else { panic!("{:?}", squad.order()) };
    assert_eq!(sim.players[HUMAN].message.0, "Area secure");
    assert!(squad.take_said().iter().any(|s| s.line == Line::Kind(voice::K_CLEAR)));
}

/// The doorway between rooms 106 and 107 of cl01, with the team on the 106 side on clear floor, the
/// player behind them, and `bodies` still players standing across the doorway: (sim, squad, the
/// doorway's middle, the unit across it toward 107, its portal, the bodies and where they stand)
#[allow(clippy::type_complexity)]
fn blocked_doorway(bodies: usize) -> Option<(Sim, Squad, V3, [f32; 2], u32, Vec<(usize, V3)>)> {
    let (mut sim, mut squad) = cl01_pocket_at([24540.0, 32768.0, 33060.0], 0.0)?;
    let nav = squad.nav.clone().unwrap();
    let mut doorway = None;
    'find: for i in 0..nav.grid.len() as u32 {
        if nav.grid.room_of(i) != 106 {
            continue;
        }
        for (j, _, tag) in nav.grid.links_of(i) {
            if let (Some(portal), true) = (tag, nav.grid.room_of(j) == 107) {
                let (a, b) = (nav.grid.at(i), nav.grid.at(j));
                doorway = Some(([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0], a, b, portal));
                break 'find;
            }
        }
    }
    let (mid, a, b, portal) = doorway.expect("rooms 106 and 107 are joined by a doorway");
    let along = [b[0] - a[0], b[2] - a[2]];
    let len = (along[0] * along[0] + along[1] * along[1]).sqrt();
    let unit = [along[0] / len, along[1] / len];
    let side = |p: V3| (p[0] - mid[0]) * unit[0] + (p[2] - mid[2]) * unit[1];
    // Places of the grid in room 106, behind the doorway and near it, apart from one another
    let mut behind: Vec<V3> = (0..nav.grid.len() as u32).filter(|&i| nav.grid.room_of(i) == 106).map(|i| nav.grid.at(i)).filter(|&p| side(p) < -60.0 && flat(p, mid) < 1400.0).collect();
    behind.sort_by(|x, y| flat(*x, mid).total_cmp(&flat(*y, mid)));
    let mut spots: Vec<V3> = Vec::new();
    for p in behind {
        if spots.iter().all(|q| flat(*q, p) > 60.0) {
            spots.push(p);
        }
        if spots.len() == 3 {
            break;
        }
    }
    assert_eq!(spots.len(), 3, "room 106 has floor behind its doorway (mid {mid:?}, a {a:?}, b {b:?})");
    for (k, spot) in spots.iter().enumerate() {
        assert!(sim.world.wall_clearance(&Player::new(*spot)) >= 0.0, "member start {k} is in a wall");
        let slot = squad.members[k].slot;
        sim.players[slot].player = Player::new(*spot);
    }
    sim.players[HUMAN].player = Player::new([a[0] - unit[0] * 600.0, a[1], a[2] - unit[1] * 600.0]);
    let perp = [-unit[1], unit[0]];
    let at = |o: f32| [mid[0] + perp[0] * o, mid[1], mid[2] + perp[1] * o];
    let offsets: &[f32] = if bodies >= 5 { &[-90.0, -45.0, 0.0, 45.0, 90.0] } else { &[-45.0, 0.0, 45.0] };
    let made: Vec<(usize, V3)> = offsets.iter().map(|&o| (sim.add_player(at(o)).expect("a slot for a body"), at(o))).collect();
    Some((sim, squad, mid, unit, portal, made))
}

#[test]
fn a_leader_goes_through_a_doorway_with_still_players_in_it_to_the_far_room() {
    let Some((mut sim, mut squad, mid, unit, portal, bodies)) = blocked_doorway(3) else { return };
    let first = squad.members[0].slot;
    let side = |p: V3| (p[0] - mid[0]) * unit[0] + (p[2] - mid[2]) * unit[1];
    assert!(side(pos(&sim, first)) < 0.0);
    // Sight would sweep the far room from where they stand: only walking does here
    squad.search_blind = true;
    sim.player_bodies = true;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    pocket_only(&mut squad, sim.time);
    let (mut came_near, mut past, mut crossed) = (false, false, false);
    for _ in 0..(60.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        // The bodies stand where they are put, as players who do nothing do
        for (slot, at) in &bodies {
            sim.players[*slot].player = Player::new(*at);
        }
        let at = pos(&sim, first);
        crossed |= squad.members[0].nav.as_ref().is_some_and(|n| n.crosses(portal));
        came_near |= flat(at, mid) < 150.0;
        past |= came_near && side(at) > 40.0;
    }
    let told = told(&squad);
    let sector_of = |d: &str| d.split_whitespace().next().unwrap().trim_start_matches("sector=").parse::<usize>().unwrap();
    let picks: Vec<(usize, usize)> = told.iter().enumerate().filter(|(_, (w, _))| *w == "pick").map(|(i, (_, d))| (i, sector_of(d))).collect();
    let stalls: Vec<(usize, usize)> = told.iter().enumerate().filter(|(_, (w, _))| *w == "stall").map(|(i, (_, d))| (i, sector_of(d))).collect();
    println!("doorway: near {came_near} past {past} crossed {crossed} picks {picks:?} stalls {stalls:?} relocated {} told {told:?}", squad.relocated);
    let sweep = squad.sweep.as_ref().unwrap();
    let (_, first_pick) = picks[0];
    assert_eq!(sweep.sector(first_pick).room, 107, "the first pick is on the far side");
    assert!(crossed, "the way to it crosses the doorway's portal");
    // Members are not stopped by the bodies of others (only the player's own body keeps out of them),
    // so he comes to the middle of the doorway and ends on the far side
    assert!(came_near && past, "near {came_near}, past {past}");
    assert!(stalls.is_empty(), "{stalls:?}");
    assert!(squad.relocated <= 6, "{} members were put somewhere else", squad.relocated);
}

// ---- shut and locked doors

/// What the search said, each with its time: (when, detail), of the telemetry word `what`
fn said(squad: &Squad, what: &str) -> Vec<(f32, String)> {
    squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { t, step, what: w, detail, .. } if step == "Search" && *w == what => Some((*t, detail.clone())),
        _ => None,
    }).collect()
}

/// The telemetry of the steps the team ran: (when, step, what, detail)
fn steps_told(squad: &Squad) -> Vec<(f32, String, &'static str, String)> {
    squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { t, step, what, detail, .. } if step != "Search" => Some((*t, step.clone(), *what, detail.clone())),
        _ => None,
    }).collect()
}

/// When the step `name` was done, after `since`
fn done_after(squad: &Squad, name: &str, since: f32) -> Option<f32> {
    steps_told(squad).iter().find(|(t, s, w, _)| *t >= since && s == name && *w == "done").map(|x| x.0)
}

/// The value of `key=` in an event's detail
fn field(detail: &str, key: &str) -> String {
    detail.split_whitespace().find_map(|w| w.strip_prefix(&format!("{key}="))).unwrap_or("").to_string()
}

fn door_named(sim: &Sim, name: &str) -> usize {
    sim.doors.iter().position(|d| d.name == name).unwrap_or_else(|| panic!("no door {name}"))
}

/// Whether a door entry's step is running or waiting
fn stepping(squad: &Squad) -> bool {
    squad.team.stepping() || squad.team.queue.iter().any(|q| q.order)
}

/// Every door of the level is locked
fn lock_all(sim: &mut Sim) {
    for d in 0..sim.doors.len() {
        sim.gadgets.locked.push(d);
    }
}

/// A gun from the kit files, when the data is here
fn kit_gun(file: &str) -> Option<std::rc::Rc<crate::weapon::Weapon>> {
    crate::weapon::read(std::path::Path::new(&format!("data/kit/{file}"))).ok().map(std::rc::Rc::new)
}

/// What a run of the search did about doors, tick by tick
#[derive(Default)]
struct Doors {
    /// The most any door was open before the first entry was made
    open_before_entry: f32,
    /// A member pressed use while no door entry was under way
    stray_press: Option<(f32, usize)>,
    /// The doors that were ever open or opening, by index
    moved: Vec<usize>,
    /// An entry began while another was still under way
    overlap: bool,
}

/// Runs the team for `seconds` (or until `until` says so), noting what its doors did
fn drive(sim: &mut Sim, squad: &mut Squad, seconds: f32, mut until: impl FnMut(&mut Sim, &mut Squad) -> bool) -> Doors {
    let mut seen = Doors::default();
    // The events are read as they come, once each
    let (mut cursor, mut entries) = (squad.events.len(), said(squad, "entry").len());
    for _ in 0..(seconds / TICK).round() as usize {
        let was_stepping = stepping(squad);
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
        let new = squad.events[cursor..].iter().filter(|e| matches!(e, AiEvent::Team { step, what: "entry", .. } if step == "Search")).count();
        cursor = squad.events.len();
        entries += new;
        if new > 0 && was_stepping {
            seen.overlap = true;
        }
        // A press of use outside an entry that is at a shut doorway (the other leaf of a doorway that is
        // open already, and the doors that are in no doorway, are the members' own to open as before)
        if !stepping(squad) {
            for m in squad.members.iter().filter(|m| squad.inputs[m.slot].use_key) {
                let (yaw, pitch) = m.gunner.facing();
                let f = movement::forward(yaw, pitch);
                let door = door_target(sim.eye(m.slot), [f[0], f[1], -f[2]], &sim.doors, &sim.door_states);
                let at_shut_doorway = door.and_then(|k| sim.doors[k].portal).is_some_and(|p| (0..sim.doors.len()).all(|d| sim.doors[d].portal != Some(p) || sim.door_states[d].open < 0.5));
                if at_shut_doorway {
                    seen.stray_press.get_or_insert((sim.time, m.slot));
                }
            }
        }
        for d in 0..sim.doors.len() {
            let s = &sim.door_states[d];
            if s.open > 0.0 || s.opening {
                if !seen.moved.contains(&d) {
                    seen.moved.push(d);
                }
                if entries == 0 {
                    seen.open_before_entry = seen.open_before_entry.max(s.open);
                }
            }
        }
        if until(sim, squad) {
            break;
        }
    }
    seen
}

#[test]
fn a_shut_door_on_the_way_is_opened_and_the_room_cleared_before_going_on() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    // The moment of the first entry: when, the door, where the leader stood, the door's state, what was swept
    let mut at_entry = None;
    let seen = drive(&mut sim, &mut squad, 240.0, |sim, squad| {
        if at_entry.is_none() {
            if let Some((t, detail)) = said(squad, "entry").first() {
                let d = door_named(sim, &field(detail, "door"));
                at_entry = Some((*t, d, flat(pos(sim, squad.members[0].slot), sim.doors[d].center(0.0)), sim.door_states[d].open, squad.sectors_swept().unwrap_or(0)));
            }
        }
        // Done when the room behind the door was cleared and the team has picked on from it
        at_entry.is_some_and(|(t, ..)| done_after(squad, "ClearRoom", t).is_some_and(|c| said(squad, "pick").iter().any(|(p, _)| *p > c)))
    });
    let entries = said(&squad, "entry");
    println!("entries {entries:?}\nsteps {:?}\nsearch {:?}", steps_told(&squad), told(&squad));
    let (t, door, near, open_then, swept_then) = at_entry.expect("no door entry was made");
    let (_, detail) = &entries[0];
    assert_eq!(field(detail, "kind"), "open", "no hostages, no contacts: it is opened: {detail}");
    // The leader stopped short of the shut door, which no one had touched
    assert!(near <= 260.0, "the leader stood {near:.0} from the door");
    // (the tick that made the entry was the one that began the opening)
    assert!(open_then < 0.1, "the door was shut when the entry began: {open_then}");
    assert_eq!(seen.open_before_entry, 0.0, "a door was opened before the entry");
    assert_eq!(seen.stray_press, None, "someone pressed a door outside an entry");
    // Open, then clear, in that order, and the search goes on after
    let opened = done_after(&squad, "ManipulateObject", t).expect("the door was never opened by its step");
    let cleared = done_after(&squad, "ClearRoom", t).expect("the room was never cleared");
    assert!(opened <= cleared, "opened {opened}, cleared {cleared}");
    assert!(sim.door_states[door].open > 0.5 || sim.door_states[door].target() > 0.5, "the door is open");
    assert!(said(&squad, "stall").iter().all(|(s, _)| *s < t || *s > cleared), "a stall during the entry: {:?}", said(&squad, "stall"));
    assert!(said(&squad, "pick").iter().any(|(p, _)| *p > cleared), "the search did not go on after the room was cleared");
    assert!(squad.sectors_swept().unwrap_or(0) > swept_then, "no sector was swept after the entry ({swept_then} then)");
}

#[test]
fn two_doors_in_a_row_are_entered_one_after_the_other_and_the_search_then_goes_on() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let seen = drive(&mut sim, &mut squad, 300.0, |_, squad| {
        let entries = said(squad, "entry");
        entries.len() >= 2 && done_after(squad, "ClearRoom", entries[1].0).is_some()
    });
    let entries = said(&squad, "entry");
    println!("entries {entries:?}\nsteps {:?}", steps_told(&squad));
    assert!(entries.len() >= 2, "only {} entries in 300 s: {:?}", entries.len(), told(&squad));
    assert!(!seen.overlap, "a second entry began while the first was under way");
    let doors: Vec<String> = entries.iter().map(|(_, d)| field(d, "door")).collect();
    assert_ne!(doors[0], doors[1], "the same door twice: {doors:?}");
    // The second began after the first one's room was cleared, and a pick came between
    let first_cleared = done_after(&squad, "ClearRoom", entries[0].0).expect("the first room was cleared");
    assert!(entries[1].0 >= first_cleared, "the second entry began at {} before the first room was cleared at {first_cleared}", entries[1].0);
    assert!(said(&squad, "pick").iter().any(|(t, _)| *t > first_cleared && *t <= entries[1].0), "no pick between the two entries");
    assert!(done_after(&squad, "ClearRoom", entries[1].0).is_some());
    assert_eq!(seen.stray_press, None);
}

#[test]
fn a_door_that_is_not_on_the_teams_way_is_never_touched_and_the_others_open_only_by_an_entry() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let seen = drive(&mut sim, &mut squad, 90.0, |_, _| false);
    let entered: Vec<usize> = said(&squad, "entry").iter().map(|(_, d)| door_named(&sim, &field(d, "door"))).collect();
    println!("entered {entered:?}, moved {:?}", seen.moved);
    assert!(!seen.moved.is_empty() && !entered.is_empty(), "the team went through no door in 90 s");
    // Every door that moved is in a doorway an entry was made at (its other leaf is walked through
    // once the doorway is open), and nothing else was opened or pressed
    let entered_portals: Vec<Option<usize>> = entered.iter().map(|&d| sim.doors[d].portal).collect();
    assert!(seen.moved.iter().all(|&d| entered_portals.contains(&sim.doors[d].portal)), "doors that moved: {:?}, entered: {entered:?}", seen.moved);
    assert_eq!(seen.open_before_entry, 0.0);
    assert_eq!(seen.stray_press, None, "a press outside an entry");
    // The shut doors beside the pocket whose doorway was not entered stay as they were
    let beside: Vec<usize> = (0..sim.doors.len()).filter(|&d| flat(sim.doors[d].center(0.0), [24540.0, 32768.0, 33940.0]) < 1500.0 && !entered_portals.contains(&sim.doors[d].portal)).collect();
    assert!(!beside.is_empty());
    assert!(beside.iter().all(|&d| sim.door_states[d].open == 0.0 && sim.door_states[d].target() == 0.0), "a door that was not entered moved");
}

#[test]
fn a_door_locked_with_nothing_to_open_it_is_barred_once_and_never_touched() {
    // Find the door the team goes to first, then lock it and send the team again
    let first = {
        let Some((mut sim, mut squad)) = slow() else { return };
        squad.command(&mut sim, HUMAN, Command::TeamSearch);
        drive(&mut sim, &mut squad, 120.0, |_, squad| !said(squad, "entry").is_empty());
        field(&said(&squad, "entry").first().expect("a first entry").1, "door")
    };
    let Some((mut sim, mut squad)) = slow() else { return };
    let d = door_named(&sim, &first);
    sim.gadgets.locked.push(d);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let portal = sim.doors[d].portal.unwrap() as u32;
    let mut crossed_after = None;
    let seen = drive(&mut sim, &mut squad, 120.0, |sim, squad| {
        // Once it is barred, no way of any member crosses it
        if !said(squad, "barred").is_empty() && squad.members.iter().any(|m| m.nav.as_ref().is_some_and(|n| n.crosses(portal))) {
            crossed_after.get_or_insert(sim.time);
        }
        !said(squad, "barred").is_empty() && said(squad, "pick").len() >= 3
    });
    assert_eq!(crossed_after, None, "a member's way crossed the barred door");
    let barred = said(&squad, "barred");
    println!("barred {barred:?}, told {:?}", told(&squad));
    // One event for that door, whatever the team did next, and it was never entered
    assert_eq!(barred.iter().filter(|(_, b)| field(b, "door") == first).count(), 1, "{barred:?}");
    assert!(said(&squad, "entry").iter().all(|(_, e)| field(e, "door") != first), "{:?}", said(&squad, "entry"));
    assert!(sim.gadgets.locked.contains(&d), "the door was unlocked");
    assert!(!seen.moved.contains(&d), "the locked door moved");
    assert_eq!(sim.door_states[d].open, 0.0);
    assert_eq!(seen.stray_press, None);
    // The search went on by another way
    assert!(said(&squad, "pick").len() >= 2, "{:?}", told(&squad));
}

#[test]
fn a_room_with_every_door_locked_and_no_breacher_has_each_barred_once_and_the_search_ends_not_reached() {
    let Some((mut sim, mut squad)) = slow() else { return };
    // The case as it was set up: at the pace ours moved at before `Sim::motion_clock`
    sim.motion_clock = false;
    lock_all(&mut sim);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    squad.take_said();
    let seen = drive(&mut sim, &mut squad, 60.0, |_, squad| squad.searching().is_none());
    let barred = said(&squad, "barred");
    println!("barred {barred:?}\nsearch {:?}", told(&squad));
    assert!(squad.searching().is_none(), "the search never ended in 60 s: {:?}", told(&squad));
    // Each door that was tried was barred once, none was entered or moved, all stay locked
    assert!(!barred.is_empty());
    let names: Vec<String> = barred.iter().map(|(_, d)| field(d, "door")).collect();
    let mut once = names.clone();
    once.sort();
    once.dedup();
    assert_eq!(names.len(), once.len(), "a door was barred twice: {names:?}");
    assert!(said(&squad, "entry").is_empty());
    assert!(seen.moved.is_empty(), "doors moved: {:?}", seen.moved);
    assert_eq!(sim.gadgets.locked.len(), sim.doors.len());
    assert_eq!(seen.stray_press, None);
    // Not "secure": rooms behind the locked doors were never searched
    let e = ended_for(&squad);
    assert!(e.len() == 1 && e[0].starts_with("why=gave_up"), "{e:?}");
    assert!(sim.players[HUMAN].message.0.starts_with("Search ended: "), "{:?}", sim.players[HUMAN].message);
    assert!(sim.players[HUMAN].message.0.ends_with("not reached"));
    assert!(squad.take_said().iter().all(|s| s.line != Line::Kind(voice::K_CLEAR) && s.line != Line::Kind(sec1())));
    // They hold where they finished
    assert!(squad.team.search_hold);
}

#[test]
fn a_locked_door_with_a_shotgun_on_the_team_is_shot_open() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    let Some((mut sim, mut squad)) = slow() else { return };
    lock_all(&mut sim);
    let gunner = squad.members[1].slot;
    sim.arm(gunner, &[(shotgun, 3)]);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    // Until a lock was shot open and the room behind it cleared
    let shot = |squad: &Squad| steps_told(squad).iter().filter(|(_, s, _, d)| s == "BreachDoor" && d.contains(&format!("slot {gunner} shot the lock"))).map(|x| x.0).next();
    drive(&mut sim, &mut squad, 240.0, |_, squad| shot(squad).is_some_and(|t| done_after(squad, "ClearRoom", t).is_some()));
    let entries = said(&squad, "entry");
    println!("entries {entries:?}\nbarred {:?}\nsteps {:?}", said(&squad, "barred"), steps_told(&squad));
    assert!(!entries.is_empty(), "no entry in 240 s: {:?}", told(&squad));
    // Every entry at a locked door is a breach, never an open or a grenade
    assert!(entries.iter().all(|(_, d)| field(d, "kind") == "breach"), "{entries:?}");
    // The shotgun's owner shot a lock, which gave the door way, and the room behind it was cleared
    let t = shot(&squad).expect("nobody shot a lock open");
    let (_, detail) = entries.iter().rev().find(|(t0, _)| *t0 <= t).expect("an entry before the shot");
    // (the leaf that was shot is the doorway's first, which may not be the one the leader came to)
    let portal = sim.doors[door_named(&sim, &field(detail, "door"))].portal;
    let leaves: Vec<usize> = (0..sim.doors.len()).filter(|&d| sim.doors[d].portal == portal).collect();
    assert!(leaves.iter().any(|&d| !sim.gadgets.locked.contains(&d) && sim.door_states[d].open > 0.5), "no leaf of the doorway was shot open: {leaves:?}");
    assert!(done_after(&squad, "ClearRoom", t).is_some());
    // The door that was shot was not barred, and no door was ever barred while a shotgun was there to breach it
    assert!(said(&squad, "barred").iter().all(|(_, b)| field(b, "door") != field(detail, "door")));
    assert!(said(&squad, "barred").iter().all(|(_, b)| field(b, "why") != "locked_no_breacher"), "{:?}", said(&squad, "barred"));
}

#[test]
fn stop_during_a_door_entry_leaves_the_team_clean() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    let Some((mut sim, mut squad)) = slow() else { return };
    lock_all(&mut sim);
    let gunner = squad.members[1].slot;
    sim.arm(gunner, &[(shotgun, 3)]);
    squad.team.speed = RoeSpeed::Cautious;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    // Into the entry, a second after it began: the shooter is on his way to the lock
    let mut began = None;
    for _ in 0..(150.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if began.is_none() && stepping(&squad) {
            began = Some(sim.time);
        }
        if began.is_some_and(|b| sim.time >= b + 1.0) {
            break;
        }
    }
    assert!(began.is_some(), "no entry began: {:?}", told(&squad));
    assert!(stepping(&squad), "the entry was over in a second");
    let door = door_named(&sim, &field(&said(&squad, "entry")[0].1, "door"));
    let target = sim.door_states[door].target();
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearchStop), "Search stopped");
    // Nothing of the entry is left
    assert!(!squad.team.stepping(), "a step is still under way");
    assert!(squad.team.queue.iter().all(|q| !q.order), "a step of the entry is still queued");
    assert!(squad.scripts.is_empty() && squad.spots.is_empty());
    assert!(matches!(squad.order(), Order::Go { reached: true, .. }), "{:?}", squad.order());
    assert_eq!((squad.team.mode, squad.team.speed), (RoeMode::Engage, RoeSpeed::Cautious));
    assert_eq!(squad.search_state(), "stopped");
    // For the next two seconds no one presses a door or fires, and the door does what it did
    for _ in 0..(2.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        for m in &squad.members {
            assert!(!squad.inputs[m.slot].use_key, "member {} pressed use after the stop", m.slot);
        }
        assert!(!squad.inputs[gunner].fire, "the shooter fired after the stop");
        assert!(squad.scripts.is_empty() && squad.spots.is_empty());
        assert_eq!(sim.door_states[door].target(), target, "the door was worked after the stop");
    }
    assert!(!stepping(&squad));
}

#[test]
fn a_team_that_runs_its_plan_never_starts_a_plan_step_under_a_search_not_even_after_an_entry() {
    use crate::plan::Step;
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.set_plan(0, &[Step::MoveTo { at: [24540.0, 32768.0, 33100.0], flag: 1 }, Step::WaitFor { code: 0 }], false);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let mut plan_step = None;
    drive(&mut sim, &mut squad, 40.0, |sim, squad| {
        if squad.team.current().is_some_and(|s| matches!(s, Step::MoveTo { .. } | Step::WaitFor { .. })) {
            plan_step.get_or_insert(sim.time);
        }
        false
    });
    println!("{:?}", said(&squad, "entered"));
    assert!(!said(&squad, "entered").is_empty(), "no entry settled in 40 s: {:?}", told(&squad));
    assert_eq!(plan_step, None, "a plan step began under the search");
    assert_eq!(squad.team.queue.len(), 2, "the plan's steps wait");
    // Every entry that was made settled: none is still under way for want of an end
    assert!(said(&squad, "barred").is_empty(), "{:?}", said(&squad, "barred"));
}

#[test]
fn a_searching_team_is_never_sent_over_a_ladder_link() {
    let Some((mut sim, mut squad)) = slow() else { return };
    let nav = squad.nav.clone().unwrap();
    // The grid has ladder links on this level (the trellis among them), or the test says nothing
    let links = (0..nav.grid.len() as u32).flat_map(|i| nav.grid.links_of(i).into_iter().filter(|l| l.2.is_some_and(|t| crate::sim::nav::ladder_of(t).is_some())).collect::<Vec<_>>()).count();
    println!("cl01: {links} ladder links in the grid, {} ladders", sim.ladders.len());
    if links == 0 {
        return;
    }
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let mut climbing = None;
    let mut ways = None;
    for _ in 0..(450.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        for m in &squad.members {
            if sim.players[m.slot].ladder.is_some() {
                climbing.get_or_insert((sim.time, m.slot));
            }
            if m.nav.as_ref().is_some_and(|n| n.climbs()) {
                ways.get_or_insert((sim.time, m.slot));
            }
        }
        if squad.searching().is_none() {
            break;
        }
    }
    assert_eq!(climbing, None, "a member mounted a ladder");
    assert_eq!(ways, None, "a member had a way over a ladder");
    // No pick lies on the far side of a ladder: a flood that may not climb reaches every sector picked
    let sweep = squad.sweep.as_ref().unwrap();
    let picks: Vec<usize> = said(&squad, "pick").iter().map(|(_, d)| field(d, "sector").parse().unwrap()).collect();
    assert!(!picks.is_empty());
    let feet = pos(&sim, HUMAN);
    let rooms = sim.standing_rooms(feet, None).0;
    let blockers = crate::sim::nav::Blockers::capture(&sim.world, sim.panes.len(), &[]).forbid_ladders(true);
    let start = nav.grid.attach_place(&sim.world, feet, &rooms).expect("a place");
    let mut flood = crate::sim::nav::Flood::new();
    flood.reset(start, None);
    while !flood.step(&nav.grid, &sim.world, &blockers, &[], &mut 20_000) {}
    let across: Vec<usize> = picks.iter().copied().filter(|&s| !flood.paths.cost[sweep.sector(s).node as usize].is_finite()).collect();
    assert!(across.is_empty(), "picks across a ladder: {across:?}");
}

#[test]
fn on_cl01_the_whole_level_is_swept_through_its_doors_and_the_team_calls_it_secure() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    squad.take_said();
    let seen = drive(&mut sim, &mut squad, 900.0, |_, squad| squad.searching().is_none());
    let entries = said(&squad, "entry");
    println!("cl01: ended {} at {:.0} s with {:?} of {:?} swept, {} entries, {} stalls, {} barred", squad.search_state(), sim.time, squad.sectors_swept(), squad.sectors(), entries.len(), said(&squad, "stall").len(), said(&squad, "barred").len());
    let stuck: Vec<(f32, usize, V3, bool)> = squad.events.iter().filter_map(|e| match e { AiEvent::MemberStuck { t, slot, at, put_back, .. } => Some((*t, *slot, *at, *put_back)), _ => None }).collect();
    println!("cl01: stuck events {stuck:?}, relocated {}", squad.relocated);
    assert_eq!(squad.search_state(), "swept", "{:?}", ended_for(&squad));
    assert_eq!(squad.sectors_swept(), squad.sectors());
    assert_eq!(sim.players[HUMAN].message.0, "Area secure");
    assert!(squad.take_said().iter().any(|s| s.line == Line::Kind(voice::K_CLEAR)));
    // Through its doors: every one by an entry (a shut door, no hostages, no contacts, no locks: opened), none stuck
    assert!(entries.len() >= 10, "{} entries", entries.len());
    assert!(entries.iter().all(|(_, d)| field(d, "kind") == "open"));
    assert!(said(&squad, "stall").is_empty() && said(&squad, "barred").is_empty(), "{:?} {:?}", said(&squad, "stall"), said(&squad, "barred"));
    assert_eq!(seen.stray_press, None);
    assert!(!seen.overlap);
    assert!(squad.relocated <= 12, "{} members put somewhere else", squad.relocated);
}

#[test]
fn an_order_given_during_a_door_entry_takes_the_entry_away_whole() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    for command in [Command::Hold, Command::FallIn, Command::TeamFollow] {
        let Some((mut sim, mut squad)) = slow() else { return };
        lock_all(&mut sim);
        sim.arm(squad.members[1].slot, &[(shotgun.clone(), 3)]);
        squad.command(&mut sim, HUMAN, Command::TeamSearch);
        let seen = drive(&mut sim, &mut squad, 60.0, |_, squad| squad.team.stepping());
        assert!(squad.team.stepping(), "{command:?}: no entry began");
        squad.command(&mut sim, HUMAN, command);
        assert_eq!(squad.searching(), None, "{command:?}");
        assert!(!squad.team.stepping(), "{command:?}: the step of the entry is still going");
        assert!(squad.team.queue.iter().all(|q| !q.order), "{command:?}: a step of the entry is still queued");
        // Nothing of it runs on in the next seconds, whatever the order was
        for _ in 0..(3.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            assert!(!squad.team.stepping(), "{command:?}: a step began after the order");
        }
        assert_eq!(seen.stray_press, None);
    }
}

/// The team goes at no open doorway: for the tests of what it does at a shut door
fn no_open_doorways(sim: &Sim, squad: &mut Squad) {
    squad.team.search.as_mut().unwrap().thrown_at = (0..sim.level.portals().len() as u32).collect();
}

/// What the team's entry at the shut door 106_door01 said (an open doorway before it may have had one too)
fn at_106(squad: &Squad) -> Option<String> {
    said(squad, "entry").into_iter().map(|e| e.1).find(|d| field(d, "door") == "106_door01")
}

/// The kind of the first entry the pocket's team makes when each member carries `kit` (flashbangs, frags),
/// the search is the careful kind or not, and a terrorist it has seen stands at `contact` (where, a
/// function of the door that the team's first entry is at: its middle and the way out of it toward the team)
fn first_entry_with(flashes: u32, frags: u32, careful: bool, behind: Option<bool>) -> Option<(String, Vec<(f32, String, &'static str, String)>)> {
    use crate::equipment::GrenadeDef;
    let (mut sim, mut squad) = slow()?;
    let mut kit = Vec::new();
    if flashes > 0 {
        kit.push((std::rc::Rc::new(GrenadeDef::flashbang()), flashes));
    }
    if frags > 0 {
        kit.push((std::rc::Rc::new(GrenadeDef::frag()), frags));
    }
    for m in &squad.members {
        sim.equip(m.slot, &kit);
        if kit.is_empty() {
            // With no kit, the game's loadout counts frags
            sim.players[m.slot].grenades_left = 0;
        }
    }
    // Where the terrorist stood when a member saw him: a long way off, then the door's far side or its near side
    sim.npcs.push(super::super::tests::terrorist_at([20000.0, 32767.0, 20000.0]));
    let npc = sim.npcs.len() - 1;
    squad.command(&mut sim, HUMAN, if careful { Command::TeamSearchCareful } else { Command::TeamSearch });
    no_open_doorways(&sim, &mut squad);
    let mut placed = false;
    for _ in 0..(60.0 / TICK) as usize {
        // The door the team is to meet first is 106_door01 (its far side is west): the sighting is put there
        if !placed {
            if let (Some(side), Some(run)) = (behind, squad.team.search.as_mut()) {
                let x = if side { 24100.0 } else { 24900.0 };
                run.contacts.push((npc, [x, 32767.0, 33003.0]));
            }
            placed = true;
        }
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        // He is not to be found or fight: kept where he is
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        if at_106(&squad).is_some() {
            break;
        }
    }
    let kind = field(&at_106(&squad)?, "kind");
    Some((kind, steps_told(&squad)))
}

#[test]
fn a_contact_seen_behind_the_door_gets_a_flashbang_else_the_door_is_opened_and_no_search_plans_a_frag() {
    // Nothing known behind the door and no flashbang: it is opened, frags or not
    let Some((kind, _)) = first_entry_with(0, 2, false, None) else { return };
    assert_eq!(kind, "open");
    // A contact on the team's own side of it is not behind it
    assert_eq!(first_entry_with(0, 2, false, Some(false)).unwrap().0, "open");
    // Behind it: a flashbang if one is carried, else it is opened: a frag at a doorway is never let go
    assert_eq!(first_entry_with(2, 2, false, Some(true)).unwrap().0, "flash");
    assert_eq!(first_entry_with(0, 2, false, Some(true)).unwrap().0, "open");
    assert_eq!(first_entry_with(2, 2, true, Some(true)).unwrap().0, "flash");
    assert_eq!(first_entry_with(0, 2, true, Some(true)).unwrap().0, "open");
    assert_eq!(first_entry_with(0, 0, false, Some(true)).unwrap().0, "open");
}

#[test]
fn a_flashbang_entry_throws_it_through_the_door_and_clears_the_room() {
    use crate::equipment::GrenadeDef;
    let Some((mut sim, mut squad)) = slow() else { return };
    for m in &squad.members {
        sim.equip(m.slot, &[(std::rc::Rc::new(GrenadeDef::flashbang()), 2)]);
    }
    sim.npcs.push(super::super::tests::terrorist_at([20000.0, 32767.0, 20000.0]));
    let npc = sim.npcs.len() - 1;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    squad.team.search.as_mut().unwrap().contacts.push((npc, [24100.0, 32767.0, 33003.0]));
    let seen = drive(&mut sim, &mut squad, 90.0, |sim, squad| {
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        said(squad, "entry").first().is_some_and(|(t, _)| done_after(squad, "ClearRoom", *t).is_some())
    });
    let (t, detail) = said(&squad, "entry").first().cloned().expect("an entry");
    println!("{detail}\n{:?}", steps_told(&squad));
    assert_eq!(field(&detail, "kind"), "flash");
    assert!(done_after(&squad, "GrenadeRoom", t).is_some(), "the flashbang step did not finish: {:?}", steps_told(&squad));
    assert!(done_after(&squad, "ClearRoom", t).is_some());
    assert_eq!(seen.stray_press, None);
}

/// A breaching charge, as the kit files give it
fn breaching_charge() -> std::rc::Rc<crate::equipment::ItemDef> {
    use crate::equipment::{ChargeKind, ItemDef, ItemKind};
    std::rc::Rc::new(ItemDef {
        key: "ST_EQP_BREACHING_CHARGE".into(),
        name: "BreachingCharge".into(),
        type_name: "Remote Charge".into(),
        kind: ItemKind::Charge(ChargeKind::Breaching),
        encumbrance: 30,
        inventory: String::new(),
        icon: String::new(),
        reticle: String::new(),
        model: None,
        explosion: Some("Breaching Charge".into()),
        zooms: Vec::new(),
    })
}

/// The pocket's team with a terrorist known to be behind the first door (106_door01, whose far side is
/// west), each member carrying `flashes` flashbangs and `frags` frags; the search is on
fn contact_behind_the_door(flashes: u32, frags: u32) -> Option<(Sim, Squad, usize)> {
    use crate::equipment::GrenadeDef;
    let (mut sim, mut squad) = slow()?;
    let mut kit = Vec::new();
    if flashes > 0 {
        kit.push((std::rc::Rc::new(GrenadeDef::flashbang()), flashes));
    }
    if frags > 0 {
        kit.push((std::rc::Rc::new(GrenadeDef::frag()), frags));
    }
    for m in &squad.members {
        sim.equip(m.slot, &kit);
    }
    sim.npcs.push(super::super::tests::terrorist_at([20000.0, 32767.0, 20000.0]));
    let npc = sim.npcs.len() - 1;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    no_open_doorways(&sim, &mut squad);
    squad.team.search.as_mut().unwrap().contacts.push((npc, [24100.0, 32767.0, 33003.0]));
    Some((sim, squad, npc))
}

/// Runs until some member is winding a grenade up, then stops the search
fn stop_at_the_charge(flashes: u32, frags: u32) {
    let Some((mut sim, mut squad, npc)) = contact_behind_the_door(flashes, frags) else { return };
    // (a flashbang alone: the others may stand by)
    for m in squad.members.drain(1..) {
        sim.players[m.slot].active = false;
    }
    let mut thrower = None;
    for _ in 0..(60.0 / TICK) as usize {
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        thrower = squad.members.iter().map(|m| m.slot).find(|&s| sim.players[s].charge_from.is_some() && sim.players[s].equipped_grenade);
        if thrower.is_some() {
            break;
        }
    }
    let t = thrower.unwrap_or_else(|| panic!("no one wound up a grenade: {:?} {:?}", told(&squad), steps_told(&squad)));
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearchStop), "Search stopped");
    for _ in 0..(6.0 / TICK) as usize {
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert!(sim.thrown.is_empty(), "a grenade was thrown after the stop");
    }
    let p = &sim.players[t];
    assert!(p.throw.is_none() && p.charge_from.is_none(), "the throw was left going");
    assert!(!p.equipped_grenade, "the thrower still holds the grenade");
    assert!(sim.thrown.is_empty());
}

#[test]
fn stop_at_the_charge_of_a_flashbang_cancels_the_throw_and_stows_it() {
    stop_at_the_charge(2, 0);
}

#[test]
fn a_team_with_frags_and_no_flashbang_goes_in_by_the_door_and_winds_nothing_up() {
    let Some((mut sim, mut squad, npc)) = contact_behind_the_door(0, 2) else { return };
    for _ in 0..(30.0 / TICK) as usize {
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert!(squad.members.iter().all(|m| sim.players[m.slot].charge_from.is_none()), "a frag was wound up: {:?}", steps_told(&squad));
    }
    let entries = said(&squad, "entry");
    assert_eq!(field(&entries.first().expect("an entry").1, "kind"), "open", "{entries:?}");
    assert!(steps_told(&squad).iter().all(|s| s.1 != "GrenadeRoom"), "{:?}", steps_told(&squad));
}

#[test]
fn stop_with_a_breaching_charge_in_hand_or_on_the_door_leaves_nothing_armed() {
    for placed in [false, true] {
        let Some((mut sim, mut squad)) = slow() else { return };
        lock_all(&mut sim);
        let carrier = squad.members[1].slot;
        sim.give_items(carrier, &[(breaching_charge(), 1)]);
        squad.command(&mut sim, HUMAN, Command::TeamSearch);
        let mut at = false;
        for _ in 0..(90.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            at = if placed { !sim.gadgets.placed.is_empty() } else { sim.gadgets.in_hand(carrier) };
            if at {
                break;
            }
        }
        assert!(at, "placed={placed}: the charge never came to that: {:?} {:?}", told(&squad), steps_told(&squad));
        squad.command(&mut sim, HUMAN, Command::TeamSearchStop);
        for _ in 0..(8.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
        }
        assert!(sim.gadgets.placed.is_empty(), "placed={placed}: a charge is left on a door");
        assert!(!sim.gadgets.in_hand(carrier), "placed={placed}: the charge is still in hand");
        assert!(sim.gadgets.blown.is_empty(), "placed={placed}: a door was blown");
        assert_eq!(sim.gadgets.loadout_of(carrier).map_or(0, |l| l.count(crate::equipment::ItemKind::Charge(crate::equipment::ChargeKind::Breaching))), 1, "placed={placed}: the charge was not given back");
    }
}

/// The mission has a hostage, far off, and a terrorist to keep it going: the rules stand, so that hostages are possible
fn with_a_hostage(sim: &mut Sim) {
    use crate::sim::rules::{MissionRules, Role};
    let far = |name: &str, at: V3| crate::sim::Npc { pos: at, floor: at[1], name: name.into(), ..crate::sim::Npc::default() };
    let first = sim.npcs.len();
    sim.npcs.push(super::super::tests::terrorist_at([20000.0, 32767.0, 20000.0]));
    sim.npcs.push(far("Hostage1", [20500.0, 32767.0, 20000.0]));
    let mut roles = vec![Role::Corpse; first];
    roles.extend([Role::Terrorist, Role::Hostage]);
    sim.start_rules(MissionRules::new(crate::mission::Kind::Classic, crate::objectives::VicCond::parse(crate::objectives::KILL_ALL), roles, None));
}

#[test]
fn a_locked_door_with_hostages_possible_is_never_blown_by_a_charge_and_a_shotgun_shoots_the_lock() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    // Only a charge on the team: the door is barred for it, never breached, and counted as not reached
    let Some((mut sim, mut squad)) = slow() else { return };
    // The case as it was set up: at the pace ours moved at before `Sim::motion_clock`
    sim.motion_clock = false;
    lock_all(&mut sim);
    with_a_hostage(&mut sim);
    sim.give_items(squad.members[1].slot, &[(breaching_charge(), 1)]);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    drive(&mut sim, &mut squad, 120.0, |_, squad| squad.searching().is_none());
    println!("{:?}", told(&squad));
    assert!(said(&squad, "entry").is_empty(), "{:?}", said(&squad, "entry"));
    assert!(!said(&squad, "barred").is_empty() && said(&squad, "barred").iter().all(|(_, d)| field(d, "why") == "locked_hostages"), "{:?}", said(&squad, "barred"));
    assert!(sim.gadgets.placed.is_empty() && sim.gadgets.blown.is_empty());
    assert!(ended_for(&squad)[0].starts_with("why=gave_up"), "{:?}", ended_for(&squad));
    // A charge and a shotgun: the shotgun shoots the lock, the charge stays where it is
    let Some((mut sim, mut squad)) = slow() else { return };
    lock_all(&mut sim);
    with_a_hostage(&mut sim);
    let (carrier, gunner) = (squad.members[0].slot, squad.members[1].slot);
    sim.give_items(carrier, &[(breaching_charge(), 1)]);
    sim.arm(gunner, &[(shotgun, 3)]);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let shot = |squad: &Squad| steps_told(squad).iter().any(|(_, s, _, d)| s == "BreachDoor" && d.contains(&format!("slot {gunner} shot the lock")));
    drive(&mut sim, &mut squad, 240.0, |_, squad| shot(squad));
    println!("{:?}", steps_told(&squad));
    assert!(shot(&squad), "the shotgun never shot a lock: {:?}", told(&squad));
    assert!(sim.gadgets.placed.is_empty() && sim.gadgets.blown.is_empty(), "a charge was used");
    assert_eq!(sim.gadgets.loadout_of(carrier).map_or(0, |l| l.count(crate::equipment::ItemKind::Charge(crate::equipment::ChargeKind::Breaching))), 1);
    assert!(said(&squad, "entry").iter().all(|(_, d)| field(d, "kind") == "breach"));
}

#[test]
fn a_contact_behind_a_door_counts_only_on_its_floor() {
    let why = |contact_y: f32| {
        let (mut sim, mut squad, npc) = contact_behind_the_door(2, 0)?;
        squad.team.search.as_mut().unwrap().contacts[0].1 = [24100.0, contact_y, 33003.0];
        for _ in 0..(60.0 / TICK) as usize {
            sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            if let Some((_, d)) = said(&squad, "entry").first() {
                return Some(field(d, "why"));
            }
        }
        panic!("no entry");
    };
    let Some(level) = why(32767.0) else { return };
    assert_eq!(level, "known");
    assert_ne!(why(32767.0 + 400.0).unwrap(), "known");
}

/// The cost of every sector from where the team stands, with the doorway `bar` closed (none: open)
fn costs_without(sim: &Sim, squad: &Squad, bar: Option<usize>) -> Vec<f32> {
    let nav = squad.nav.clone().unwrap();
    let portals = sim.level.portals().len();
    let barred = (0..portals).map(|p| Some(p) == bar).collect::<Vec<_>>();
    let blockers = crate::sim::nav::Blockers::capture(&sim.world, sim.panes.len(), &[]).bar(barred).forbid_ladders(true);
    let feet = pos(sim, HUMAN);
    let start = nav.grid.attach_place(&sim.world, feet, &sim.standing_rooms(feet, None).0).expect("a place");
    let mut flood = crate::sim::nav::Flood::new();
    flood.reset(start, None);
    while !flood.step(&nav.grid, &sim.world, &blockers, &[], &mut 20_000) {}
    let sweep = SweepMap::from_patches(&nav.patches, |_| false);
    (0..sweep.len()).map(|s| flood.paths.cost[sweep.sector(s).node as usize]).collect()
}

#[test]
fn a_sector_no_flood_could_reach_does_not_turn_a_search_with_a_barred_door_into_not_reached() {
    let Some((mut sim, mut squad)) = slow() else { return };
    // One door locked, the rooms behind it reached by another way; and a sector on the grid's own island
    let first = {
        let Some((mut s2, mut q2)) = slow() else { return };
        q2.command(&mut s2, HUMAN, Command::TeamSearch);
        drive(&mut s2, &mut q2, 120.0, |_, q| !said(q, "entry").is_empty());
        field(&said(&q2, "entry")[0].1, "door")
    };
    let d = door_named(&sim, &first);
    sim.gadgets.locked.push(d);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let mut patches = squad.nav.as_ref().unwrap().patches.clone();
    patches.push(crate::net::tactics::Patch { at: [0.0, 0.0, 0.0], room: 9999, node: u32::MAX - 1 });
    squad.sweep = Some(SweepMap::from_patches(&patches, |_| false));
    drive(&mut sim, &mut squad, 900.0, |_, squad| squad.searching().is_none());
    println!("{:?}", ended_for(&squad));
    assert!(said(&squad, "barred").iter().any(|(_, b)| field(b, "door") == first), "{:?}", said(&squad, "barred"));
    assert_eq!(squad.search_state(), "swept", "{:?}", ended_for(&squad));
    assert_eq!(sim.players[HUMAN].message.0, "Area secure");
}

#[test]
fn a_room_really_cut_off_by_the_barred_door_ends_not_reached_with_the_right_count() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    // The doorway whose locking cuts the most sectors off from where the team stands (a wing: not one
    // that sight alone sweeps)
    let open = costs_without(&sim, &squad, None);
    let portals = sim.level.portals().len();
    let mut best: Option<(usize, Vec<usize>)> = None;
    for p in (0..portals).filter(|&p| sim.doors.iter().any(|d| d.portal == Some(p))) {
        let cut: Vec<usize> = costs_without(&sim, &squad, Some(p)).iter().enumerate().filter(|(s, c)| !c.is_finite() && open[*s].is_finite()).map(|(s, _)| s).collect();
        if !cut.is_empty() && best.as_ref().is_none_or(|b| cut.len() > b.1.len()) {
            best = Some((p, cut));
        }
    }
    let (portal, cut) = best.expect("cl01 has a doorway that is the only way to some room");
    println!("portal {portal} cuts off {} sectors: {cut:?}", cut.len());
    for d in 0..sim.doors.len() {
        if sim.doors[d].portal == Some(portal) {
            sim.gadgets.locked.push(d);
        }
    }
    drive(&mut sim, &mut squad, 900.0, |_, squad| squad.searching().is_none());
    let sweep = squad.sweep.as_ref().unwrap();
    let left = cut.iter().filter(|&&s| !matches!(sweep.state(s), SectorState::Swept { .. })).count();
    println!("{:?} left {left}, message {:?}", ended_for(&squad), sim.players[HUMAN].message);
    assert!(left > 0, "the cut-off sectors were all swept by sight: the test says nothing");
    assert_eq!(squad.search_state(), "none");
    assert!(ended_for(&squad)[0].starts_with("why=gave_up"), "{:?}", ended_for(&squad));
    let want = if left == 1 { "Search ended: 1 area not reached".to_string() } else { format!("Search ended: {left} areas not reached") };
    assert_eq!(sim.players[HUMAN].message.0, want);
    assert!(said(&squad, "barred").iter().any(|(_, b)| field(b, "portal") == portal.to_string()), "{:?}", said(&squad, "barred"));
}

#[test]
fn an_entry_cut_by_its_limit_with_the_door_open_sends_the_team_on_and_bars_nothing() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    // Into the clear of the room behind the first door, which stands open
    let mut cut = false;
    drive(&mut sim, &mut squad, 40.0, |sim, squad| {
        if !cut && said(squad, "entry").len() == 1 && sim.doors.iter().any(|d| d.name == "106_door01") && sim.door_states[door_named(sim, "106_door01")].open > 0.9 && squad.team.stepping() {
            squad.team.search.as_mut().unwrap().entry.as_mut().unwrap().since = -1000.0;
            cut = true;
        }
        cut && said(squad, "pick").iter().any(|(t, _)| *t > sim.time - 0.5)
    });
    assert!(cut, "the entry never got to its clear: {:?}", told(&squad));
    println!("{:?}", told(&squad));
    assert!(said(&squad, "barred").is_empty(), "an open door was barred: {:?}", said(&squad, "barred"));
    assert!(said(&squad, "entered").iter().any(|(_, d)| d.contains("cut=true")), "{:?}", said(&squad, "entered"));
    assert!(!squad.team.stepping() && squad.team.search.as_ref().unwrap().entry.is_none());
    // And it goes on: a pick after the cut
    assert!(said(&squad, "pick").len() >= 7, "{:?}", said(&squad, "pick"));
}

#[test]
fn an_open_entry_opens_the_door_by_its_index_whatever_its_name_is_or_shares() {
    for how in ["empty", "shared"] {
        let Some((mut sim, mut squad)) = slow() else { return };
        let (d, other) = (door_named(&sim, "106_door01"), 0usize);
        match how {
            "empty" => sim.doors[d].name = String::new(),
            _ => sim.doors[other].name = "106_door01".to_string(),
        }
        squad.command(&mut sim, HUMAN, Command::TeamSearch);
        drive(&mut sim, &mut squad, 40.0, |_, squad| !said(squad, "entered").is_empty());
        println!("{how}: {:?}", told(&squad));
        assert!(said(&squad, "barred").is_empty(), "{how}: {:?}", said(&squad, "barred"));
        assert!(sim.door_states[d].open > 0.5 || sim.door_states[d].target() > 0.5, "{how}: the door was not opened");
        if how == "shared" {
            assert_eq!(sim.door_states[other].open, 0.0, "the other door of the same name was opened");
        }
        assert!(said(&squad, "entered").iter().all(|(_, e)| field(e, "opened") == "true"));
    }
}

#[test]
fn a_search_that_ends_lets_go_of_the_room_it_held_even_with_no_entry_under_way() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    // The first room cleared: the team holds its sectors till the player comes, and the entry is over
    let mut held = false;
    drive(&mut sim, &mut squad, 40.0, |_, squad| {
        held = squad.team.holds_room() && !squad.team.stepping() && squad.team.search.as_ref().is_some_and(|r| r.entry.is_none());
        held
    });
    assert!(held, "no room was held after an entry that was over: {:?}", steps_told(&squad));
    squad.command(&mut sim, HUMAN, Command::TeamSearchStop);
    assert!(!squad.team.holds_room(), "the old room's spots are still held after the search");
}

#[test]
fn with_the_room_entry_setting_the_clear_after_a_flashbang_is_the_settings_and_a_stop_during_it_leaves_nothing() {
    // The setting adds the clear after a grenade or a breach: the entry queues none of its own, one clear is made
    let Some((mut sim, mut squad, npc)) = contact_behind_the_door(2, 0) else { return };
    squad.room_entry = true;
    drive(&mut sim, &mut squad, 40.0, |sim, squad| {
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        !said(squad, "entered").is_empty()
    });
    let (t, detail) = said(&squad, "entry").first().cloned().expect("an entry");
    assert_eq!(field(&detail, "kind"), "flash");
    let clears = steps_told(&squad).iter().filter(|(t0, s, w, _)| *t0 >= t && s == "ClearRoom" && *w == "done").count();
    assert_eq!(clears, 1, "{:?}", steps_told(&squad));
    // Again, stopped in the clear the setting added
    let Some((mut sim, mut squad, npc)) = contact_behind_the_door(2, 0) else { return };
    squad.room_entry = true;
    let mut in_clear = false;
    drive(&mut sim, &mut squad, 40.0, |sim, squad| {
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        in_clear = matches!(squad.team.current(), Some(crate::plan::Step::ClearRoom { .. }));
        in_clear
    });
    assert!(in_clear, "{:?}", steps_told(&squad));
    squad.command(&mut sim, HUMAN, Command::TeamSearchStop);
    assert!(!squad.team.stepping() && squad.team.queue.iter().all(|q| !q.order), "a step is left");
    assert!(!squad.team.holds_room());
    for _ in 0..(3.0 / TICK) as usize {
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert!(!squad.team.stepping(), "a step began again");
    }
}

#[test]
fn a_terrorist_seen_through_the_opening_door_is_a_contact_with_his_place_kept_and_a_dead_one_is_forgotten() {
    let Some((mut sim, mut squad)) = slow() else { return };
    // He stands a little way beyond 106_door01 (its far side is west), where the opening door shows him
    let at = [24250.0, 32667.72, 33003.0];
    sim.npcs.push(super::super::tests::terrorist_at(at));
    let npc = sim.npcs.len() - 1;
    sim.god = true;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let known = |squad: &Squad| squad.team.search.as_ref().and_then(|r| r.contacts.iter().find(|c| c.0 == npc).map(|c| c.1));
    let mut first = None;
    for _ in 0..(40.0 / TICK) as usize {
        sim.npcs[npc].pos = at;
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if first.is_none() {
            assert!(known(&squad).is_none() || sim.door_states[door_named(&sim, "106_door01")].open > 0.0, "known before the door opened");
            first = known(&squad);
        }
        if first.is_some() {
            break;
        }
    }
    let first = first.unwrap_or_else(|| panic!("a member never saw him: {:?} {:?}", told(&squad), steps_told(&squad)));
    assert!(flat(first, at) < 5.0, "{first:?}");
    // He moves, and is seen again: the place follows him
    let moved = [24300.0, 32667.72, 33080.0];
    let mut now_at = None;
    for _ in 0..(10.0 / TICK) as usize {
        sim.npcs[npc].pos = moved;
        sim.npcs[npc].floor = moved[1];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if known(&squad).is_some_and(|k| flat(k, moved) < 5.0) {
            now_at = known(&squad);
            break;
        }
    }
    assert!(now_at.is_some(), "his place was not kept: {:?}", known(&squad));
    // Dead, he is forgotten
    sim.npcs[npc].health.state = crate::combat::NpcState::Dead { motion: "thdu_e2", start: sim.time };
    assert!(sim.npcs[npc].health.is_dead());
    let input = stand(&sim);
    squad.tick(&mut sim, HUMAN, input);
    assert_eq!(known(&squad), None, "a dead terrorist is still a contact");
}

#[test]
fn an_entry_that_settles_does_not_begin_another_on_the_same_tick_at_a_side_door() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    drive(&mut sim, &mut squad, 150.0, |_, squad| said(squad, "entered").len() >= 4);
    let entered = said(&squad, "entered");
    let entries = said(&squad, "entry");
    assert!(entered.len() >= 3, "{entered:?}");
    for (t, d) in &entered {
        assert!(entries.iter().all(|(t0, _)| (t0 - t).abs() > 0.01), "an entry began on the tick {t} that {d} settled: {entries:?}");
    }
}

/// The radio's security-system line, which is not the end of a search
fn sec1() -> u8 {
    voice::kind_of("sec1").expect("the radio has sec1")
}

// ---- every team of the squad

/// The search's events of team `team`: (when, what, detail)
fn told_by(squad: &Squad, team: u32) -> Vec<(f32, &'static str, String)> {
    squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { t, team: n, step, what, detail, .. } if step == "Search" && *n == team => Some((*t, *what, detail.clone())),
        _ => None,
    }).collect()
}

fn ended_for_team(squad: &Squad, team: u32) -> Vec<String> {
    told_by(squad, team).into_iter().filter(|e| e.1 == "end").map(|e| e.2).collect()
}

/// A team of the squad by its number
fn team_of(squad: &Squad, n: u32) -> &Squad {
    squad.team_numbered(n).unwrap_or_else(|| panic!("no team {n}"))
}

/// cl01 with its plan's four teams at their insertion points (data needed), started as a live game
/// starts them (each in file behind its point), no terrorists: the player's team (0) follows the
/// player, the others have their plans
fn cl01_teams() -> Option<(Sim, Squad)> {
    let mut teams = plan_teams("cl01", "data/plan/cl01_hrc.pln", false)?;
    // Whole-level sweep fixture assumes unlocked doors (no breachers carried)
    teams.0.gadgets.locked.clear();
    teams.1.walk_sweeps_blind = true;
    assert_eq!(teams.1.teams().map(|t| t.team.number).collect::<Vec<_>>(), [0, 1, 2, 3]);
    Some(teams)
}

/// As `cl01_teams`, for the level `name` and the plan file `plan`, with the original's ledge climb
/// on when `ledges` is
pub(in crate::sim::squad) fn plan_teams(name: &str, plan: &str, ledges: bool) -> Option<(Sim, Squad)> {
    let (mut sim, _) = level(name)?;
    if ledges {
        sim.ledge_climb = true;
        sim.ledge_measure = true;
    }
    let plan = crate::plan::read(std::path::Path::new(plan)).ok()?;
    let start = plan.start(crate::plan::StartRule::live(7))?;
    sim.npcs.retain(|n| n.mind.is_none());
    // As a card's `terrorists none`: the mission's rules go with its terrorists
    sim.rules = None;
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    let in_file = !start.file.is_empty();
    let room_of = |p: V3| if in_file { sim.room_with_floor(p) } else { None };
    let spot = |p: V3| [p[0], sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]), p[2]];
    let starts: Vec<V3> = start.teams.iter().map(|t| spot(t.at)).collect();
    let spots = start.spots(room_of);
    let teams: Vec<Vec<V3>> = start.teams.iter().map(|t| t.spots(room_of)).collect();
    let me = spot(spots[start.place]);
    sim.players[HUMAN].player = Player::new(me);
    sim.players[HUMAN].look.0 = crate::sim::quantize(start.yaw);
    let mut squad = Squad::new(Some(Navigation::for_squad_from(&sim, &map_file(name), &starts)));
    let others: Vec<V3> = spots.into_iter().enumerate().filter(|(k, _)| *k != start.place).map(|(_, p)| p).collect();
    let mates = squad.enlist_at(&mut sim, HUMAN, &others, start.mates.len());
    if in_file {
        for slot in mates {
            sim.players[slot].look.0 = crate::sim::quantize(start.yaw);
        }
    }
    let own = start.teams.iter().find(|t| t.number == start.team)?;
    squad.set_plan(own.number, &own.orders, true);
    for (plan, spots) in start.teams.iter().zip(&teams).filter(|(t, _)| t.number != start.team) {
        let mut team = squad.sibling();
        team.raise_team(&mut sim, spots, plan.yaw);
        team.set_plan(plan.number, &plan.orders, false);
        squad.add_team(team);
    }
    Some((sim, squad))
}

/// What one whole-level search of cl01 came to
#[derive(Clone, Debug, Default)]
struct Sweep {
    /// When the last team's search ended (or the time limit), and how each team's ended
    secs: f32,
    ends: Vec<(u32, String)>,
    swept: usize,
    sectors: usize,
    /// Sectors swept by each team
    by_team: Vec<(u32, usize)>,
    /// Ticks on which two teams went to one sector
    shared_ticks: usize,
    /// Ticks on which a team still went to a sector swept a tick before
    swept_targets: usize,
    /// Ticks on which two teams were in a door entry by one doorway
    door_overlaps: usize,
    /// The most picks one team made of one sector
    most_picks: usize,
    /// How many times a team waited for another's door entry
    door_waits: usize,
    /// Sectors two teams were sent to, the first not having let it go (by a stall or its hold running out)
    picked_by_two: usize,
}

/// Searches cl01 with the teams `scope` names, from the plan's start, for at most `limit` seconds
fn sweep_cl01(scope: SearchScope, limit: f32) -> Option<Sweep> {
    sweep_cl01_with(scope, limit, false)
}

/// As `sweep_cl01`, with the search mended and `ordered` or not
fn sweep_cl01_with(scope: SearchScope, limit: f32, ordered: bool) -> Option<Sweep> {
    let (mut sim, mut squad) = cl01_teams()?;
    if ordered {
        sim.search_mend = true;
        sim.ordered_search = true;
    }
    let order = if scope == SearchScope::Own { Command::TeamSearch } else { Command::TeamsSearch(scope, false) };
    let text = squad.command(&mut sim, HUMAN, order);
    assert_eq!(text, "Search", "{scope:?}");
    let ordered = squad.scope_numbers(scope);
    let mut out = Sweep::default();
    let mut last_swept: Vec<bool> = Vec::new();
    for _ in 0..(limit / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let sweep = squad.sweep.as_ref().unwrap();
        let targets: Vec<usize> = squad.teams().filter_map(|t| t.team.search.as_ref().and_then(|r| r.target)).collect();
        if squad.search_shared() > 0 {
            out.shared_ticks += 1;
        }
        if targets.iter().any(|&s| last_swept.get(s).copied().unwrap_or(false)) {
            out.swept_targets += 1;
        }
        let portals: Vec<u32> = squad.teams().filter_map(|t| t.team.search.as_ref().and_then(|r| r.entry.as_ref()).map(|e| e.portal)).collect();
        if portals.iter().enumerate().any(|(i, p)| portals[..i].contains(p)) {
            out.door_overlaps += 1;
        }
        last_swept = (0..sweep.len()).map(|s| matches!(sweep.state(s), SectorState::Swept { .. })).collect();
        if squad.teams().all(|t| t.team.search.is_none()) {
            break;
        }
    }
    let sweep = squad.sweep.as_ref().unwrap();
    out.secs = sim.time;
    out.swept = sweep.swept_count();
    out.sectors = sweep.len();
    out.by_team = ordered.iter().map(|&n| (n, (0..sweep.len()).filter(|&s| matches!(sweep.state(s), SectorState::Swept { by, .. } if by == n)).count())).collect();
    out.ends = ordered.iter().map(|&n| (n, ended_for_team(&squad, n).pop().unwrap_or_else(|| "none".to_string()))).collect();
    for &n in &ordered {
        let picks: Vec<String> = told_by(&squad, n).iter().filter(|e| e.1 == "pick").map(|e| field(&e.2, "sector")).collect();
        out.most_picks = out.most_picks.max(picks.iter().map(|s| picks.iter().filter(|t| *t == s).count()).max().unwrap_or(0));
        out.door_waits += told_by(&squad, n).iter().filter(|e| e.1 == "wait_door").count();
    }
    out.picked_by_two = picked_by_two(&squad, &ordered);
    Some(out)
}

/// How many sectors two teams of `teams` were sent to, where none of them let it go first (by a stall
/// or its hold running out): only the claims keep a second team off a sector the first is going to
fn picked_by_two(squad: &Squad, teams: &[u32]) -> usize {
    let mut by: Vec<(String, Vec<u32>)> = Vec::new();
    let mut released: Vec<String> = Vec::new();
    for &n in teams {
        for (_, what, d) in told_by(squad, n) {
            let s = field(&d, "sector");
            match what {
                "pick" => match by.iter_mut().find(|e| e.0 == s) {
                    Some(e) if !e.1.contains(&n) => e.1.push(n),
                    Some(_) => {}
                    None => by.push((s, vec![n])),
                },
                "stall" | "lapsed" => released.push(s),
                _ => {}
            }
        }
    }
    by.iter().filter(|(s, teams)| teams.len() > 1 && !released.contains(s)).count()
}

/// The four teams' sweep of cl01, run once for the tests that read it
fn four_teams() -> Option<Sweep> {
    static RUN: std::sync::OnceLock<Option<Sweep>> = std::sync::OnceLock::new();
    RUN.get_or_init(|| sweep_cl01(SearchScope::All, 900.0)).clone()
}

#[test]
fn all_four_teams_on_cl01_sweep_the_whole_level_faster_than_one_team() {
    let Some(all) = four_teams() else { return };
    let Some(one) = sweep_cl01(SearchScope::Own, 900.0) else { return };
    println!("cl01, one team: {:.0} s, {} of {} sectors, ends {:?}, by team {:?}", one.secs, one.swept, one.sectors, one.ends, one.by_team);
    println!("cl01, four teams: {:.0} s, {} of {} sectors, ends {:?}, by team {:?}, most picks of one sector {}, door waits {}", all.secs, all.swept, all.sectors, all.ends, all.by_team, all.most_picks, all.door_waits);
    assert!(all.ends.iter().all(|(_, e)| e != "none"), "a team's search never ended: {:?}", all.ends);
    assert!(all.swept >= one.swept, "four teams swept {} where one swept {}", all.swept, one.swept);
    assert!(all.secs < one.secs, "four teams took {:.0} s, one team {:.0} s", all.secs, one.secs);
    // Every team took part
    assert!(all.by_team.iter().all(|&(_, n)| n > 0), "{:?}", all.by_team);
}

#[test]
fn two_teams_searching_cl01_never_go_to_one_sector_and_none_is_sent_to_one_sector_again_and_again() {
    let Some(all) = four_teams() else { return };
    assert_eq!(all.shared_ticks, 0, "ticks with two teams going to one sector");
    assert!(all.most_picks <= 3, "one team picked one sector {} times", all.most_picks);
}


#[test]
fn four_teams_searching_cl01_in_order_sweep_it_all_never_go_to_one_sector_and_each_takes_part() {
    let Some(all) = sweep_cl01_with(SearchScope::All, 900.0, true) else { return };
    println!("cl01, four teams in order: {:.0} s, {} of {} sectors, ends {:?}, by team {:?}, most picks of one sector {}, door waits {}", all.secs, all.swept, all.sectors, all.ends, all.by_team, all.most_picks, all.door_waits);
    let Some(before) = four_teams() else { return };
    assert!(all.ends.iter().all(|(_, e)| e != "none"), "a team's search never ended: {:?}", all.ends);
    assert!(all.swept >= before.swept, "in order four teams swept {} where they swept {} before", all.swept, before.swept);
    assert_eq!(all.shared_ticks, 0, "ticks with two teams going to one sector");
    assert!(all.most_picks <= 3, "one team picked one sector {} times", all.most_picks);
    assert!(all.by_team.iter().all(|&(_, n)| n > 0), "{:?}", all.by_team);
}

#[test]
fn a_team_waits_at_a_doorway_another_team_is_going_in_by() {
    // Red is going in by the pocket's door (as far as the map knows); the player's team, sent through
    // it, waits rather than begin an entry of its own, and goes in once red has let it go
    let Some((mut sim, mut squad)) = slow() else { return };
    let spots: Vec<V3> = (0..2).map(|k| [24540.0 - 100.0 * k as f32, 32768.0, 33800.0]).collect();
    let mut red = squad.sibling();
    assert_eq!(red.raise_team(&mut sim, &spots, 90.0).len(), 2);
    red.set_plan(1, &[], false);
    squad.add_team(red);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::Team(1), false));
    // Red stands still (held where it is), and the map says it is going in by the doorway of 106_door02
    squad.others[0].order = Order::Hold;
    // (the pocket's team goes in by 106_door02 first)
    let portals = sim.doors[door_named(&sim, "106_door02")].portal.expect("in a doorway") as u32;
    let mut waited = None;
    for _ in 0..(120.0 / TICK) as usize {
        for p in [portals] {
            squad.sweep.as_mut().unwrap().enter(1, Some(p));
        }
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if let Some((t, _)) = said(&squad, "wait_door").first() {
            waited = Some(*t);
            break;
        }
    }
    let t = waited.unwrap_or_else(|| panic!("the team never came to a door red was entering: {:?}", told_by(&squad, 0)));
    assert!(told_by(&squad, 0).iter().all(|e| e.1 != "entry"), "the player's team began an entry at a door red was going in by: {:?}", told_by(&squad, 0));
    // Ten seconds of waiting: no entry, no stall
    for _ in 0..(10.0 / TICK) as usize {
        for p in [portals] {
            squad.sweep.as_mut().unwrap().enter(1, Some(p));
        }
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
    }
    assert!(told_by(&squad, 0).iter().all(|e| e.1 != "entry" && !(e.1 == "stall" && e.0 > t)), "{:?}", told_by(&squad, 0));
    // Red lets the doors go: the player's team goes in
    let mut entered = false;
    for _ in 0..(20.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if told_by(&squad, 0).iter().any(|e| e.1 == "entry") {
            entered = true;
            break;
        }
    }
    assert!(entered, "{:?}", told_by(&squad, 0));
}

#[test]
fn a_team_is_not_sent_to_the_same_sector_again_and_again() {
    // A team that has held its sector for the hold's time without getting there lets it go as after a
    // stall; the second time it gives it up for good
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.search_blind = true;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let mut first = None;
    for _ in 0..(20.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if let Some(t) = squad.team.search.as_ref().and_then(|r| r.target) {
            first = Some(t);
            break;
        }
    }
    let s = first.expect("no pick");
    assert_eq!(squad.sweep.as_ref().unwrap().claim_of(s).map(|c| c.0), Some(squad.team.number), "the pick is held");
    for round in 1..=2 {
        // The hold runs out
        let run = squad.team.search.as_mut().unwrap();
        run.target = Some(s);
        run.claim_until = sim.time - 0.1;
        run.flood = None;
        run.busy_since = None;
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let lapsed: Vec<String> = said(&squad, "lapsed").into_iter().map(|e| e.1).collect();
        assert_eq!(lapsed.len(), round, "{:?}", told(&squad));
        assert_eq!(field(&lapsed[round - 1], "sector"), s.to_string());
        assert_eq!(field(&lapsed[round - 1], "gave_up"), (round == 2).to_string());
        let run = squad.team.search.as_ref().unwrap();
        assert_ne!(run.target, Some(s));
        assert_ne!(squad.sweep.as_ref().unwrap().claim_of(s).map(|c| c.0), Some(squad.team.number), "let go");
    }
    // Given up: never picked again
    let picks_before = said(&squad, "pick").len();
    spend(&mut sim, &mut squad, 90.0);
    let again: Vec<(f32, String)> = said(&squad, "pick").into_iter().skip(picks_before).filter(|(_, d)| field(d, "sector") == s.to_string()).collect();
    assert!(again.is_empty(), "sector {s} was picked again: {again:?}");
}

#[test]
fn taking_over_a_searching_team_ends_its_search_and_leaves_no_move() {
    let Some((mut sim, mut squad)) = cl01_teams() else { return };
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false)), "Search");
    spend(&mut sim, &mut squad, 3.0);
    assert!(team_of(&squad, 1).team.search.is_some());
    // The team key: the player takes over red's leader
    squad.switch_team(&mut sim, HUMAN, 1).expect("a takeover");
    assert_eq!(squad.team.number, 1);
    let red = told_by(&squad, 1);
    assert!(red.iter().any(|e| e.1 == "end" && e.2.starts_with("why=takeover")), "{red:?}");
    // Nothing of the search is left with the team the player now leads: no search, no move it set
    assert!(squad.team.search.is_none() && squad.searching().is_none());
    assert_eq!(squad.order(), Order::Follow);
    assert!(!squad.team.search_hold, "a team taken over is the player's, not held");
    let picks = told_by(&squad, 1).iter().filter(|e| e.1 == "pick").count();
    spend(&mut sim, &mut squad, 3.0);
    assert_eq!(told_by(&squad, 1).iter().filter(|e| e.1 == "pick").count(), picks, "red picked on after the takeover");
    assert_eq!(squad.order(), Order::Follow);
}

/// Each team's plan on Mint (the game's own Terrorist Hunt plan, when it is there), run for
/// `seconds`, the player's team under the AI or the player standing: how far each got, and any
/// point it went back to
fn mint_run(observing: bool, seconds: f32) -> Option<Vec<(u32, usize, usize, Vec<String>)>> {
    let (mut sim, mut squad) = plan_teams("CL09", "data/plan/CL09_THT.pln", true)?;
    if observing {
        squad.observe(&mut sim, HUMAN)?;
    } else {
        squad.set_follow(false);
    }
    let mut best: BTreeMap<u32, usize> = BTreeMap::new();
    let mut back: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for _ in 0..(seconds / TICK).round() as usize {
        let input = stand(&mut sim);
        squad.tick(&mut sim, HUMAN, input);
        for t in squad.teams() {
            let [i, n] = t.team.point_progress();
            let top = best.entry(t.team.number).or_insert(0);
            if i < *top {
                back.entry(t.team.number).or_default().push(format!("t={:.1} back from point {} to {} of {n}", sim.time, *top, i));
                *top = i;
            }
            *top = (*top).max(i);
        }
    }
    println!("mint (observing {observing}): {:?}", squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { t, team, step, what, point, leader, .. } if step == "MoveTo" => Some(format!("{t:.1} team {team} {what} point {}/{} leader {leader:?}", point[0], point[1])),
        _ => None,
    }).collect::<Vec<_>>());
    Some(squad.teams().map(|t| (t.team.number, t.team.point_progress()[0], t.team.point_progress()[1], back.remove(&t.team.number).unwrap_or_default())).collect())
}

#[test]
fn on_mint_no_team_goes_back_to_an_earlier_point_of_its_plan_with_the_player_watching_or_not() {
    for observing in [false, true] {
        let Some(run) = mint_run(observing, 240.0) else { return };
        for (team, at, of, back) in run {
            println!("mint observing {observing}: team {team} at point {at} of {of}");
            assert!(back.is_empty(), "team {team} (observing {observing}) went back: {back:?}");
        }
    }
}

#[test]
fn the_search_orders_work_while_observing_as_they_do_controlling_a_man() {
    let Some((mut sim, mut squad)) = cl01_teams() else { return };
    squad.observe(&mut sim, HUMAN).expect("watching begins");
    assert!(squad.observing());
    // A scoped order reaches every team that has someone up
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false)), "Search");
    spend(&mut sim, &mut squad, 3.0);
    assert!(team_of(&squad, 1).team.search.is_some(), "red did not search while the player watched");
    assert!(team_of(&squad, 0).team.search.is_some(), "the team watched did not search");
    // The plain order means the team watched
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearchStop), "Search stopped");
    assert!(team_of(&squad, 0).team.search.is_none());
    assert!(team_of(&squad, 1).team.search.is_some());
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearchCareful), "Search carefully");
    assert!(team_of(&squad, 0).team.search.as_ref().is_some_and(|r| r.careful));
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearchStop(SearchScope::All)), "Search stopped");
    assert!(squad.teams().all(|t| t.team.search.is_none()));
    // The other orders go to the team watched too, as in play; the man's own are none
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Go), "none");
}

#[test]
fn the_team_the_player_leaves_goes_on_searching() {
    let Some((mut sim, mut squad)) = cl01_teams() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false));
    spend(&mut sim, &mut squad, 3.0);
    squad.switch_team(&mut sim, HUMAN, 1).expect("a takeover");
    // Blue, the team the player left, is an AI team now and goes on with its search
    assert!(team_of(&squad, 0).team.search.is_some(), "{:?}", told_by(&squad, 0));
    assert!(told_by(&squad, 0).iter().all(|e| e.1 != "end"), "{:?}", told_by(&squad, 0));
    let picks = told_by(&squad, 0).iter().filter(|e| e.1 == "pick").count();
    // (a room with corners is walked into before the next pick: longer than a look from its door)
    spend(&mut sim, &mut squad, 60.0);
    assert!(told_by(&squad, 0).iter().filter(|e| e.1 == "pick").count() > picks, "blue stopped searching");
}

#[test]
fn the_leader_falling_hands_the_lead_on_without_a_repick() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.search_blind = true;
    // One sector left, some way off by the walk, so that the walk to it outlasts the fall
    let costs = no_ladder_ways_from(&sim, &squad, squad.members[0].slot);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    let far = (0..sweep.len()).find(|&s| (2000.0..4000.0).contains(&costs[sweep.sector(s).node as usize])).expect("a sector 2000 to 4000 away");
    for s in (0..sweep.len()).filter(|&s| s != far) {
        sweep.walked(s, now, 99);
    }
    let mut target = None;
    for _ in 0..(20.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        target = squad.team.search.as_ref().and_then(|r| r.target);
        if target.is_some() {
            break;
        }
    }
    spend(&mut sim, &mut squad, 1.0);
    let t = target.expect("no pick");
    let goal = squad.sweep.as_ref().unwrap().sector(t).at;
    let picks = said(&squad, "pick").len();
    let (old, next) = (squad.members[0].slot, squad.members[1].slot);
    sim.players[old].hp = 0.0;
    let fell = sim.time;
    let start = flat(pos(&sim, next), goal);
    let mut lead = None;
    for _ in 0..(2.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        lead = lead.or_else(|| said(&squad, "lead").first().cloned());
        if squad.team.search.as_ref().and_then(|r| r.target) != Some(t) {
            break;
        }
    }
    let (at, detail) = lead.expect("the lead was not handed on");
    assert!(at - fell < 0.5, "handed on {:.2} s after the fall", at - fell);
    assert_eq!((field(&detail, "from"), field(&detail, "to"), field(&detail, "sector")), (old.to_string(), next.to_string(), t.to_string()));
    // The same sector, no pick, and the new leader goes on to it
    assert_eq!(squad.team.search.as_ref().and_then(|r| r.target), Some(t), "{:?}", told(&squad));
    assert_eq!(said(&squad, "pick").len(), picks, "a new pick: {:?}", told(&squad));
    assert!(said(&squad, "stall").is_empty(), "{:?}", told(&squad));
    assert_eq!(squad.order(), Order::Go { point: goal, reached: false });
    assert!(flat(pos(&sim, next), goal) < start - 100.0, "the new leader did not go on: {start:.0} then {:.0}", flat(pos(&sim, next), goal));
}

#[test]
fn stop_search_ends_every_team_it_reached() {
    let Some((mut sim, mut squad)) = cl01_teams() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false));
    spend(&mut sim, &mut squad, 2.0);
    assert!(squad.teams().all(|t| t.team.search.is_some()));
    // Gold alone first: the others go on
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearchStop(SearchScope::Team(3))), "Search stopped");
    assert_eq!(sim.players[HUMAN].message.0, "Gold: Search stopped");
    assert_eq!(team_of(&squad, 3).search_state(), "stopped");
    assert!([0, 1, 2].iter().all(|&n| team_of(&squad, n).team.search.is_some()));
    // Then every team: each that searched stops
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearchStop(SearchScope::All)), "Search stopped");
    for n in 0..4 {
        assert_eq!(team_of(&squad, n).search_state(), "stopped", "team {n}");
        // The player's own team holds where it stopped; the others go back to their plans
        assert_eq!(team_of(&squad, n).team.search_hold, n == 0, "team {n}");
    }
    assert_eq!(told(&squad).iter().filter(|(w, d)| *w == "end" && d.starts_with("why=stop")).count(), 4);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearchStop(SearchScope::All)), "Not searching");
}

#[test]
fn the_others_and_a_named_team_search_and_the_players_team_stays() {
    let Some((mut sim, mut squad)) = cl01_teams() else { return };
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::Team(2), false)), "Search");
    assert_eq!(sim.players[HUMAN].message.0, "Green: Search");
    assert_eq!(squad.order_caption(sim.time), Some("GREEN: SEARCH"));
    assert_eq!(team_of(&squad, 2).search_state(), "searching");
    assert!([0, 1, 3].iter().all(|&n| team_of(&squad, n).team.search.is_none()));
    // Green's leader answers
    let green_leader = team_of(&squad, 2).members[0].slot;
    let said = squad.take_said();
    assert!(said.iter().any(|s| s.line == Line::Roger && s.speaker == green_leader), "{said:?}");
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::AllAi, false)), "Search");
    assert!([1, 2, 3].iter().all(|&n| team_of(&squad, n).team.search.is_some()));
    assert!(squad.team.search.is_none(), "the player's own team is not one of the others");
    // One map, shared
    assert!(squad.sweep.is_some() && squad.others.iter().all(|t| t.sweep.is_none()));
    // A team that is not in the mission
    let (mut sim1, mut one) = on(2);
    assert_eq!(one.command(&mut sim1, HUMAN, Command::TeamsSearch(SearchScope::Team(2), false)), "No team");
    assert_eq!(one.command(&mut sim1, HUMAN, Command::TeamsSearch(SearchScope::AllAi, false)), "No team");
}

#[test]
fn an_ai_teams_plan_does_not_go_on_while_it_searches_and_goes_on_after() {
    let Some((mut sim, mut squad)) = cl01_teams() else { return };
    let red = |squad: &Squad| team_of(squad, 1).team.queue.iter().filter(|q| !q.order).count();
    let before = red(&squad);
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::Team(1), false));
    for _ in 0..(60.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let t = team_of(&squad, 1);
        assert!(red(&squad) == before, "red ran a step of its plan while searching: {:?}", t.team.current());
    }
    squad.command(&mut sim, HUMAN, Command::TeamsSearchStop(SearchScope::Team(1)));
    spend(&mut sim, &mut squad, 10.0);
    let t = team_of(&squad, 1);
    assert!(!t.team.search_hold && (t.team.stepping() || red(&squad) < before), "red did not go back to its plan after the search");
}

#[test]
fn the_players_own_walk_sweeps_for_every_team() {
    let Some((mut sim, mut squad)) = cl01_teams() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::Team(1), false));
    spend(&mut sim, &mut squad, 1.0);
    // The player walks (is put) into a sector far from red's team
    let red_at = pos(&sim, team_of(&squad, 1).members[0].slot);
    let sweep = squad.sweep.as_ref().unwrap();
    let far = (0..sweep.len()).filter(|&s| sweep.state(s) == SectorState::Unswept).max_by(|&a, &b| flat(sweep.sector(a).at, red_at).total_cmp(&flat(sweep.sector(b).at, red_at))).unwrap();
    let at = sweep.sector(far).at;
    // (a room is swept by every point of it being stood near, so he walks them all)
    for at in squad.sweep.as_ref().unwrap().points_of(far) {
        sim.players[HUMAN].player = Player::new(at);
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
    }
    assert!(matches!(squad.sweep.as_ref().unwrap().state(far), SectorState::Swept { by: 0, .. }), "{:?}", squad.sweep.as_ref().unwrap().state(far));
    spend(&mut sim, &mut squad, 30.0);
    assert!(told_by(&squad, 1).iter().all(|e| !(e.1 == "pick" && field(&e.2, "sector") == far.to_string())), "red was sent where the player had been");
}

#[test]
fn an_other_teams_end_names_it_and_its_leader_calls_the_room_clear_after_its_colour() {
    let Some((mut sim, mut squad)) = slow() else { return };
    // A second team, red, beside the player's in the pocket; the pocket alone is to be swept
    let spots: Vec<V3> = (0..2).map(|k| [24540.0 - 100.0 * k as f32, 32768.0, 33800.0]).collect();
    let mut red = squad.sibling();
    assert_eq!(red.raise_team(&mut sim, &spots, 90.0).len(), 2);
    red.set_plan(1, &[], false);
    squad.add_team(red);
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::Team(1), false));
    pocket_only(&mut squad, sim.time);
    squad.take_said();
    let mut said = Vec::new();
    let mut messages: Vec<String> = Vec::new();
    for _ in 0..(120.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        said.extend(squad.take_said());
        if !messages.contains(&sim.players[HUMAN].message.0) {
            messages.push(sim.players[HUMAN].message.0.clone());
        }
        if team_of(&squad, 1).team.search.is_none() {
            break;
        }
    }
    assert_eq!(team_of(&squad, 1).search_state(), "swept", "{:?}", told_by(&squad, 1));
    assert!(messages.iter().any(|m| m == "Red: area secure"), "{messages:?}");
    assert_eq!(squad.order_caption(sim.time), Some("RED: AREA SECURE"));
    let leader = team_of(&squad, 1).members[0].slot;
    assert!(said.iter().any(|s| s.speaker == leader && s.line == Line::Kind(voice::K_RED) && s.then == Some(Line::Kind(voice::K_CLEAR))), "{said:?}");
    assert!(said.iter().all(|s| s.line != Line::Kind(sec1()) && s.then != Some(Line::Kind(sec1()))));
}

// ---- a part of the level the search cannot get to

/// rm10 (data needed) with no terrorists and the player and three teammates where a reported game's team
/// ended its search: the lower ground of the level
fn rm10_low() -> Option<(Sim, Squad)> {
    let (mut sim, _) = level("rm10")?;
    sim.npcs.retain(|n| n.mind.is_none());
    // As a card's `terrorists none`: the mission's rules go with its terrorists
    sim.rules = None;
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    let at = [34989.0, 31861.0, 27584.0];
    let feet = [at[0], sim.world.ground_at(at[0], at[2], at[1] + 100.0).unwrap_or(at[1]), at[2]];
    sim.players[HUMAN].player = Player::new(feet);
    let nav = Navigation::for_squad_from(&sim, "data/map/rm10/rm10.map", &[feet]);
    let mut squad = Squad::new(Some(nav));
    let near: Vec<V3> = (0..3).map(|k| [feet[0] + 100.0 + 60.0 * k as f32, feet[1], feet[2] - 90.0]).collect();
    assert_eq!(squad.enlist_at(&mut sim, HUMAN, &near, 3).len(), 3);
    squad.place_team(&mut sim, HUMAN);
    squad.set_plan(2, &[], true);
    Some((sim, squad))
}

/// The cost of every grid node from where `slot` stands, by every way (ladders too) and no door barred
fn all_ways_from(sim: &Sim, squad: &Squad, slot: usize) -> Vec<f32> {
    let nav = squad.nav.clone().unwrap();
    let at = pos(sim, slot);
    let start = nav.grid.attach_place(&sim.world, at, &sim.standing_rooms(at, None).0).expect("on the grid");
    let blockers = Blockers::capture(&sim.world, sim.panes.len(), &[]);
    let mut flood = Flood::new();
    flood.reset(start, None);
    while !flood.step(&nav.grid, &sim.world, &blockers, &[], &mut 1_000_000) {}
    flood.paths.cost.clone()
}

/// The same with ladders closed, as a search's own ways are
fn no_ladder_ways_from(sim: &Sim, squad: &Squad, slot: usize) -> Vec<f32> {
    let nav = squad.nav.clone().unwrap();
    let at = pos(sim, slot);
    let start = nav.grid.attach_place(&sim.world, at, &sim.standing_rooms(at, None).0).expect("on the grid");
    let blockers = Blockers::capture(&sim.world, sim.panes.len(), &[]).forbid_ladders(true);
    let mut flood = Flood::new();
    flood.reset(start, None);
    while !flood.step(&nav.grid, &sim.world, &blockers, &[], &mut 1_000_000) {}
    flood.paths.cost.clone()
}

/// cl14 (data needed) with no terrorists, the player and three teammates at the mission's first spawn,
/// sight off, and the search ordered: the sectors a way leads to from there only over a ladder (the
/// yard below), and every other sector but those within a short walk counts as swept already
fn cl14_and_the_yard() -> Option<(Sim, Squad, Vec<usize>)> {
    let (mut sim, spawns) = level("cl14")?;
    sim.npcs.retain(|n| n.mind.is_none());
    // As a card's `terrorists none`: the mission's rules go with its terrorists
    sim.rules = None;
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    let p = *spawns.first()?;
    let feet = [p[0], sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]), p[2]];
    sim.players[HUMAN].player = Player::new(feet);
    let mut squad = Squad::new(Some(Navigation::for_squad_from(&sim, "data/map/cl14/cl14.map", &[feet])));
    assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
    squad.set_plan(0, &[], true);
    squad.search_blind = true;
    squad.search_as_before = true;
    let lead = squad.members[0].slot;
    let (all, own) = (all_ways_from(&sim, &squad, lead), no_ladder_ways_from(&sim, &squad, lead));
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    let yard: Vec<usize> = (0..sweep.len()).filter(|&s| { let n = sweep.sector(s).node as usize; all[n].is_finite() && !own[n].is_finite() }).collect();
    for s in 0..sweep.len() {
        if own[sweep.sector(s).node as usize] > 2500.0 && !yard.contains(&s) {
            sweep.walked(s, now, 99);
        }
    }
    println!("cl14: {} sectors, {} only a ladder leads to: {yard:?}; {} left to sweep", sweep.len(), yard.len(), sweep.len() - sweep.swept_count());
    Some((sim, squad, yard))
}

#[test]
fn a_part_of_the_level_only_a_ladder_leads_to_is_not_reached_and_never_secure() {
    let Some((mut sim, mut squad, roof)) = cl14_and_the_yard() else { return };
    assert!(!roof.is_empty(), "no sector of cl14 is over a ladder: nothing to test");
    squad.take_said();
    let mut said = Vec::new();
    for _ in 0..(300.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        said.extend(squad.take_said());
        if squad.searching().is_none() {
            break;
        }
    }
    let sweep = squad.sweep.as_ref().unwrap();
    let unswept_roof = roof.iter().filter(|&&s| !matches!(sweep.state(s), SectorState::Swept { .. })).count();
    println!("ended {:?} at {:.0} s, message {:?}, {unswept_roof} of the roof's {} not swept", ended_for(&squad), sim.time, sim.players[HUMAN].message.0, roof.len());
    let e = ended_for(&squad);
    assert!(e.len() == 1 && e[0].starts_with("why=gave_up"), "{e:?} {:?}", told(&squad));
    assert_eq!(unswept_roof, roof.len(), "the search swept a sector over a ladder");
    // What it gave up after stalls counts too
    let given_up = told(&squad).iter().filter(|(w, d)| matches!(*w, "stall" | "lapsed") && field(d, "gave_up") == "true").count();
    let n = roof.len() + given_up;
    let want = if n == 1 { "Search ended: 1 area not reached".to_string() } else { format!("Search ended: {n} areas not reached") };
    assert_eq!(sim.players[HUMAN].message.0, want);
    assert!(said.iter().all(|s| s.line != Line::Kind(voice::K_CLEAR) && s.line != Line::Kind(sec1())), "{said:?}");
}

#[test]
fn a_part_one_team_cannot_get_to_is_left_to_the_team_that_can() {
    let Some((mut sim, mut squad, yard)) = cl14_and_the_yard() else { return };
    assert!(!yard.is_empty());
    // The player's team is put in the yard, from which it cannot climb back up; red takes its place
    // up top, where the rest is left to sweep
    let top: Vec<V3> = squad.members.iter().map(|m| pos(&sim, m.slot)).take(2).collect();
    let at = squad.sweep.as_ref().unwrap().sector(yard[0]).at;
    for (k, m) in squad.members.iter().enumerate() {
        sim.players[m.slot].player = Player::new([at[0] + 60.0 * k as f32, at[1], at[2]]);
    }
    sim.players[HUMAN].player = Player::new([at[0], at[1], at[2] - 80.0]);
    let mut red = squad.sibling();
    assert_eq!(red.raise_team(&mut sim, &top, 0.0).len(), 2);
    red.set_plan(1, &[], false);
    red.search_blind = true;
    squad.add_team(red);
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::Team(1), false));
    let mut ended: Vec<(u32, f32)> = Vec::new();
    for _ in 0..(400.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        for t in squad.teams() {
            if t.team.search.is_none() && !ended.iter().any(|e| e.0 == t.team.number) {
                ended.push((t.team.number, sim.time));
            }
        }
        if ended.len() == 2 {
            break;
        }
    }
    let sweep = squad.sweep.as_ref().unwrap();
    let by = |n: u32| (0..sweep.len()).filter(|&s| matches!(sweep.state(s), SectorState::Swept { by, .. } if by == n)).count();
    println!("two teams: ends {ended:?}, blue swept {}, red {}, {} of {} swept; blue {:?}; red {:?}", by(0), by(1), sweep.swept_count(), sweep.len(), told_by(&squad, 0), ended_for_team(&squad, 1));
    assert_eq!(ended.len(), 2, "a search never ended");
    assert!(by(1) > 0, "red swept nothing");
    // The player's team swept the yard, then waited for red rather than end with the rest not reached,
    // and counted none of what red swept as not reached
    assert!(told_by(&squad, 0).iter().any(|e| e.1 == "wait_others"), "{:?}", told_by(&squad, 0));
    let given_up = told_by(&squad, 0).iter().filter(|e| matches!(e.1, "stall" | "lapsed") && field(&e.2, "gave_up") == "true").count();
    assert!(ended_for_team(&squad, 0).iter().any(|d| d.starts_with(if given_up == 0 { "why=swept" } else { "why=gave_up" })), "{:?}", told_by(&squad, 0));
    assert!(told_by(&squad, 0).iter().filter(|e| e.1 == "gave_up").all(|e| field(&e.2, "left") == given_up.to_string()), "{:?}", told_by(&squad, 0));
    let (blue_end, red_end) = (ended.iter().find(|e| e.0 == 0).unwrap().1, ended.iter().find(|e| e.0 == 1).unwrap().1);
    assert!(blue_end >= red_end - 0.5, "blue ended at {blue_end:.1} s while red still searched until {red_end:.1} s");
}

/// rm10 as `rm10_low`, with one terrorist kept and put where a reported game's last one was, in the sauna
fn rm10_with_the_sauna_terrorist() -> Option<(Sim, Squad, usize)> {
    rm10_sauna_from([34989.0, 31861.0, 27584.0])
}

/// As `rm10_with_the_sauna_terrorist`, the team starting at `at`
fn rm10_sauna_from(at: V3) -> Option<(Sim, Squad, usize)> {
    let (mut sim, _) = level("rm10")?;
    let keep = (0..sim.npcs.len()).find(|&i| sim.npcs[i].mind.is_some() && !sim.is_hostage(i))?;
    let mut k = 0;
    sim.npcs.retain(|n| {
        let kept = n.mind.is_none() || k == keep;
        k += 1;
        kept
    });
    let npc = (0..sim.npcs.len()).find(|&i| sim.npcs[i].mind.is_some())?;
    sim.rules = None;
    sim.npcs[npc].pos = SAUNA;
    sim.npcs[npc].floor = SAUNA[1];
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    let feet = [at[0], sim.world.ground_at(at[0], at[2], at[1] + 100.0).unwrap_or(at[1]), at[2]];
    sim.players[HUMAN].player = Player::new(feet);
    let nav = Navigation::for_squad_from(&sim, "data/map/rm10/rm10.map", &[feet]);
    let mut squad = Squad::new(Some(nav));
    let near: Vec<V3> = (0..3).map(|k| [feet[0] + 100.0 + 60.0 * k as f32, feet[1], feet[2] - 90.0]).collect();
    assert_eq!(squad.enlist_at(&mut sim, HUMAN, &near, 3).len(), 3);
    squad.place_team(&mut sim, HUMAN);
    squad.set_plan(2, &[], true);
    Some((sim, squad, npc))
}

#[test]
fn on_rm10_the_last_terrorist_left_unseen_in_the_sauna_is_found_and_only_then_is_it_secure() {
    // A reported game: by the time green searched, every sector had been walked or seen, and the
    // last terrorist squatted in the sauna unseen; the search ended at once, "Area secure". Now,
    // nothing known of him, the team goes round again and finds him.
    let Some((mut sim, mut squad, npc)) = rm10_with_the_sauna_terrorist() else { return };
    let sauna_patch = squad.nav.clone().unwrap().patch_at(&sim, SAUNA).expect("the sauna is in a patch");
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let sauna = squad.sweep.as_ref().unwrap().sector_of_patch(sauna_patch).expect("the sauna is in a sector");
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    for s in 0..sweep.len() {
        sweep.walked(s, now, 0);
    }
    squad.take_said();
    let mut lines = Vec::new();
    let mut secure_with_him_up = false;
    let mut down_at = None;
    for _ in 0..(600.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        lines.extend(squad.take_said());
        let up = !sim.npcs[npc].health.is_dead();
        secure_with_him_up |= up && sim.players[HUMAN].message.0.contains("secure");
        if !up && down_at.is_none() {
            down_at = Some(sim.time);
        }
        if squad.searching().is_none() {
            break;
        }
    }
    let hot = said_hot(&squad, sauna);
    println!("rm10 sauna: revisit {:?}, the sauna hot at {hot:?}, he fell at {down_at:?}, ended {:?} at {:.0} s, message {:?}", said(&squad, "revisit"), ended_for(&squad), sim.time, sim.players[HUMAN].message.0);
    assert_eq!(said(&squad, "revisit").len(), 1, "no revisit pass: {:?}", told(&squad));
    assert!(hot.is_some(), "he was never seen in the sauna: {:?}", told(&squad));
    assert!(!secure_with_him_up, "secure called with him up");
    assert!(down_at.is_some(), "he was found but is still up");
    assert_eq!(ended_for(&squad).len(), 1);
    assert!(ended_for(&squad)[0].starts_with("why=done"), "{:?}", ended_for(&squad));
    assert_eq!(sim.players[HUMAN].message.0, "Area secure");
    assert!(lines.iter().any(|s| s.line == Line::Kind(voice::K_CLEAR)), "{lines:?}");
}

/// The rules a live game plays by, as a card's game has them
fn live_game_rules(sim: &mut Sim) {
    use crate::recording::Rules;
    Rules { player_bodies: true, ladder_run: true, smart_aim: true, terrorist_doors: true, fear_and_stealth: true, team_search: true, ladder_walls: true, plan_execution: true, aim_at_seen_part: true, difficulty_skills: true, armour_damage: true, heard_look: true, spaced_starts: true, scaled_starts: true, steady_follow: true, smooth_turns: true, walk_by_route: true, rooms_fully_seen: true, thrown_collision: true, ..Rules::default() }.apply(sim);
}

#[test]
fn on_rm10_a_search_leader_gets_through_the_first_door_with_smooth_turns() {
    let Some((mut sim, mut squad, _npc)) = rm10_sauna_from([34460.0, 32767.0, 32100.0]) else { return };
    live_game_rules(&mut sim);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let mut trail = Vec::new();
    let mut got_through = false;
    for k in 0..(60.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let up = squad.up(&sim);
        if let Some(&l) = up.first() {
            let at = pos(&sim, l);
            if k % 25 == 0 {
                trail.push((sim.time as i32, at[0] as i32, at[2] as i32));
            }
            got_through |= at[0] > 34520.0 || at[2] > 32200.0;
        }
    }
    println!("rm10 leader: {trail:?}");
    assert!(got_through, "the leader never got through the door: {trail:?}");
}

/// When sector `s` was first made hot
fn said_hot(squad: &Squad, s: usize) -> Option<f32> {
    said(squad, "hot").into_iter().find(|(_, d)| field(d, "sector") == s.to_string()).map(|(t, _)| t)
}

#[test]
fn on_rm10_a_terrorist_seen_in_the_sauna_makes_its_sector_one_to_search_again() {
    let Some((mut sim, mut squad, npc)) = rm10_with_the_sauna_terrorist() else { return };
    let nav = squad.nav.clone().unwrap();
    let sauna_patch = nav.patch_at(&sim, SAUNA).expect("the sauna is in a patch");
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let sauna = squad.sweep.as_ref().unwrap().sector_of_patch(sauna_patch).expect("the sauna is in a sector");
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    for s in 0..sweep.len() {
        sweep.walked(s, now, 0);
    }
    // A teammate stands at the sauna's sector's point (where walking sweeps it), facing him
    let point = squad.sweep.as_ref().unwrap().sector(sauna).at;
    let m = squad.members[0].slot;
    sim.players[m].player = Player::new(point);
    sim.players[m].look.0 = crate::sim::quantize(yaw_of(sub(SAUNA, point)));
    let mut contact = None;
    let mut secure = false;
    let mut sent = false;
    for _ in 0..(10.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        secure |= !sim.npcs[npc].health.is_dead() && sim.players[HUMAN].message.0 == "Area secure";
        if contact.is_none() {
            contact = said(&squad, "contact").into_iter().find(|(_, d)| field(d, "sector") == sauna.to_string() && field(d, "terrorist") == npc.to_string());
        }
        sent |= squad.team.search.as_ref().is_some_and(|r| r.target == Some(sauna));
        if contact.is_some() && (sent || squad.searching().is_none()) {
            break;
        }
    }
    println!("rm10: contact {contact:?}, the sauna's sector {:?}, events {:?}", squad.sweep.as_ref().unwrap().state(sauna), told(&squad));
    assert!(contact.is_some(), "the terrorist in sight did not make his sector one to search");
    assert!(!secure, "the area was called secure with him up");
    // The team is sent to his sector, unless the one who saw him there put him down first (then the
    // search is done)
    let dead = sim.npcs[npc].health.is_dead();
    assert!(sent || (dead && ended_for(&squad).iter().any(|e| e.starts_with("why=done"))), "the team was not sent to his sector: {:?}", told(&squad));
}

/// Where the last terrorist of a reported rm10 game squatted, in the sauna, all game long
const SAUNA: V3 = [34457.0, 32767.0, 33677.0];

// A report, not a check that must hold in every build: what the grid has at the sauna and how its
// sectors were swept (data needed). Run it with `tools/remote.sh test 'on_rm10_the_sauna -- --ignored'`.
#[test]
#[ignore]
fn on_rm10_the_sauna_is_visited_or_the_search_says_it_was_not_reached() {
    let Some((mut sim, mut squad)) = rm10_low() else { return };
    let nav = squad.nav.clone().unwrap();
    // What the grid has at the sauna
    let floor = sim.world.floor_rooms(SAUNA);
    let standing = sim.standing_rooms(SAUNA, None).0;
    let place = nav.grid.attach_place(&sim.world, SAUNA, &standing);
    let near_place = nav.grid.locate(SAUNA, &standing);
    let home = nav.grid.attach_place(&sim.world, pos(&sim, squad.members[0].slot), &sim.standing_rooms(pos(&sim, squad.members[0].slot), None).0);
    println!("sauna: floor rooms {floor:?}, standing rooms {standing:?}, attach place {place:?}, nearest place {near_place:?} at {:?} (room {:?}, group {:?}; the team's group {:?})",
        near_place.map(|i| nav.grid.at(i)), near_place.map(|i| nav.grid.room_of(i)), near_place.map(|i| nav.grid.group_of(i)), home.map(|i| nav.grid.group_of(i)));
    let held = nav.patch_at(&sim, SAUNA);
    println!("sauna: its patch {held:?} {:?}", held.map(|p| (nav.patches[p].at, nav.patches[p].room, nav.patches[p].node, flat(nav.patches[p].at, SAUNA))));
    let close: Vec<usize> = (0..nav.patches.len()).filter(|&p| flat(nav.patches[p].at, SAUNA) < 1600.0 && (nav.patches[p].at[1] - SAUNA[1]).abs() < 300.0).collect();
    let all = all_ways_from(&sim, &squad, squad.members[0].slot);
    for &p in &close {
        let pa = &nav.patches[p];
        println!("sauna: near patch {p} at {:?} room {} node {} {:.0} from the spot, cost by every way {:.0}", pa.at, pa.room, pa.node, flat(pa.at, SAUNA), all[pa.node as usize]);
    }
    // Whether the sauna is in sight of its sector's point, by the walls alone and as the game stands
    if let Some(p) = held {
        let up = |v: V3| [v[0], v[1] + 100.0, v[2]];
        let (a, b) = (up(nav.patches[p].at), up(SAUNA));
        let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
        let dir = [(b[0] - a[0]) / d, (b[1] - a[1]) / d, (b[2] - a[2]) / d];
        let doors: Vec<usize> = (0..sim.doors.len()).collect();
        let walls = sim.world.line_hit_past(a, dir, d, &doors).map(|h| h.dist);
        let start = nav.patches[p].node;
        let mut flood = Flood::new();
        flood.reset(start, None);
        let blockers = Blockers::capture(&sim.world, sim.panes.len(), &[]);
        while !flood.step(&nav.grid, &sim.world, &blockers, &[], &mut 1_000_000) {}
        let walk = near_place.map(|n| flood.paths.cost[n as usize]);
        println!("sauna: from its sector's point {d:.0} straight: ray_clear {}, the walls stop the line at {walls:?}, the walk there costs {walk:?}", ray_clear(&sim, a, b));
        // The places of the grid in the sauna's cell that the point does not see
        let hidden: Vec<(u32, V3)> = nav.grid.points().filter(|&(_, at, room)| room == nav.patches[p].room && nav.patch_at(&sim, at) == Some(p))
            .filter(|&(_, at, _)| {
                let c = up(at);
                let d = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2) + (c[2] - a[2]).powi(2)).sqrt().max(1.0);
                sim.world.line_hit_past(a, [(c[0] - a[0]) / d, (c[1] - a[1]) / d, (c[2] - a[2]) / d], d, &doors).is_some_and(|h| h.dist < d - 30.0)
            }).map(|(n, at, _)| (n, at)).collect();
        let all_in = nav.grid.points().filter(|&(_, at, room)| room == nav.patches[p].room && nav.patch_at(&sim, at) == Some(p)).count();
        println!("sauna: its cell has {all_in} grid places, {} hidden from the point; hidden ones near the spot: {:?}", hidden.len(), hidden.iter().filter(|(_, at)| flat(*at, SAUNA) < 200.0).take(5).collect::<Vec<_>>());
    }
    for (d, door) in sim.doors.iter().enumerate().filter(|(_, d)| flat(d.center(0.0), SAUNA) < 1200.0) {
        println!("sauna: door {d} {} portal {:?} open {:.2} at {:?}", door.name, door.portal, sim.door_states[d].open, door.center(0.0));
    }
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    squad.take_said();
    let mut said = Vec::new();
    let mut nearest = f32::INFINITY;
    let mut how: Vec<(usize, f32, String)> = Vec::new();
    let mut was: Vec<bool> = Vec::new();
    for _ in 0..(1500.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        said.extend(squad.take_said());
        let up = squad.up(&sim);
        for &m in &up {
            let at = pos(&sim, m);
            if (at[1] - SAUNA[1]).abs() < 150.0 {
                nearest = nearest.min(flat(at, SAUNA));
            }
        }
        let sweep = squad.sweep.as_ref().unwrap();
        was.resize(sweep.len(), false);
        for &p in &close {
            if !was[p] && matches!(sweep.state(p), SectorState::Swept { .. }) {
                was[p] = true;
                let target = sweep.sector(p).at;
                let (who, d) = up.iter().map(|&m| (m, flat(pos(&sim, m), target))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((usize::MAX, f32::INFINITY));
                let by = if d <= search::ARRIVE { "walked".to_string() } else { format!("seen by {who} from {:?}, {d:.0} off", pos(&sim, who)) };
                how.push((p, sim.time, by));
            }
        }
        if squad.searching().is_none() {
            break;
        }
    }
    println!("sauna: swept {how:?}");
    println!("sauna: the nearest a member came on its floor {nearest:.0}; ended {:?} at {:.0} s, message {:?}, {} of {} swept", ended_for(&squad), sim.time, sim.players[HUMAN].message.0, squad.sectors_swept().unwrap_or(0), squad.sectors().unwrap_or(0));
    let visited = nearest <= search::ARRIVE;
    let not_reached = sim.players[HUMAN].message.0.ends_with("not reached") && ended_for(&squad).iter().any(|e| e.starts_with("why=gave_up"));
    assert!(visited || not_reached, "the sauna was never visited (nearest {nearest:.0}) and the search ended {:?}: {:?}", ended_for(&squad), sim.players[HUMAN].message.0);
    if not_reached {
        assert!(said.iter().all(|s| s.line != Line::Kind(voice::K_CLEAR)), "a clear call with the sauna not reached");
    }
}

// ---- the review's round

#[test]
fn a_sector_swept_by_one_team_is_never_gone_to_by_another_for_sweeping() {
    let Some(all) = four_teams() else { return };
    assert_eq!(all.swept_targets, 0, "ticks on which a team still went to a sector swept before");
    // Two teams are never sent to one sector the first has not let go: what the first sweeps, the
    // second never set out for
    assert_eq!(all.picked_by_two, 0, "sectors two teams were sent to");
}

/// cl01's pocket with the player's team and red beside it, both searching
fn pocket_two_teams() -> Option<(Sim, Squad)> {
    let (mut sim, mut squad) = slow()?;
    let spots: Vec<V3> = (0..2).map(|k| [24540.0 - 100.0 * k as f32, 32768.0, 33800.0]).collect();
    let mut red = squad.sibling();
    assert_eq!(red.raise_team(&mut sim, &spots, 90.0).len(), 2);
    red.set_plan(1, &[], false);
    squad.add_team(red);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false)), "Search");
    Some((sim, squad))
}

/// As `pocket_two_teams`, with all but the room behind the pocket's door 106_door02 swept already:
/// both teams' ways go through that one shut door
fn pocket_two_teams_one_door() -> Option<(Sim, Squad)> {
    let (sim, mut squad) = pocket_two_teams()?;
    let nav = squad.nav.clone().unwrap();
    let portal = sim.doors[door_named(&sim, "106_door02")].portal.expect("in a doorway") as u32;
    let mut beyond = None;
    for i in 0..nav.grid.len() as u32 {
        for (j, _, tag) in nav.grid.links_of(i) {
            if tag == Some(portal) {
                beyond = [nav.grid.room_of(i), nav.grid.room_of(j)].into_iter().find(|r| !matches!(r, 106 | 107));
            }
        }
    }
    let room = beyond.expect("a room behind the door");
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    let others: Vec<usize> = (0..sweep.len()).filter(|&s| sweep.sector(s).room != room).collect();
    for s in others {
        sweep.walked(s, now, 99);
    }
    println!("behind 106_door02: room {room}, {} sectors", sweep.len() - sweep.swept_count());
    Some((sim, squad))
}

#[test]
fn a_door_being_entered_by_one_team_is_not_entered_by_another_at_the_same_time() {
    // Two teams start side by side in the pocket, whose ways out are its shut doors
    let Some((mut sim, mut squad)) = pocket_two_teams_one_door() else { return };
    let mut overlaps = 0;
    for _ in 0..(150.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let portals: Vec<u32> = squad.teams().filter_map(|t| t.team.search.as_ref().and_then(|r| r.entry.as_ref()).map(|e| e.portal)).collect();
        if portals.iter().enumerate().any(|(i, p)| portals[..i].contains(p)) {
            overlaps += 1;
        }
    }
    let waits: Vec<(f32, &'static str, String)> = [0, 1].iter().flat_map(|&n| told_by(&squad, n)).filter(|e| e.1 == "wait_door").collect();
    println!("two teams in the pocket: {overlaps} ticks with both in one doorway, waits {waits:?}");
    assert_eq!(overlaps, 0, "ticks with two teams' entries at one doorway");
    assert!(!waits.is_empty(), "no team ever came to a doorway the other was going in by: the test says nothing");
}

#[test]
fn a_claim_is_kept_while_the_team_makes_headway() {
    // A team on a long walk to its sector, making headway all the way, keeps it: its hold is made
    // to run out a second after the pick (as a walk longer than the hold would), and it still gets there
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.search_blind = true;
    let costs = no_ladder_ways_from(&sim, &squad, squad.members[0].slot);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    let far = (0..sweep.len()).find(|&s| (2000.0..4000.0).contains(&costs[sweep.sector(s).node as usize])).expect("a sector 2000 to 4000 away");
    for s in (0..sweep.len()).filter(|&s| s != far) {
        sweep.walked(s, now, 99);
    }
    let mut shortened = false;
    for _ in 0..(90.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if let Some(run) = squad.team.search.as_mut().filter(|r| r.target == Some(far) && !shortened) {
            run.claim_until = sim.time + 1.0;
            shortened = true;
        }
        if squad.searching().is_none() {
            break;
        }
    }
    println!("long walk: {:?}", told(&squad));
    assert!(shortened, "the far sector was never picked");
    assert!(said(&squad, "lapsed").is_empty(), "the hold ran out while the team made headway: {:?}", told(&squad));
    assert!(matches!(squad.sweep.as_ref().unwrap().state(far), SectorState::Swept { by: 0, .. }), "the team never got there: {:?}", told(&squad));
}

#[test]
fn an_ai_teams_search_that_ends_gives_it_back_its_plan_and_only_the_players_team_holds() {
    let Some((mut sim, mut squad)) = cl01_teams() else { return };
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false)), "Search");
    spend(&mut sim, &mut squad, 3.0);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearchStop(SearchScope::All)), "Search stopped");
    let mut resumed: Vec<u32> = Vec::new();
    for _ in 0..(5.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        for t in squad.others.iter().filter(|t| t.team.current().is_some()) {
            if !resumed.contains(&t.team.number) {
                resumed.push(t.team.number);
            }
        }
    }
    resumed.sort_unstable();
    assert_eq!(resumed, [1, 2, 3], "the AI teams that went back to their plans");
    assert!(squad.others.iter().all(|t| !t.team.search_hold));
    // The player's own team holds where it stopped, until his next order
    assert!(squad.team.search_hold && !squad.team.stepping());
    assert!(matches!(squad.order(), Order::Go { reached: true, .. }), "{:?}", squad.order());
}

#[test]
fn the_players_teams_word_and_another_teams_on_one_tick_are_both_shown() {
    let Some((mut sim, mut squad)) = cl01_teams() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false));
    spend(&mut sim, &mut squad, 0.5);
    // On one tick the player's team and red both have a word for the HUD
    let now = sim.time;
    squad.caption = Some(("AREA SECURE".to_string(), now + ORDER_SHOWN));
    squad.others[0].caption = Some(("RED: AREA SECURE".to_string(), now + ORDER_SHOWN));
    let input = stand(&sim);
    squad.tick(&mut sim, HUMAN, input);
    assert_eq!(squad.order_caption(sim.time), Some("AREA SECURE / RED: AREA SECURE"));
    // An older word of the player's is replaced
    let now = sim.time;
    squad.caption = Some(("SEARCH".to_string(), now + 1.0));
    squad.others[0].caption = Some(("RED: AREA SECURE".to_string(), now + ORDER_SHOWN));
    let input = stand(&sim);
    squad.tick(&mut sim, HUMAN, input);
    assert_eq!(squad.order_caption(sim.time), Some("RED: AREA SECURE"));
}

#[test]
fn the_terrorists_left_are_the_missions_count_where_it_has_one() {
    // The box room, with a terrorist far off whom the mission does not count (it is not one of its
    // terrorists): the count the player is told is the mission's, so the area is secure
    use crate::sim::rules::{MissionRules, Role};
    let (mut sim, mut squad) = on(2);
    let first = sim.npcs.len();
    sim.npcs.push(super::super::tests::terrorist_at([20000.0, 0.0, 20000.0]));
    let mut roles = vec![Role::Corpse; first];
    roles.push(Role::Corpse);
    sim.start_rules(MissionRules::new(crate::mission::Kind::Classic, crate::objectives::VicCond::parse(crate::objectives::KILL_ALL), roles, None));
    assert_eq!(sim.mission_status().map(|m| m.terrorists_left), Some(0));
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    spend(&mut sim, &mut squad, 20.0);
    assert_eq!(squad.searching(), None, "{:?}", told(&squad));
    assert_eq!(sim.players[HUMAN].message.0, "Area secure");
}

// ---- contacts, hostages, the revisit pass, the last terrorist

/// A terrorist far off the level, where no one can see him or get to him: still up, so counted
fn far_terrorist(sim: &mut Sim) -> usize {
    sim.npcs.push(super::super::tests::terrorist_at([20000.0, 32767.0, 20000.0]));
    sim.npcs.len() - 1
}

/// A terrorist is shot dead
fn kill(sim: &mut Sim, npc: usize) {
    sim.npcs[npc].health.state = crate::combat::NpcState::Dead { motion: "x", start: sim.time };
}

/// The sectors of cl01's pocket (rooms 106 and 107) and what walking to each costs from where the
/// first member stands (none of the level's other rooms)
fn pocket_costs(sim: &Sim, squad: &Squad, from: usize) -> Vec<(usize, f32)> {
    let costs = no_ladder_ways_from(sim, squad, from);
    let sweep = squad.sweep.as_ref().expect("a search was ordered");
    (0..sweep.len()).filter(|&s| matches!(sweep.sector(s).room, 106 | 107)).map(|s| (s, costs[sweep.sector(s).node as usize])).filter(|(_, c)| c.is_finite()).collect()
}

/// The pocket's sector that costs the most to walk to
fn pocket_far(sim: &Sim, squad: &Squad, from: usize) -> usize {
    pocket_costs(sim, squad, from).into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).expect("the pocket has sectors").0
}

/// The first sector the search picked, and why
fn first_pick(squad: &Squad) -> Option<(String, String)> {
    said(squad, "pick").first().map(|(_, d)| (field(d, "sector"), field(d, "reason")))
}

/// Searches cl01's pocket with the leader on his way to a point a step and a half off and the second
/// man held far behind him and never stuck, so that he stands and waits for that man: when the first
/// stall came, in seconds of the `seconds` run (none: there was none)
fn stall_with_a_man_left_behind(ai: RainbowAi, ordered: bool, doors: bool, seconds: f32) -> Option<Option<f32>> {
    let (mut sim, mut squad) = slow()?;
    sim.ordered_search = ordered;
    sim.double_doors = doors;
    squad.set_ai(ai, 7);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    pocket_only(&mut squad, sim.time);
    for _ in 0..(5.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if count(&squad, "pick") > 0 {
            break;
        }
    }
    let (first, second) = (squad.members[0].slot, squad.members[1].slot);
    let held = pos(&sim, first);
    let near = [held[0] + 150.0, held[1], held[2]];
    let behind = [held[0] + 3000.0, held[1], held[2]];
    // He is sent to the pocket's farthest sector, which he does not see from where he stands, by the
    // near point: kept as a place to look from, so the search does not move it
    let sweep = squad.sweep.as_ref().unwrap();
    let away = |s: usize| flat(sweep.sector(s).at, held);
    let t = (0..sweep.len()).filter(|&s| matches!(sweep.sector(s).room, 106 | 107) && !matches!(sweep.state(s), SectorState::Swept { .. })).max_by(|&a, &b| away(a).total_cmp(&away(b))).expect("a sector left");
    let unseen = sweep.goal_from(t, None, sweep.sector(t).at);
    let run = squad.team.search.as_mut().unwrap();
    (run.target, run.vantage) = (Some(t), Some((unseen, near)));
    squad.order = Order::Go { point: near, reached: false };
    let began = sim.time;
    while sim.time - began < seconds {
        sim.players[first].player = Player::new(held);
        sim.players[second].player = Player::new(behind);
        squad.members[1].stuck = 0;
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if count(&squad, "stall") > 0 {
            return Some(Some(sim.time - began));
        }
    }
    Some(None)
}

#[test]
fn a_leader_waiting_for_a_man_left_behind_does_not_stall() {
    for ai in [RainbowAi::Original, RainbowAi::Elite] {
        let Some(stalled_at) = stall_with_a_man_left_behind(ai, true, true, 18.0) else { return };
        assert_eq!(stalled_at, None, "{ai:?}: stalled while he waited");
    }
}

#[test]
fn a_wait_for_a_man_left_behind_that_never_ends_is_still_a_stall() {
    let Some(stalled_at) = stall_with_a_man_left_behind(RainbowAi::Original, true, true, 60.0) else { return };
    let at = stalled_at.expect("no stall in 60 s: the wait was not capped");
    assert!(at >= search::BUSY_CAP, "stalled at {at:.1} s, before the cap");
    // With the search as before the wait holds nothing
    let Some(before) = stall_with_a_man_left_behind(RainbowAi::Original, false, true, 60.0) else { return };
    assert!(before.is_some_and(|at| at < search::BUSY_CAP), "{before:?}");
}

// A scene from before the doors' rule plays its wait as it did
#[test]
fn without_the_doors_rule_a_wait_for_a_man_left_behind_is_a_stall_as_before() {
    let Some(before) = stall_with_a_man_left_behind(RainbowAi::Original, true, false, 60.0) else { return };
    assert!(before.is_some_and(|at| at < search::BUSY_CAP), "{before:?}");
}

#[test]
fn while_a_member_fights_no_pick_and_no_stall() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    pocket_only(&mut squad, sim.time);
    for _ in 0..(5.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if count(&squad, "pick") > 0 {
            break;
        }
    }
    assert!(count(&squad, "pick") > 0, "{:?}", told(&squad));
    let first = squad.members[0].slot;
    let held = pos(&sim, first);
    // The pricing of the sectors for a new pick is under way when the fight begins
    {
        let nav = squad.nav.clone().unwrap();
        let start = nav.grid.attach_place(&sim.world, held, &sim.standing_rooms(held, None).0).expect("on the grid");
        let run = squad.team.search.as_mut().unwrap();
        run.target = None;
        let mut flood = Flood::new();
        flood.reset(start, None);
        run.flood = Some(Pending { flood, blockers: Blockers::capture(&sim.world, sim.panes.len(), &[]).forbid_ladders(true), start });
    }
    let (picks, stalls) = (count(&squad, "pick"), count(&squad, "stall") + count(&squad, "lapsed"));
    // The first member fights for 15 s, standing where he is: no pick, no stall
    for _ in 0..(15.0 / TICK) as usize {
        squad.members[0].target = Some(Held { npc: 0, aim: sim.eye(first), seen_at: sim.time });
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        sim.players[first].player = Player::new(held);
    }
    assert_eq!(count(&squad, "pick"), picks, "a pick while a member fought: {:?}", told(&squad));
    assert_eq!(count(&squad, "stall") + count(&squad, "lapsed"), stalls, "a stall while a member fought: {:?}", told(&squad));
    assert!(squad.searching().is_some());
    // The fight over, the pick comes
    spend(&mut sim, &mut squad, 3.0);
    assert!(count(&squad, "pick") > picks, "no pick after the fight: {:?}", told(&squad));
}

#[test]
fn the_revisit_pass_runs_oldest_first_and_again_and_again_while_a_terrorist_is_up() {
    let Some((mut sim, mut squad)) = slow() else { return };
    // The doors locked, nothing to open them: the pocket is all the team can stand in again. A
    // terrorist is up where no one can see him or get to him.
    lock_all(&mut sim);
    far_terrorist(&mut sim);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    pocket_only(&mut squad, sim.time);
    squad.take_said();
    let mut said_lines = Vec::new();
    let mut list: Option<(f32, Vec<usize>)> = None;
    for _ in 0..(300.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        said_lines.extend(squad.take_said());
        if list.is_none() {
            if let Some(r) = squad.team.search.as_ref().and_then(|r| r.revisit.clone()) {
                list = Some(r);
            }
        }
        if squad.searching().is_none() {
            break;
        }
    }
    println!("revisit: {:?}", told(&squad));
    let (since, order) = list.expect("no revisit pass");
    assert!(said(&squad, "revisit").len() >= 2, "the pass was begun once: {:?}", told(&squad));
    // Its picks follow the pass's order, oldest swept first, but where a stall sent the team on
    let events = told(&squad);
    let mut at = None;
    let mut revisits = 0;
    let mut passes = 0;
    for (what, d) in &events {
        match *what {
            "revisit" => passes += 1,
            // (the first pass's order; the passes after it are of what a way still leads to)
            "pick" if field(d, "reason") == "revisit" && passes == 1 => {
                let s: usize = field(d, "sector").parse().unwrap();
                let k = order.iter().position(|&o| o == s).expect("a revisit pick not in the pass");
                assert!(at.is_none_or(|a| k > a), "sector {s} at {k} after {at:?}: {events:?}");
                at = Some(k);
                revisits += 1;
            }
            // (a stall, or a door it found it cannot open, prices the sectors again)
            "stall" | "lapsed" | "barred" => at = None,
            _ => {}
        }
    }
    assert!(revisits > 0);
    // Every sector of the pocket stood in again, and the pass begun again: with him up the search
    // does not end swept, nor is anything called secure, until the player stops it
    let sweep = squad.sweep.as_ref().unwrap();
    let missed: Vec<usize> = pocket_costs(&sim, &squad, squad.members[0].slot).into_iter().map(|(s, _)| s).filter(|&s| !sweep.walked_since(s, since)).collect();
    assert!(missed.is_empty(), "the revisit never stood in {missed:?}");
    assert!(squad.searching().is_some() && ended_for(&squad).is_empty(), "{:?}", told(&squad));
    assert!(said_lines.iter().all(|s| s.line != Line::Kind(voice::K_CLEAR)), "{said_lines:?}");
}

#[test]
fn no_terrorists_left_ends_done() {
    let (mut sim, mut squad) = on(3);
    let npc = far_terrorist(&mut sim);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    squad.take_said();
    spend(&mut sim, &mut squad, 1.0);
    assert!(squad.searching().is_some(), "it ended with him up: {:?}", told(&squad));
    kill(&mut sim, npc);
    spend(&mut sim, &mut squad, 0.5);
    assert_eq!(squad.searching(), None, "{:?}", told(&squad));
    assert_eq!(squad.search_state(), "done");
    let e = ended_for(&squad);
    assert!(e.len() == 1 && e[0].starts_with("why=done"), "{e:?}");
    assert_eq!(sim.players[HUMAN].message.0, "Area secure");
    assert_eq!(squad.order_caption(sim.time), Some("AREA SECURE"));
    assert!(squad.take_said().iter().any(|s| s.line == Line::Kind(voice::K_CLEAR)));
    assert!(squad.team.search_hold && matches!(squad.order(), Order::Go { reached: true, .. }), "they hold where they finished");
    // With none up from the start, a search is not done at once: it sweeps, then says secure
    let (mut sim, mut squad) = on(3);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    spend(&mut sim, &mut squad, 0.2);
    assert!(said(&squad, "done").is_empty());
}

/// cl01's pocket with `terrorists` far off, the search ordered and only the pocket left to sweep:
/// what `know` tells the search's memory is known of him before the first pick, and the first pick
fn first_pick_with(terrorists: usize, know: &str) -> Option<(usize, Option<(String, String)>, Squad)> {
    let (mut sim, mut squad) = slow()?;
    let npcs: Vec<usize> = (0..terrorists).map(|_| far_terrorist(&mut sim)).collect();
    squad.search_blind = true;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    pocket_only(&mut squad, sim.time);
    let far = pocket_far(&sim, &squad, squad.members[0].slot);
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    let at = sweep.sector(far).at;
    match know {
        // A member saw him there a while ago
        "seen" => sweep.saw(npcs[0], at, now),
        // His gunfire was heard from there, after the sector had been swept
        "heard" => {
            sweep.walked(far, now - 5.0, 0);
            sweep.heard_shot(at, now);
        }
        _ => {}
    }
    for _ in 0..(5.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if count(&squad, "pick") > 0 {
            break;
        }
    }
    Some((far, first_pick(&squad), squad))
}

#[test]
fn with_one_terrorist_left_the_team_goes_to_him_and_with_two_it_does_not() {
    // One left, seen there: the team goes where he was last seen, though it is the pocket's farthest
    let Some((far, pick, squad)) = first_pick_with(1, "seen") else { return };
    assert_eq!(pick, Some((far.to_string(), "known".to_string())), "{:?}", told(&squad));
    assert!(said(&squad, "known").iter().any(|(_, d)| field(d, "how") == "seen" && field(d, "sector") == far.to_string()), "{:?}", told(&squad));
    // Heard there after it was swept: it is searched again, first
    let Some((far, pick, squad)) = first_pick_with(1, "heard") else { return };
    assert_eq!(pick, Some((far.to_string(), "known".to_string())), "{:?}", told(&squad));
    assert!(said(&squad, "known").iter().any(|(_, d)| field(d, "how") == "heard"));
    // Two left: what is known of one of them is not where the team goes first
    let Some((far, pick, squad)) = first_pick_with(2, "seen") else { return };
    let (s, reason) = pick.expect("a pick");
    assert_ne!((s, reason.as_str()), (far.to_string(), "known"), "{:?}", told(&squad));
    assert!(said(&squad, "known").is_empty());
    // One left, nothing known of him: nothing the squad could not know is used
    let Some((_, pick, squad)) = first_pick_with(1, "nothing") else { return };
    assert_eq!(pick.map(|p| p.1), Some("nearest".to_string()), "{:?}", told(&squad));
    assert!(said(&squad, "known").is_empty());
}

/// The mission's rules, with a terrorist far off (so that it goes on) and a hostage at `at`: the
/// hostage's character
fn with_hostage_at(sim: &mut Sim, at: V3) -> usize {
    use crate::sim::rules::{MissionRules, Role};
    let first = sim.npcs.len();
    sim.npcs.push(super::super::tests::terrorist_at([20000.0, 32767.0, 20000.0]));
    sim.npcs.push(crate::sim::Npc { pos: at, floor: at[1], name: "Hostage1".into(), ..crate::sim::Npc::default() });
    let mut roles = vec![Role::Corpse; first];
    roles.extend([Role::Terrorist, Role::Hostage]);
    sim.start_rules(MissionRules::new(crate::mission::Kind::Classic, crate::objectives::VicCond::parse(crate::objectives::KILL_ALL), roles, None));
    first + 1
}

#[test]
fn a_hostage_who_follows_a_searching_member_ends_it_escort() {
    // The player's own team: a hostage waits in the pocket's farthest sector
    let Some((mut sim, mut squad)) = slow() else { return };
    // A hostage joins a team on the Escort rule: this one is, and searches
    squad.team.mode = crate::plan::RoeMode::Escort;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let far = pocket_far(&sim, &squad, squad.members[0].slot);
    let at = squad.sweep.as_ref().unwrap().sector(far).at;
    let hostage = with_hostage_at(&mut sim, at);
    pocket_only(&mut squad, sim.time);
    squad.take_said();
    let mut said_lines = Vec::new();
    for _ in 0..(90.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        said_lines.extend(squad.take_said());
        if squad.searching().is_none() {
            break;
        }
    }
    let care = sim.rules.as_ref().unwrap().hostages[0].care;
    println!("escort: {care:?} {:?}", told(&squad));
    let slots: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
    assert!(matches!(care, crate::sim::rules::Care::Following(s) if slots.contains(&s)), "{care:?}");
    let e = ended_for(&squad);
    assert!(e.len() == 1 && e[0].starts_with("why=escort"), "{e:?}");
    assert_eq!(squad.search_state(), "escort");
    assert_eq!(sim.players[HUMAN].message.0, "Hostage found");
    assert_eq!(squad.order_caption(sim.time), Some("HOSTAGE FOUND"));
    assert!(said_lines.iter().any(|s| s.line == Line::Kind(voice::K_ESCORTING)), "{said_lines:?}");
    // The player's team holds there with the hostage, until his next order
    assert!(squad.team.search_hold && matches!(squad.order(), Order::Go { reached: true, .. }));
    assert!(said(&squad, "hostage").iter().any(|(_, d)| field(d, "hostage") == hostage.to_string()));

    // A hostage already going with a member when the search begins does not end it
    let Some((mut sim, mut squad)) = slow() else { return };
    let beside = pos(&sim, squad.members[1].slot);
    let hostage = with_hostage_at(&mut sim, [beside[0] + 40.0, beside[1], beside[2]]);
    sim.tell_hostage(hostage, crate::sim::rules::Care::Following(squad.members[1].slot));
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    spend(&mut sim, &mut squad, 5.0);
    assert!(squad.searching().is_some() && said(&squad, "hostage").is_empty(), "{:?}", told(&squad));

    // Another team: it names itself, and goes back to its plan with the hostage along
    let Some((mut sim, mut squad)) = slow() else { return };
    let spots: Vec<V3> = (0..2).map(|k| [24540.0 - 100.0 * k as f32, 32768.0, 33800.0]).collect();
    let mut red = squad.sibling();
    assert_eq!(red.raise_team(&mut sim, &spots, 90.0).len(), 2);
    red.set_plan(1, &[], false);
    // On the Escort rule, which a hostage joins
    red.team.mode = crate::plan::RoeMode::Escort;
    squad.add_team(red);
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::Team(1), false));
    let far = pocket_far(&sim, &squad, team_of(&squad, 1).members[0].slot);
    let at = squad.sweep.as_ref().unwrap().sector(far).at;
    with_hostage_at(&mut sim, at);
    pocket_only(&mut squad, sim.time);
    let mut messages: Vec<String> = Vec::new();
    for _ in 0..(90.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if !messages.contains(&sim.players[HUMAN].message.0) {
            messages.push(sim.players[HUMAN].message.0.clone());
        }
        if team_of(&squad, 1).team.search.is_none() {
            break;
        }
    }
    let red = team_of(&squad, 1);
    assert!(ended_for_team(&squad, 1).iter().any(|d| d.starts_with("why=escort")), "{:?}", told_by(&squad, 1));
    assert!(messages.iter().any(|m| m == "Red: hostage found"), "{messages:?}");
    assert!(!red.team.search_hold, "red holds: it goes back to its plan");
}

#[test]
fn a_team_searching_turns_while_it_walks_and_does_not_spin_on_the_spot() {
    let run_it = |smooth: bool| {
        let (mut sim, mut squad) = slow()?;
        sim.smooth_turns = smooth;
        sim.steady_follow = true;
        assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "Search");
        let mut turns = super::super::tests::Turns::default();
        for _ in 0..(40.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            turns.watch(&sim, &squad);
        }
        Some(turns)
    };
    let (Some(old), Some(new)) = (run_it(false), run_it(true)) else { return };
    println!("search: spins {:?} -> {:?}, flips {:?} -> {:?}", old.spins, new.spins, old.flips, new.flips);
    assert!(new.spins.iter().sum::<usize>() <= old.spins.iter().sum::<usize>(), "{:?} {:?}", old.spins, new.spins);
    assert!(new.flips.iter().sum::<usize>() <= old.flips.iter().sum::<usize>(), "{:?} {:?}", old.flips, new.flips);
}

#[test]
fn on_cl01_the_sectors_are_rooms_and_not_the_grids_patches() {
    let Some((mut sim, mut squad)) = slow_rooms() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let sweep = squad.sweep.as_ref().expect("a search was ordered");
    let patches = squad.nav.as_ref().unwrap().patches.len();
    let mut sizes: Vec<usize> = (0..sweep.len()).map(|s| sweep.weight(s)).collect();
    sizes.sort_unstable();
    let tiny = sizes.iter().filter(|&&n| n <= super::search::TINY_ROOM).count();
    println!("cl01: {patches} patches make {} sectors, sizes {sizes:?}, {tiny} of {} points or fewer", sweep.len(), super::search::TINY_ROOM);
    assert_eq!(sizes.iter().sum::<usize>(), patches, "every patch is in one sector");
    assert!(sweep.len() * 2 <= patches, "{} sectors of {patches} patches", sweep.len());
    assert!(sizes.last().copied().unwrap_or(0) >= 4, "no room of any size");
    // Each patch is held by the sector that says it holds it
    for p in 0..patches {
        assert!(sweep.sector_of_patch(p).is_some_and(|s| s < sweep.len()));
    }
}

/// rm10 with its sauna terrorist and a second one, standing in the room of the sector farthest from
/// the team (as it stands: unseen from anywhere but there)
fn rm10_with_two_terrorists() -> Option<(Sim, Squad, [usize; 2])> {
    let (mut sim, squad, first) = rm10_with_the_sauna_terrorist()?;
    let nav = squad.nav.clone()?;
    let start = sim.players[HUMAN].player.pos;
    let far = nav.patches.iter().filter(|p| (p.at[1] - start[1]).abs() < 150.0 && ((p.at[0] - SAUNA[0]).powi(2) + (p.at[2] - SAUNA[2]).powi(2)).sqrt() > 4000.0)
        .max_by(|a, b| ((a.at[0] - start[0]).powi(2) + (a.at[2] - start[2]).powi(2)).total_cmp(&((b.at[0] - start[0]).powi(2) + (b.at[2] - start[2]).powi(2))))?.at;
    sim.npcs.push(super::super::tests::terrorist_at(far));
    let second = sim.npcs.len() - 1;
    Some((sim, squad, [first, second]))
}

#[test]
fn on_rm10_with_two_up_and_every_sector_swept_an_order_keeps_the_teams_searching_until_both_are_found() {
    // The reported game: "2 left and it says search completed". Every sector walked or seen, two
    // terrorists up: the order does not end swept; the pass goes round again until none is up
    let Some((mut sim, mut squad, npcs)) = rm10_with_two_terrorists() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    for s in 0..sweep.len() {
        sweep.walked(s, now, 0);
    }
    squad.take_said();
    let mut swept_with_up = false;
    let mut down: Vec<Option<f32>> = vec![None; 2];
    for _ in 0..(2400.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        for (k, &n) in npcs.iter().enumerate() {
            if sim.npcs[n].health.is_dead() && down[k].is_none() {
                down[k] = Some(sim.time);
            }
        }
        swept_with_up |= squad.search_state() == "swept";
        if squad.searching().is_none() {
            break;
        }
    }
    println!("rm10 two up: revisits {}, they fell at {down:?}, ended {:?} at {:.0} s", said(&squad, "revisit").len(), ended_for(&squad), sim.time);
    assert!(!swept_with_up, "it ended swept with terrorists up: {:?}", told(&squad));
    assert!(down.iter().all(|d| d.is_some()), "both were not found: {down:?} {:?}", told(&squad));
    assert!(ended_for(&squad).iter().any(|d| d.starts_with("why=done")), "{:?}", ended_for(&squad));
    assert_eq!(sim.players[HUMAN].message.0, "Area secure");
}

// ---- A reported cl01 hunt: a revisit that stood still, far picks

/// cl01's pocket by rooms, the doors locked and a terrorist up where no one can get to him, every
/// sector seen whole from afar and none stood in, then a minute of the search: how far
/// the leader walked, how many revisit passes were begun, and how many picks were made
fn revisit_of_a_pocket_seen_whole(mended: bool) -> Option<(f32, usize, usize)> {
    let (mut sim, mut squad) = slow_rooms()?;
    sim.search_mend = mended;
    lock_all(&mut sim);
    far_terrorist(&mut sim);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    // (as in the reported game every sector of the level was seen whole, those of the locked rooms too)
    let now = sim.time;
    let sweep = squad.sweep.as_mut().expect("a search was ordered");
    for s in 0..sweep.len() {
        sweep.see_whole(s, now, 0);
    }
    squad.take_said();
    let slot = squad.members[0].slot;
    let mut walked = 0.0;
    let mut at = pos(&sim, slot);
    for _ in 0..(60.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let p = pos(&sim, slot);
        walked += ((p[0] - at[0]).powi(2) + (p[2] - at[2]).powi(2)).sqrt();
        at = p;
    }
    Some((walked, count(&squad, "revisit"), count(&squad, "pick")))
}

#[test]
fn a_revisit_of_rooms_seen_whole_walks_them_again_and_does_not_stand_still() {
    // A reported game: every room was seen, none of it stood in, and a terrorist still up. The revisit
    // took a room seen whole as stood in already, so each pass was over the tick it began: the team
    // picked a sector, dropped it at once and began again, standing where it was.
    let Some((walked, passes, picks)) = revisit_of_a_pocket_seen_whole(false) else { return };
    println!("as before: walked {walked:.0}, {passes} passes, {picks} picks");
    assert!(passes > 20, "as before the revisit is begun again and again, each pass over at once: walked {walked:.0}, {passes} passes");
    let Some((walked, passes, picks)) = revisit_of_a_pocket_seen_whole(true) else { return };
    println!("mended: walked {walked:.0}, {passes} passes, {picks} picks");
    assert!(walked > 1000.0, "the revisit walks the pocket's rooms again: walked {walked:.0}");
    assert!(passes <= 4, "a pass is begun only when the one before is walked: {passes} passes in a minute");
}

/// cl01 with the team where Red stood at one of his late picks, and the sectors left unswept chosen
/// as his were: four that are the nearest by straight line but a long walk round (a wall between),
/// and one farther by line that is a short walk. The sector the search then picks first, and its cost
/// and the four's cheapest; none if no such five are found from there.
fn first_pick_with_a_wall_between(at: V3, mended: bool) -> Option<(usize, f32, usize, f32)> {
    let (mut sim, mut squad) = cl01_pocket_at(at, 0.0)?;
    squad.search_as_before = false;
    sim.search_mend = mended;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let slot = squad.members[0].slot;
    let feet = pos(&sim, slot);
    let costs = no_ladder_ways_from(&sim, &squad, slot);
    let sweep = squad.sweep.as_mut().expect("a search was ordered");
    let lines: Vec<f32> = (0..sweep.len()).map(|s| {
        let a = sweep.sector(s).at;
        ((a[0] - feet[0]).powi(2) + (a[2] - feet[2]).powi(2)).sqrt() + super::search::FLOOR_PENALTY * ((feet[1] - a[1]).abs() / crate::net::tactics::FLOOR).floor()
    }).collect();
    let walks: Vec<f32> = (0..sweep.len()).map(|s| costs.get(sweep.sector(s).node as usize).copied().unwrap_or(f32::INFINITY)).collect();
    let line = |s: usize| lines[s];
    let cost = |s: usize| walks[s];
    let mut by_line: Vec<usize> = (0..sweep.len()).filter(|&s| cost(s).is_finite()).collect();
    by_line.sort_by(|&a, &b| line(a).total_cmp(&line(b)));
    // The cheap one, and the four nearer by line that each cost at least 3000 more to walk to
    let (near, cheap) = by_line.iter().find_map(|&b| {
        let four: Vec<usize> = by_line.iter().copied().filter(|&a| line(a) < line(b) && cost(a) > cost(b) + 3000.0).take(4).collect();
        (four.len() == 4).then_some((four, b))
    })?;
    let now = sim.time;
    for s in 0..sweep.len() {
        if s != cheap && !near.contains(&s) {
            sweep.walked(s, now, 99);
        }
    }
    let four_cheapest = near.iter().map(|&s| cost(s)).fold(f32::INFINITY, f32::min);
    let cheap_cost = cost(cheap);
    squad.take_said();
    for _ in 0..(5.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if let Some((_, d)) = said(&squad, "pick").first() {
            let s: usize = field(d, "sector").parse().unwrap();
            println!("from {at:?}: four by line {near:?} (cheapest {four_cheapest:.0}), cheap {cheap} ({cheap_cost:.0}); picked {d}");
            return Some((s, field(d, "cost").parse().unwrap(), cheap, cheap_cost));
        }
    }
    panic!("no pick from {at:?}: {:?}", told(&squad));
}

#[test]
fn a_pick_is_the_cheapest_walk_not_the_cheapest_of_the_four_nearest_by_line() {
    // Red, alone, picked sectors that cost 6000 to 10000 to walk to as "nearest": the four nearest by
    // straight line were priced, and those can all be a wall away and a long way round
    let mut found = false;
    for at in [[25410.0, 32668.0, 34980.0], [24222.0, 32671.0, 30218.0], [27253.0, 32668.0, 34671.0], [25064.0, 32767.0, 33729.0], [27150.0, 32767.0, 33497.0]] {
        let Some((old, old_cost, cheap, cheap_cost)) = first_pick_with_a_wall_between(at, false) else { continue };
        assert!(old != cheap && old_cost > cheap_cost + 3000.0, "as before the pick is one of the four nearest by line");
        let Some((new, new_cost, _, _)) = first_pick_with_a_wall_between(at, true) else { continue };
        assert_eq!((new, new_cost.round()), (cheap, cheap_cost.round()), "mended, the cheapest walk goes");
        found = true;
    }
    if level("cl01").is_some() {
        assert!(found, "no place with a wall between was found");
    }
}

// ---- A reported rm13 hunt: stuck teammates put back far away, onto ground they could not leave

/// rm13 (data needed) with no terrorists, the player at `player` looking at `look`, and one teammate
/// at `at` sent to `goal`, which no way on the grid leads to from there: the snow slope of room 1 and
/// the strip of room 91 below it, which the grid does not join. Twenty seconds of it: the largest move
/// the teammate made in one tick, how many times it was put back, and whether at the end a way on the
/// grid leads from where it stands back to where it began.
fn stuck_on_rm13(at: V3, goal: V3, player: V3, look: V3, safe: bool) -> Option<(f32, usize, bool)> {
    let (mut sim, _) = level("rm13")?;
    sim.npcs.retain(|n| n.mind.is_none());
    sim.rules = None;
    sim.safe_put_back = safe;
    let floor = |sim: &Sim, p: V3| [p[0], sim.world.ground_at(p[0], p[2], p[1] + 61.0).unwrap_or(p[1]), p[2]];
    let pf = floor(&sim, player);
    sim.players[HUMAN].player = Player::new(pf);
    sim.players[HUMAN].look.0 = crate::sim::quantize(crate::net::bot::yaw_of([look[0] - pf[0], 0.0, look[2] - pf[2]]));
    let start = floor(&sim, [30105.0, 34867.0, 24439.0]);
    let nav = Navigation::for_squad_from(&sim, "data/map/rm13/rm13.map", &[start]);
    let mut squad = Squad::new(Some(nav));
    let f = floor(&sim, at);
    assert_eq!(squad.enlist_at(&mut sim, HUMAN, &[f], 1).len(), 1);
    let slot = squad.members[0].slot;
    sim.players[slot].player = Player::new(f);
    squad.set_plan(0, &[], true);
    let g = floor(&sim, goal);
    let nav = squad.nav.clone().unwrap();
    assert!(nav.grid.path_past_doors(&sim.world, f, &sim.standing_rooms(f, None).0, g, &sim.standing_rooms(g, None).0, &[], &[]).is_err(), "a way leads to the goal");
    squad.order = Order::Go { point: g, reached: false };
    let mut hop: f32 = 0.0;
    let mut was = pos(&sim, slot);
    for _ in 0..(20.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let p = pos(&sim, slot);
        hop = hop.max(((p[0] - was[0]).powi(2) + (p[2] - was[2]).powi(2)).sqrt());
        was = p;
    }
    let put = squad.events.iter().filter(|e| matches!(e, AiEvent::MemberStuck { put_back: true, .. })).count();
    let home = nav.grid.path_past_doors(&sim.world, was, &sim.standing_rooms(was, None).0, f, &sim.standing_rooms(f, None).0, &[], &[]).is_ok();
    println!("rm13 stuck at {at:?}, safe {safe}: largest move in a tick {hop:.0}, put back {put} times, ends at {was:?}, a way home {home}");
    Some((hop, put, home))
}

/// Where green's leader stood stuck on the snow slope, the strip of room 91 below it, and a place
/// for the player away up the slope
const GREEN_STUCK: V3 = [30464.0, 32308.0, 34567.0];
const ROOM_91: V3 = [30340.0, 32142.0, 34980.0];
const UP_THE_SLOPE: V3 = [30460.0, 32400.0, 33200.0];

#[test]
fn a_stuck_teammate_is_never_put_far_away_or_onto_ground_it_cannot_leave() {
    // Without the safe put-back: never put beside the point it was going to on the strip of room 91
    // that no way on the grid leaves (as green was in a reported game), where no way leads back
    let Some((hop, put, home)) = stuck_on_rm13(GREEN_STUCK, ROOM_91, UP_THE_SLOPE, [30460.0, 32400.0, 30000.0], false) else { return };
    assert!(home, "put where no way leads back: hop {hop:.0}, put back {put}");
    // Now: never more than a short hop, and never off the part of the grid that leads on
    let Some((hop, _, home)) = stuck_on_rm13(GREEN_STUCK, ROOM_91, UP_THE_SLOPE, [30460.0, 32400.0, 30000.0], true) else { return };
    assert!(hop <= 200.0 + 1.0, "moved {hop:.0} in one tick");
    assert!(home, "it was put where no way leads back");
}

#[test]
fn a_stuck_teammate_the_player_is_looking_at_is_not_put_back() {
    // Green's leader stuck on the slope, going down it to a point of the grid there: a short hop is a
    // sane place for him, but not while the player looks at him (he would see him vanish)
    let Some((mut sim, _)) = level("rm13") else { return };
    sim.npcs.retain(|n| n.mind.is_none());
    let floor = |sim: &Sim, p: V3| [p[0], sim.world.ground_at(p[0], p[2], p[1] + 61.0).unwrap_or(p[1]), p[2]];
    let start = floor(&sim, [30105.0, 34867.0, 24439.0]);
    let nav = Navigation::for_squad_from(&sim, "data/map/rm13/rm13.map", &[start]);
    let me = sim.add_player(floor(&sim, GREEN_STUCK)).expect("room for a teammate");
    let goal = floor(&sim, [30580.0, 32219.0, 34900.0]);
    let pace = super::super::Pace::at_point(goal, 0.0);
    // (near enough that no fold of the slope hides him)
    let pf = floor(&sim, [30470.0, 32330.0, 34250.0]);
    sim.players[HUMAN].player = Player::new(pf);
    let look_at = |sim: &mut Sim, at: V3| sim.players[HUMAN].look.0 = crate::sim::quantize(crate::net::bot::yaw_of([at[0] - pf[0], 0.0, at[2] - pf[2]]));
    // Looking away: put a short hop off, on ground that leads to the goal
    look_at(&mut sim, [pf[0], pf[1], pf[2] - 1000.0]);
    let spot = super::super::put_back(&sim, Some(&nav), HUMAN, &pace, me).expect("a place a short hop off");
    let feet = pos(&sim, me);
    assert!(((spot[0] - feet[0]).powi(2) + (spot[2] - feet[2]).powi(2)).sqrt() <= 200.0 + 1.0, "{spot:?} from {feet:?}");
    // Looking at him: not put back at all
    look_at(&mut sim, feet);
    assert_eq!(super::super::put_back(&sim, Some(&nav), HUMAN, &pace, me), None);
}

#[test]
fn a_searching_team_says_searching_careful_or_not() {
    let Some((mut sim, mut squad)) = slow() else { return };
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "Search");
    let line = squad.line(&sim, Some(HUMAN));
    assert_eq!(line.caption, Some(("SEARCHING", None)));
    assert_eq!(line.action, "SEARCHING");
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearchCareful), "Search carefully");
    assert_eq!(squad.line(&sim, Some(HUMAN)).caption, Some(("SEARCHING", None)));
}

// ---- A reported rm06 hunt: the search left close rooms for later

/// rm06 (data needed) with no terrorists, the search's rules on (rooms seen whole, mended) and the
/// player and three teammates at `at`
fn rm06_team(at: V3) -> Option<(Sim, Squad)> {
    rm06_with(at, 3)
}

/// As `rm06_team`, with `mates` teammates
fn rm06_with(at: V3, mates: usize) -> Option<(Sim, Squad)> {
    let (mut sim, _) = level("rm06")?;
    sim.npcs.retain(|n| n.mind.is_none());
    sim.rules = None;
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    sim.search_mend = true;
    let feet = [at[0], sim.world.ground_at(at[0], at[2], at[1] + 100.0).unwrap_or(at[1]), at[2]];
    sim.players[HUMAN].player = Player::new(feet);
    let nav = Navigation::for_squad_from(&sim, "data/map/rm06/rm06.map", &[feet]);
    let mut squad = Squad::new(Some(nav));
    squad.walk_sweeps_blind = true;
    let near: Vec<V3> = (0..mates).map(|k| [feet[0] + 100.0 + 60.0 * k as f32, feet[1], feet[2] - 90.0]).collect();
    assert_eq!(squad.enlist_at(&mut sim, HUMAN, &near, mates).len(), mates);
    squad.place_team(&mut sim, HUMAN);
    squad.set_plan(1, &[], true);
    Some((sim, squad))
}

/// One pick of a team's search, or a look at where it stands (`sector` none): when, the sector and
/// why, where the leader stood, the walk cost of every sector from there by the team's own ways (no
/// ladder, its barred doors closed) to its point and to the nearest of its places (its doorway, for a
/// room), which sectors another team was going to then, and which the team had stalled on or given up
struct Picked {
    t: f32,
    sector: usize,
    reason: String,
    feet: V3,
    costs: Vec<f32>,
    near: Vec<f32>,
    held: Vec<bool>,
    cooled: Vec<bool>,
    /// Which sectors the team was to leave alone then for a while: its own cool-off after a stall, or
    /// another team's stall mark (none it has given up)
    resting: Vec<bool>,
}

/// What a search of rm06 came to: each team's picks and what it said (by team number), when each
/// sector was swept (infinite: never) and by which team, each sector's floor height and whether it
/// is open to the sky, how many ticks two teams went to one sector, and how each team's search ended
struct Searched {
    picks: Vec<Vec<Picked>>,
    /// Each team's looks at where it stands, a second apart
    looks: Vec<Vec<Picked>>,
    told: Vec<Vec<(f32, &'static str, String)>>,
    ends: Vec<String>,
    swept_at: Vec<f32>,
    swept_by: Vec<u32>,
    floors: Vec<f32>,
    open: Vec<bool>,
    /// The house each sector is in (`SweepMap::house_of`)
    houses: Vec<Option<u32>>,
    shared: usize,
}

impl Searched {
    fn swept(&self) -> usize {
        self.swept_at.iter().filter(|t| t.is_finite()).count()
    }

    /// Whether sector `s` is a room (under a roof) on the floor at height `y`
    fn room_on(&self, s: usize, y: f32) -> bool {
        !self.open[s] && (self.floors[s] - y).abs() < crate::net::tactics::FLOOR
    }
}

/// Searches with the teams `scope` names for at most `limit` seconds, keeping every pick of every team
fn record(mut sim: Sim, mut squad: Squad, scope: SearchScope, limit: f32) -> Searched {
    let order = if scope == SearchScope::Own { Command::TeamSearch } else { Command::TeamsSearch(scope, false) };
    assert_eq!(squad.command(&mut sim, HUMAN, order), "Search");
    let numbers = squad.scope_numbers(scope);
    let teams = numbers.iter().copied().max().unwrap() as usize + 1;
    let n = squad.sweep.as_ref().unwrap().len();
    let sweep = squad.sweep.as_ref().unwrap();
    let floors = (0..n).map(|s| sweep.sector(s).at[1]).collect();
    let open = (0..n).map(|s| sweep.sector(s).open).collect();
    let houses = (0..n).map(|s| sweep.house_of(s)).collect();
    let mut out = Searched { houses, picks: (0..teams).map(|_| Vec::new()).collect(), looks: (0..teams).map(|_| Vec::new()).collect(), told: vec![Vec::new(); teams], ends: vec!["none".to_string(); teams], swept_at: vec![f32::INFINITY; n], swept_by: vec![u32::MAX; n], floors, open, shared: 0 };
    let nav = squad.nav.clone().unwrap();
    let mut heard = vec![0; teams];
    for _ in 0..(limit / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        out.shared += usize::from(squad.search_shared() > 0);
        let sweep = squad.sweep.as_ref().unwrap();
        for s in 0..n {
            if let SectorState::Swept { by, .. } = sweep.state(s) {
                if !out.swept_at[s].is_finite() {
                    out.swept_at[s] = sim.time;
                    out.swept_by[s] = by;
                }
            }
        }
        let look = (sim.time / LOOK_EVERY).floor() != ((sim.time - TICK) / LOOK_EVERY).floor();
        for &number in &numbers {
            let said = told_by(&squad, number);
            let team = team_of(&squad, number);
            let Some(run) = team.team.search.as_ref() else { continue };
            // Where the team stands, priced as its search prices it
            let at = |t: f32, sector: usize, reason: String| {
                let feet = pos(&sim, team.up(&sim)[0]);
                let rooms = sim.standing_rooms(feet, None).0;
                let start = nav.grid.attach_place(&sim.world, feet, &rooms).or_else(|| nav.grid.locate(feet, &rooms)).expect("on the grid");
                let blockers = Blockers::capture(&sim.world, sim.panes.len(), &[]).bar(run.barred.clone()).forbid_ladders(true);
                let mut flood = Flood::new();
                flood.reset(start, None);
                while !flood.step(&nav.grid, &sim.world, &blockers, &[], &mut 1_000_000) {}
                let costs = (0..n).map(|s| flood.paths.cost.get(sweep.sector(s).node as usize).copied().unwrap_or(f32::INFINITY)).collect();
                let mut near = vec![f32::INFINITY; n];
                for (node, &c) in flood.paths.cost.iter().enumerate() {
                    if let Some(s) = nav.patch_of_node(node as u32).and_then(|p| sweep.sector_of_patch(p)) {
                        near[s] = near[s].min(c);
                    }
                }
                // (a sector another team is going to, or one the ordered search leaves to another team: beside its target)
                let held = (0..n).map(|s| sweep.claim_of(s).is_some_and(|(by, _)| by != number) || sweep.crowd(number, team.up(&sim).len(), sweep.house_of(sector.min(n - 1)), s) > 0).collect();
                let cooled = (0..n).map(|s| run.cooled.iter().any(|&(_, c, _)| c == s)).collect();
                let resting = (0..n).map(|s| !search::given_up(&run.cooled, number, s)
                    && (run.cooled.iter().any(|&(by, c, until)| by == number && c == s && t < until) || sweep.stall_mark(s).is_some_and(|(by, until)| by != number && t < until))).collect();
                Picked { t, sector, reason, feet, costs, near, held, cooled, resting }
            };
            for (t, what, detail) in said.iter().skip(heard[number as usize]) {
                if *what == "pick" {
                    out.picks[number as usize].push(at(*t, field(detail, "sector").parse().unwrap(), field(detail, "reason")));
                }
            }
            heard[number as usize] = said.len();
            if look {
                out.looks[number as usize].push(at(sim.time, usize::MAX, String::new()));
            }
        }
        if squad.teams().all(|t| t.team.search.is_none()) {
            break;
        }
    }
    for &number in &numbers {
        out.told[number as usize] = told_by(&squad, number);
        out.ends[number as usize] = ended_for_team(&squad, number).pop().unwrap_or_else(|| "none".to_string());
    }
    out
}

/// How often (s) a team's place is looked at for `left_for_later`
const LOOK_EVERY: f32 = 1.0;

/// The rooms team `team` walked past and left for later: each room (a sector under a roof) on the
/// floor its leader stood on, not swept, that no other team was going to and it had not stalled on,
/// whose nearest place (its doorway) was a short walk from the leader (`CLOSE` or less) at one of its
/// looks, and that the team then went far from (a walk of `FAR` or more) before it came back to sweep
/// it itself, as (the room, when it was close). A team that sweeps a house keeps to it, so while it
/// goes to a sector of one, a room of another house is not one it left
fn left_for_later(run: &Searched, team: usize) -> Vec<(usize, f32)> {
    const CLOSE: f32 = 1000.0;
    const FAR: f32 = 3000.0;
    let looks = &run.looks[team];
    let mut out: Vec<(usize, f32)> = Vec::new();
    for (k, p) in looks.iter().enumerate() {
        // On a stair he is on the floor nearest his feet, not on each one within reach
        let off = |s: usize| (run.floors[s] - p.feet[1]).abs();
        let nearest = (0..p.costs.len()).map(off).fold(f32::MAX, f32::min);
        for s in 0..p.costs.len() {
            let kept = run.picks[team].iter().rev().find(|q| q.t <= p.t).and_then(|q| run.houses[q.sector]);
            if kept.is_some_and(|h| run.houses[s] != Some(h)) || off(s) > nearest + 40.0 || run.swept_at[s] <= p.t || (run.swept_at[s].is_finite() && run.swept_by[s] != team as u32) || !run.room_on(s, p.feet[1]) || p.held[s] || p.cooled[s] || p.near[s] > CLOSE || out.iter().any(|o| o.0 == s) {
                continue;
            }
            if !run.swept_at[s].is_finite() || looks[k + 1..].iter().any(|q| q.t < run.swept_at[s] && q.near[s] >= FAR && !q.cooled[s]) {
                out.push((s, p.t));
            }
        }
    }
    out
}

/// The times team `team` went from the rooms of one floor to those of another (from one room it
/// picked to the next, contacts aside) with rooms of the first floor still to sweep that a way led to
/// and that no other team was going to, as (when, the room picked, those free to be picked then, those
/// left alone then for a while, see `Picked::resting`). The rooms are those of the house the team was
/// in: it keeps to that one, floor by floor, before any other
fn floor_changes(run: &Searched, team: usize) -> Vec<(f32, usize, Vec<usize>, Vec<usize>)> {
    let rooms: Vec<&Picked> = run.picks[team].iter().filter(|p| p.reason != "hot" && !run.open[p.sector]).collect();
    rooms.windows(2).filter(|w| !run.room_on(w[1].sector, run.floors[w[0].sector])).map(|w| {
        let (was, p) = (w[0], w[1]);
        let y = run.floors[was.sector];
        let (resting, free) = (0..p.costs.len()).filter(|&s| run.room_on(s, y) && run.houses[s] == run.houses[was.sector] && run.swept_at[s] > p.t && p.costs[s].is_finite() && !p.held[s]).partition(|&s| p.resting[s]);
        (p.t, p.sector, free, resting)
    }).collect()
}

/// The floor changes of `floor_changes` with rooms free to be picked left behind, as (when, the room
/// picked, how many were left)
fn floor_left_behind(run: &Searched, team: usize) -> Vec<(f32, usize, usize)> {
    floor_changes(run, team).into_iter().filter(|c| !c.2.is_empty()).map(|c| (c.0, c.1, c.2.len())).collect()
}

/// Each pick of an order that is not of what the team said it planned last (the rooms of a floor, or
/// its open air), as (team, when, sector)
fn off_the_plan(run: &Searched) -> Vec<(usize, f32, usize)> {
    let mut out = Vec::new();
    for (team, told) in run.told.iter().enumerate() {
        let mut plan: Option<(f32, String)> = None;
        for (t, what, d) in told {
            match *what {
                "plan" => plan = Some((field(d, "floor").parse().unwrap(), field(d, "part"))),
                "pick" if field(d, "reason") == "order" => {
                    let s: usize = field(d, "sector").parse().unwrap();
                    let (y, part) = plan.clone().expect("an order is planned before its first pick");
                    if run.open[s] != (part == "open") || (run.floors[s] - y).abs() >= crate::net::tactics::FLOOR {
                        out.push((team, *t, s));
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// rm06 (data needed) as the owner ordered his search: the player and one teammate (team 0) and two
/// teams of three (1 and 2) where they stood, no terrorists, the search's rules on and `ordered` or not
fn rm06_teams(ordered: bool) -> Option<(Sim, Squad)> {
    let (mut sim, mut squad) = rm06_with([29857.0, 32747.0, 32796.0], 1)?;
    sim.ordered_search = ordered;
    squad.set_plan(0, &[], true);
    for (n, spots) in [(1, [[29756.0, 32747.0, 32530.0], [29756.0, 32747.0, 32450.0], [29756.0, 32747.0, 32370.0]]), (2, [[29967.0, 32747.0, 32722.0], [29967.0, 32747.0, 32642.0], [29967.0, 32747.0, 32562.0]])] {
        let mut team = squad.sibling();
        assert_eq!(team.raise_team(&mut sim, &spots, 0.0).len(), 3);
        team.set_plan(n, &[], false);
        squad.add_team(team);
    }
    Some((sim, squad))
}

/// rm06's searches, as before and in order: one team from where the owner's team 1 stood, and his
/// three teams together; run once for the tests that read them
fn rm06_runs() -> Option<&'static [Searched; 4]> {
    static RUNS: std::sync::OnceLock<Option<[Searched; 4]>> = std::sync::OnceLock::new();
    RUNS.get_or_init(|| {
        let one = |ordered: bool| rm06_team([29756.0, 32747.0, 32530.0]).map(|(mut sim, mut squad)| {
            // The case as it was set up: at the pace ours moved at before `Sim::motion_clock`, and its doors turning at
            // the press, and with no slowing on the way up, by whose timing the teams take their sectors
            (sim.ordered_search, sim.motion_clock, sim.operating_door) = (ordered, false, false);
            sim.pace_rules = false;
            record(sim, squad, SearchScope::Own, 900.0)
        });
        let three = |ordered: bool| rm06_teams(ordered).map(|(mut sim, mut squad)| {
            (sim.motion_clock, sim.operating_door, sim.pace_rules) = (false, false, false);
            record(sim, squad, SearchScope::All, 900.0)
        });
        Some([one(false)?, one(true)?, three(false)?, three(true)?])
    }).as_ref()
}

fn report(name: &str, run: &Searched) {
    for team in (0..run.picks.len()).filter(|&t| !run.picks[t].is_empty()) {
        let picks = run.picks[team].iter().map(|p| format!("{}:{}:{:.0}", p.sector, p.reason, p.costs[p.sector])).collect::<Vec<_>>().join(" ");
        println!("rm06 {name} team {team} ({}): {} picks, left for later {:?}, floors left behind {:?}\n  {picks}", run.ends[team], run.picks[team].len(), left_for_later(run, team), floor_left_behind(run, team));
        for (t, what, d) in run.told[team].iter().filter(|e| matches!(e.1, "plan" | "skip")) {
            println!("    {t:.1} {what} {d}");
        }
    }
    println!("rm06 {name}: swept {}/{}, ticks two teams went to one sector {}", run.swept(), run.swept_at.len(), run.shared);
}

#[test]
fn on_rm06_the_ordered_search_leaves_no_more_close_rooms_for_later_than_its_known_limit() {
    let Some([one_before, one, three_before, three]) = rm06_runs() else { return };
    for (name, run) in [("one team as before", one_before), ("one team in order", one), ("three teams as before", three_before), ("three teams in order", three)] {
        report(name, run);
    }
    let left = |run: &Searched| (0..run.picks.len()).map(|t| left_for_later(run, t).len()).sum::<usize>();
    assert!(left(one_before) + left(three_before) > 0, "as before, a team leaves close rooms for later");
    // The known limit: a team takes the near sector first, a sector's cost rising by another
    // team's target beside it, so a close room can wait while the teams spread (none with one team,
    // 3 with three)
    assert!(left(one) <= 3 && left(three) <= 3, "in order, more close rooms are left for later: {} and {}", left(one), left(three));
    // And everything is still swept, the teams never going to one sector together
    assert_eq!(one.swept(), one.swept_at.len());
    // (rm06 has an open sector the teams' walk can stall short of, ordered or not, and which of
    // the two runs gets it goes by their timing: one such sector may be left)
    let unswept = |run: &Searched| (0..run.swept_at.len()).filter(|&s| !run.swept_at[s].is_finite()).collect::<Vec<_>>();
    assert!(unswept(three).len() <= 1 && unswept(three).iter().all(|&s| three.open[s] || unswept(three_before).contains(&s)), "{:?} against {:?}", unswept(three), unswept(three_before));
    assert_eq!(three.shared, 0);
    assert!(three.ends.iter().all(|e| e != "none"), "{:?}", three.ends);
}

#[test]
fn on_rm06_the_ordered_search_seldom_takes_a_stair_with_rooms_of_the_floor_left() {
    let Some([one_before, one, three_before, three]) = rm06_runs() else { return };
    let behind = |run: &Searched| (0..run.picks.len()).flat_map(|t| floor_left_behind(run, t).into_iter().map(move |b| (t, b))).collect::<Vec<_>>();
    println!("rm06 rooms of a floor left behind for another floor: one team as before {:?}, in order {:?}; three teams as before {:?}, in order {:?}", behind(one_before), behind(one), behind(three_before), behind(three));
    assert!(!behind(one_before).is_empty(), "as before, the cheapest walk goes up or down with rooms of the floor left");
    // The near sector goes first, also when it is over a stair: the floor's order only settles near
    // ties, so a stair can be taken with rooms of the floor left. Counted in rooms left behind, the
    // known limit is 4 with one team (two stairs, 3 and 1) and 1 with three
    let rooms = |run: &Searched| behind(run).iter().map(|b| b.1.2).sum::<usize>();
    assert!(rooms(one) <= 4 && rooms(three) <= 1, "one team {:?}, three teams {:?}", behind(one), behind(three));
    // A room is passed over for a while only after a stall on it: no team stalls in the runs in order
    let resting = |run: &Searched| {
        let mut all: Vec<(usize, usize)> = (0..run.picks.len()).flat_map(|t| floor_changes(run, t).into_iter().flat_map(move |c| c.3.into_iter().map(move |s| (t, s)))).collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    assert_eq!(resting(one), []);
    assert_eq!(resting(three), []);
    // Each pick of an order is of what the team said it planned: the rooms of one floor, or its open air
    assert_eq!(off_the_plan(one), []);
    assert_eq!(off_the_plan(three), []);
}

/// Ticks until the team has said `what` `count` times in all, for at most `limit` seconds
fn until_said(sim: &mut Sim, squad: &mut Squad, what: &str, count: usize, limit: f32) -> bool {
    for _ in 0..(limit / TICK) as usize {
        if said(squad, what).len() >= count {
            return true;
        }
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
    }
    said(squad, what).len() >= count
}

/// The sector of the order under way that the team comes to last, far from where it goes, with a
/// terrorist put in it, and the sector it goes to: rm06's one team, searching in order with `left`
/// sectors or more of its order still to do
fn rm06_ordered_with_a_way_to_go(left: usize) -> Option<(Sim, Squad, usize)> {
    let (mut sim, mut squad) = rm06_team([29756.0, 32747.0, 32530.0])?;
    sim.ordered_search = true;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let waits = |squad: &Squad| squad.team.search.as_ref().map_or(0, |r| r.plan.iter().filter(|&&s| !matches!(squad.sweep.as_ref().unwrap().state(s), SectorState::Swept { .. })).count());
    let mut picks = 2;
    assert!(until_said(&mut sim, &mut squad, "pick", picks, 120.0), "{:?}", told(&squad));
    // (a house of a few rooms is soon done: wait for an order with some way to go)
    while waits(&squad) < left {
        picks += 1;
        assert!(until_said(&mut sim, &mut squad, "pick", picks, 120.0), "{:?}", told(&squad));
    }
    let from = pos(&sim, squad.members[0].slot);
    let sweep = squad.sweep.as_ref().unwrap();
    let far = (0..sweep.len()).filter(|&s| !matches!(sweep.state(s), SectorState::Swept { .. }))
        .max_by(|&a, &b| flat(sweep.sector(a).at, from).total_cmp(&flat(sweep.sector(b).at, from))).unwrap();
    Some((sim, squad, far))
}

/// Ticks `seconds`, the team never standing to pick again
fn goes_on_without_a_halt(sim: &mut Sim, squad: &mut Squad, seconds: f32) {
    let was = squad.team.search.as_ref().unwrap().target;
    for _ in 0..(seconds / TICK) as usize {
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
        assert!(!matches!(squad.order(), Order::Go { reached: true, .. }) || squad.team.search.as_ref().unwrap().target != was, "the team halted: {:?}", told(squad));
    }
}

#[test]
fn on_rm06_a_terrorist_seen_far_off_neither_halts_nor_turns_the_ordered_search() {
    let Some((mut sim, mut squad, far)) = rm06_ordered_with_a_way_to_go(3) else { return };
    let at = squad.sweep.as_ref().unwrap().sector(far).at;
    let npc = sim.npcs.len();
    // (three up: with one the search goes to where he was last known, with two it may be told)
    for _ in 0..3 {
        sim.npcs.push(super::super::tests::terrorist_at(at));
    }
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    sweep.saw(npc, at, now);
    sweep.hot(far, now);
    // (as a sector newly hot sets it)
    squad.team.search.as_mut().unwrap().rethink = true;
    let target = squad.team.search.as_ref().unwrap().target;
    let picks = count(&squad, "pick");
    goes_on_without_a_halt(&mut sim, &mut squad, 1.0);
    let run = squad.team.search.as_ref().unwrap();
    assert!(!run.rethink, "it was weighed");
    assert_eq!((run.target, count(&squad, "pick"), count(&squad, "repick")), (target, picks, 0), "{:?}", told(&squad));
}

#[test]
fn on_rm06_where_the_known_places_put_the_last_two_the_search_turns_there_without_a_halt() {
    let Some((mut sim, mut squad, far)) = rm06_ordered_with_a_way_to_go(3) else { return };
    let at = squad.sweep.as_ref().unwrap().sector(far).at;
    for _ in 0..2 {
        sim.npcs.push(super::super::tests::terrorist_at(at));
    }
    squad.search_known = true;
    let was = squad.team.search.as_ref().unwrap().target;
    // A man has since died at a doorway the team keeps off from where it stands
    assert!(squad.team.search.as_ref().unwrap().way_bar.is_empty());
    let nav = squad.nav.clone().unwrap();
    let feet = pos(&sim, squad.members[0].slot);
    let start = nav.grid.attach_place(&sim.world, feet, &sim.standing_rooms(feet, None).0).expect("a place");
    let bars = (0..squad.sweep.as_ref().unwrap().doorways().len()).any(|d| {
        let door = squad.sweep.as_ref().unwrap().doorways()[d].mids[0];
        let sweep = squad.sweep.as_mut().unwrap();
        sweep.man(99, true, door, sim.time);
        sweep.man(99, false, door, sim.time);
        !squad.way_bar(squad.sweep.as_ref().unwrap(), &nav, squad.team.search.as_ref().unwrap(), start, sim.time).is_empty()
    });
    assert!(bars, "no doorway to bar");
    goes_on_without_a_halt(&mut sim, &mut squad, 1.0);
    let target = squad.team.search.as_ref().unwrap().target;
    assert_ne!(target, was, "{:?}", told(&squad));
    assert!(said(&squad, "repick").iter().any(|(_, d)| d.ends_with("why=hot")), "{:?}", told(&squad));
    assert!(!squad.team.search.as_ref().unwrap().way_bar.is_empty(), "it goes by the doorways as they are now");
}

/// The free sector nearest the leader that the team does not go to, three terrorists seen in it:
/// hot, and the walking team to weigh it
fn hot_beside_the_team(sim: &mut Sim, squad: &mut Squad) -> usize {
    let from = pos(sim, squad.members[0].slot);
    let target = squad.team.search.as_ref().unwrap().target;
    let sweep = squad.sweep.as_ref().unwrap();
    let s = (0..sweep.len()).filter(|&s| Some(s) != target && !matches!(sweep.state(s), SectorState::Swept { .. }))
        .min_by(|&a, &b| flat(sweep.sector(a).at, from).total_cmp(&flat(sweep.sector(b).at, from))).unwrap();
    let at = sweep.sector(s).at;
    let npc = sim.npcs.len();
    for _ in 0..3 {
        sim.npcs.push(super::super::tests::terrorist_at(at));
    }
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    sweep.saw(npc, at, now);
    sweep.hot(s, now);
    squad.team.search.as_mut().unwrap().rethink = true;
    s
}

/// One tick, the rethink's flood under way after it
fn flood_begins(sim: &mut Sim, squad: &mut Squad) {
    let input = stand(sim);
    squad.tick(sim, HUMAN, input);
    let run = squad.team.search.as_ref().unwrap();
    assert!(run.flood.is_some() && run.asked.is_some(), "{:?}", told(squad));
}

#[test]
fn on_rm06_the_walk_made_while_the_flood_ran_keeps_the_team_from_turning_back() {
    let Some((mut sim, mut squad, _)) = rm06_ordered_with_a_way_to_go(3) else { return };
    hot_beside_the_team(&mut sim, &mut squad);
    let target = squad.team.search.as_ref().unwrap().target;
    flood_begins(&mut sim, &mut squad);
    squad.team.search.as_mut().unwrap().asked.as_mut().unwrap().walked = 1.0e6;
    goes_on_without_a_halt(&mut sim, &mut squad, 1.0);
    assert_eq!((squad.team.search.as_ref().unwrap().target, count(&squad, "repick")), (target, 0), "{:?}", told(&squad));
}

#[test]
fn on_rm06_a_flood_whose_target_was_swept_meanwhile_is_made_again_from_where_the_team_stands() {
    let Some((mut sim, mut squad, _)) = rm06_ordered_with_a_way_to_go(3) else { return };
    hot_beside_the_team(&mut sim, &mut squad);
    flood_begins(&mut sim, &mut squad);
    let run = squad.team.search.as_mut().unwrap();
    let target = run.target.take().unwrap();
    let now = sim.time;
    squad.sweep.as_mut().unwrap().walked(target, now, 0);
    let picks = count(&squad, "pick");
    let mut again = false;
    for _ in 0..(1.0 / TICK) as usize {
        let input = stand(&mut sim);
        squad.tick(&mut sim, HUMAN, input);
        let run = squad.team.search.as_ref().unwrap();
        // (no pick from the old flood: the first comes of one started with no target)
        if run.flood.is_some() && run.asked.is_none() {
            again = true;
        }
        if count(&squad, "pick") > picks {
            break;
        }
    }
    assert!(again, "{:?}", told(&squad));
}

#[test]
fn on_rm06_each_pick_says_the_way_to_the_nearest_free_sector_it_did_not_take() {
    let Some((_sim, squad, _)) = rm06_ordered_with_a_way_to_go(3) else { return };
    let picks = said(&squad, "pick");
    assert!(picks.len() > 1 && picks.iter().all(|(_, d)| d.contains(" near=")), "{picks:?}");
}

/// Where a reported game on rm13 (medium) had the only two terrorists up: the bunker at the tower's
/// top (room 102, behind a shut door) and one in room 403
const RM13_LAST: [V3; 2] = [[33107.0, 33167.0, 33907.0], [32515.0, 32967.0, 30677.0]];

/// rm13 with the live game's ladders (the wall strips) and rules, only the terrorists of `RM13_LAST`
/// up and kept where they stand, and the team where the reported game's was when its search gave up
fn rm13_with_the_last_two(at: V3) -> Option<(Sim, Squad, Vec<usize>)> {
    let (mut sim, _) = level("rm13")?;
    let keep: Vec<usize> = RM13_LAST.iter().filter_map(|&w| (0..sim.npcs.len()).filter(|&i| sim.npcs[i].mind.is_some() && !sim.is_hostage(i))
        .min_by(|&a, &b| flat(sim.npcs[a].pos, w).total_cmp(&flat(sim.npcs[b].pos, w)))).collect();
    let mut k = 0;
    sim.npcs.retain(|n| {
        let kept = n.mind.is_none() || keep.contains(&k);
        k += 1;
        kept
    });
    let npcs: Vec<usize> = (0..sim.npcs.len()).filter(|&i| sim.npcs[i].mind.is_some()).collect();
    sim.rules = None;
    live_game_rules(&mut sim);
    pin_rm13_last(&mut sim, &npcs);
    sim.use_live_ladders(&[]);
    sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
    let feet = [at[0], sim.world.ground_at(at[0], at[2], at[1] + 100.0).unwrap_or(at[1]), at[2]];
    sim.players[HUMAN].player = Player::new(feet);
    let nav = Navigation::for_squad_from(&sim, "data/map/rm13/rm13.map", &[feet]);
    let mut squad = Squad::new(Some(nav));
    let near: Vec<V3> = (0..3).map(|k| [feet[0] + 100.0 + 60.0 * k as f32, feet[1], feet[2] - 90.0]).collect();
    assert_eq!(squad.enlist_at(&mut sim, HUMAN, &near, 3).len(), 3);
    squad.place_team(&mut sim, HUMAN);
    squad.set_plan(2, &[], true);
    squad.search_as_before = false;
    squad.search_blind = true;
    Some((sim, squad, npcs))
}

/// The terrorists `npcs` stand where `RM13_LAST` says, as terrorists on hold do
fn pin_rm13_last(sim: &mut Sim, npcs: &[usize]) {
    for &i in npcs {
        let w = RM13_LAST.iter().copied().min_by(|&a, &b| flat(sim.npcs[i].pos, a).total_cmp(&flat(sim.npcs[i].pos, b))).unwrap();
        sim.npcs[i].pos = w;
        sim.npcs[i].floor = w[1];
    }
}

/// rm13 as `rm13_with_the_last_two` with only the terrorist of `RM13_LAST[0]` (room 102, up the tower,
/// behind a shut door) kept, the search ordered and every sector walked already but the ones no way
/// leads to except over a ladder (room 500's, on the reported game's team's way): returns those sectors
fn rm13_search_with_a_ladder_room(hint: bool, leave_rooms: &[u32]) -> Option<(Sim, Squad, Vec<usize>, Vec<usize>)> {
    let (mut sim, mut squad, npcs) = rm13_with_the_last_two([32490.0, 32625.0, 34825.0])?;
    // (only the bunker's terrorist: the other is the one nearest the room 403 point, killed)
    let keep = npcs.iter().copied().find(|&i| flat(sim.npcs[i].pos, RM13_LAST[0]) < 1.0)?;
    for &i in npcs.iter().filter(|&&i| i != keep) {
        kill(&mut sim, i);
    }
    squad.search_hint = hint;
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let lead = squad.members[0].slot;
    let (all, own) = (all_ways_from(&sim, &squad, lead), no_ladder_ways_from(&sim, &squad, lead));
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    let over_a_ladder: Vec<usize> = (0..sweep.len()).filter(|&s| { let n = sweep.sector(s).node as usize; all[n].is_finite() && !own[n].is_finite() }).collect();
    for s in 0..sweep.len() {
        if !over_a_ladder.contains(&s) && !leave_rooms.contains(&sweep.sector(s).room) {
            sweep.walked(s, now, 99);
        }
    }
    Some((sim, squad, vec![keep], over_a_ladder))
}

#[test]
fn a_search_with_a_terrorist_up_tries_the_ladders_before_it_says_an_area_was_not_reached() {
    // The reported game: every sector walked but one only a ladder leads to, and the last terrorist
    // up, unseen, in a room behind a shut door: the search ended "1 area not reached" a second after it
    // began, never going round again to find him.
    let Some((mut sim, mut squad, npcs, ladder_only)) = rm13_search_with_a_ladder_room(false, &[]) else { return };
    assert!(!ladder_only.is_empty(), "no sector of rm13 is over a ladder: nothing to test");
    for _ in 0..(400.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        pin_rm13_last(&mut sim, &npcs);
        if squad.searching().is_none() {
            break;
        }
    }
    for (w, d) in told(&squad).iter().filter(|(w, _)| !matches!(*w, "plan" | "hot" | "lead" | "pick")) {
        println!("  {w}: {d}");
    }
    println!("rm13 ended {:?} at {:.0} s, up {:?}", ended_for(&squad), sim.time, npcs.iter().map(|&i| !sim.npcs[i].health.is_dead()).collect::<Vec<_>>());
    let sweep = squad.sweep.as_ref().unwrap();
    assert!(told(&squad).iter().any(|(w, _)| *w == "ladders"), "no try over the ladders: {:?}", told(&squad));
    assert!(ladder_only.iter().all(|&s| matches!(sweep.state(s), SectorState::Swept { .. })), "the room over the ladder was not swept");
}

/// Runs the search on for `seconds` (or until it ends), the terrorists kept where they stand
fn run_rm13(sim: &mut Sim, squad: &mut Squad, npcs: &[usize], seconds: f32) {
    for _ in 0..(seconds / TICK) as usize {
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
        pin_rm13_last(sim, npcs);
        if squad.searching().is_none() {
            break;
        }
    }
}

/// The rooms of the patches of sector `s`
fn rooms_of_sector(squad: &Squad, s: usize) -> Vec<u32> {
    let sweep = squad.sweep.as_ref().unwrap();
    squad.nav.as_ref().unwrap().patches.iter().enumerate().filter(|(p, _)| sweep.sector_of_patch(*p) == Some(s)).map(|(_, p)| p.room).collect()
}

/// The portal of the door of room `room`'s own
fn portal_of_room_door(sim: &Sim, room: u32) -> usize {
    let name = format!("{room}_door");
    sim.doors.iter().find(|d| d.name.starts_with(&name)).and_then(|d| d.portal).expect("a door named for the room")
}

#[test]
fn an_area_no_way_leads_to_with_a_terrorist_up_starts_the_hint_at_his_room_and_those_beside_it() {
    // Room 102's only door is barred (as a locked one the team cannot open is): no way leads to the
    // room the terrorist stands in. The ladder is tried first, then the rooms beside his come first.
    let Some((mut sim, mut squad, npcs, _)) = rm13_search_with_a_ladder_room(true, &[102]) else { return };
    let portal = portal_of_room_door(&sim, 102);
    run_rm13(&mut sim, &mut squad, &npcs, 1.0);
    squad.team.search.as_mut().unwrap().barred.resize(portal + 1, false);
    squad.team.search.as_mut().unwrap().barred[portal] = true;
    run_rm13(&mut sim, &mut squad, &npcs, 300.0);
    let told = told(&squad);
    let at = |what: &str| told.iter().position(|(w, _)| *w == what);
    println!("rm13 hint test: ladders at {:?}, first hint at {:?}", at("ladders"), at("hint"));
    for (w, d) in told.iter().filter(|(w, _)| !matches!(*w, "plan" | "entry" | "entered" | "lead")) {
        println!("  {w}: {d}");
    }
    let (ladders, hint) = (at("ladders").expect("the ladders were tried"), at("hint").expect("the hint began"));
    assert!(ladders < hint, "the hint came before the ladders");
    let first = told.iter().find(|(w, _)| *w == "hint").unwrap();
    assert_eq!(field(&first.1, "why"), "unreached");
    // His own room cannot be gone to: the first of the hint is a room beside it
    let rooms = rooms_of_sector(&squad, field(&first.1, "sector").parse().unwrap());
    let beside: Vec<u32> = sim.doors.iter().filter(|d| d.rooms.len() == 2 && d.rooms.contains(&102)).flat_map(|d| d.rooms.iter().copied().filter(|&r| r != 102)).collect();
    assert!(rooms.iter().any(|r| beside.contains(r)), "the first hint sector's rooms {rooms:?} are not beside 102 ({beside:?})");
}

/// The room 102 search of `rm13_search_with_a_ladder_room` under a `team_search_help` choice: how many hints it was
/// given, and how many times it went to a terrorist's known place
fn rm13_with_search_help(word: &str) -> Option<(usize, usize)> {
    let (hint, known) = crate::sim::squad::search_help(word);
    let (mut sim, mut squad, npcs, _) = rm13_search_with_a_ladder_room(hint, &[102])?;
    squad.search_known = known;
    let portal = portal_of_room_door(&sim, 102);
    run_rm13(&mut sim, &mut squad, &npcs, 1.0);
    squad.team.search.as_mut().unwrap().barred.resize(portal + 1, false);
    squad.team.search.as_mut().unwrap().barred[portal] = true;
    run_rm13(&mut sim, &mut squad, &npcs, 200.0);
    Some((count(&squad, "hint"), count(&squad, "known")))
}

#[test]
fn with_search_help_off_the_search_gets_no_hint_and_knows_no_place() {
    let Some(got) = rm13_with_search_help("off") else { return };
    assert_eq!(got, (0, 0));
}

#[test]
fn with_rough_search_help_the_search_gets_a_hint_and_knows_no_place() {
    let Some((hints, known)) = rm13_with_search_help("rough") else { return };
    assert!(hints >= 1 && known == 0, "{hints} hints, {known} known");
}

#[test]
fn with_exact_search_help_the_search_knows_the_last_terrorists_place() {
    let Some((_, known)) = rm13_with_search_help("exact") else { return };
    assert!(known >= 1, "{known}");
}

#[test]
fn with_the_hint_off_no_hint_is_given() {
    let Some((mut sim, mut squad, npcs, _)) = rm13_search_with_a_ladder_room(false, &[102]) else { return };
    let portal = portal_of_room_door(&sim, 102);
    run_rm13(&mut sim, &mut squad, &npcs, 1.0);
    squad.team.search.as_mut().unwrap().barred.resize(portal + 1, false);
    squad.team.search.as_mut().unwrap().barred[portal] = true;
    run_rm13(&mut sim, &mut squad, &npcs, 200.0);
    assert_eq!(count(&squad, "hint"), 0, "{:?}", told(&squad));
    assert!(count(&squad, "ladders") >= 1, "the ladders are tried with the hint off too");
}

/// The search of `rm13_search_with_a_ladder_room`, on from where its first full recheck is made (as
/// if the revisit pass had been walked), with `more` terrorists far off, up and out of reach
fn rm13_search_rechecked(more: usize) -> Option<(Sim, Squad, Vec<usize>)> {
    let (mut sim, mut squad, npcs, _) = rm13_search_with_a_ladder_room(true, &[])?;
    for _ in 0..more {
        far_terrorist(&mut sim);
    }
    run_rm13(&mut sim, &mut squad, &npcs, 0.5);
    let run = squad.team.search.as_mut()?;
    run.revisit_used = true;
    run.revisit = Some((0.0, Vec::new()));
    Some((sim, squad, npcs))
}

#[test]
fn the_hint_begins_after_the_first_full_recheck_with_five_or_fewer_up_and_comes_first_in_the_pick() {
    let Some((mut sim, mut squad, npcs)) = rm13_search_rechecked(0) else { return };
    run_rm13(&mut sim, &mut squad, &npcs, 300.0);
    let told = told(&squad);
    for (w, d) in told.iter().filter(|(w, _)| matches!(*w, "ladders" | "hint" | "revisit" | "gave_up" | "end")) {
        println!("  {w}: {d}");
    }
    let first = told.iter().find(|(w, _)| *w == "hint").expect("the hint began");
    assert_eq!(field(&first.1, "why"), "recheck");
    assert!(rooms_of_sector(&squad, field(&first.1, "sector").parse().unwrap()).contains(&102), "his own room is first: {first:?}");
    // It was picked: the team went to the hint's sector first
    let pick = told.iter().find(|(w, d)| *w == "pick" && d.contains("reason=hint")).expect("a pick by the hint");
    assert_eq!(field(&pick.1, "sector"), field(&first.1, "sector"));
}

#[test]
fn with_more_than_five_up_the_recheck_gives_no_hint() {
    let Some((mut sim, mut squad, npcs)) = rm13_search_rechecked(5) else { return };
    run_rm13(&mut sim, &mut squad, &npcs, 200.0);
    assert_eq!(count(&squad, "hint"), 0, "{:?}", told(&squad));
    assert!(squad.searching().is_some() || ended_for(&squad).iter().all(|e| !e.contains("gave_up")), "{:?}", ended_for(&squad));
}

#[test]
fn an_area_no_way_leads_to_is_tried_by_ladders_and_a_round_then_said_and_held() {
    // Room 102 is cut off (its only door barred) and its terrorist stays up, unseen: the team tries the
    // ladders, goes round what it can reach once more, and then says what it did not reach, and holds
    let Some((mut sim, mut squad, npcs, _)) = rm13_search_with_a_ladder_room(false, &[102]) else { return };
    let portal = portal_of_room_door(&sim, 102);
    run_rm13(&mut sim, &mut squad, &npcs, 1.0);
    squad.team.search.as_mut().unwrap().barred.resize(portal + 1, false);
    squad.team.search.as_mut().unwrap().barred[portal] = true;
    // (the round is made of the sectors it can reach: the revisit pass, shortened to a few sectors)
    for _ in 0..40 {
        run_rm13(&mut sim, &mut squad, &npcs, 5.0);
        assert!(squad.searching().is_some(), "ended before the round: {:?}", told(&squad));
        if let Some((_, list)) = squad.team.search.as_mut().and_then(|run| run.revisit.as_mut()) {
            list.truncate(3);
            break;
        }
    }
    run_rm13(&mut sim, &mut squad, &npcs, 600.0);
    let told = told(&squad);
    let at = |what: &str| told.iter().position(|(w, _)| *w == what);
    assert!(at("ladders").is_some() && at("revisit").is_some(), "{told:?}");
    assert!(ended_for(&squad).iter().any(|e| e.starts_with("why=gave_up")), "{:?} {told:?}", ended_for(&squad));
    assert_eq!(sim.players[HUMAN].message.0, "Search ended: 1 area not reached, 1 terrorist left");
    assert_eq!(squad.caption.as_ref().map(|c| c.0.as_str()), Some("SEARCH ENDED"));
    assert!(squad.team.search_hold, "the team does not hold");
}

/// bt02 (data needed): the teams of its plan, searching
fn bt02_teams() -> Option<(Sim, Squad)> {
    plan_teams("BT02", "data/plan/mileston.pln", false)
}

/// Runs a search of every team on bt02 and lists each time a team held a target with its leader
/// standing still for over `still` seconds (no entry, no step, no fight): (team, when, where, target, order)
fn bt02_stood_still(still: f32, limit: f32, fall_in_clear: Option<u32>) -> Option<Vec<(u32, f32, V3, usize, String)>> {
    let (mut sim, mut squad) = bt02_teams()?;
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false));
    let mut seen: BTreeMap<u32, (V3, f32)> = BTreeMap::new();
    let mut out: Vec<(u32, f32, V3, usize, String)> = Vec::new();
    let mut fell: Option<(f32, usize)> = None;
    for _ in 0..(limit / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        // The leader of the team falls as its first room clear begins
        if let Some(n) = fell.is_none().then_some(fall_in_clear).flatten() {
            let clearing = squad.events.iter().any(|e| matches!(e, AiEvent::Team { team, step, what: "info", .. } if *team == n && step == "ClearRoom"));
            let leader = squad.teams().find(|t| t.team.number == n).and_then(|t| t.up(&sim).first().copied());
            if let (true, Some(l)) = (clearing, leader) {
                sim.players[l].hp = 0.0;
                fell = Some((sim.time, l));
            }
        }
        for t in squad.teams() {
            let Some(run) = t.team.search.as_ref() else { continue };
            let Some(&lead) = t.up(&sim).first() else { continue };
            let at = pos(&sim, lead);
            let entry = seen.entry(t.team.number).or_insert((at, sim.time));
            if flat(entry.0, at) > 20.0 {
                *entry = (at, sim.time);
            }
            let idle = run.entry.is_none() && !t.team.has_steps() && t.members.iter().all(|m| m.target.is_none());
            if let (true, Some(target)) = (idle, run.target) {
                if sim.time - entry.1 > still && !out.iter().any(|o| o.0 == t.team.number && (o.1 - sim.time).abs() < 20.0) {
                    out.push((t.team.number, sim.time, at, target, format!("{:?}", t.order())));
                }
            } else {
                entry.1 = sim.time;
            }
        }
        if squad.teams().all(|t| t.team.search.is_none()) {
            break;
        }
    }
    Some(out)
}

#[test]
fn on_bt02_no_team_stands_still_for_seconds_holding_a_target() {
    let Some(still) = bt02_stood_still(3.0, 400.0, None) else {
        eprintln!("SKIPPED: no bt02");
        return;
    };
    assert!(still.is_empty(), "stood still: {still:?}");
}

#[test]
fn on_bt02_a_leader_falling_in_a_room_clear_leaves_no_team_standing_with_a_target() {
    for team in 0..3 {
        let Some(still) = bt02_stood_still(3.0, 200.0, Some(team)) else {
            eprintln!("SKIPPED: no bt02");
            return;
        };
        assert!(still.is_empty(), "team {team}: stood still: {still:?}");
    }
}

/// bt02 (data needed): team 2 (a three-man team) stands just inside the door `206_door01`, every sector
/// but 22 swept; its leader falls at 3 s, during the room clear of the door entry. When the clear
/// began, when it was done, and where the new leader stood each half second from the fall.
fn bt02_leader_falls_in_the_room_clear() -> Option<(f32, f32, Vec<(f32, V3)>)> {
    let (mut sim, mut squad) = bt02_teams()?;
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false));
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    for s in (0..sweep.len()).filter(|&s| s != 22) {
        sweep.walked(s, now, 99);
    }
    let at = [33750.0, 32764.5, 31467.0];
    let slots: Vec<usize> = squad.teams().find(|t| t.team.number == 2)?.members.iter().map(|m| m.slot).collect();
    for (k, &slot) in slots.iter().enumerate() {
        sim.players[slot].player = Player::new([at[0] + 60.0 * k as f32, at[1], at[2]]);
    }
    let mut stood: Vec<(f32, V3)> = Vec::new();
    let mut fell = None;
    for i in 0..(20.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if fell.is_none() && steps_told(&squad).iter().any(|e| e.1 == "ClearRoom" && e.2 == "info") && sim.time >= 3.0 {
            sim.players[slots[0]].hp = 0.0;
            fell = Some(sim.time);
        }
        if let (Some(f), Some(&lead)) = (fell, team_of(&squad, 2).up(&sim).first()) {
            if i % 12 == 0 {
                stood.push((sim.time - f, pos(&sim, lead)));
            }
        }
    }
    let steps = steps_told(&squad);
    let began = steps.iter().find(|e| e.1 == "ClearRoom" && e.2 == "info")?.0;
    let done = steps.iter().find(|e| e.1 == "ClearRoom" && e.2 == "done")?.0;
    Some((began, done, stood))
}

#[test]
fn on_bt02_a_room_clear_does_not_wait_for_a_sector_its_member_has_no_way_to() {
    let Some((began, done, stood)) = bt02_leader_falls_in_the_room_clear() else { return };
    // The clear holds the members 3.5 s at their sectors; one that cannot get to his is let off it after
    // 1.5 s of having no way, not waited for to the clear's 15 s limit
    assert!(done - began < 6.0, "the clear began at {began:.1} and was done at {done:.1}: {stood:?}");
}

#[test]
fn on_bt02_the_new_leader_goes_on_within_seconds_of_the_fall_in_a_room_clear() {
    let Some((_, _, stood)) = bt02_leader_falls_in_the_room_clear() else { return };
    let first = stood.first().expect("the leader fell").1;
    let moved = stood.iter().find(|(t, at)| *t <= 7.0 && flat(*at, first) > 300.0);
    assert!(moved.is_some(), "the new leader stood about for 7 s after the fall: {stood:?}");
}

/// cl01's pocket searched with `up` terrorists up: one at the middle of the pocket's sector farthest
/// from the team, the rest off the level; whether within 2 s the team picks that sector as a hot one,
/// and that sector
fn picks_the_far_terrorists_sector(known: bool, up: usize) -> Option<(bool, usize)> {
    let (mut sim, mut squad) = slow()?;
    squad.set_search_known(known);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "Search");
    pocket_only(&mut squad, sim.time);
    let feet = pos(&sim, HUMAN);
    let sweep = squad.sweep.as_ref().unwrap();
    let flat = |a: V3, b: V3| ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    let far = (0..sweep.len()).filter(|&s| matches!(sweep.sector(s).room, 106 | 107)).max_by(|&a, &b| flat(sweep.sector(a).at, feet).total_cmp(&flat(sweep.sector(b).at, feet)))?;
    sim.npcs.push(super::super::tests::terrorist_at(sweep.sector(far).at));
    for k in 1..up {
        sim.npcs.push(super::super::tests::terrorist_at([20000.0 + 500.0 * k as f32, 32767.0, 20000.0]));
    }
    let before = told(&squad).len();
    spend(&mut sim, &mut squad, 2.0);
    let hit = told(&squad)[before..].iter().any(|(w, d)| *w == "pick" && field(d, "sector") == far.to_string() && field(d, "reason") == "hot");
    Some((hit, far))
}

#[test]
fn with_two_or_fewer_up_and_the_known_places_on_a_searching_team_goes_to_where_one_is() {
    let Some((hit, far)) = picks_the_far_terrorists_sector(true, 2) else { return };
    assert!(hit, "two up, known places on: sector {far} is picked as hot");
    let (hit, _) = picks_the_far_terrorists_sector(true, 1).unwrap();
    assert!(hit, "one up");
    let (hit, _) = picks_the_far_terrorists_sector(true, 3).unwrap();
    assert!(!hit, "three up: not known");
    let (hit, _) = picks_the_far_terrorists_sector(false, 2).unwrap();
    assert!(!hit, "the setting off: not known");
}

#[test]
fn every_sector_swept_is_in_the_teams_log_with_how_and_from_where() {
    let Some((mut sim, mut squad)) = slow_rooms() else { return };
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "Search");
    pocket_only(&mut squad, sim.time);
    spend(&mut sim, &mut squad, 10.0);
    let swept: Vec<String> = told(&squad).into_iter().filter(|(w, _)| *w == "sector_swept").map(|(_, d)| d).collect();
    assert!(!swept.is_empty(), "{:?}", told(&squad));
    assert!(swept.iter().all(|d| matches!(field(d, "how").as_str(), "walk" | "look") && field(d, "from").split(',').count() == 3 && !field(d, "room").is_empty()), "{swept:?}");
}

/// RM13 with a team of four at the level's first spawn, terrorists out, its search ordered and run
/// until it ends (at most 900 s)
fn rm13_searched() -> Option<(Sim, Squad)> {
    let (mut sim, spawns) = level("rm13")?;
    // The walk as it was set up: its doors turning at the press
    sim.operating_door = false;
    sim.npcs.retain(|n| n.mind.is_none());
    sim.rules = None;
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    sim.search_mend = true;
    let at = spawns[0];
    let feet = [at[0], sim.world.ground_at(at[0], at[2], at[1] + 100.0).unwrap_or(at[1]), at[2]];
    sim.players[HUMAN].player = Player::new(feet);
    let nav = Navigation::for_squad_from(&sim, "data/map/rm13/rm13.map", &[feet]);
    let mut squad = Squad::new(Some(nav));
    let near: Vec<V3> = (0..3).map(|k| [feet[0] + 60.0 * k as f32, feet[1], feet[2] - 90.0]).collect();
    squad.enlist_at(&mut sim, HUMAN, &near, 3);
    squad.place_team(&mut sim, HUMAN);
    squad.set_plan(1, &[], true);
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    for _ in 0..(900.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if said(&squad, "swept").len() + said(&squad, "gave_up").len() > 0 { break }
    }
    Some((sim, squad))
}

#[test]
fn on_rm13_a_room_behind_a_shut_door_is_not_swept_by_walking_past_it() {
    let Some((sim, squad)) = rm13_searched() else { return };
    // Room 403's only door
    let door = sim.doors.iter().position(|d| d.name.contains("403_doorinthingeswknob01")).expect("the door of room 403");
    let swept: Vec<String> = told(&squad).into_iter().filter(|(what, d)| *what == "sector_swept" && d.contains("room=403")).map(|(_, d)| d).collect();
    assert!(swept.is_empty() || sim.door_states[door].open > 0.0, "room 403 was swept from behind its shut door: {swept:?}");
}

/// bt02 (data needed): the last terrorist squats in the nook behind the open leaf of `206_door01`
/// (the leaf is held open by the team's own entry), unaware, still. Every other sector is swept.
/// Team 1 starts far off; with the known places on, it is sent to him. Whether he is dead by `limit`
/// seconds, and what the searches said.
fn bt02_last_behind_an_open_door(limit: f32) -> Option<(bool, Vec<(&'static str, String)>)> {
    let (mut sim, mut squad) = bt02_teams()?;
    live_game_rules(&mut sim);
    sim.free_doors = true;
    squad.set_ai(RainbowAi::Elite, 7);
    squad.set_search_known(true);
    sim.ordered_search = true;
    squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false));
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    for s in (0..sweep.len()).filter(|&s| s != 22) {
        sweep.walked(s, now, 99);
    }
    let at = [33170.0, 33114.0, 34165.0];
    let slots: Vec<usize> = team_of(&squad, 1).members.iter().map(|m| m.slot).collect();
    for (k, &slot) in slots.iter().enumerate() {
        sim.players[slot].player = Player::new([at[0] + 60.0 * k as f32, at[1], at[2]]);
    }
    let spot = [33479.0, 32764.0, 31462.0];
    for i in 0..(limit / TICK) as usize {
        if i == 3 {
            let mut n = super::super::tests::terrorist_at(spot);
            n.stance = Some(crate::mission::Stance::Squat);
            n.yaw = 339.0;
            // (he sees nothing and holds the spot)
            n.mind.as_mut().unwrap().sight = 0.0;
            sim.npcs.push(n);
        }
        if let (true, Some(n)) = (i > 3, sim.npcs.last_mut().filter(|n| !n.health.is_dead())) {
            n.pos = spot;
            n.floor = spot[1];
        }
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if sim.npcs.last().is_some_and(|n| n.health.is_dead()) {
            break;
        }
    }
    let dead = sim.npcs.last().is_some_and(|n| n.health.is_dead());
    Some((dead, told(&squad)))
}

#[test]
fn on_bt02_a_last_terrorist_behind_an_open_door_leaf_is_found_not_given_up_on() {
    let Some((dead, told)) = bt02_last_behind_an_open_door(300.0) else { return };
    let said = |w: &str| told.iter().filter(|(what, _)| *what == w).count();
    assert!(dead, "the last terrorist was never found: {told:?}");
    assert!(said("known_door") > 0, "the leaf was not shut: {told:?}");
    assert_eq!(said("gave_up"), 0, "{told:?}");
}

// ---- bt04: a closed-in raised place, and a point with something in the way

/// Where a man stood in the back of the trailer of bt04's yard, its floor a ledge over the yard
const TRAILER_MAN: V3 = [26364.0, 33701.0, 24601.0];
/// A spot in the yard by the trailer's open back
const TRAILER_YARD: V3 = [27300.0, 33568.0, 25300.0];

/// A team (the player's, or with `other` one he is not in) searches the yard with all of the level
/// swept but what is in the trailer, a terrorist standing in it: whether one of them came to see
/// him, and what the search said. None without the game's data.
fn bt04_trailer_search(other: bool) -> Option<(bool, Vec<(&'static str, String)>)> {
    let (mut sim, _) = level("bt04")?;
    sim.npcs.retain(|n| n.mind.is_some());
    sim.npcs.truncate(1);
    sim.rules = None;
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    sim.search_mend = true;
    let man = &mut sim.npcs[0];
    man.pos = TRAILER_MAN;
    man.floor = TRAILER_MAN[1];
    man.mind = Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.0, 0.0, 0.0, crate::sim::aim::MP5K, 30, 3));
    sim.god = true;
    let nav = Navigation::for_squad_from(&sim, "data/map/bt04/bt04.map", &[TRAILER_YARD]);
    // Four places of the yard's grid by it, apart from one another: the player's and the team's
    let mut spots: Vec<V3> = Vec::new();
    for (_, p, _) in nav.grid.points() {
        if spots.len() < 4 && level_apart(p, TRAILER_YARD) < 400.0 && (p[1] - TRAILER_YARD[1]).abs() < 30.0 && sim.world.wall_clearance(&Player::new(p)) > 20.0 && spots.iter().all(|&q| level_apart(p, q) > 100.0) {
            spots.push(p);
        }
    }
    assert_eq!(spots.len(), 4);
    let team = spots.split_off(1);
    sim.players[HUMAN].player = Player::new(spots[0]);
    let mut squad = Squad::new(Some(nav));
    squad.set_plan(0, &[], true);
    let command = if other {
        let mut t = squad.sibling();
        assert_eq!(t.raise_team(&mut sim, &team, 0.0).len(), 3);
        t.set_plan(1, &[], false);
        squad.add_team(t);
        Command::TeamsSearch(crate::sim::squad::SearchScope::Team(1), false)
    } else {
        assert_eq!(squad.raise_team(&mut sim, &team, 0.0).len(), 3);
        Command::TeamSearch
    };
    spend(&mut sim, &mut squad, 0.1);
    squad.command(&mut sim, HUMAN, command);
    let now = sim.time;
    let sweep = squad.sweep.as_mut().expect("a search was ordered");
    for k in 0..sweep.len() {
        if !sweep.points_of(k).iter().any(|p| p[1] > TRAILER_MAN[1] - 50.0 && level_apart(*p, TRAILER_MAN) < 1200.0) {
            sweep.walked(k, now, 99);
        }
    }
    let mut seen = false;
    for _ in 0..(60.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        seen |= squad.teams().flat_map(|t| t.members.iter()).any(|m| m.seen.contains(&0));
        if seen {
            break;
        }
    }
    let said = squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { step, what, detail, .. } if step == "Search" && *what != "sector_swept" => Some((*what, detail.clone())),
        _ => None,
    }).collect();
    Some((seen, said))
}

#[test]
fn the_players_team_looks_into_the_trailer_and_finds_the_man_in_it() {
    let Some((seen, said)) = bt04_trailer_search(false) else { return };
    assert!(seen, "{said:?}");
}

#[test]
fn another_team_looks_into_the_trailer_and_finds_the_man_in_it() {
    let Some((seen, said)) = bt04_trailer_search(true) else { return };
    assert!(seen, "{said:?}");
}

#[test]
fn a_point_reached_but_hidden_from_there_is_looked_at_from_another_place() {
    if !Path::new("data/mission/BT04_THT.tht").exists() {
        return;
    }
    let off = crate::score::elite_switches("", false).unwrap_or_default();
    let m = crate::score::Mission { label: "bt04".into(), file: "BT04_THT.tht".into() };
    let mut game = crate::score::live_mission_game(&m, 1, crate::score::Ai::Elite, off, crate::mission::Difficulty::Medium).unwrap();
    let me = game.slot;
    let (sim, squad) = (&mut game.sim, &mut game.squad);
    sim.npcs.retain(|n| n.mind.is_none());
    sim.rules = None;
    sim.god = true;
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    sim.search_mend = true;
    for _ in 0..(15.0 / TICK) as usize {
        let input = stand(sim);
        squad.tick(sim, me, input);
    }
    // The point of the room by door 94 that a face stands between it and the place a man stops at
    let hidden: V3 = [33060.0, 33087.0, 25220.0];
    let at: [V3; 3] = [[33007.0, 33087.0, 25264.0], [32931.0, 33087.0, 25371.0], [32865.0, 33087.0, 25480.0]];
    for (m, &p) in squad.members.iter().zip(&at) {
        sim.players[m.slot].player = Player::new(p);
    }
    squad.command(sim, me, Command::TeamSearch);
    let now = sim.time;
    let sweep = squad.sweep.as_mut().expect("a search was ordered");
    let room = (0..sweep.len()).find(|&s| sweep.points_of(s).iter().any(|p| level_apart(*p, hidden) < 1.0 && (p[1] - hidden[1]).abs() < 50.0)).expect("a sector holds the point");
    for s in (0..sweep.len()).filter(|&s| s != room) {
        sweep.walked(s, now, 99);
    }
    for _ in 0..(60.0 / TICK) as usize {
        let input = stand(sim);
        squad.tick(sim, me, input);
        if squad.searching().is_none() {
            break;
        }
    }
    let said: Vec<(&str, String)> = squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { step, what, detail, .. } if step == "Search" && *what != "sector_swept" => Some((*what, detail.clone())),
        _ => None,
    }).collect();
    let sweep = squad.sweep.as_ref().unwrap();
    assert!(matches!(sweep.state(room), SectorState::Swept { .. }), "{} {said:?}", sweep.describe_sector(room));
    assert!(!said.iter().any(|(w, _)| *w == "stall"), "{said:?}");
}

#[test]
fn a_team_with_nothing_free_to_go_to_goes_over_the_swept_ground_again_while_terrorists_are_up() {
    let (mut sim, mut squad) = on(2);
    let mut far = super::super::tests::terrorist_at([0.0, 0.0, 6000.0]);
    far.mind = Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.0, 0.0, 0.0, crate::sim::aim::MP5K, 30, 3));
    sim.npcs.push(far);
    // A sector a patch, so the room has several
    squad.search_as_before = true;
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "Search");
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    for s in 1..sweep.len() {
        sweep.walked(s, now, 99);
    }
    assert!(sweep.len() > 1);
    // The one left is another team's to leave alone for a while
    sweep.stalled_on(0, 99, now + COOL_FOR);
    spend(&mut sim, &mut squad, 3.0);
    let said = told(&squad);
    assert!(said.iter().any(|(w, d)| *w == "pick" && d.contains("reason=revisit ")), "{said:?}");
}

fn level_apart(a: V3, b: V3) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

#[test]
fn a_place_to_look_from_that_was_not_found_is_not_looked_for_again_until_something_moves() {
    let mut failed = None;
    let mut looked = 0;
    let key = ([1.0; 3], [2.0; 3], 0.0);
    for _ in 0..100 {
        assert_eq!(unless_failed(&mut failed, key, || { looked += 1; None }), None);
    }
    assert_eq!(looked, 1);
    // A door moved
    assert_eq!(unless_failed(&mut failed, (key.0, key.1, 0.5), || { looked += 1; Some([3.0; 3]) }), Some([3.0; 3]));
    assert_eq!((looked, failed), (2, None));
}

// ---- what goes through a doorway

/// The first entry's detail (at 106_door01 with `door`) where the team's first `carriers` members carry one flashbang each
fn entry_with_flashes(carriers: usize, door: bool, before: impl FnOnce(&mut Sim, &mut Squad)) -> Option<String> {
    use crate::equipment::GrenadeDef;
    let (mut sim, mut squad) = slow()?;
    for (k, m) in squad.members.iter().enumerate() {
        sim.players[m.slot].grenades_left = 0;
        if k < carriers {
            sim.equip(m.slot, &[(std::rc::Rc::new(GrenadeDef::flashbang()), 1)]);
        }
    }
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    if door {
        no_open_doorways(&sim, &mut squad);
    }
    before(&mut sim, &mut squad);
    let found = |squad: &Squad| if door { at_106(squad) } else { said(squad, "entry").first().map(|e| e.1.clone()) };
    drive(&mut sim, &mut squad, 60.0, |_, squad| found(squad).is_some());
    found(&squad)
}

#[test]
fn a_room_nobody_looked_into_gets_a_flashbang_and_a_team_short_of_them_keeps_them() {
    let Some(three) = entry_with_flashes(3, false, |_, _| {}) else { return };
    assert_eq!((field(&three, "kind"), field(&three, "why")), ("flash".to_string(), "unlooked".to_string()), "{three}");
    let two = entry_with_flashes(2, false, |_, _| {}).unwrap();
    assert_eq!(field(&two, "kind"), "open", "{two}");
}

#[test]
fn a_room_is_looked_into_once_a_point_of_it_is_seen_or_swept() {
    let Some((mut sim, mut squad)) = slow() else { return };
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let now = sim.time;
    let sweep = squad.sweep.as_mut().unwrap();
    let s = sweep.len() - 1;
    let at = sweep.sector(s).at;
    let near = |p: V3| flat(p, at) < 1.0 && (p[1] - at[1]).abs() < 1.0;
    assert!(!sweep.looked_into(near));
    sweep.walked(s, now, 99);
    assert!(sweep.looked_into(near));
    // A place with no point of the search has nothing to look into
    assert!(sweep.looked_into(|_| false), "a place with no point of the search wants no flashbang");
}

#[test]
fn a_terrorist_another_team_knows_of_and_a_man_killed_there_count_as_known_behind_the_door() {
    let npc_at = |sim: &mut Sim| {
        sim.npcs.push(super::super::tests::terrorist_at([20000.0, 32767.0, 20000.0]));
        sim.npcs.len() - 1
    };
    // Seen by some team, not in this team's own list
    let Some(seen) = entry_with_flashes(2, true, |sim, squad| {
        let npc = npc_at(sim);
        let now = sim.time;
        squad.sweep.as_mut().unwrap().saw(npc, [24100.0, 32767.0, 33003.0], now);
    }) else { return };
    assert_eq!((field(&seen, "kind"), field(&seen, "why")), ("flash".to_string(), "known".to_string()), "{seen}");
    // A man was killed in the room, and one from it
    for (at, from) in [([24100.0, 32767.0, 33003.0], None), ([24900.0, 32767.0, 33003.0], Some([24100.0, 32767.0, 33003.0]))] {
        let fell = entry_with_flashes(2, true, |sim, squad| {
            // (long enough ago that no way is bent round where he was shot from: it still counts)
            let then = sim.time - 2.0 * crate::sim::squad::danger::DANGER_FOR;
            squad.sweep.as_mut().unwrap().fell(1, at, from, None, then);
        }).unwrap();
        assert_eq!((field(&fell, "kind"), field(&fell, "why")), ("flash".to_string(), "killed".to_string()), "{fell}");
    }
}

#[test]
fn a_grenade_goes_through_an_open_doorway_to_a_known_terrorist_too() {
    let Some((mut sim, mut squad, npc)) = contact_behind_the_door(2, 0) else { return };
    let portal = sim.doors[door_named(&sim, "106_door01")].portal;
    for d in 0..sim.doors.len() {
        if sim.doors[d].portal == portal {
            sim.door_states[d].head(true);
            sim.door_states[d].open = 1.0;
        }
    }
    // Whichever side the team comes to the doorway from, a terrorist is known on the other
    let run = squad.team.search.as_mut().unwrap();
    run.thrown_at.clear();
    sim.npcs.push(super::super::tests::terrorist_at([20000.0, 32767.0, 20000.0]));
    let other = sim.npcs.len() - 1;
    run.contacts.push((other, [24900.0, 32767.0, 33003.0]));
    drive(&mut sim, &mut squad, 90.0, |sim, squad| {
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        said(squad, "entry").iter().any(|(t, d)| field(d, "portal") == portal.unwrap().to_string() && done_after(squad, "GrenadeRoom", *t).is_some())
    });
    let (t, detail) = said(&squad, "entry").into_iter().find(|(_, d)| field(d, "portal") == portal.unwrap().to_string()).expect("an entry at the open doorway");
    assert_eq!(field(&detail, "kind"), "flash", "{detail}");
    assert_eq!(field(&detail, "open"), "true", "{detail}");
    assert!(done_after(&squad, "GrenadeRoom", t).is_some(), "{:?}", steps_told(&squad));
    // And it is thrown once: the doorway is not gone at again
    drive(&mut sim, &mut squad, 20.0, |sim, _| {
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        false
    });
    let at_it = said(&squad, "entry").iter().filter(|(_, d)| field(d, "portal") == field(&detail, "portal")).count();
    assert_eq!(at_it, 1, "{:?}", said(&squad, "entry"));
}

#[test]
fn the_log_says_what_each_man_carries_and_every_grenade_thrown() {
    let Some((mut sim, mut squad, npc)) = contact_behind_the_door(2, 0) else { return };
    let carried = said(&squad, "carries");
    assert_eq!(carried.len(), squad.members.len(), "{:?}", told(&squad));
    assert!(carried.iter().all(|(_, d)| field(d, "flash") == "2" && field(d, "frag") == "0" && field(d, "smoke") == "0"), "{carried:?}");
    drive(&mut sim, &mut squad, 90.0, |sim, squad| {
        sim.npcs[npc].pos = [20000.0, 32767.0, 20000.0];
        !said(squad, "thrown").is_empty()
    });
    let (_, d) = said(&squad, "thrown").first().cloned().expect("a throw told");
    assert_eq!(field(&d, "what"), "Flashbang", "{d}");
    assert!(field(&d, "why").starts_with("flash/"), "{d}");
    assert!(!field(&d, "who").is_empty() && !field(&d, "at").is_empty(), "{d}");
}

// ---- smoke to cross open ground

#[test]
fn smoke_is_called_for_only_on_open_ground_just_after_being_shot_at_and_not_again_at_once() {
    use super::smoke_now;
    assert!(smoke_now(Some(10.0), 11.0, true, 0.0));
    assert!(!smoke_now(None, 11.0, true, 0.0), "no one shot at them");
    assert!(!smoke_now(Some(5.0), 11.0, true, 0.0), "long ago");
    assert!(!smoke_now(Some(10.0), 11.0, false, 0.0), "under a roof");
    assert!(!smoke_now(Some(10.0), 11.0, true, 20.0), "one was thrown a moment ago");
}

/// The pocket's team, the second member with a smoke grenade if `carries`, told to throw it
fn smoking(carries: bool) -> Option<(Sim, Squad, usize)> {
    use crate::equipment::GrenadeDef;
    let (mut sim, mut squad) = slow()?;
    sim.smoke_cloud = true;
    let slot = squad.members[1].slot;
    for m in &squad.members {
        sim.players[m.slot].grenades_left = 0;
    }
    if carries {
        sim.equip(slot, &[(std::rc::Rc::new(GrenadeDef::smoke()), 1)]);
    }
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    spend(&mut sim, &mut squad, 1.0);
    let at = pos(&sim, slot);
    let run = squad.team.search.as_mut().unwrap();
    run.smoke = Some(super::super::search::SmokeThrow::new(slot, [at[0] - 600.0, at[1], at[2]], sim.time));
    Some((sim, squad, slot))
}

#[test]
fn a_smoke_throw_leaves_the_hand_is_told_and_ends() {
    let Some((mut sim, mut squad, slot)) = smoking(true) else { return };
    let mut seen = false;
    for _ in 0..(9.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        seen |= sim.thrown.iter().any(|t| t.def.as_ref().is_some_and(|d| d.is_smoke()));
    }
    assert!(seen, "no smoke left the hand: {:?}", told(&squad));
    assert!(squad.team.search.as_ref().is_none_or(|r| r.smoke.is_none()), "the hold did not end");
    assert!(!sim.players[slot].equipped_grenade, "he still holds a grenade");
    let thrown = said(&squad, "thrown");
    assert!(thrown.iter().any(|(_, d)| field(d, "what") == "SmokeGrenade" && field(d, "why") == "smoke/under_fire"), "{thrown:?}");
}

#[test]
fn a_smoke_throw_that_cannot_be_made_ends_all_the_same() {
    let Some((mut sim, mut squad, _)) = smoking(false) else { return };
    spend(&mut sim, &mut squad, 10.0);
    assert!(squad.team.search.as_ref().is_none_or(|r| r.smoke.is_none()), "the hold did not end");
}

/// A team searching cl01's pocket, a few seconds in
fn under_way() -> Option<(Sim, Squad)> {
    let (mut sim, mut squad) = slow()?;
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "Search");
    pocket_only(&mut squad, sim.time);
    spend(&mut sim, &mut squad, 2.0);
    Some((sim, squad))
}

/// A man of the team is shot from a little way off, as the search would note it
fn a_man_of_the_team_falls(sim: &Sim, squad: &mut Squad) {
    let (who, at, now) = (squad.members[2].slot, pos(sim, squad.members[2].slot), sim.time);
    let from = [at[0] + 300.0, at[1], at[2] + 300.0];
    squad.sweep.as_mut().unwrap().fell(who, at, Some(from), None, now);
}

#[test]
fn a_man_falling_stops_his_team_short_and_the_stop_ends_when_the_fall_is_cold() {
    let Some((mut sim, mut squad)) = under_way() else { return };
    a_man_of_the_team_falls(&sim, &mut squad);
    let fell = sim.time;
    spend(&mut sim, &mut squad, 1.0);
    assert_eq!(field(&said(&squad, "halt")[0].1, "why"), "fell");
    assert_eq!(squad.order, Order::Go { point: pos(&sim, squad.members[0].slot), reached: true });
    spend(&mut sim, &mut squad, 25.0);
    let resumed = said(&squad, "resume");
    assert_eq!(resumed.len(), 1, "{:?}", told(&squad));
    assert_eq!(field(&resumed[0].1, "why"), "cold");
    assert!(resumed[0].0 - fell < 22.0);
    assert_eq!(said(&squad, "halt").len(), 1, "no second stop for the same fall");
}

#[test]
fn stops_one_after_another_end_after_thirty_seconds_and_the_team_goes_on() {
    let Some((mut sim, mut squad)) = under_way() else { return };
    a_man_of_the_team_falls(&sim, &mut squad);
    let fell = sim.time;
    spend(&mut sim, &mut squad, 15.0);
    a_man_of_the_team_falls(&sim, &mut squad);
    spend(&mut sim, &mut squad, 17.0);
    let resumed = said(&squad, "resume");
    let last = resumed.last().unwrap();
    assert_eq!(field(&last.1, "why"), "patience", "{:?}", told(&squad));
    assert!(last.0 - fell < 31.0);
    // Nothing stops it again for a while
    let stops = said(&squad, "halt").len();
    a_man_of_the_team_falls(&sim, &mut squad);
    spend(&mut sim, &mut squad, 2.0);
    assert_eq!(said(&squad, "halt").len(), stops);
}

#[test]
fn another_teams_dead_man_stops_no_team_but_marks_the_places_it_was_shot_from() {
    let Some((mut sim, mut squad)) = under_way() else { return };
    let (at, now) = (pos(&sim, squad.members[0].slot), sim.time);
    squad.sweep.as_mut().unwrap().fell(usize::MAX, at, Some([at[0] + 100.0, at[1], at[2]]), None, now);
    spend(&mut sim, &mut squad, 2.0);
    assert!(said(&squad, "halt").is_empty());
    assert!(!squad.sweep.as_ref().unwrap().danger.current().is_empty());
}

#[test]
fn no_frag_is_let_go_where_it_would_reach_a_man_of_the_team() {
    let Some((sim, squad)) = under_way() else { return };
    let thrower = squad.members[0].slot;
    let mate = pos(&sim, squad.members[1].slot);
    let level = [mate[0], sim.eye(thrower)[1], mate[2]];
    let own: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
    assert!(super::throw_barred(&sim, &own, crate::plan::Grenade::FragGrenade, thrower, level).is_some());
}

#[test]
fn the_view_of_a_known_terrorist_is_looked_over_a_few_casts_a_tick_and_the_old_one_stands_meanwhile() {
    use crate::sim::squad::danger::{Eye, CASTS};
    let Some((sim, mut squad)) = under_way() else { return };
    let grid = squad.nav.clone().unwrap();
    let at = pos(&sim, squad.members[0].slot);
    let eye = |npc: usize, feet: V3| Eye { npc: Some(npc), feet, seen: true };
    let danger = &mut squad.sweep.as_mut().unwrap().danger;
    let mut now = sim.time + 10.0;
    let mut look = |danger: &mut crate::sim::squad::danger::DangerMap, eyes: &[Eye]| {
        now += TICK;
        danger.places(&sim, &grid.grid, eyes, now)
    };
    let first = [eye(0, at)];
    let mut ticks = 0;
    while !danger.knows(0) {
        assert!(look(danger, &first).is_empty() || danger.knows(0), "half a view was handed out");
        ticks += 1;
        assert!(ticks < 2000, "the view was never ready");
    }
    assert!(ticks > 1, "{CASTS} casts a tick were not enough to spread this");
    let view = danger.current();
    assert!(!view.is_empty());
    // Another man, somewhere else: the old view stands until the new one is whole, and then the
    // look that no eye has any more is dropped
    let second = [eye(1, [at[0] - 800.0, at[1], at[2]])];
    for _ in 0..2000 {
        let now_seen = look(danger, &second);
        if danger.knows(1) {
            break;
        }
        assert_eq!(now_seen, view);
    }
    assert!(danger.knows(1) && !danger.knows(0));
    assert_eq!(danger.cells(), 1);
}

// ---- a room already seen into

/// The first entry of `entry_with_flashes(3, false, ..)` once `before` has told the sweep something of the room
/// behind that entry's doorway: what was said of the doorway (the word and its detail)
fn second_look(before: impl FnOnce(&mut Sim, &mut Squad, V3)) -> Option<(String, String)> {
    let first = entry_with_flashes(3, false, |_, _| {})?;
    assert_eq!(field(&first, "open"), "true", "{first}");
    let portal: usize = field(&first, "portal").parse().unwrap();
    let mut heard = None;
    let (mut sim, mut squad) = slow()?;
    for (k, m) in squad.members.iter().enumerate() {
        sim.players[m.slot].grenades_left = 0;
        if k < 3 {
            sim.equip(m.slot, &[(std::rc::Rc::new(crate::equipment::GrenadeDef::flashbang()), 1)]);
        }
    }
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let lead = sim.players[squad.members[0].slot].player.pos;
    let inside = portal_doorway(&sim, portal).unwrap().toward(lead).inside(room::CLEAR_REACH);
    before(&mut sim, &mut squad, inside);
    let of_it = |detail: &str| field(detail, "portal") == portal.to_string();
    drive(&mut sim, &mut squad, 60.0, |_, squad| {
        heard = ["entry", "no_flash"].iter().find_map(|&w| said(squad, w).iter().find(|e| of_it(&e.1)).map(|e| (w.to_string(), e.1.clone())));
        heard.is_some()
    });
    heard
}

/// The entry word of `second_look`, with the level's data there; none without it
fn second_word(before: impl FnOnce(&Sim, &mut SweepMap, V3)) -> Option<(String, String)> {
    slow()?;
    Some(second_look(|sim, squad, inside| before(sim, squad.sweep.as_mut().unwrap(), inside)).expect("the doorway was never entered or refused"))
}

/// A terrorist dead by now, as one the team saw and shot
fn dead_man() -> usize {
    usize::MAX
}

#[test]
fn an_open_room_a_terrorist_was_seen_in_gets_no_flashbang_for_being_unlooked() {
    let Some((word, detail)) = second_word(|sim, sweep, inside| sweep.saw(dead_man(), inside, sim.time)) else { return };
    assert_eq!((word.as_str(), field(&detail, "why")), ("no_flash", "sighted".to_string()), "{detail}");
}

#[test]
fn an_open_room_seen_into_but_heard_from_still_gets_the_flashbang() {
    let Some((word, detail)) = second_word(|sim, sweep, inside| {
        sweep.saw(dead_man(), inside, sim.time);
        sweep.heard_shot(inside, sim.time);
    }) else { return };
    assert_eq!((word.as_str(), field(&detail, "kind"), field(&detail, "why")), ("entry", "flash".to_string(), "unlooked".to_string()), "{detail}");
}

#[test]
fn an_open_room_where_a_man_fell_is_still_entered_as_one() {
    let Some((word, detail)) = second_word(|sim, sweep, inside| {
        sweep.saw(dead_man(), inside, sim.time);
        sweep.fell(HUMAN, inside, None, None, sim.time);
    }) else { return };
    assert_eq!((word.as_str(), field(&detail, "why")), ("entry", "killed".to_string()), "{detail}");
}

// A man the search knows of, alive, is a known man behind the door: his room gets the flashbang
#[test]
fn an_open_room_with_a_known_living_terrorist_gets_the_flashbang_though_seen_into() {
    let Some(first) = entry_with_flashes(3, false, |_, _| {}) else { return };
    let portal: usize = field(&first, "portal").parse().unwrap();
    let (mut sim, mut squad) = slow().unwrap();
    for m in &squad.members {
        sim.players[m.slot].grenades_left = 0;
        sim.equip(m.slot, &[(std::rc::Rc::new(crate::equipment::GrenadeDef::flashbang()), 1)]);
    }
    squad.command(&mut sim, HUMAN, Command::TeamSearch);
    let lead = sim.players[squad.members[0].slot].player.pos;
    let d = portal_doorway(&sim, portal).unwrap().toward(lead);
    let inside = d.inside(room::CLEAR_REACH);
    squad.sweep.as_mut().unwrap().saw(dead_man(), inside, sim.time);
    let up = squad.up(&sim);
    let choose = |squad: &Squad| {
        let run = squad.team.search.as_ref().unwrap();
        squad.choose_entry(&sim, &up, run, squad.sweep.as_ref().unwrap(), &d, false, true)
    };
    assert_eq!(choose(&squad).1, "sighted");
    squad.sweep.as_mut().unwrap().known(0, inside);
    let up = squad.up(&sim);
    let run = squad.team.search.as_ref().unwrap();
    let (how, why) = squad.choose_entry(&sim, &up, run, squad.sweep.as_ref().unwrap(), &d, false, true);
    assert_eq!((how, why), (Entry::Flash, "known"));
}

// Gunfire counts by its age and by its own room: long past it says nothing, and a later shot elsewhere does not erase it
#[test]
fn gunfire_heard_long_ago_no_longer_brings_a_flashbang_and_a_later_shot_elsewhere_does_not_erase_one() {
    let Some((word, detail)) = second_word(|sim, sweep, inside| {
        sweep.saw(dead_man(), inside, sim.time);
        sweep.heard_shot(inside, sim.time - crate::sim::squad::danger::DANGER_FOR - 1.0);
    }) else { return };
    assert_eq!((word.as_str(), field(&detail, "why")), ("no_flash", "sighted".to_string()), "{detail}");
    let (_, detail) = second_word(|sim, sweep, inside| {
        sweep.saw(dead_man(), inside, sim.time);
        sweep.heard_shot(inside, sim.time);
        sweep.heard_shot([0.0, 0.0, 0.0], sim.time);
    }).unwrap();
    assert_eq!(field(&detail, "why"), "unlooked", "{detail}");
}

#[test]
fn a_man_at_the_lip_of_a_slit_in_the_floor_finds_a_way_off_it() {
    // Two places of rm06 where a body holds a little past a floor's edge, over a slit between floors
    for (from, to) in [([37012.1f32, 32471.1, 34123.4], [37220.0f32, 32447.0, 31580.0]), ([35482.5, 31950.2, 28196.8], [33220.0, 31910.285, 27460.0])] {
        let Some((mut sim, mut squad)) = rm06_team([29756.0, 32747.0, 32530.0]) else { return };
        // The case as it was set up: at the pace ours moved at before `Sim::motion_clock`
        sim.motion_clock = false;
        let man = squad.members[0].slot;
        sim.players[man].player = Player::new(from);
        squad.order = Order::Go { point: to, reached: false };
        let mut came = false;
        for _ in 0..(40.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            came |= flat(pos(&sim, man), to) < 200.0;
        }
        let stuck = squad.events.iter().filter(|e| matches!(e, AiEvent::MemberStuck { .. })).count();
        assert!(came && stuck == 0, "from {from:?}: ended at {:?}, {stuck} times stuck", pos(&sim, man));
    }
}

/// par+: rainbow_ai
/// rm06's three elite teams searching on the player's order: the ticks, of the first `seconds`, on
/// which two of them are going to one room under a roof; none without the data
fn ticks_with_a_room_shared(splitsearch: bool, seconds: f32) -> Option<usize> {
    let (mut sim, mut squad) = rm06_teams(true)?;
    sim.search_mend = true;
    squad.set_ai(RainbowAi::Elite, 7);
    squad.set_switches(crate::sim::squad::Switches { splitsearch, ..Default::default() });
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false)), "Search");
    let mut shared = 0;
    for _ in 0..(seconds / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let sweep = squad.sweep.as_ref().unwrap();
        let rooms: Vec<u32> = squad.teams().filter_map(|t| t.team.search.as_ref().and_then(|r| r.target)).filter(|&s| !sweep.sector(s).open).map(|s| sweep.sector(s).room).collect();
        shared += usize::from(rooms.iter().enumerate().any(|(i, r)| rooms[..i].contains(r)));
    }
    Some(shared)
}

#[test]
fn searching_teams_with_few_terrorists_left_take_separate_rooms() {
    let (Some(with), Some(without)) = (ticks_with_a_room_shared(true, 900.0), ticks_with_a_room_shared(false, 900.0)) else { return };
    println!("SPLITSEARCH shared-room ticks: {with} with, {without} without");
    assert!(without > 0, "the scene does not test the part");
    assert!(with * 4 < without, "{with} with against {without} without");
}

// The original's teams search tick for tick as they did, the part on or off
#[test]
fn the_originals_teams_search_the_same_with_the_split_part_on_and_off() {
    let sums = |splitsearch: bool| {
        let (mut sim, mut squad) = rm06_teams(true)?;
        squad.set_switches(crate::sim::squad::Switches { splitsearch, ..Default::default() });
        assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false)), "Search");
        let mut sums = Vec::new();
        for _ in 0..(300.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            sums.push(sim.checksum());
        }
        Some(sums)
    };
    assert!(sums(true) == sums(false), "the original's search changed");
}

// The count falls to the few while two teams already go to one room: one of them picks again
#[test]
fn with_few_left_the_farther_of_two_teams_bound_for_one_room_picks_again() {
    let Some((mut sim, mut squad)) = rm06_teams(true) else { return };
    sim.search_mend = true;
    squad.set_ai(RainbowAi::Elite, 7);
    let off = crate::sim::squad::Switches { splitsearch: false, ..Default::default() };
    squad.set_switches(off);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamsSearch(SearchScope::All, false)), "Search");
    let shared = |squad: &Squad| {
        let sweep = squad.sweep.as_ref().unwrap();
        let rooms: Vec<u32> = squad.teams().filter_map(|t| t.team.search.as_ref().and_then(|r| r.target)).filter(|&s| !sweep.sector(s).open).map(|s| sweep.sector(s).room).collect();
        rooms.iter().enumerate().any(|(i, r)| rooms[..i].contains(r))
    };
    let tick = |sim: &mut Sim, squad: &mut Squad| {
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
    };
    let mut found = false;
    for _ in 0..(900.0 / TICK) as usize {
        tick(&mut sim, &mut squad);
        if shared(&squad) {
            found = true;
            break;
        }
    }
    assert!(found, "the scene does not test the part");
    squad.set_switches(Default::default());
    for _ in 0..3 {
        tick(&mut sim, &mut squad);
    }
    assert!(!shared(&squad), "two teams still go to one room at once");
    for _ in 0..(2.0 / TICK) as usize {
        tick(&mut sim, &mut squad);
    }
    assert!(!shared(&squad), "two teams still go to one room");
}
