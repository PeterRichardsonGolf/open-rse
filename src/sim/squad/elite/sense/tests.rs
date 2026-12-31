use super::super::{RainbowAi, Switches};
use super::*;
use crate::collision::Player;
use crate::mission::Stance;
use crate::net::bot::horizontal;
use crate::sim::aim::MP5K;
use crate::sim::Input;
use crate::sim::characters::Npc;
use crate::sim::squad::tests::{HUMAN, level, room, run, stand, terrorist_at};
use crate::sim::squad::{Command, Navigation};
use crate::sim::tactical::sightings::{SightingStore, StoreEvent};
use crate::mission::Alertness;
use crate::sim::terrorist::Mind;

/// A terrorist that sees nothing and so never fires, stands where it is, and makes no noise
fn silent_at(at: V3) -> Npc {
    let mut n = terrorist_at(at);
    n.mind = Some(Mind::new(Alertness::Bored, 0.4, 0.3, 0.0, MP5K, 30, 3));
    n
}

/// A lone elite member in the demo room, and which way he faces
fn lane() -> (Sim, Squad, usize, V3) {
    let (mut sim, mut squad) = room(1);
    squad.set_ai(RainbowAi::Elite, 3);
    let input = stand(&sim);
    squad.tick(&mut sim, HUMAN, input);
    let m = squad.members()[0].slot;
    let facing = squad.elite.as_ref().expect("the elite state").minds[0].gunner.facing().0;
    sim.players[HUMAN].player = Player::new([450.0, 0.0, 450.0]);
    // The team's own reach, whatever the demo mission's sight is
    sim.sight = SIGHT;
    (sim, squad, m, horizontal(facing))
}

/// Whether the member `m`, standing at `from`, sees a silent terrorist at `to` (as `stance`, still)
/// on a look of his own
fn sighted(sim: &mut Sim, squad: &mut Squad, m: usize, from: V3, to: V3, stance: Stance) -> bool {
    sim.players[m].player = Player::new(from);
    sim.players[m].peek = None;
    let mut n = silent_at(to);
    n.stance = Some(stance);
    sim.npcs = vec![n];
    // The tick this member looks round on
    squad.ticks = (ELITE_SCAN_EVERY - m as u64 % ELITE_SCAN_EVERY) % ELITE_SCAN_EVERY;
    sense(squad, sim, HUMAN)[0].iter().any(|s| s.npc == 0)
}

/// Whether the member `m`, standing at `from` and facing along `dir`, sees a silent terrorist at
/// `to` (as `stance`, still) on a look whose reach his own stance scales by `factor`. The demo room
/// is far smaller than the team's reach, so the tests scale the reach down to the room with it.
fn looked(sim: &mut Sim, m: usize, factor: f32, from: V3, dir: V3, to: V3, stance: Stance) -> bool {
    sim.players[m].player = Player::new(from);
    let mut n = silent_at(to);
    n.stance = Some(stance);
    sim.npcs = vec![n];
    let room = sim.players[m].current_room;
    look(sim, m, &super::super::aim::Marks::default(), sim.eye(m), from, room, (yaw_of(dir), 0.0), false, factor, 1.0, None).iter().any(|s| s.npc == 0)
}

/// `from` and `to` a distance `d` apart along `dir`, centred on the room
fn along(dir: V3, d: f32) -> (V3, V3) {
    ([-dir[0] * d / 2.0, 0.0, -dir[2] * d / 2.0], [dir[0] * d / 2.0, 0.0, dir[2] * d / 2.0])
}

/// The share of the team's reach that is 500 units, the length of the tests' lane
const SCALE: f32 = 500.0 / SIGHT;

#[test]
fn an_elite_member_sees_out_to_the_teams_reach_as_his_stance_scales_it() {
    let (mut sim, _squad, m, dir) = lane();
    let (from, to) = along(dir, 0.96 * 500.0);
    assert!(looked(&mut sim, m, SCALE, from, dir, to, Stance::Stand), "at 0.96 of the reach");
    let (from, to) = along(dir, 1.04 * 500.0);
    assert!(!looked(&mut sim, m, SCALE, from, dir, to, Stance::Stand), "at 1.04 of the reach");
    // Crouched he sees a fifth further; at a run 0.7 as far
    assert!(looked(&mut sim, m, SCALE * 1.2, from, dir, to, Stance::Stand), "crouched, at 1.04");
    let (from, to) = along(dir, 0.75 * 500.0);
    assert!(!looked(&mut sim, m, SCALE * 0.7, from, dir, to, Stance::Stand), "running, at 0.75");
    // His own factor, as the game has him: standing still 1, crouched 1.2, running 0.7
    sim.players[m].player = Player::new(from);
    sim.players[m].moved_speed = 0.0;
    assert_eq!(viewer_factor(&sim, m), 1.0);
    sim.players[m].player.crouched = true;
    assert!((viewer_factor(&sim, m) - 1.2).abs() < 1e-6);
    sim.players[m].player.crouched = false;
    let speed = |mv| crate::sim::movement::pace(mv, false, 0, 0);
    sim.players[m].moved_speed = speed(crate::sim::movement::Movement::Run);
    assert!((viewer_factor(&sim, m) - 0.7).abs() < 1e-6);
    sim.players[m].moved_speed = speed(crate::sim::movement::Movement::Walk);
    assert_eq!(viewer_factor(&sim, m), 1.0, "a walk is not a run");
}

