//! A man's death: where the view of him starts, how he falls, who is taken over after him.

use std::path::Path;

use super::*;

/// A level as the game builds it with no mission file of its own, with one man at `at`
pub(super) fn level_with_a_man(map: &str, at: V3) -> Option<Sim> {
    let model = "data/character/team_hrt/blue_M_a.CRP";
    if !Path::new(map).exists() || !Path::new(model).exists() {
        assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and {map} or {model} is missing");
        println!("skipped: no {map}");
        return None;
    }
    let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).expect("the level builds");
    sim.load_ladder_walls();
    assert_eq!(sim.add_player(at), Some(0));
    Some(sim)
}

/// The rooms drawn from `eye`, looking level along `dir` (1 for +z, -1 for -z), the walk starting in `room`
fn drawn(sim: &Sim, room: u32, eye: V3, dir: f32) -> Vec<u32> {
    let clip = move |p: V3| {
        let d = (p[2] - eye[2]) * dir;
        [p[0] - eye[0], p[1] - eye[1], d, d]
    };
    sim.visibility.walk(&[room], eye, &clip, [640.0, 480.0]).iter().map(|r| r.room).collect()
}

const BT02_BODY: V3 = [33270.0, 33114.0, 32592.0];
const BT02_EYE: V3 = [33270.0, 33124.0, 32660.0];

/// BT02's doorway between rooms 5211 and 310: a man hit in 5211 whose head falls through it. The view is in 310, and
/// that room has to be drawn, while he falls and when he lies.
#[test]
fn a_head_that_falls_through_a_doorway_takes_the_view_into_the_room_beyond() {
    let Some(sim) = level_with_a_man("data/map/BT02/bt02.map", BT02_BODY) else { return };
    let base = sim.eye_at(BT02_BODY, false, None, 0);
    let (area, standing) = sim.followed_view_room(None, BT02_BODY, base, base);
    assert_eq!(standing, Some(5211), "the room he was hit in");
    let head = [BT02_EYE[0], BT02_EYE[1] - 10.0, BT02_EYE[2]];
    for ended in [false, true] {
        let (_, room) = sim.fallen_view_room(area, BT02_BODY, base, head, ended);
        for dir in [1.0, -1.0] {
            let rooms = drawn(&sim, room.unwrap(), BT02_EYE, dir);
            assert!(rooms.contains(&310), "ended {ended}, looking {dir}: from {room:?} only {rooms:?} are drawn");
        }
    }
}

/// The player leaves a fallen man once his fall is over and more than 4 seconds have passed since he went down; the time he
/// fell off a ladder does not count
#[test]
fn a_fallen_man_is_left_only_when_he_lies_and_four_seconds_are_over() {
    let Some(mut sim) = level_with_a_man("data/map/BT02/bt02.map", BT02_BODY) else { return };
    sim.rainbow_deaths = true;
    assert_eq!(sim.fall_over_at(0), None);
    sim.strike_dead(0);
    let start = sim.players[0].hit.unwrap().start;
    let over = sim.fall_over_at(0).unwrap();
    assert!(over > start + 0.5, "the fall takes a while: {start} {over}");
    for (at, may) in [(start, false), (start + 3.9, false), (start + 4.1, true)] {
        sim.time = at;
        assert_eq!(sim.may_leave(0), may && at >= over, "{at}");
    }
    sim.players[0].ladder_fall = true;
    sim.time = over + 3.9;
    assert!(!sim.may_leave(0));
    sim.time = over + 4.1;
    assert!(sim.may_leave(0));
    // An older recording's is left as soon as he lies
    sim.rainbow_deaths = false;
    sim.players[0].ladder_fall = false;
    sim.time = over;
    assert!(sim.may_leave(0));
}