#[test]
fn through_a_scope_an_elite_member_sees_as_many_times_further_as_it_magnifies() {
    let (mut sim, _squad, m, dir) = lane();
    let (from, to) = along(dir, 900.0);
    sim.players[m].player = Player::new(from);
    sim.npcs = vec![silent_at(to)];
    let (eye, room, yaw) = (sim.eye(m), sim.players[m].current_room, yaw_of(dir));
    let sees = |turn: f32, pitch: f32, zoom: f32| !look(&sim, m, &super::super::aim::Marks::default(), eye, from, room, (yaw + turn, pitch), false, SCALE, zoom, None).is_empty();
    assert!(!sees(0.0, 0.0, 1.0), "900 units on with the bare eye, whose reach is 500");
    assert!(sees(0.0, 0.0, 6.0), "through a 6x scope on him");
    assert!(!sees(20.0, 0.0, 6.0), "the scope is 20 degrees to his side");
    assert!(!sees(0.0, 20.0, 6.0), "the scope is 20 degrees above him");
    // What is near he still sees beside the scope
    let near = along(dir, 300.0);
    sim.players[m].player = Player::new(near.0);
    sim.npcs = vec![silent_at(near.1)];
    let eye = sim.eye(m);
    assert!(!look(&sim, m, &super::super::aim::Marks::default(), eye, near.0, room, (yaw + 60.0, 0.0), false, SCALE, 6.0, None).is_empty(), "beside the scope, near");
}

#[test]
fn an_elite_member_sees_the_teams_field_to_each_side() {
    let (mut sim, mut squad, m, dir) = lane();
    let at = |angle: f32, d: f32| {
        let w = horizontal(yaw_of(dir) + angle);
        [w[0] * d, 0.0, w[2] * d]
    };
    let from = [0.0; 3];
    assert!(sighted(&mut sim, &mut squad, m, from, at(30.0, 400.0), Stance::Stand), "ahead");
    assert!(sighted(&mut sim, &mut squad, m, from, at(90.0, 400.0), Stance::Stand), "to the side");
    assert!(sighted(&mut sim, &mut squad, m, from, at(130.0, 400.0), Stance::Stand), "well back to the side");
    assert!(!sighted(&mut sim, &mut squad, m, from, at(180.0, 400.0), Stance::Stand), "behind");
    assert!(sighted(&mut sim, &mut squad, m, from, at(180.0, 200.0), Stance::Stand), "behind, close");
    // Hit just now, he looks all round
    sim.players[m].hp -= 20.0;
    assert!(sighted(&mut sim, &mut squad, m, from, at(180.0, 400.0), Stance::Stand), "behind, just after a hit");
}

#[test]
fn a_crouched_still_terrorist_is_seen_0_7_as_far() {
    let (mut sim, _squad, m, dir) = lane();
    let (from, to) = along(dir, 0.64 * 500.0);
    assert!(looked(&mut sim, m, SCALE, from, dir, to, Stance::Kneel));
    let (from, to) = along(dir, 0.76 * 500.0);
    assert!(!looked(&mut sim, m, SCALE, from, dir, to, Stance::Kneel), "crouched, past 0.7");
    assert!(looked(&mut sim, m, SCALE, from, dir, to, Stance::Stand), "standing there, seen");
    // A crouched viewer sees him a fifth further
    assert!(looked(&mut sim, m, SCALE * 1.2, from, dir, to, Stance::Kneel), "both crouched, at 0.76");
}

#[test]
fn an_elite_member_never_targets_a_terrorist_that_has_given_up() {
    let (mut sim, _squad) = room(1);
    sim.npcs.push(silent_at([0.0, 0.0, 300.0]));
    assert!(target_of(&sim, 0).is_some());
    sim.npcs[0].mind.as_mut().unwrap().spent = Some(crate::sim::terrorist::Spent::Surrendered);
    assert!(target_of(&sim, 0).is_none());
}

/// The gun's sound and the shot of terrorist 0 standing at `feet`, firing from its eye toward `end`,
/// as the game gives them
fn gunfire(feet: V3, end: V3) -> Vec<Event> {
    vec![
        Event::Sound { name: "gun.wav".to_string(), at: Some(feet), gain: 1.0, by: Some(SoundBy::Npc(0)) },
        Event::CharacterShot { npc: 0, start: [feet[0], feet[1] + 165.0, feet[2]], end },
    ]
}

/// A squad of `count` elite members in the demo room with a record to fill, a silent terrorist
/// at `at`, and the gun's sound reaching 1500 units
fn hearing_room(count: usize, at: V3) -> (Sim, Squad) {
    let (mut sim, mut squad) = room(count);
    sim.reaches.insert("gun.wav".to_string(), 1500.0);
    sim.reaches.insert("c_bhtht.wav".to_string(), 1500.0);
    sim.npcs = vec![silent_at(at)];
    squad.set_ai(RainbowAi::Elite, 3);
    squad.sync_minds(&sim);
    squad.sightings = Some(SightingStore::new());
    squad.sensing = true;
    (sim, squad)
}

fn heard_by(squad: &Squad) -> Vec<usize> {
    let mut by: Vec<usize> = squad.sightings().unwrap().contacts().iter().flat_map(|c| c.samples.iter().map(|s| s.2)).collect();
    by.sort();
    by.dedup();
    by
}

#[test]
fn every_member_in_reach_hears_a_terrorists_shot_even_while_fighting() {
    let (sim, mut squad) = hearing_room(2, [0.0, 0.0, 300.0]);
    let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
    // One of them is in the middle of a fight
    squad.members[0].target = Some(crate::sim::squad::Held { npc: 0, aim: [0.0, 100.0, 300.0], seen_at: 0.0 });
    let events = gunfire([0.0, 0.0, 300.0], [0.0, 100.0, -300.0]);
    assert_eq!(threats(&sim, &events).len(), 1, "the gun's sound and the shot are one noise");
    hear(&mut squad, &sim, HUMAN, &events);
    assert_eq!(heard_by(&squad), slots);
    let store = squad.sightings().unwrap();
    assert!(store.contacts().iter().all(|c| c.how == Sense::Heard || c.how == Sense::ShotFrom), "{:?}", store.contacts());
    // One that carries only a little is heard by none in the room beyond its reach
    let (sim, mut squad) = hearing_room(2, [0.0, 0.0, 300.0]);
    let mut sim = sim;
    sim.reaches.insert("gun.wav".to_string(), 100.0);
    hear(&mut squad, &sim, HUMAN, &gunfire([0.0, 0.0, 300.0], [400.0, 100.0, 300.0]));
    assert!(heard_by(&squad).is_empty(), "{:?}", squad.sightings().unwrap().contacts());
}

#[test]
fn a_shot_near_a_friend_is_still_heard() {
    let (mut sim, mut squad) = hearing_room(2, [0.0, 0.0, 0.0]);
    // Terrorist 0 stands a hundred units from the first member, in a place the player is not near
    let first = squad.members()[0].slot;
    let at = sim.players[first].player.pos;
    sim.npcs[0] = silent_at([at[0] + 100.0, 0.0, at[2]]);
    let feet = sim.npcs[0].pos;
    hear(&mut squad, &sim, HUMAN, &gunfire(feet, [feet[0], 100.0, feet[2] + 500.0]));
    assert!(heard_by(&squad).contains(&first), "{:?}", squad.sightings().unwrap().contacts());
}

#[test]
fn a_hostages_noise_is_never_a_contact() {
    let (mut sim, mut squad) = hearing_room(2, [0.0, 0.0, 300.0]);
    // A hostage fires a gun it has, its cry, and a terrorist's bullet strikes the wall
    let mut hostage = terrorist_at([100.0, 0.0, 300.0]);
    hostage.mind = None;
    sim.npcs.push(hostage);
    let events = vec![
        Event::Sound { name: "gun.wav".to_string(), at: Some([100.0, 0.0, 300.0]), gain: 1.0, by: Some(SoundBy::Npc(1)) },
        Event::CharacterShot { npc: 1, start: [100.0, 165.0, 300.0], end: [100.0, 100.0, -300.0] },
        Event::Sound { name: "c_bhtht.wav".to_string(), at: Some([0.0, 100.0, -400.0]), gain: 1.0, by: Some(SoundBy::Npc(0)) },
        Event::Sound { name: "gun.wav".to_string(), at: Some([0.0, 0.0, -300.0]), gain: 1.0, by: Some(SoundBy::Player(HUMAN)) },
        Event::Sound { name: "gun.wav".to_string(), at: Some([0.0, 0.0, -300.0]), gain: 1.0, by: None },
    ];
    assert!(threats(&sim, &events).is_empty());
    hear(&mut squad, &sim, HUMAN, &events);
    assert!(squad.sightings().unwrap().contacts().is_empty(), "{:?}", squad.sightings().unwrap().contacts());
}