/// Every man killed is heard once as he reaches the floor: the man played, one the AI plays and a terrorist, with the gear
/// of the gun he holds, a grenade's holder with the light gear; and nothing of a body that lay there already.
#[test]
fn every_dead_man_is_heard_once_as_he_reaches_the_floor() {
    use crate::body_fall::{BodyFalls, Who};
    let Some(mut sim) = level_with_a_man("data/map/bt02/bt02.map", BT02_BODY) else { return };
    let mate = sim.add_player(BT02_BODY).expect("a second man");
    (sim.players[mate].ai_played, sim.players[mate].equipped_grenade) = (true, true);
    sim.god = false;
    sim.npcs = vec![characters::Npc { pos: [BT02_BODY[0], BT02_BODY[1] + 100.0, BT02_BODY[2]], floor: BT02_BODY[1], scale: [1.0; 3], ..Default::default() }];
    sim.rainbow_deaths = true;
    let mut falls = BodyFalls::default();
    assert_eq!(falls.landings(&sim, sim.time), [], "no one is down");
    sim.strike_dead(0);
    sim.strike_dead(mate);
    sim.npcs[0].health.state = combat::NpcState::Dead { motion: "thdu_1", start: sim.time };
    let mut late = BodyFalls::default();
    let mut heard: Vec<(Who, Option<&'static str>)> = Vec::new();
    for tick in 0..240 {
        heard.extend(falls.landings(&sim, sim.time + tick as f32 / 60.0).iter().map(|l| (l.who, l.gear)));
    }
    assert_eq!(late.landings(&sim, sim.time + 9.0), [], "they lay there when it was first looked");
    let gear = |who| heard.iter().filter(|h| h.0 == who).map(|h| h.1).collect::<Vec<_>>();
    assert_eq!(gear(Who::Player(mate)), [Some("C_EQLT.WAV")]);
    let own = gear(Who::Player(0));
    assert!(own.len() == 1 && own[0].is_some(), "{own:?}");
    assert_eq!(gear(Who::Npc(0)).len(), 1);
    // By the rules before, nobody's fall is heard
    sim.rainbow_deaths = false;
    let mut before = BodyFalls::default();
    assert!((0..240).all(|tick| before.landings(&sim, sim.time + tick as f32 / 60.0).is_empty()));
}

/// The next man may be taken once all of the fall is over; the view starts to darken two frames before. By the rules before
/// both were at once. The same for the man played, one the AI plays and one watched
#[test]
fn a_fall_is_over_with_its_last_frame() {
    let Some(mut sim) = level_with_a_man("data/map/BT02/bt02.map", BT02_BODY) else { return };
    let mate = sim.add_player(BT02_BODY).expect("a second man");
    sim.players[mate].ai_played = true;
    sim.god = false;
    for slot in [0, mate] {
        sim.strike_dead(slot);
        let hit = sim.players[slot].hit.unwrap();
        let frames = sim.characters.as_ref().unwrap().frames_of(hit.motion).unwrap();
        for (rule, over) in [(true, frames), (false, frames - 2.0)] {
            sim.rainbow_deaths = rule;
            let (at, dims) = (sim.fall_over_at(slot).unwrap(), sim.fall_dims_at(slot).unwrap());
            assert!((at - hit.start - over / 30.0).abs() < 1e-4, "slot {slot}, rule {rule}: {at}");
            assert!((dims - hit.start - (frames - 2.0) / 30.0).abs() < 1e-4, "slot {slot}, rule {rule}: {dims}");
        }
    }
}

/// A client draws a dead man's blood and what he had in hand as the host has them
#[test]
fn a_client_knows_where_a_man_was_hit_and_what_he_held() {
    let Some(mut sim) = level_with_a_man("data/map/BT02/bt02.map", BT02_BODY) else { return };
    let mate = sim.add_player(BT02_BODY).expect("a second man");
    sim.players[mate].ai_played = true;
    let Some(mut client) = level_with_a_man("data/map/BT02/bt02.map", BT02_BODY) else { return };
    sim.god = false;
    for (slot, held) in [(0, Held::Gadget(crate::equipment::ItemKind::Binoculars)), (mate, Held::Grenade)] {
        sim.strike_dead(slot);
        sim.players[slot].hit.as_mut().unwrap().zone = 5;
        sim.players[slot].died_holding = held;
    }
    crate::net::proto::Snapshot::capture(&sim, 1, 0, 0).apply(&mut client, 0);
    for slot in [0, mate] {
        let (now, then) = (&client.players[slot], &sim.players[slot]);
        assert_eq!((now.hit.unwrap().zone, now.died_holding), (5, then.died_holding), "slot {slot}");
    }
}

/// Where the five who went through the deck of the 747 stood (rm05), each beside a wall under a low ceiling
const DECK_DEATHS: [V3; 5] = [[37900.0, 32447.0, 36573.0], [37642.0, 32447.0, 36963.0], [37692.0, 32767.0, 35885.0], [37650.0, 32767.0, 35837.0], [37982.0, 32767.0, 33280.0]];

/// The furthest a body killed at `at` is lowered by its fall, over every fall of one standing or kneeling and a turn's headings
fn lowest_lift(sim: &mut Sim, at: V3) -> f32 {
    let mut lowest = 0.0f32;
    for motion in ["thdu_1", "thdu_2", "thdu_3", "thdu_4", "thdc_e1", "thdc_e2"] {
        for turn in 0..24 {
            let body = characters::Npc { pos: at, floor: at[1], yaw: turn as f32 * 15.0, stance: Some(crate::mission::Stance::Stand), ..Default::default() };
            sim.npcs = vec![body];
            sim.npcs[0].health.state = combat::NpcState::Dead { motion, start: sim.time };
            sim.fell(0, combat::Facing::Front);
            if let characters::FallHold::Ease { left, .. } = sim.npcs[0].fall {
                lowest = lowest.min(left[1]);
            }
        }
    }
    lowest
}

/// A man killed on an upper deck of the 747 lies on that deck: the floor his fall is fitted to is not the one of the room
/// round the whole hull, which the point over his body is in under a low ceiling
#[test]
fn a_man_killed_under_a_low_ceiling_does_not_fall_through_the_deck() {
    let Some(mut sim) = level_with_a_man("data/map/rm05/rm05.map", DECK_DEATHS[0]) else { return };
    crate::recording::Rules::live(&crate::recording::LiveSettings::default(), false, &[]).apply(&mut sim);
    let lifts = DECK_DEATHS.map(|at| lowest_lift(&mut sim, at));
    assert!(lifts.iter().all(|&l| l > -61.0), "lowered through the deck: {lifts:?}");
    // By an older recording's rules they went down to the hull's floor, 368 and more below
    sim.falls_keep_storey = false;
    let before = DECK_DEATHS.map(|at| lowest_lift(&mut sim, at));
    assert!(before.iter().all(|&l| l < -300.0), "{before:?}");
}