/// A silent terrorist only the player can see: the player at one end of the demo room looking along
/// it, the terrorist 380 from them, and the one member (holding, his watches off) at the other end
/// facing away from him
fn only_the_player_sees(player_senses: bool) -> (Sim, Squad, usize) {
    let (mut sim, mut squad) = room(1);
    sim.heard_look = true;
    squad.set_ai(RainbowAi::Elite, 3);
    squad.switches = Switches { player_senses, watch: false, ..Switches::ALL };
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
    let m = squad.members()[0].slot;
    sim.players[m].player = Player::new([470.0, 0.0, 0.0]);
    sim.players[HUMAN].player = Player::new([-420.0, 0.0, 0.0]);
    let mut look = Input::default();
    look.set_look(270.0, 0.0);
    sim.players[HUMAN].look = (look.yaw, look.pitch);
    sim.npcs = vec![silent_at([-40.0, 0.0, 0.0])];
    // The member faces away from him, to the wall behind: he is behind the member's field
    squad.sync_minds(&sim);
    let away = yaw_of([1.0, 0.0, 0.0]);
    squad.elite.as_mut().expect("the elite state").minds.iter_mut().for_each(|mind| mind.gunner.face_now(away, 0.0));
    squad.members[0].gunner.face_now(away, 0.0);
    (sim, squad, m)
}

#[test]
fn the_players_sight_feeds_the_store_and_members_learn_it_after_the_radio_delay() {
    let (mut sim, mut squad, m) = only_the_player_sees(true);
    let mut first = None;
    let mut learnt = None;
    run(&mut sim, &mut squad, 2.0, stand, |sim, squad| {
        let store = squad.sightings().expect("the record");
        if first.is_none() && store.contacts().iter().any(|c| c.npc == Some(0)) {
            first = Some(sim.time);
        }
        if learnt.is_none() && store.known(m, sim.time).iter().any(|k| k.npc == Some(0)) {
            learnt = Some(sim.time);
        }
    });
    let store = squad.sightings().unwrap();
    let c = store.contacts().iter().find(|c| c.npc == Some(0)).expect("the terrorist is in the record");
    assert!(c.samples.iter().all(|s| s.2 == HUMAN), "only the player sensed him: {c:?}");
    let (first, learnt) = (first.unwrap(), learnt.expect("the member learnt it"));
    assert!(learnt - first >= crate::sim::tactical::sightings::RADIO_DELAY - 0.05, "learnt {learnt} after it was sensed at {first}");
    assert!(!store.known(m, sim.time)[0].firsthand);
}

#[test]
fn with_player_senses_off_a_contact_only_the_human_sees_never_reaches_a_member() {
    let (mut sim, mut squad, m) = only_the_player_sees(false);
    run(&mut sim, &mut squad, 4.0, stand, |_, _| {});
    let store = squad.sightings().expect("the record");
    assert!(store.contacts().is_empty(), "{:?}", store.contacts());
    assert!(store.known(m, sim.time).is_empty());
}

/// A shot from a terrorist 400 units off, passing a member's head and on 400 beyond him
fn passing_shot(sim: &Sim, m: usize) -> (Vec<Event>, V3) {
    let eye = sim.eye(m);
    let feet = sim.players[m].player.pos;
    let start = [feet[0] + 20.0, eye[1], feet[2] - 400.0];
    let end = [feet[0] + 20.0, eye[1], feet[2] + 400.0];
    (vec![Event::CharacterShot { npc: 0, start, end }], start)
}

#[test]
fn a_shot_passing_close_to_a_head_counts_as_shot_at() {
    let (mut sim, mut squad) = hearing_room(1, [0.0, 0.0, 0.0]);
    let m = squad.members()[0].slot;
    sim.players[m].player = Player::new([0.0, 0.0, 0.0]);
    let (events, start) = passing_shot(&sim, m);
    assert!(events.iter().all(|e| matches!(e, Event::CharacterShot { end, .. } if (end[2] - sim.players[m].player.pos[2]).abs() > 300.0)));
    hear(&mut squad, &sim, HUMAN, &events);
    let store = squad.sightings.as_mut().unwrap();
    let shot_at: Vec<StoreEvent> = store.take_events().into_iter().filter(|e| matches!(e, StoreEvent::ShotAt { .. })).collect();
    assert!(matches!(shot_at.as_slice(), [StoreEvent::ShotAt { member, .. }] if *member == m), "{shot_at:?}");
    assert!(store.contacts().iter().any(|c| c.how == Sense::ShotFrom));
    // He keeps the way it came from: toward where it started
    let dir = squad.elite.as_ref().expect("elite").minds[0].sense.shot_dir.expect("the direction");
    let eye = sim.eye(m);
    let want = crate::util::unit3(sub(start, eye));
    assert!(dir.iter().zip(want).map(|(a, b)| a * b).sum::<f32>() > 0.999, "{dir:?} against {want:?}");
    assert!((length(dir) - 1.0).abs() < 1e-4);
    // A shot well wide of him is none
    let wide = vec![Event::CharacterShot { npc: 0, start: [200.0, 165.0, -400.0], end: [200.0, 165.0, 400.0] }];
    let (mut sim, mut squad) = hearing_room(1, [0.0, 0.0, 0.0]);
    let m = squad.members()[0].slot;
    sim.players[m].player = Player::new([0.0, 0.0, 0.0]);
    hear(&mut squad, &sim, HUMAN, &wide);
    assert!(squad.sightings().unwrap().contacts().is_empty());
}

#[test]
fn a_shot_from_contact_is_on_the_coarse_grid() {
    let (mut sim, mut squad) = hearing_room(1, [0.0, 0.0, 0.0]);
    let m = squad.members()[0].slot;
    sim.players[m].player = Player::new([37.0, 0.0, -11.0]);
    let (events, _) = passing_shot(&sim, m);
    hear(&mut squad, &sim, HUMAN, &events);
    let store = squad.sightings().unwrap();
    let c = store.contacts().iter().find(|c| c.how == Sense::ShotFrom).expect("a shot-from contact");
    let at = c.samples.last().unwrap().1;
    let on_grid = |x: f32| ((x - 200.0) / 400.0).fract().abs() < 1e-3;
    assert!(on_grid(at[0]) && on_grid(at[2]), "{at:?} is not the middle of a cell");
    // And no further back than the mission's sight
    assert!(crate::util::dist3(at, sim.eye(m)) <= sim.sight + 400.0);
}

/// rm05 with a squad of three on its grid, every terrorist as the level has it
fn rm05_elite(seed: u64) -> Option<(Sim, Squad)> {
    let (mut sim, spawns) = level("rm05")?;
    let mut squad = Squad::new(Some(Navigation::for_map(&sim, "data/map/rm05/rm05.map", None)));
    assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
    squad.set_ai(RainbowAi::Elite, seed);
    Some((sim, squad))
}

/// An extra terrorist no one can sense, frozen with no mind (so that it draws nothing from the
/// game's dice and takes no part), changes nothing any member decides: a member's input is the
/// same every tick with it as without, to the end, since no event of the record is ever about it.
/// Every later part of the elite brain keeps this green.
#[test]
fn an_unperceived_terrorist_never_changes_a_decision() {
    let Some((mut a_sim, mut a)) = rm05_elite(21) else { return };
    let (mut b_sim, mut b) = rm05_elite(21).unwrap();
    // The extra one stands where the farthest of the level's terrorists does, a place the team never reaches
    let start = a_sim.players[HUMAN].player.pos;
    let far = (0..b_sim.npcs.len()).filter(|&i| b_sim.npcs[i].mind.is_some())
        .max_by(|&i, &j| crate::sim::squad::flat(b_sim.npcs[i].pos, start).total_cmp(&crate::sim::squad::flat(b_sim.npcs[j].pos, start)))
        .expect("rm05 has terrorists");
    let mut extra = b_sim.npcs[far].clone();
    extra.mind = None;
    b_sim.npcs.push(extra);
    let extra_at = b_sim.npcs.len() - 1;
    for tick in 0..900 {
        let (ia, ib) = (stand(&a_sim), stand(&b_sim));
        a.tick(&mut a_sim, HUMAN, ia);
        b.tick(&mut b_sim, HUMAN, ib);
        assert_eq!(a.inputs, b.inputs, "tick {tick}");
        for k in 0..a.members().len() {
            assert_eq!(a_sim.players[a.members()[k].slot].player.pos, b_sim.players[b.members()[k].slot].player.pos, "tick {tick}");
        }
        let about_it = |s: &Squad| s.sightings().is_some_and(|st| st.contacts().iter().any(|c| c.npc == Some(extra_at)));
        assert!(!about_it(&b), "tick {tick}: the record has a contact for the one no one can sense");
    }
}

#[test]
fn with_sight_and_hearing_off_the_original_senses_are_used() {
    let (mut sim, mut squad, m, dir) = lane();
    squad.switches = Switches { sight: false, hearing: false, ..Switches::ALL };
    // The original's own sight is not scaled by how a terrorist stands: a kneeling one is seen
    let (from, to) = along(dir, 400.0);
    assert!(sighted(&mut sim, &mut squad, m, from, to, Stance::Kneel));
}

/// What became of the cl01 case, for one stance of the shooter: his shots, the member's hp, and
/// when (seconds in) the member turned to him, took him as his target and fired
struct Cl01 {
    his_shots: usize,
    turned: Option<f32>,
    engaged: Option<f32>,
    fired: Option<f32>,
    dead: bool,
}

/// A report (cl01, the Embassy): a terrorist squatting in the garden fired on the team on the
/// roof for 17 s, about 20 m off with a clear line, and no member fired back. Here: the player
/// and one member stand where they stood on the roof, facing away from him, and he squats (or
/// stands) where he did, Alert, for six seconds, with the elite parts `switches` on. None when the
/// level's data is not here.
fn cl01_squatter(stance: Stance, switches: Switches) -> Option<Cl01> {
    let (mut sim, _) = level("cl01")?;
    sim.original_brain = true;
    sim.aim_at_seen_part = true;
    // The case as it was set up: at the pace ours moved at before `Sim::motion_clock`. With the clock on, the member's push
    // ends against the player before he has fired, and he holds his fire for a friend that near
    sim.motion_clock = false;
    // No one falls (one of his rounds can end a member at once): what is asked is whether they fight
    sim.god = true;
    // Where he squatted, and where the player and the member stood on the roof
    let (at, player_at, member_at) = ([24672.0, 32668.0, 36017.0], [25962.0, 33337.0, 34202.0], [25912.0, 33337.0, 34560.0]);
    let first = sim.npcs.iter().position(|n| n.mind.is_some()).expect("cl01 has terrorists");
    let mut t = sim.npcs[first].clone();
    t.pos = at;
    t.floor = sim.world.ground_at(at[0], at[2], at[1] + 50.0).expect("the garden's floor");
    t.stance = Some(stance);
    t.yaw = terrorist_yaw(yaw_of(sub(player_at, at)));
    if let Some(m) = t.mind.as_mut() {
        m.alertness = Alertness::Alert;
        m.awareness = 2;
    }
    sim.npcs = vec![t];
    sim.players[HUMAN].player = Player::new(player_at);
    let mut squad = Squad::new(Some(Navigation::for_map(&sim, "data/map/cl01/cl01.map", None)));
    let member = squad.enlist_at(&mut sim, HUMAN, &[member_at], 1)[0];
    squad.set_ai(RainbowAi::Elite, 5);
    squad.set_switches(switches);
    // Both face away from him: the member's gun too, which is where his eyes look
    let mut away = Input { run: true, ..Input::default() };
    away.set_look(yaw_of(sub(player_at, at)), 0.0);
    sim.players[HUMAN].look = (away.yaw, away.pitch);
    sim.players[member].look = (away.yaw, away.pitch);
    squad.members[0].gunner.face_now(yaw_of(sub(player_at, at)), 0.0);
    let feet = sim.players[member].player.pos;
    let (low, crouched) = (SIGHT * terrorist::visibility(true, false), SIGHT * 1.2 * terrorist::visibility(true, false));
    println!("{stance:?}: his feet {:.0} from the member's; a still low one is seen to {low:.0} standing, {crouched:.0} crouched", crate::util::dist3(feet, [at[0], sim.npcs[0].floor, at[2]]));
    let mut out = Cl01 { his_shots: 0, turned: None, engaged: None, fired: None, dead: false };
    let (start, rounds) = (sim.time, sim.players[member].ammo);
    for _ in 0..(6.0 / crate::sim::TICK) as usize {
        let events = squad.tick(&mut sim, HUMAN, away);
        out.his_shots += events.iter().filter(|e| matches!(e, Event::CharacterShot { .. })).count();
        let now = sim.time - start;
        if !alive(&sim, member) || sim.npcs[0].health.is_dead() {
            break;
        }
        let facing = squad.elite.as_ref().expect("the elite state").minds[0].gunner.facing().0;
        let want = yaw_of(sub(at, sim.eye(member)));
        if out.turned.is_none() && crate::net::bot::angle_between(facing, want).abs() < 20.0 {
            out.turned = Some(now);
        }
        if out.engaged.is_none() && squad.members()[0].target.is_some_and(|h| h.npc == 0) {
            out.engaged = Some(now);
        }
        if out.fired.is_none() && sim.players[member].ammo < rounds {
            out.fired = Some(now);
        }
    }
    out.dead = sim.npcs[0].health.is_dead();
    println!(
        "{stance:?}: his shots {}, member hp {}, crouched {}: turned {:?} engaged {:?} fired {:?}, him dead {}",
        out.his_shots, sim.players[member].hp, sim.players[member].player.crouched, out.turned, out.engaged, out.fired, out.dead
    );
    Some(out)
}

#[test]
fn on_cl01_a_member_shot_at_by_a_squatting_terrorist_20_m_off_turns_to_him_and_fires() {
    for stance in [Stance::Stand, Stance::Squat] {
        let Some(r) = cl01_squatter(stance, Switches::default()) else { return };
        // As in the report, he fires on them (standing, he may be down before he does)
        assert!(r.his_shots > 0 || stance == Stance::Stand, "{stance:?}: he never fired");
        assert!(r.turned.is_some_and(|t| t < 4.0), "{stance:?}: it never turned to him");
        assert!(r.engaged.is_some_and(|t| t < 5.0), "{stance:?}: it never took him as its target");
        assert!(r.fired.is_some() || r.dead, "{stance:?}: it never fired");
    }
}

// The owner's report: teammates failed against crouched terrorists. A member takes on a terrorist
// kneeling, cowering or sitting as he does a squatting one: he aims at the body that stance leaves.
#[test]
fn on_cl01_a_member_fights_a_terrorist_kneeling_cowering_or_sitting() {
    for stance in [Stance::Kneel, Stance::Cower, Stance::Sit] {
        let Some(r) = cl01_squatter(stance, Switches::default()) else { return };
        assert!(r.engaged.is_some_and(|t| t < 5.0), "{stance:?}: it never took him as its target");
        assert!(r.fired.is_some() || r.dead, "{stance:?}: it never fired");
    }
}

/// The same with the answer to an unseen shooter off: the sight alone (the team's reach, 0.7 of it
/// for one squatting, past his 2027) answers him once the member turns to the shot
#[test]
fn on_cl01_with_the_shooter_part_off_the_sight_alone_answers_the_squatting_shooter() {
    for stance in [Stance::Stand, Stance::Squat] {
        let Some(r) = cl01_squatter(stance, Switches { shooter: false, ..Switches::default() }) else { return };
        assert!(r.his_shots > 0 || stance == Stance::Stand, "{stance:?}: he never fired");
        assert!(r.engaged.is_some_and(|t| t < 5.0), "{stance:?}: it never took him as its target");
        assert!(r.fired.is_some() || r.dead, "{stance:?}: it never fired");
    }
}

#[test]
fn a_mission_with_a_longer_sight_gives_an_elite_member_a_longer_reach() {
    let (mut sim, _squad, _m, _dir) = lane();
    assert_eq!(reach(&sim), SIGHT);
    sim.sight = 4500.0;
    assert_eq!(reach(&sim), 4500.0);
    assert_eq!(view(&sim).range, 4500.0);
}

#[test]
fn a_mission_with_a_shorter_sight_keeps_the_teams_reach() {
    let (mut sim, _squad, _m, _dir) = lane();
    sim.sight = 2500.0;
    assert_eq!(reach(&sim), SIGHT);
    assert_eq!(view(&sim).range, SIGHT);
}

#[test]
fn the_longer_reach_is_scaled_by_stance_and_visibility_as_before() {
    let (mut sim, _squad, m, dir) = lane();
    sim.sight = 2.0 * SIGHT;
    // 500 units of lane is a 1/14 share of the doubled reach
    let scale = 500.0 / reach(&sim);
    let (from, to) = along(dir, 0.96 * 500.0);
    assert!(looked(&mut sim, m, scale, from, dir, to, Stance::Stand), "at 0.96 of the reach");
    let (from, to) = along(dir, 1.04 * 500.0);
    assert!(!looked(&mut sim, m, scale, from, dir, to, Stance::Stand), "at 1.04 of the reach");
    assert!(looked(&mut sim, m, scale * 1.2, from, dir, to, Stance::Stand), "crouched, a fifth further");
    // A still kneeling target is seen 0.7 as far
    let (from, to) = along(dir, 0.8 * 500.0);
    assert!(!looked(&mut sim, m, scale, from, dir, to, Stance::Kneel), "kneeling, at 0.8");
}

#[test]
fn a_blast_is_heard_where_the_sim_has_it_like_any_sound() {
    let by = Some(SoundBy::Npc(3));
    let blast = Event::BlastSound { name: "C_GRFRAG.WAV".to_string(), at: [1.0, 2.0, 3.0], heard_at: [1.0, 7.0, 3.0], room: None, gain: 1.0, by };
    assert_eq!(sound_of(&blast), Some(("C_GRFRAG.WAV", [1.0, 2.0, 3.0], by)));
    let sound = Event::Sound { name: "x.wav".to_string(), at: Some([4.0; 3]), gain: 1.0, by: None };
    assert_eq!(sound_of(&sound), Some(("x.wav", [4.0; 3], None)));
    assert_eq!(sound_of(&Event::Sound { name: "x.wav".to_string(), at: None, gain: 1.0, by: None }), None);
}

/// Whether a viewer at the origin sees, in a second of looks, a terrorist 20 m off behind a wall `wall` high half way
fn sees_over_a_wall(wall: f32, shown_parts: bool) -> bool {
    let (mut sim, _) = room(0);
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-400.0, 0.0, -2.0], [400.0, wall, 2.0])]);
    sim.sight = SIGHT;
    sim.shown_parts = shown_parts;
    sim.aim_at_seen_part = true;
    sim.npcs = vec![silent_at([0.0, 0.0, 1000.0])];
    let from = [0.0, 0.0, -1000.0];
    let eye = sim.eye_at(from, false, None, 0);
    let mut top = TopSeen::default();
    (0..60).any(|_| {
        sim.time += crate::sim::TICK;
        !look(&sim, 0, &super::super::aim::Marks::default(), eye, from, None, (yaw_of([0.0, 0.0, 1.0]), 0.0), false, 1.0, 1.0, Some(&mut top)).is_empty()
    })
}

#[test]
fn the_top_of_a_head_over_a_wall_is_seen_by_an_elite_member_at_20_m_only_under_the_shown_parts_rule() {
    assert!(sees_over_a_wall(170.0, true));
    assert!(!sees_over_a_wall(170.0, false), "the rule before");
    assert!(!sees_over_a_wall(400.0, true), "a wall that hides all of him");
}

/// Whether a terrorist sees, in two seconds, the player standing 20 m off behind a wall `wall` high half way
fn terrorist_sees_over_a_wall(wall: f32, shown_parts: bool) -> bool {
    terrorist_sees_with(wall, shown_parts, false)
}

/// The same with the original's fight on the move and its one ray from eye to eye, or without
fn terrorist_sees_with(wall: f32, shown_parts: bool, one_ray: bool) -> bool {
    let (mut sim, _) = room(0);
    (sim.original_brain, sim.fight_on_the_move) = (one_ray, one_ray);
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-400.0, 0.0, -2.0], [400.0, wall, 2.0])]);
    sim.sight = SIGHT;
    sim.shown_parts = shown_parts;
    sim.aim_at_seen_part = true;
    sim.players[HUMAN].player = Player::new([0.0, 0.0, 1000.0]);
    let mut man = terrorist_at([0.0, 0.0, -1000.0]);
    man.mind = Some(Mind::new(Alertness::Alert, 0.4, 0.3, SIGHT, MP5K, 30, 3));
    sim.npcs = vec![man];
    (0..120).any(|_| {
        let input = stand(&sim);
        sim.tick(&[input], crate::sim::TICK);
        sim.npcs[0].mind.as_ref().unwrap().known.iter().any(|k| k.who == Some(HUMAN) && k.sign == crate::sim::terrorist::Sign::Seen)
    })
}

#[test]
fn a_terrorist_sees_the_top_of_a_head_over_a_wall_at_20_m_only_under_the_shown_parts_rule() {
    assert!(terrorist_sees_over_a_wall(170.0, true));
    assert!(!terrorist_sees_over_a_wall(170.0, false), "the rule before");
    assert!(!terrorist_sees_over_a_wall(400.0, true), "a wall that hides all of him");
}

// The original's one ray from eye to eye does not take the elite team's sight from the terrorists
#[test]
fn a_terrorist_still_sees_the_top_of_a_head_where_he_fights_on_the_move() {
    assert!(terrorist_sees_with(170.0, true, true));
    assert!(!terrorist_sees_with(170.0, false, true), "the original's sight");
    assert!(!terrorist_sees_with(400.0, true, true), "a wall that hides all of him");
}
